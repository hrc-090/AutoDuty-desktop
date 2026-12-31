//! Slint bindings for the virtual sheet. Only the worker owns the grid and disk I/O.
use crate::{
    Column, Command, Grid, MainWindow, Queue, Review, Row, Sheet, State, grid::err, message, model,
    ui,
};
use autoduty_core::{Edit, Kind, Result, manual_date};
use chrono::NaiveDate;
use slint::{ComponentHandle, Model, ModelRc};

pub(crate) fn kind(page: i32) -> Option<Kind> {
    match page {
        1 => Some(Kind::Duty),
        2 => Some(Kind::Alias),
        _ => None,
    }
}

fn row(number: usize, cells: Vec<String>) -> Row {
    Row {
        number: number as i32,
        cells: model(cells.into_iter().map(Into::into).collect()),
    }
}

pub fn reset(w: &MainWindow) {
    let sheet = w.global::<Sheet>();
    sheet.set_focus_entry(false);
    sheet.set_rows(ModelRc::default());
    sheet.set_columns(ModelRc::default());
    sheet.set_total(0);
    sheet.set_r(0);
    sheet.set_c(0);
    sheet.set_cell("".into());
    sheet.set_scroll(0.);
    sheet.set_query("".into());
    sheet.set_conflict("".into());
    sheet.set_revision("".into());
    sheet.set_choice("".into());
    sheet.set_dirty(false);
    sheet.set_pending(false);
    sheet.set_can_undo(false);
    sheet.set_can_redo(false);
    sheet.set_filtered(false);
    sheet.set_busy(false);
}

pub fn bind(window: &MainWindow, q: &Queue) {
    let jobs = q.clone();
    let w = window.as_weak();
    window.global::<Sheet>().on_view(move |first, num| {
        if let Some(w) = w.upgrade()
            && let Some(k) = kind(w.get_page())
        {
            jobs.run(move |st| {
                if st.grid.as_ref().is_some_and(|(t, _)| k == *t) {
                    st.render(k, first.max(0) as usize, num.max(1) as usize, false, None)?
                }
                Ok(())
            })
        }
    });
    let jobs = q.clone();
    let w = window.as_weak();
    window.global::<Sheet>().on_resize(move |col, size| {
        if let Some(w) = w.upgrade()
            && let Some(k) = kind(w.get_page())
        {
            let sheet = w.global::<Sheet>();
            let first = sheet.get_base();
            let count = sheet.get_count();
            jobs.run(move |st| {
                if let Some(v) = st.sheet(k)?.widths.get_mut(col as usize) {
                    *v = size.clamp(65, 600);
                }
                st.render(k, first as usize, count as usize, true, None)
            })
        }
    });
}

impl State {
    // The same queue serializes keystrokes, saves, navigation and shutdown.
    pub(crate) fn leave_sheet(&mut self) {
        if let Some((k, mut grid)) = self.grid.take()
            && let Err(e) = grid.autosave(&self.s, k)
        {
            message(&self.w, format!("自动保存失败，已保留草稿。{e}"));
        }
        self.review = None;
    }

    fn autosave(&mut self, k: Kind, revision: &str) -> Result<()> {
        let service = self.s.clone();
        let g = self.sheet(k)?;
        if g.revision_id() != revision || !g.pending {
            return Ok(());
        }
        let result = g.autosave(&service, k);
        let dirty = g.dirty();
        let revision = g.revision_id();
        let conflict = g.conflict.clone().unwrap_or_default();
        ui(&self.w, move |w| {
            if kind(w.get_page()) == Some(k) {
                let sheet = w.global::<Sheet>();
                sheet.set_pending(false);
                sheet.set_dirty(dirty);
                sheet.set_revision(revision.into());
                sheet.set_conflict(conflict.into());
            }
        });
        result.map_err(|e| format!("自动保存失败，已保留草稿。{e}"))
    }

    pub(crate) fn sheet(&mut self, k: Kind) -> Result<&mut Grid> {
        self.grid
            .as_mut()
            .filter(|(t, _)| *t == k)
            .map(|(_, g)| g)
            .ok_or("请先重载工作表".into())
    }

