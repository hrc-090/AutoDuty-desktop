//! Keep the workbook shown in the confirmation dialog on the worker. A later
//! refresh, a changed draft, or a new disk revision invalidates the selection.
use crate::{Command, MainWindow, Queue, Review, ReviewItem, State, editor::kind, model, ui};
use autoduty_core::{
    AssignmentPlan, Backup, Edit, ImportPlan, Kind, Result, manual_date, target_date,
};
use chrono::{Datelike, Local, NaiveDate};
use slint::{ComponentHandle, Model};

pub enum Pending {
    Dates {
        token: i32,
        version: String,
        journal: blake3::Hash,
        plan: AssignmentPlan,
    },
    Restore {
        token: i32,
        kind: Kind,
        version: String,
        versions: Vec<Backup>,
    },
    Import {
        token: i32,
        kind: Kind,
        version: String,
        journal: blake3::Hash,
        plan: ImportPlan,
    },
}

#[derive(Default)]
struct Display {
    filename: String,
    summary: String,
    rows: Vec<(String, String, String)>,
    error: String,
}

pub(crate) fn day(d: NaiveDate) -> String {
    let weekday =
        ["一", "二", "三", "四", "五", "六", "日"][d.weekday().num_days_from_monday() as usize];
    format!("{d} 周{weekday}")
}

impl State {
    fn preview_dates(&mut self, token: i32, weekdays: &[u8], input: &str) -> Result<Display> {
        let first = match input.trim() {
            "" => None,
            d => Some(manual_date(d).map_err(|_| "首日请按 YYYY-MM-DD 填写有效日期")?),
        };
        let now = Local::now().naive_local();
        let automatic = target_date(now, self.s.config().switch_hour);
        let grid = self.sheet(Kind::Duty)?;
        if grid.conflict.is_some() {
            return Err("请先处理 Excel 与草稿的冲突".into());
        }
        let plan = grid
            .table
            .plan_assignment(weekdays, now.date(), automatic, first)?;
        let rows = plan
            .assignments
            .iter()
            .map(|item| {
                let period = item.period;
                let range = if period.first == period.last {
                    day(period.first)
                } else {
                    format!("{} 至 {}", day(period.first), day(period.last))
                };
                (format!("第 {} 行", item.row + 1), range, plan.people(item))
            })
            .collect();
        let origin = match (first, plan.previous) {
            (Some(date), _) => format!("从 {date} 开始"),
            (_, Some(last)) => format!("接续 {last} 之后的安排"),
            _ => format!("从自动日期 {automatic} 开始"),
        };
        let summary = format!("{origin}，共 {} 组", plan.assignments.len());
        let (version, journal) = grid.revision();
        self.review = Some(Pending::Dates {
            token,
            version: version.into(),
            journal,
            plan,
        });
        Ok(Display {
            summary,
            rows,
            ..Default::default()
        })
    }

    fn preview_backups(&mut self, token: i32, k: Kind) -> Result<Display> {
        let books = &self.s.workbooks;
        let versions = books.backups(k)?;
        let rows = versions
            .iter()
            .enumerate()
            .map(|(i, version)| {
                let time = chrono::DateTime::from_timestamp_micros(version.created_micros())
                    .map(|v| {
                        v.with_timezone(&Local)
                            .format("%Y-%m-%d  %H:%M:%S")
                            .to_string()
                    })
                    .unwrap_or_default();
                (
                    format!("备份 {}", i + 1),
                    time,
                    format!("{:.1} KB", version.size() as f64 / 1024.0),
                )
            })
            .collect();
        let error = if versions.is_empty() {
            "暂无备份。首次保存更改后，原文件会出现在这里。"
        } else if books.path(k).with_extension("draft").exists() {
            "有未保存的草稿，请先保存或归档草稿后再恢复。"
        } else {
            ""
        };
        let version = books.version(k)?;
        let summary = format!("本地备份  ·  {} 份", versions.len());
        if error.is_empty() {
            self.review = Some(Pending::Restore {
                token,
                kind: k,
                version,
                versions,
            });
        }
        Ok(Display {
            summary,
            rows,
            error: error.into(),
            ..Default::default()
        })
    }

    fn preview_import(&mut self, token: i32, k: Kind, path: std::path::PathBuf) -> Result<Display> {
        let filename = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let plan = ImportPlan::read(k, path)?;
        let grid = self.sheet(k)?;
        if grid.conflict.is_some() {
            return Err("请先处理 Excel 与草稿的冲突".into());
        }
        let table = plan.table();
        let summary = format!(
            "{} 行  ·  {} 列{}",
            table.rows.len(),
            table.headers.len(),
            if plan.added_date() {
                "  ·  已补充值日日期列"
            } else {
                ""
            }
        );
        let mut rows = Vec::new();
        for (i, row) in std::iter::once(&table.headers)
            .chain(&table.rows)
            .take(6)
            .enumerate()
        {
            let label = if i == 0 {
                "表头".into()
            } else {
                format!("第 {i} 行")
            };
            let values = row
                .iter()
                .map(|s| if s.is_empty() { "—" } else { s.as_str() })
                .collect::<Vec<_>>()
                .join("   ·   ");
            rows.push((label, values, String::new()));
        }
        let (version, journal) = grid.revision();
        self.review = Some(Pending::Import {
            token,
            kind: k,
            version: version.into(),
            journal,
            plan,
        });
        Ok(Display {
            filename,
            summary,
            rows,
            ..Default::default()
        })
    }

