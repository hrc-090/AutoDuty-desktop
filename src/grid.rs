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

impl Delta {
    /// Map old coordinates once on replay. A rectangular paste may straddle
    /// the moved column, so keep its non-contiguous parts in one undo step.
    fn date_first(self, date: Option<usize>, width: usize) -> Result<Self> {
        let old_width = width - usize::from(date.is_none());
        let pivot = date.unwrap_or(old_width);
        Ok(match self {
            Write(r, c, lines) => {
                if c > old_width
                    || r > 1_048_575
                    || lines.len() > 1_048_575 - r
                    || lines.iter().any(|v| v.len() > old_width - c)
                {
                    return Err("旧草稿超出工作表范围".into());
                }
                if c > pivot {
                    return Ok(Write(r, c, lines));
                }
                if lines.iter().all(|v| c + v.len() <= pivot) {
                    return Ok(Write(r, c + 1, lines));
                }
                let mut batch = Vec::new();
                for (i, mut row) in lines.into_iter().enumerate() {
                    if row.len() > pivot - c {
                        let date = row.remove(pivot - c);
                        batch.push(Write(r + i, 0, vec![vec![date]]));
                    }
                    batch.push(Write(r + i, c + 1, vec![row]));
                }
                Batch(batch)
            }
            Insert(r, mut cells) if cells.len() == old_width => {
                if date.is_some() {
                    cells[..=pivot].rotate_right(1);
                } else {
                    cells.insert(0, String::new());
                }
                Insert(r, cells)
            }
            Insert(..) => return Err("旧草稿列数无效".into()),
            Batch(items) => Batch(
                items
                    .into_iter()
                    .map(|d| d.date_first(date, width))
                    .collect::<Result<_>>()?,
            ),
            other => other,
        })
    }
}

// Existing journals contain bare deltas. Preserve that representation for
// ordinary edits and annotate the direction only for undo/redo operations.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Record<T> {
    Edit(T),
    Undo { undo: T },
    Redo { redo: T },
    Layout { date_first: bool },
}

#[derive(Default)]
pub struct Grid {
    pub table: Table,
    pub version: String,
    pub index: Option<Vec<usize>>,
    query: String,
    undo: Vec<Delta>,
    redo: Vec<Delta>,
    path: PathBuf,
    pub widths: Vec<i32>,
    clipboard: Option<arboard::Clipboard>,
    pub choices: VecDeque<Ambiguity>,
    pub alias_version: Option<String>,
    pub conflict: Option<String>,
    journal: blake3::Hasher,
    modified: Option<std::time::SystemTime>,
    // Older drafts address cells in disk order until a layout marker is appended.
    legacy_layout: bool,
    // A recovered draft requires explicit review before its first commit.
    recovered: bool,
    pub pending: bool,
    saved_depth: Option<usize>,
}
impl Grid {
    pub fn load(s: &Service, k: Kind, discard: bool) -> Result<(Self, String)> {
        let snap = s.workbooks.snapshot(k)?;
        let path = s.workbooks.path(k).with_extension("draft");
        let mut message = "";
        let disk_version = snap.version;
        let mut version = disk_version.clone();
        let mut table = snap.table;
        let mut original_date = snap.source_date_index;
        let mut journal = blake3::Hasher::new();
        let mut changes: Vec<Record<Delta>> = Vec::new();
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
                journal.update(&bytes[..end]);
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
                    original_date = table.date_index();
                    if k == Kind::Duty {
                        table.date_first()?;
                    }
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
                        .set_len(journal.count())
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
                .map(|n| match (k, n.as_str()) {
                    (Kind::Alias, _) => 240,
                    (_, "星期") => 76,
                    _ if n.contains("日期") || n.contains("时间") => 218,
                    _ => 100,
                })
                .collect(),
            table,
            version,
            path,
            conflict,
            legacy_layout: journal.count() > 0 && k == Kind::Duty && original_date != Some(0),
            recovered: journal.count() > 0,
            saved_depth: Some(0),
            journal,
            ..Default::default()
        };
        for record in changes {
            let (change, mode) = match record {
                Record::Layout { date_first: true } => {
                    grid.legacy_layout = false;
                    continue;
                }
                Record::Layout { date_first: false } => return Err("无法识别草稿列顺序".into()),
                Record::Edit(d) => (d, Command::Edit),
                Record::Undo { undo } => (undo, Command::Undo),
                Record::Redo { redo } => (redo, Command::Redo),
            };
            let change = if grid.legacy_layout {
                change.date_first(original_date, grid.widths.len())?
            } else {
                change
            };
            grid.validate(&change)?;
            grid.apply_change(change, mode);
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
        self.journal.count() != 0
    }