    fn render(
        &mut self,
        k: Kind,
        start: usize,
        count: usize,
        header: bool,
        selection: Option<(usize, usize)>,
    ) -> Result<()> {
        let g = self.sheet(k)?;
        let total = g.count();
        let pending = g.pending && g.choices.is_empty();
        let start = start.min(total.saturating_sub(1));
        let data = (start..(start + count).min(total))
            .map(|i| {
                let r = g.number(i);
                (r, g.table.rows[r].clone())
            })
            .collect::<Vec<_>>();
        let columns = header.then(|| (g.table.headers.clone(), g.widths.clone()));
        let selected = selection.map(|(r, c)| {
            let value = g
                .table
                .rows
                .get(r)
                .filter(|_| total > 0)
                .and_then(|v| v.get(c))
                .cloned()
                .unwrap_or_default();
            (r, c, value)
        });
        let dirty = g.dirty();
        let revision = g.revision_id();
        let can_undo = g.can_undo();
        let can_redo = g.can_redo();
        let filtered = g.index.is_some();
        let conflict = g.conflict.clone().unwrap_or_default();
        let choice = g.choices.front().map(|item| {
            (
                format!(
                    "待确认 {} 处   ·   第 {} 行  {}  ·  {}",
                    g.choices.len(),
                    item.line - 1,
                    g.table.headers[item.col],
                    item.original
                ),
                item.names.clone(),
            )
        });
        let pending = pending && self.s.config().auto_save;
        ui(&self.w, move |w| {
            if kind(w.get_page()) != Some(k) {
                return;
            }
            let sheet = w.global::<Sheet>();
            if let Some((names, widths)) = columns {
                let mut offset = 0;
                sheet.set_columns(model(
                    names
                        .into_iter()
                        .zip(widths)
                        .map(|(name, size)| {
                            let x = offset;
                            offset += size;
                            Column {
                                name: name.into(),
                                size,
                                offset: x,
                            }
                        })
                        .collect(),
                ));
                sheet.set_span(offset);
            }
            sheet.set_total(total as i32);
            sheet.set_base(start as i32);
            sheet.set_rows(model(data.into_iter().map(|(i, v)| row(i, v)).collect()));
            sheet.set_dirty(dirty);
            sheet.set_pending(pending);
            sheet.set_revision(revision.into());
            sheet.set_can_undo(can_undo);
            sheet.set_can_redo(can_redo);
            sheet.set_filtered(filtered);
            sheet.set_conflict(conflict.into());
            let (label, names) = choice.unwrap_or_default();
            if sheet.get_choice().as_str() != label {
                sheet.set_choice(label.into());
                sheet.set_names(model(names.into_iter().map(Into::into).collect()));
                sheet.set_selected(-1);
            }
            if let Some((r, c, value)) = selected {
                sheet.set_r(r as i32);
                sheet.set_c(c as i32);
                sheet.set_cell(value.into());
            }
        });
        Ok(())
    }

    pub(crate) fn load(&mut self, k: Kind, discard: bool, count: usize) -> Result<()> {
        self.load_at(k, discard, count, None)
    }

    fn load_at(
        &mut self,
        k: Kind,
        discard: bool,
        count: usize,
        date: Option<(NaiveDate, bool)>,
    ) -> Result<()> {
        if self.grid.as_ref().is_some_and(|(old, _)| *old != k) {
            self.leave_sheet();
        }
        let (mut g, mut msg) = Grid::load(&self.s, k, discard)?;
        let mut added = false;
        let selection = if let Some((day, add)) = date {
            let before = g.table.rows.len();
            match g.select_day(day, add) {
                Ok(cell) => {
                    added = g.table.rows.len() > before;
                    if added {
                        msg = format!("已添加 {day}，请填写值日人员");
                    } else if add {
                        msg = format!("{day} 已有排班，已定位到原行");
                    }
                    cell
                }
                Err(error) => {
                    msg = format!("未定位到 {day}。{error}");
                    (0, 0)
                }
            }
        } else {
            (0, 0)
        };
        let first = selection.0.saturating_sub(count.saturating_sub(5) / 2);
        self.grid = Some((k, g));
        self.render(k, first, count, true, Some(selection))?;
        self.scroll_to(k, first, true);
        if added {
            ui(&self.w, move |w| {
                if kind(w.get_page()) == Some(k) {
                    w.global::<Sheet>().set_focus_entry(true);
                }
            });
        }
        message(&self.w, msg);
        Ok(())
    }