    pub fn import_reviewed(&mut self, k: Kind, token: i32) -> Result<String> {
        let Some(Pending::Import {
            token: reviewed,
            kind,
            version,
            journal,
            plan,
        }) = self.review.take()
        else {
            return Err("导入预览已过期，请重新选择文件".into());
        };
        let service = self.s.clone();
        let grid = self.sheet(k)?;
        if token != reviewed || kind != k || grid.revision() != (version.as_str(), journal) {
            return Err("表格或草稿已改变，请重新预览导入内容".into());
        }
        grid.save(&service, k, Some(Edit::ReviewedImport(plan)))
    }

    pub fn save_plan(&mut self, token: i32) -> Result<String> {
        let Some(Pending::Dates {
            token: reviewed,
            version,
            journal,
            plan,
        }) = self.review.take()
        else {
            return Err("排班预览已过期，请重新分配".into());
        };
        let service = self.s.clone();
        let grid = self.sheet(Kind::Duty)?;
        if token != reviewed || grid.revision() != (version.as_str(), journal) {
            return Err("表格或草稿已改变，请重新预览排班".into());
        }
        grid.save(&service, Kind::Duty, Some(Edit::Save(plan.table)))?;
        Ok(format!(
            "已保存草稿和 {} 组值日日期",
            plan.assignments.len()
        ))
    }

    pub fn restore_backup(
        &mut self,
        k: Kind,
        token: i32,
        selected: i32,
        count: usize,
    ) -> Result<()> {
        let Some(Pending::Restore {
            token: reviewed,
            kind,
            version,
            versions,
        }) = self.review.take()
        else {
            return Err("请重新选择要恢复的备份".into());
        };
        if token != reviewed
            || kind != k
            || self.s.workbooks.path(k).with_extension("draft").exists()
        {
            return Err("工作表或草稿已改变，请重新核对".into());
        }
        let backup = versions
            .get(selected as usize)
            .ok_or("请选择要恢复的备份")?;
        let result = self.s.workbooks.restore(backup, &version)?;
        if result.conflict {
            return Err("Excel 已在外部更改，请重新打开备份列表".into());
        }
        self.load(k, false, count)?;
        crate::message(&self.w, result.message);
        Ok(())
    }
}

pub fn bind(window: &MainWindow, q: &Queue) {
    let jobs = q.clone();
    let weak = window.as_weak();
    window.global::<Review>().on_prepare(move || {
        let Some(w) = weak.upgrade() else {
            return;
        };
        let Some(k) = kind(w.get_page()) else {
            return;
        };
        let cmd = w.get_confirm();
        let review = w.global::<Review>();
        let token = review.get_token();
        let start = review.get_start().to_string();
        let weekdays: Vec<_> = review
            .get_weekdays()
            .iter()
            .enumerate()
            .filter_map(|(i, yes)| yes.then_some(i as u8 + 1))
            .collect();
        jobs.run(move |st| {
            st.review = None;
            let display = match cmd {
                Command::Assign if k == Kind::Duty => st.preview_dates(token, &weekdays, &start),
                Command::Restore => st.preview_backups(token, k),
                Command::LoadFile => match crate::editor::pick(None) {
                    Ok(Some(path)) => st.preview_import(token, k, path),
                    Ok(None) => {
                        ui(&st.w, move |w| {
                            if w.get_confirm() == cmd && w.global::<Review>().get_token() == token {
                                w.set_confirm(Command::Idle);
                            }
                        });
                        return Ok(());
                    }
                    Err(e) => Err(e),
                },
                _ => return Ok(()),
            }
            .unwrap_or_else(|error| Display {
                error,
                ..Default::default()
            });
            ui(&st.w, move |w| {
                let review = w.global::<Review>();
                if review.get_token() != token
                    || w.get_confirm() != cmd
                    || kind(w.get_page()) != Some(k)
                {
                    return;
                }
                review.set_error(display.error.into());
                review.set_filename(display.filename.into());
                review.set_summary(display.summary.into());
                review.set_items(model(
                    display
                        .rows
                        .into_iter()
                        .map(|(label, date, detail)| ReviewItem {
                            label: label.into(),
                            date: date.into(),
                            detail: detail.into(),
                        })
                        .collect(),
                ));
                review.set_loading(false);
            });
            Ok(())
        });
    });
    let jobs = q.clone();
    let weak = window.as_weak();
    window.global::<Review>().on_clear(move || {
        if let Some(w) = weak.upgrade() {
            let review = w.global::<Review>();
            review.set_items(Default::default());
            review.set_summary(Default::default());
            review.set_filename(Default::default());
            review.set_error(Default::default());
            review.set_loading(false);
            review.set_selected(-1);
        }
        jobs.run(|st| {
            st.review = None;
            Ok(())
        });
    });
}
