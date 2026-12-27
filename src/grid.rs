use autoduty_core::{Edit, Kind, Result, Service, Table};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::PathBuf};

#[derive(Clone, Serialize, Deserialize)]
enum Delta {
    Write(usize, usize, Vec<Vec<String>>),
    Insert(usize, Vec<String>),
    Remove(usize),
    Truncate(usize),
    Batch(Vec<Delta>),
}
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
}
impl Grid {
    pub fn load(s: &Service, k: Kind, discard: bool) -> Result<(Self, String)> {
        let snap = s.workbooks.snapshot(k)?;
        let path = s.workbooks.path(k).with_extension("draft");
        let mut g = Self {
            widths: snap
                .table
                .headers
                .iter()
                .map(|n| if n.contains("日期") { 235 } else { 112 })
                .collect(),
            table: snap.table,
            version: snap.version,
            path,
            ..Default::default()
        };
        let mut msg = "已读取本地工作簿".to_string();
        if g.path.try_exists().map_err(err)? {
            if discard {
                fs::rename(
                    &g.path,
                    g.path
                        .with_extension(format!("{}.bak", chrono::Local::now().timestamp_micros())),
                )
                .map_err(err)?;
            } else {
                let data = fs::read_to_string(&g.path).map_err(err)?;
                let mut lines = data.lines();
                if lines.next() != Some(&g.version) {
                    return Err("外部文件与草稿版本冲突。请先备份目录中的 .draft 文件，重载可归档草稿并使用磁盘版本".into());
                }
                for line in lines {
                    let d = serde_json::from_str(line).map_err(err)?;
                    g.validate(&d)?;
                    let inv = g.apply(d);
                    g.undo.push(inv);
                }
                msg = "已恢复本地草稿，请核对后保存".into();
            }
        }
        Ok((g, msg))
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
    fn change(&mut self, d: Delta, mode: &str) -> Result<()> {
        self.validate(&d)?;
        let mut buf = serde_json::to_vec(&d).map_err(err)?;
        buf.push(b'\n');
        let mut file = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&self.path)
            .map_err(err)?;
        if file.metadata().map_err(err)?.len() == 0 {
            writeln!(file, "{}", self.version).map_err(err)?;
        }
        file.write_all(&buf).map_err(err)?;
        let inv = self.apply(d);
        match mode {
            "undo" => {
                self.undo.pop();
                self.redo.push(inv)
            }
            "redo" => {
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
    pub fn count(&self) -> usize {
        self.index.as_ref().map_or(self.table.rows.len(), Vec::len)
    }
    pub fn number(&self, i: usize) -> usize {
        self.index.as_ref().map_or(i, |v| v[i])
    }
    pub fn command(&mut self, cmd: &str, r: usize, c: usize, text: &str) -> Result<usize> {
        let n = self.table.rows.len();
        let delta = match cmd {
            "find" => {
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
            "edit" => Write(r, c, vec![vec![text.into()]]),
            "delete" => Remove(r),
            "add" => Insert(n, vec![String::new(); self.widths.len()]),
            "undo" => self.undo.last().cloned().ok_or("没有可撤销的编辑")?,
            "redo" => self.redo.last().cloned().ok_or("没有可重做的编辑")?,
            "copy" | "paste" => {
                if self.clipboard.is_none() {
                    self.clipboard = Some(arboard::Clipboard::new().map_err(err)?);
                }
                let clip = self.clipboard.as_mut().unwrap();
                if cmd == "copy" {
                    let (h, w) = text.split_once(':').ok_or("请填写行数:列数")?;
                    let (h, w) = (
                        h.parse::<usize>().map_err(err)?,
                        w.parse::<usize>().map_err(err)?,
                    );
                    if h == 0
                        || w == 0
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
        if !matches!(cmd, "edit" | "paste") {
            self.index = None;
        }
        Ok(if cmd == "add" {
            n
        } else {
            r.min(self.table.rows.len().saturating_sub(1))
        })
    }
    pub fn save(&mut self, s: &Service, k: Kind, edit: Option<Edit>) -> Result<String> {
        let result = s.workbooks.edit(
            k,
            edit.unwrap_or_else(|| Edit::Save(self.table.clone())),
            &self.version,
        )?;
        if !result.success {
            return Err(result.message);
        }
        let mut msg = result.message;
        for a in result.ambiguities.iter().take(3) {
            msg.push_str(&format!(
                " · 第 {} 行第 {} 列 {} 请选填 {}",
                a.line - 1,
                a.col + 1,
                a.original,
                a.names.join(" / ")
            ));
        }
        *self = Self::load(s, k, true)?.0;
        Ok(msg)
    }
}
pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[test]
fn journal_roundtrip_and_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let s = Service::new(dir.path().into()).unwrap();
    let k = Kind::Duty;
    let mut g = Grid::load(&s, k, false).unwrap().0;
    let old = g.table.clone();
    g.change(
        Write(
            1,
            1,
            vec![vec!["甲".into(), "乙".into()], vec!["丙".into()]],
        ),
        "paste",
    )
    .unwrap();
    let new = g.table.clone();
    g.command("undo", 0, 0, "").unwrap();
    assert_eq!(g.table, old);
    g.command("redo", 0, 0, "").unwrap();
    assert_eq!(g.table, new);
    let mut h = Grid::load(&s, k, false).unwrap().0;
    assert_eq!(h.table, new);
    assert!(h.command("edit", 0, 500, "x").is_err());
    s.workbooks.edit(k, Edit::Save(new), &g.version).unwrap();
    assert!(h.save(&s, k, None).is_err());
    assert!(Grid::load(&s, k, false).is_err());
}