    fn scroll_to(&self, k: Kind, first: usize, clear: bool) {
        ui(&self.w, move |w| {
            if kind(w.get_page()) == Some(k) {
                let sheet = w.global::<Sheet>();
                if clear {
                    sheet.set_query("".into());
                }
                sheet.set_scroll(-(first as f32) * 34.);
            }
        });
    }

    fn external(&mut self, k: Kind, count: usize) -> Result<()> {
        let version = self.s.workbooks.version(k)?;
        if self.grid.is_none() {
            return self.load(k, false, count);
        }
        let g = self.sheet(k)?;
        if g.version == version {
            if g.conflict.take().is_some() {
                ui(&self.w, move |w| {
                    if kind(w.get_page()) == Some(k) {
                        w.global::<Sheet>().set_conflict(Default::default());
                    }
                });
            }
            return Ok(());
        }
        if !g.dirty() {
            self.load(k, false, count)?;
            message(&self.w, "已同步外部修改");
        } else {
            g.conflict = Some(version.clone());
            ui(&self.w, move |w| {
                if kind(w.get_page()) == Some(k) {
                    w.global::<Sheet>().set_conflict(version.into());
                }
            });
        }
        Ok(())
    }

    fn check_confirmation(&mut self, k: Kind, revision: &str, row_changed: bool) -> Result<()> {
        let disk = self.s.workbooks.version(k)?;
        let g = self.sheet(k)?;
        if row_changed || g.version != disk || g.revision_id() != revision {
            return Err("表格或选中行已变化，请重新确认".into());
        }
        Ok(())
    }

    fn persist(
        &mut self,
        cmd: Command,
        selection: Selection,
        token: i32,
        confirmed: String,
    ) -> Result<()> {
        let Selection {
            k,
            count,
            start,
            r,
            c,
        } = selection;
        let result = if cmd == Command::Assign && k == Kind::Duty {
            self.save_plan(token)
        } else if cmd == Command::LoadFile {
            self.import_reviewed(k, token)
        } else {
            let s = self.s.clone();
            let g = self.sheet(k)?;
            match cmd {
                Command::Overwrite => g.overwrite(&s, k, &confirmed),
                Command::Fill => g.save(&s, k, Some(Edit::FillDraft(g.table.clone()))),
                Command::Save => g.save(&s, k, None),
                _ => return Err("该工作表不支持此操作".into()),
            }
        };
        let g = self.sheet(k)?;
        // A failed save must still surface a newly detected conflict.
        let reset = result.is_ok() && cmd == Command::LoadFile;
        let (first, row, col) = if reset {
            (0, 0, 0)
        } else {
            let row = g.index.as_ref().map_or_else(
                || r.min(g.count().saturating_sub(1)),
                |rows| {
                    rows.get(rows.binary_search(&r).unwrap_or(0))
                        .copied()
                        .unwrap_or(0)
                },
            );
            (
                start.min(g.count().saturating_sub(1)),
                row,
                c.min(g.widths.len().saturating_sub(1)),
            )
        };
        self.scroll_to(k, first, reset);
        self.render(k, first, count, true, Some((row, col)))?;
        message(&self.w, result?);
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) use crate::desktop::pick;

#[cfg(not(windows))]
pub(crate) fn pick(save_as: Option<&str>) -> Result<Option<std::path::PathBuf>> {
    use std::process::Command;
    let mut zenity = Command::new("zenity");
    let mut kde = Command::new("kdialog");
    zenity.arg("--file-selection");
    if let Some(name) = save_as {
        zenity
            .args([
                "--save",
                "--title=导出月表到新文件",
                "--file-filter=Excel | *.xlsx",
            ])
            .arg(format!("--filename={name}"));
        kde.args([
            "--getsavefilename",
            name,
            "Excel (*.xlsx)",
            "--title",
            "导出月表到新文件",
        ]);
    } else {
        zenity.args(["--title=导入工作表", "--file-filter=Excel | *.xls *.xlsx"]);
        kde.args([
            "--getopenfilename",
            ".",
            "Excel (*.xls *.xlsx)",
            "--title",
            "导入工作表",
        ]);
    }
    for mut app in [zenity, kde] {
        match app.output() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(err(e)),
            Ok(out) if out.status.code() == Some(1) => return Ok(None),
            Ok(out) if out.status.success() => {
                let path = String::from_utf8(out.stdout).map_err(err)?;
                let path = path.trim_end_matches(['\n', '\r']);
                return Ok((!path.is_empty()).then(|| path.into()));
            }
            Ok(_) => return Err("文件选择器启动失败".into()),
        }
    }
    Err("选择 Excel 文件需要安装 zenity 或 kdialog".into())
}

