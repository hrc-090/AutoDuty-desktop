//! Workbook editor. Each draft stores its base once, followed by reversible changes.
//! A change is journaled before it is applied to the in-memory sheet.
use autoduty_core::{Ambiguity, Edit, Kind, Result, Service, Table};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Deserialize)]
struct Base {
    version: String,
    table: Table,
}

#[derive(Clone, Serialize, Deserialize)]
enum Delta {
    Write(usize, usize, Vec<Vec<String>>),
    Insert(usize, Vec<String>),
    Remove(usize),
    Truncate(usize),
    Batch(Vec<Delta>),
}
use crate::Command;
use Delta::*;

#[derive(Default)]
pub struct Grid {
    pub table: Table,
    pub version: String,
    pub index: Option<Vec<usize>>,
    undo: Vec<Delta>,
    redo: Vec<Delta>,
    path: PathBuf,
    pub widths: Vec<i32>,
    clipboard: Option<arboard::Clipboard>,
    pub choices: VecDeque<Ambiguity>,
    pub conflict: Option<String>,
    journal_len: u64,
}
impl Grid {
    pub fn load(s: &Service, k: Kind, discard: bool) -> Result<(Self, String)> {
        let snap = s.workbooks.snapshot(k)?;
        let path = s.workbooks.path(k).with_extension("draft");
        let mut message = "已读取本地工作簿";
        let disk_version = snap.version;
        let mut version = disk_version.clone();
        let mut table = snap.table;
        let mut journal_len = 0;
        let mut changes = Vec::new();
        if path.try_exists().map_err(err)? {
            if discard {
                Self::archive(&path)?;
                message = "已重载工作簿，旧草稿已归档";
            } else {
                let bytes = fs::read(&path).map_err(err)?;
                // A partial final record after a crash was never committed. Keep a
                // copy for inspection and repair the tail before the next append.
                let end = bytes
                    .iter()
                    .rposition(|&b| b == b'\n')
                    .ok_or("草稿不完整，可重载归档后读取 Excel")?
                    + 1;
                journal_len = end as u64;
                let mut lines = std::str::from_utf8(&bytes[..end]).map_err(err)?.lines();
                let first = lines.next().ok_or("草稿缺少版本")?;
                if first.starts_with('{') {
                    let base: Base = serde_json::from_str(first).map_err(err)?;
                    let width = base.table.headers.len();
                    if !(1..=16_384).contains(&width)
                        || base.table.rows.len() >= 1_048_576
                        || base.table.rows.iter().any(|r| r.len() != width)
                    {
                        return Err("草稿行列数无效，原文件已保留".into());
                    }
                    version = base.version;
                    table = base.table;
                } else if first != version {
                    // The beta.1 journal had only a hash and deltas, not a base table.
                    return Err("旧草稿与磁盘版本冲突，无法安全回放。可重载归档后读取 Excel".into());
                }
                for line in lines {
                    changes.push(serde_json::from_str(line).map_err(err)?);
                }
                message = "已恢复本地草稿，请核对后保存";
                if end != bytes.len() {
                    fs::copy(&path, Self::backup(&path)).map_err(err)?;
                    fs::OpenOptions::new()
                        .write(true)
                        .open(&path)
                        .map_err(err)?
                        .set_len(journal_len)
                        .map_err(err)?;
                    message = "已恢复完整编辑，末尾不完整的记录已备份";
                }
            }
        }
        let conflict = (version != disk_version).then_some(disk_version);
        let mut grid = Self {
            widths: table
                .headers
                .iter()
                .map(|n| if n.contains("日期") { 235 } else { 112 })
                .collect(),
            table,
            version,
            path,
            conflict,
            journal_len,
            ..Default::default()
        };
        for change in changes {
            grid.validate(&change)?;
            let inverse = grid.apply(change);
            grid.undo.push(inverse);
        }
        Ok((grid, message.into()))
    }

    fn backup(path: &Path) -> PathBuf {
        path.with_extension(format!(
            "{}.draft.bak",
            chrono::Local::now().timestamp_micros()
        ))
    }

    fn archive(path: &Path) -> Result<()> {
        fs::rename(path, Self::backup(path)).map_err(err)
    }

    pub fn dirty(&self) -> bool {
        self.journal_len != 0
    }