    pub fn revision(&self) -> (&str, blake3::Hash) {
        (&self.version, self.journal.finalize())
    }

    pub fn revision_id(&self) -> String {
        let (version, journal) = self.revision();
        format!("{version}:{journal}")
    }

    fn check_journal(&self) -> Result<()> {
        match fs::File::open(&self.path) {
            Ok(file)
                if self.dirty()
                    && file.metadata().map_err(err)?.len() == self.journal.count()
                    && blake3::Hasher::new()
                        .update_reader(&file)
                        .map_err(err)?
                        .finalize()
                        == self.journal.finalize() =>
            {
                Ok(())
            }
            Err(e) if !self.dirty() && e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            _ => Err("草稿文件已在外部改变，请重新打开表格".into()),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Recheck the working copy. An unsaved draft may already cover a day
    /// that the saved calendar still marks as free. Insert as one undo step.
    pub fn select_day(&mut self, day: chrono::NaiveDate, add: bool) -> Result<(usize, usize)> {
        let date_col = self.table.date_index().ok_or("未找到值日日期列")?;
        if !add {
            return Ok((self.table.assignment_row(day)?, date_col));
        }
        if let Some(existing) = self.table.find_assignment(day)? {
            return Ok((existing, date_col));
        }
        let task = self
            .table
            .first_task_index()
            .ok_or("请先在值日表中添加岗位列")?;
        let row = self.table.rows.len();
        let mut cells = vec![String::new(); self.widths.len()];
        cells[date_col] = day.to_string();
        self.change(Insert(row, cells), Command::Add)?;
        Ok((row, task))
    }

    fn append(&mut self, change: &Delta, mode: Command) -> Result<()> {
        let entry = match mode {
            Command::Undo => Record::Undo { undo: change },
            Command::Redo => Record::Redo { redo: change },
            _ => Record::Edit(change),
        };
        let mut record = Vec::new();
        if self.legacy_layout && self.dirty() {
            record.extend_from_slice(b"{\"date_first\":true}\n");
        }
        serde_json::to_writer(&mut record, &entry).map_err(err)?;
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
            self.journal.update(&header).update(b"\n");
        } else {
            let mut file = fs::OpenOptions::new()
                .append(true)
                .open(&self.path)
                .map_err(err)?;
            let meta = file.metadata().map_err(err)?;
            if meta.len() != self.journal.count() {
                return Err("草稿文件已在外部改变，请重新打开表格".into());
            }
            // Avoid re-reading a large base table for every keystroke. Always
            // check the full content again before committing or removing it.
            if self.modified.is_none() || meta.modified().ok() != self.modified {
                self.check_journal()?;
            }
            if let Err(e) = file.write_all(&record).and_then(|_| file.sync_data()) {
                let _ = file.set_len(self.journal.count());
                return Err(err(e));
            }
        }
        self.legacy_layout = false;
        self.journal.update(&record);
        self.modified = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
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
                } else if r == old {
                    Truncate(old)
                } else {
                    // Only overwrite existing rows on undo. A truncate already
                    // removes every appended row, including all its columns.
                    values.truncate(old - r);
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
                // Flatten older nested journals as well. Repeating undo and
                // redo must not increase the nesting depth on each cycle.
                let changes: Vec<_> = ds.into_iter().map(|d| self.apply(d)).collect();
                let mut inverses = Vec::with_capacity(changes.len());
                for d in changes.into_iter().rev() {
                    match d {
                        Batch(items) => inverses.extend(items),
                        item => inverses.push(item),
                    }
                }
                Batch(inverses)
            }
        }
    }
    fn change(&mut self, d: Delta, mode: Command) -> Result<()> {
        self.validate(&d)?;
        if self.conflict.is_some() {
            return Err("请先处理 Excel 与草稿的冲突".into());
        }
        let back_to_disk = match mode {
            Command::Undo => self.undo.len().checked_sub(1),
            Command::Redo => Some(self.undo.len() + 1),
            _ => None,
        };
        if self.dirty() && back_to_disk.is_some() && back_to_disk == self.saved_depth {
            self.check_journal()?;
            fs::remove_file(&self.path).map_err(err)?;
            self.journal.reset();
            self.modified = None;
            self.recovered = false;
        } else {
            self.append(&d, mode)?;
        }
        self.apply_change(d, mode);
        self.pending = self.dirty() && !self.recovered;
        Ok(())
    }

    fn apply_change(&mut self, d: Delta, mode: Command) {
        if mode != Command::Resolve {
            self.choices.clear();
        }
        let inv = self.apply(d);
        match mode {
            Command::Undo => {
                // An undo across an autosave boundary can be the first record
                // after a restart. The older undo stack is then unavailable.
                if self.undo.pop().is_none() {
                    self.saved_depth = None;
                }
                self.redo.push(inv)
            }
            Command::Redo => {
                self.redo.pop();
                self.undo.push(inv)
            }
            _ => {
                if self.saved_depth.is_some_and(|d| d > self.undo.len()) {
                    self.saved_depth = None;
                }
                self.redo.clear();
                self.undo.push(inv)
            }
        }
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
        self.query.clear();
        Ok((r, c))
    }

    pub fn count(&self) -> usize {
        self.index.as_ref().map_or(self.table.rows.len(), Vec::len)
    }
    pub fn number(&self, i: usize) -> usize {
        self.index.as_ref().map_or(i, |v| v[i])
    }

    fn filter(&mut self, text: &str) -> Result<usize> {
        self.index = if text.is_empty() {
            None
        } else if let Some(v) = text.strip_prefix('#') {
            let pos = v.parse::<usize>().map_err(|_| "请在 # 后输入有效行号")?;
            Some(
                pos.checked_sub(1)
                    .filter(|&i| i < self.table.rows.len())
                    .into_iter()
                    .collect(),
            )
        } else {
            Some(
                self.table
                    .rows
                    .iter()
                    .enumerate()
                    .filter_map(|(i, row)| row.iter().any(|s| s.contains(text)).then_some(i))
                    .collect(),
            )
        };
        self.query = text.into();
        Ok(if self.count() == 0 { 0 } else { self.number(0) })
    }
    pub fn command(&mut self, cmd: Command, r: usize, c: usize, text: &str) -> Result<usize> {
        let n = self.table.rows.len();
        if matches!(
            cmd,
            Command::Edit | Command::Delete | Command::Copy | Command::Paste
        ) && self
            .index
            .as_ref()
            .is_some_and(|rows| rows.binary_search(&r).is_err())
        {
            return Err("请先选择筛选结果中的行".into());
        }
        let delta = match cmd {
            Command::Find => return self.filter(text),
            Command::Edit
                if self
                    .table
                    .rows
                    .get(r)
                    .and_then(|line| line.get(c))
                    .is_some_and(|old| old == text) =>
            {
                return Ok(r);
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
            self.query.clear();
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
            false,
        )
    }

    /// Only overwrite the exact external revision that the user confirmed.
    pub fn overwrite(&mut self, s: &Service, k: Kind, confirmed: &str) -> Result<String> {
        if self.conflict.as_deref() != Some(confirmed) || !self.dirty() {
            return Err("冲突版本已变化，请重新核对".into());
        }
        self.commit(s, k, Edit::Save(self.table.clone()), confirmed, false)
    }

    pub fn autosave(&mut self, s: &Service, k: Kind) -> Result<()> {
        if !self.pending
            || !self.choices.is_empty()
            || self.conflict.is_some()
            || !s.config().auto_save
        {
            return Ok(());
        }
        self.pending = false;
        self.commit(
            s,
            k,
            Edit::Save(self.table.clone()),
            &self.version.clone(),
            true,
        )?;
        Ok(())
    }

    fn commit(
        &mut self,
        s: &Service,
        k: Kind,
        edit: Edit,
        expected: &str,
        automatic: bool,
    ) -> Result<String> {
        self.check_journal()?;
        let import = matches!(edit, Edit::Import(_) | Edit::ReviewedImport(_));
        let result = s.workbooks.edit(k, edit, expected)?;
        if result.conflict {
            self.conflict = Some(result.version);
            return Err(result.message);
        }
        if !result.success {
            return Err(result.message);
        }
        if self.dirty() {
            self.check_journal()
                .map_err(|_| "Excel 已保存，但草稿在保存时发生变化，已保留草稿")?;
            if import {
                Self::archive(&self.path)?;
            } else {
                fs::remove_file(&self.path)
                    .map_err(|e| format!("Excel 已保存，但未能清除草稿：{e}"))?;
            }
        }
        if automatic {
            // Preserve the working buffer, including the active filter, empty
            // rows and cursor coordinates while new keystrokes are queued.
            self.version = result.version;
            self.journal.reset();
            self.modified = None;
            self.saved_depth = Some(self.undo.len());
            return Ok(result.message);
        }
        let mut next = Self::load(s, k, false)?.0;
        if next.table.headers == self.table.headers {
            next.widths.clone_from(&self.widths);
            if !import && self.index.is_some() {
                // Rebuild the previously validated filter: saving may compact
                // empty alias rows or replace the search term with a full name.
                next.filter(&self.query)?;
            }
        }
        if next.version == result.version {
            next.choices = result.ambiguities.into();
            next.alias_version = result.alias_version;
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