pub fn action(w: &MainWindow, q: &Queue, cmd: Command) {
    use Command::*;
    let Some(k) = kind(w.get_page()) else { return };
    let sheet = w.global::<Sheet>();
    if sheet.get_busy() && cmd != External {
        return;
    }
    let r = sheet.get_r().max(0) as usize;
    let c = sheet.get_c().max(0) as usize;
    let start = (-sheet.get_scroll() / 34.) as usize;
    let count = sheet.get_count().max(5) as usize;
    let date = if cmd == Page && k == Kind::Duty {
        manual_date(&w.get_edit_date())
            .ok()
            .map(|day| (day, w.get_add_day()))
    } else {
        None
    };
    let text = match cmd {
        Autosave => sheet.get_revision(),
        Find => sheet.get_query(),
        Copy => sheet.get_extent(),
        Resolve => sheet
            .get_names()
            .row_data(sheet.get_selected() as usize)
            .unwrap_or_default(),
        Overwrite => w.get_confirmed_version(),
        _ => sheet.get_cell(),
    }
    .to_string();
    let review = w.global::<Review>();
    let token = review.get_token();
    let selected = review.get_selected();
    let confirmed = matches!(cmd, Delete | Fill).then(|| {
        (
            w.get_confirmed_revision().to_string(),
            w.get_confirmed_row(),
        )
    });
    let busy = matches!(
        cmd,
        Page | Reload | Save | LoadFile | Assign | Fill | Overwrite | Resolve | Restore | Delete
    );
    if busy {
        sheet.set_busy(true);
    }
    q.run(move |st| {
        let selection = Selection {
            k,
            r,
            c,
            start,
            count,
        };
        // Watcher events can reload a clean workbook while a question is on
        // screen. Never apply the old confirmation to a newly selected row.
        let checked = confirmed.map_or(Ok(()), |(revision, row)| {
            st.check_confirmation(k, &revision, cmd == Delete && row != r as i32)
        });
        let result = checked.and_then(|()| match cmd {
            External => st.external(k, count),
            Restore => st.restore_backup(k, token, selected, count),
            Autosave => st.autosave(k, &text),
            OpenBackups => open::that(st.s.workbooks.backup_dir(k)).map_err(err),
            Open => {
                let revision = st.sheet(k)?.revision_id();
                st.autosave(k, &revision)?;
                open::that(st.s.workbooks.path(k)).map_err(err)
            }
            Page | Reload => st.load_at(k, cmd == Reload, count, date),
            Save | LoadFile | Assign | Fill | Overwrite => st.persist(cmd, selection, token, text),
            _ => selection.apply(st, cmd, &text),
        });
        if busy {
            ui(&st.w, move |w| {
                if kind(w.get_page()) == Some(k) {
                    w.global::<Sheet>().set_busy(false);
                }
            });
        }
        result
    });
}

struct Selection {
    k: Kind,
    r: usize,
    c: usize,
    start: usize,
    count: usize,
}