    fn append(&mut self, change: &Delta) -> Result<()> {
        let mut record = serde_json::to_vec(change).map_err(err)?;
        record.push(b'\n');
        if !self.dirty() {
            let mut file =
                NamedTempFile::new_in(self.path.parent().ok_or("无效的草稿路径")?).map_err(err)?;
            #[derive(Serialize)]
            struct Header<'a> {
                version: &'a str,
                table: &'a Table,
            }
            let header = serde_json::to_vec(&Header {
                version: &self.version,
                table: &self.table,
            })
            .map_err(err)?;
            file.write_all(&header)
                .and_then(|_| file.write_all(b"\n"))
                .and_then(|_| file.write_all(&record))
                .and_then(|_| file.as_file().sync_data())
                .map_err(err)?;
            file.persist_noclobber(&self.path)
                .map_err(|e| format!("无法创建草稿，请重载检查：{}", e.error))?;
            self.journal_len = (header.len() + 1 + record.len()) as u64;
        } else {
            let mut file = fs::OpenOptions::new()
                .append(true)
                .open(&self.path)
                .map_err(err)?;
            if file.metadata().map_err(err)?.len() != self.journal_len {
                return Err("草稿文件已在外部改变，请重新打开表格".into());
            }
            if let Err(e) = file.write_all(&record) {
                let _ = file.set_len(self.journal_len);
                return Err(err(e));
            }
            self.journal_len += record.len() as u64;
        }
        Ok(())
    }

    fn validate(&self, d: &Delta) -> Result<()> {
        let mut len = self.table.rows.len();
        let width = self.widths.len();
        fn check(d: &Delta, n: &mut usize, w: usize) -> bool {
            match d {
                Write(r, c, v) => {
                    *r <= *n
                        && v.len() <= 1048575 - r
                        && v.iter().all(|l| l.len() <= w.saturating_sub(*c) && *c <= w)
                        && {
                            *n = (*n).max(r + v.len());
                            true
                        }
                }
                Insert(r, v) => {
                    *r <= *n && *n < 1048575 && v.len() == w && {
                        *n += 1;
                        true
                    }
                }
                Remove(r) => {
                    *r < *n && {
                        *n -= 1;
                        true
                    }
                }
                Truncate(r) => {
                    *r <= *n && {
                        *n = *r;
                        true
                    }
                }
                Batch(ds) => ds.iter().all(|d| check(d, n, w)),
            }
        }
        check(d, &mut len, width)
            .then_some(())
            .ok_or("编辑超出工作表范围，请检查行列数".into())
    }
    fn apply(&mut self, d: Delta) -> Delta {
        let rows = &mut self.table.rows;
        match d {
            Write(r, c, mut values) => {
                let old = rows.len();
                if r + values.len() > old {
                    rows.resize_with(r + values.len(), || vec![String::new(); self.widths.len()]);
                }
                for (i, line) in values.iter_mut().enumerate() {
                    for (j, v) in line.iter_mut().enumerate() {
                        std::mem::swap(v, &mut rows[r + i][c + j]);
                    }
                }
                if rows.len() == old {
                    Write(r, c, values)
                } else {
                    Batch(vec![Write(r, c, values), Truncate(old)])
                }
            }
            Insert(r, v) => {
                rows.insert(r, v);
                Remove(r)
            }
            Remove(r) => Insert(r, rows.remove(r)),
            Truncate(r) => Write(r, 0, rows.split_off(r)),
            Batch(ds) => {
                let mut inverses: Vec<_> = ds.into_iter().map(|d| self.apply(d)).collect();
                inverses.reverse();
                Batch(inverses)
            }
        }
    }
    fn change(&mut self, d: Delta, mode: Command) -> Result<()> {
        self.validate(&d)?;
        if self.conflict.is_some() {
            return Err("请先处理 Excel 与草稿的冲突".into());
        }
        self.append(&d)?;
        if mode != Command::Resolve {
            self.choices.clear();
        }
        let inv = self.apply(d);
        match mode {
            Command::Undo => {
                self.undo.pop();
                self.redo.push(inv)
            }
            Command::Redo => {
                self.redo.pop();
                self.undo.push(inv)
            }
            _ => {
                self.redo.clear();
                self.undo.push(inv)
            }
        }
        Ok(())
    }
    pub fn resolve(&mut self, selected: &str) -> Result<(usize, usize)> {
        let item = self.choices.front().ok_or("没有待确认的姓名")?;
        let r = item.line.checked_sub(2).ok_or("无效的行号")?;
        let c = item.col;
        let current = self
            .table
            .rows
            .get(r)
            .and_then(|row| row.get(c))
            .ok_or("请重新填充姓名")?;
        let next = item.replacement(current, selected)?;
        self.change(Write(r, c, vec![vec![next]]), Command::Resolve)?;
        self.choices.pop_front();
        self.index = None;
        Ok((r, c))
    }

    pub fn count(&self) -> usize {
        self.index.as_ref().map_or(self.table.rows.len(), Vec::len)
    }
    pub fn number(&self, i: usize) -> usize {
        self.index.as_ref().map_or(i, |v| v[i])
    }
    pub fn command(&mut self, cmd: Command, r: usize, c: usize, text: &str) -> Result<usize> {
        let n = self.table.rows.len();
        let delta = match cmd {
            Command::Find => {
                self.index = if text.is_empty() {
                    None
                } else if let Some(v) = text.strip_prefix('#') {
                    let pos = v.parse::<usize>().map_err(err)?;
                    if !(1..=n).contains(&pos) {
                        return Err("找不到该行".into());
                    }
                    Some(vec![pos - 1])
                } else {
                    Some(
                        self.table
                            .rows
                            .iter()
                            .enumerate()
                            .filter_map(|(i, row)| {
                                row.iter().any(|s| s.contains(text)).then_some(i)
                            })
                            .collect(),
                    )
                };
                return Ok(if self.count() == 0 { 0 } else { self.number(0) });
            }
            Command::Edit if r < n => Write(r, c, vec![vec![text.into()]]),
            Command::Edit => return Err("请先添加行".into()),
            Command::Delete => Remove(r),
            Command::Add => Insert(n, vec![String::new(); self.widths.len()]),
            Command::Undo => self.undo.last().cloned().ok_or("没有可撤销的编辑")?,
            Command::Redo => self.redo.last().cloned().ok_or("没有可重做的编辑")?,
            Command::Copy | Command::Paste => {
                if self.clipboard.is_none() {
                    self.clipboard = Some(arboard::Clipboard::new().map_err(err)?);
                }
                let clip = self.clipboard.as_mut().unwrap();
                if cmd == Command::Copy {
                    let (h, w) = text.split_once(':').ok_or("请填写行数:列数")?;
                    let (h, w) = (
                        h.parse::<usize>().map_err(err)?,
                        w.parse::<usize>().map_err(err)?,
                    );
                    if h == 0
                        || w == 0
                        || (self.index.is_some() && h > 1)
                        || h > n.saturating_sub(r)
                        || w > self.widths.len().saturating_sub(c)
                    {
                        return Err("复制范围无效".into());
                    }
                    clip.set_text(
                        self.table.rows[r..r + h]
                            .iter()
                            .map(|v| v[c..c + w].join("\t"))
                            .collect::<Vec<_>>()
                            .join("\r\n"),
                    )
                    .map_err(err)?;
                    return Ok(r);
                }
                let data = clip.get_text().map_err(err)?;
                if self.index.is_some() && data.lines().count() > 1 {
                    return Err("多行粘贴前请清除筛选".into());
                }
                Write(
                    r,
                    c,
                    data.lines()
                        .map(|l| l.split('\t').map(String::from).collect())
                        .collect(),
                )
            }
            _ => return Err("未知编辑".into()),
        };
        self.change(delta, cmd)?;
        if !matches!(cmd, Command::Edit | Command::Paste) {
            self.index = None;
        }
        Ok(if cmd == Command::Add {
            n
        } else {
            r.min(self.table.rows.len().saturating_sub(1))
        })
    }
    pub fn save(&mut self, s: &Service, k: Kind, edit: Option<Edit>) -> Result<String> {
        if self.conflict.is_some() {
            return Err("请先处理 Excel 与草稿的冲突".into());
        }
        self.commit(
            s,
            k,
            edit.unwrap_or_else(|| Edit::Save(self.table.clone())),
            &self.version.clone(),
        )
    }

    /// Only overwrite the exact external revision that the user confirmed.
    pub fn overwrite(&mut self, s: &Service, k: Kind, confirmed: &str) -> Result<String> {
        if self.conflict.as_deref() != Some(confirmed) || !self.dirty() {
            return Err("冲突版本已变化，请重新核对".into());
        }
        self.commit(s, k, Edit::Save(self.table.clone()), confirmed)
    }

    fn commit(&mut self, s: &Service, k: Kind, edit: Edit, expected: &str) -> Result<String> {
        let import = matches!(edit, Edit::Import(_));
        let result = s.workbooks.edit(k, edit, expected)?;
        if result.conflict {
            self.conflict = Some(result.version);
            return Err(result.message);
        }
        if !result.success {
            return Err(result.message);
        }
        if self.dirty() {
            if import {
                Self::archive(&self.path)?;
            } else {
                fs::remove_file(&self.path)
                    .map_err(|e| format!("Excel 已保存，但未能清除草稿：{e}"))?;
            }
        }
        let mut next = Self::load(s, k, false)?.0;
        if next.table.headers == self.table.headers {
            next.widths.clone_from(&self.widths);
        }
        if next.version == result.version {
            next.choices = result.ambiguities.into();
        }
        *self = next;
        Ok(result.message)
    }
}
pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests;
