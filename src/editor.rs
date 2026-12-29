//! Slint bindings for the virtual sheet. Only the worker owns the grid and disk I/O.
use crate::{
    Column, Command, Grid, MainWindow, Queue, Row, Sheet, State, grid::err, message, model, ui,
};
use autoduty_core::{Edit, Kind, Result};
use slint::{ComponentHandle, Model, ModelRc};

fn kind(page: i32) -> Option<Kind> {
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
    sheet.set_rows(ModelRc::default());
    sheet.set_columns(ModelRc::default());
    sheet.set_total(0);
    sheet.set_r(0);
    sheet.set_c(0);
    sheet.set_cell("".into());
    sheet.set_scroll(0.);
    sheet.set_query("".into());
    sheet.set_conflict("".into());
    sheet.set_choice("".into());
    sheet.set_dirty(false);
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
    fn sheet(&mut self, k: Kind) -> Result<&mut Grid> {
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
                .and_then(|v| v.get(c))
                .cloned()
                .unwrap_or_default();
            (r, c, value)
        });
        let dirty = g.dirty();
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

    fn load(&mut self, k: Kind, discard: bool, count: usize) -> Result<()> {
        let (g, msg) = Grid::load(&self.s, k, discard)?;
        self.grid = Some((k, g));
        self.scroll_to(k, 0, true);
        self.render(k, 0, count, true, Some((0, 0)))?;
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
        let g = self.sheet(k)?;
        if g.version == version {
            if g.conflict.take().is_some() {
                self.render(k, 0, count, false, None)?;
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

    fn persist(
        &mut self,
        cmd: Command,
        k: Kind,
        count: usize,
        days: Vec<u8>,
        confirmed: String,
    ) -> Result<()> {
        let s = self.s.clone();
        let g = self.sheet(k)?;
        let edit = match cmd {
            Command::Assign if days.is_empty() => return Err("请至少选择一个交接日".into()),
            Command::Assign => Some(Edit::Assign { weekdays: days }),
            Command::Fill => Some(Edit::Fill),
            Command::LoadFile => {
                let Some(path) = pick()? else {
                    return Ok(());
                };
                Some(Edit::Import(path))
            }
            _ => None,
        };
        let result = if cmd == Command::Overwrite {
            g.overwrite(&s, k, &confirmed)
        } else {
            let save_first = g.dirty() && matches!(cmd, Command::Assign | Command::Fill);
            let prepared = if save_first {
                g.save(&s, k, None).map(|_| ())
            } else {
                Ok(())
            };
            prepared.and_then(|()| g.save(&s, k, edit))
        };
        // A failed save must still surface a newly detected conflict.
        if result.is_ok() {
            g.index = None;
        }
        let first = if g.count() > 0 { g.number(0) } else { 0 };
        self.scroll_to(k, 0, result.is_ok());
        self.render(k, 0, count, true, Some((first, 0)))?;
        message(&self.w, result?);
        Ok(())
    }
}

#[cfg(windows)]
use crate::desktop::pick;

#[cfg(not(windows))]
fn pick() -> Result<Option<std::path::PathBuf>> {
    use std::process::Command;
    for (app, args) in [
        (
            "zenity",
            &[
                "--file-selection",
                "--title=导入工作表",
                "--file-filter=Excel | *.xls *.xlsx",
            ][..],
        ),
        (
            "kdialog",
            &[
                "--getopenfilename",
                ".",
                "Excel (*.xls *.xlsx)",
                "--title",
                "导入工作表",
            ][..],
        ),
    ] {
        match Command::new(app).args(args).output() {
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
    Err("导入 Excel 需要安装 zenity 或 kdialog".into())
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
    let text = match cmd {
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
    let days = w
        .get_weekdays()
        .iter()
        .enumerate()
        .filter_map(|(i, yes)| yes.then_some(i as u8 + 1))
        .collect();
    let busy = matches!(
        cmd,
        Page | Reload | Save | LoadFile | Assign | Fill | Overwrite | Resolve
    );
    if busy {
        sheet.set_busy(true);
    }
    q.run(move |st| {
        let result = match cmd {
            External => st.external(k, count),
            Open => open::that(st.s.workbooks.path(k)).map_err(err),
            Page | Reload => st.load(k, cmd == Reload, count),
            Save | LoadFile | Assign | Fill | Overwrite => st.persist(cmd, k, count, days, text),
            _ => Selection {
                k,
                r,
                c,
                start,
                count,
            }
            .apply(st, cmd, &text),
        };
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
            (g.command(cmd, r, c, text)?, c)
        };
        if cmd == Edit {
            let cells = g.table.rows[r].clone();
            ui(&st.w, move |w| {
                if kind(w.get_page()) == Some(k) {
                    let sheet = w.global::<Sheet>();
                    sheet.set_dirty(true);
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
            message(&st.w, "已确认全部姓名，请保存表格");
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