impl Selection {
    fn apply(self, st: &mut State, cmd: Command, text: &str) -> Result<()> {
        use Command::*;
        let Self {
            k,
            r,
            c,
            start,
            count,
        } = self;
        if cmd == Resolve {
            let current_aliases = st.s.workbooks.version(Kind::Alias)?;
            let grid = st.sheet(k)?;
            if grid.alias_version.as_ref() != Some(&current_aliases) {
                grid.choices.clear();
                st.render(k, start, count, false, None)?;
                return Err("别名表已改变，请重新填充姓名".into());
            }
        }
        let g = st.sheet(k)?;
        if matches!(cmd, Up | Down) {
            if g.count() == 0 {
                return Ok(());
            }
            let pos = g
                .index
                .as_ref()
                .and_then(|v| v.binary_search(&r).ok())
                .unwrap_or(r);
            let pos = if cmd == Up {
                pos.saturating_sub(1)
            } else {
                pos + 1
            }
            .min(g.count() - 1);
            let idx = g.number(pos);
            let value = g.table.rows[idx].get(c).ok_or("请重新选择单元格")?.clone();
            ui(&st.w, move |w| {
                if kind(w.get_page()) != Some(k) {
                    return;
                }
                let sheet = w.global::<Sheet>();
                sheet.set_r(idx as i32);
                sheet.set_cell(value.into());
                if pos < start || pos + 6 >= start + count {
                    sheet.set_scroll(-(pos as f32) * 34.);
                }
            });
            return Ok(());
        }
        if g.count() == 0 && matches!(cmd, Edit | Delete | Paste) && g.index.is_some() {
            return Err("请先清除筛选".into());
        }
        let (pos, c) = if cmd == Resolve {
            g.resolve(text)?
        } else {
            match g.command(cmd, r, c, text) {
                Ok(pos) => (pos, c),
                Err(error) if cmd == Edit => {
                    // A rejected keystroke must not look like a committed edit.
                    // Do not clobber a subsequent edit or a new selection.
                    let value = g
                        .table
                        .rows
                        .get(r)
                        .filter(|_| g.count() > 0)
                        .and_then(|line| line.get(c))
                        .cloned()
                        .unwrap_or_default();
                    let rejected = text.to_owned();
                    ui(&st.w, move |w| {
                        let sheet = w.global::<Sheet>();
                        if kind(w.get_page()) == Some(k)
                            && sheet.get_r() == r as i32
                            && sheet.get_c() == c as i32
                            && sheet.get_cell().as_str() == rejected
                        {
                            sheet.set_cell(value.into());
                        }
                    });
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
        };
        if cmd == Edit {
            let cells = g.table.rows[r].clone();
            let revision = g.revision_id();
            let dirty = g.dirty();
            let can_undo = g.can_undo();
            let can_redo = g.can_redo();
            let pending = g.pending && st.s.config().auto_save;
            ui(&st.w, move |w| {
                if kind(w.get_page()) == Some(k) {
                    let sheet = w.global::<Sheet>();
                    sheet.set_dirty(dirty);
                    sheet.set_pending(pending);
                    sheet.set_revision(revision.into());
                    sheet.set_can_undo(can_undo);
                    sheet.set_can_redo(can_redo);
                    sheet.set_choice("".into());
                    let rows = sheet.get_rows();
                    if let Some(i) = (0..rows.row_count())
                        .find(|&i| rows.row_data(i).is_some_and(|x| x.number == r as i32))
                    {
                        rows.set_row_data(i, row(r, cells));
                    }
                }
            });
            return Ok(());
        }
        if cmd == Copy {
            message(&st.w, "已复制");
            return Ok(());
        }
        if cmd == Resolve && g.choices.is_empty() {
            message(&st.w, "已确认全部姓名");
        }
        let g = st.sheet(k)?;
        let first = match cmd {
            Find => 0,
            Add | Resolve => pos.saturating_sub(count.saturating_sub(7)),
            _ => start.min(g.count().saturating_sub(1)),
        };
        let reset = g.index.is_none();
        st.scroll_to(k, first, reset);
        st.render(k, first, count, false, Some((pos, c)))
    }
}
