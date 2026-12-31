//! Calendar of saved assignments. All edits are staged in the workbook editor.
use crate::{
    Command, DayCell, DayState, MainWindow, MonthView, Queue, dashboard::describe, model, ui,
};
use autoduty_core::{Kind, Roster, manual_date, target_date};
use chrono::{Datelike, Local, Months, NaiveDate};
use slint::{ComponentHandle, Model};

pub const PAGE: i32 = 5;

pub fn clear(w: &MainWindow) {
    let month = w.global::<MonthView>();
    month.set_token(month.get_token().wrapping_add(1));
    month.set_days(Default::default());
    month.set_title(Default::default());
    month.set_revision(Default::default());
    month.set_exporting(false);
    month.set_selected(0);
    month.set_loading(false);
    month.set_reload(false);
    month.set_draft(false);
}

fn anchor(date: NaiveDate, cmd: Command, today: NaiveDate) -> NaiveDate {
    let next = match cmd {
        Command::Earlier => date.checked_sub_months(Months::new(1)),
        Command::Later => date.checked_add_months(Months::new(1)),
        Command::Today => Some(today),
        _ => None,
    };
    next.filter(|d| (1000..=9999).contains(&d.year()))
        .unwrap_or(date)
}

// Let each line end between names. The details area still shows the original
// text, and compact tiles keep the single-line summary with an ellipsis.
fn name_lines(names: &str) -> String {
    let entries: Vec<_> = names
        .split(['、', '，', ',', '\n'])
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    entries
        .chunks(2)
        .map(|pair| pair.join("、"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn cell(roster: Option<&Roster>, day: NaiveDate, today: NaiveDate) -> DayCell {
    let (state, summary, detail) = match roster {
        None => (
            DayState::Attention,
            "读取失败".to_owned(),
            "暂时无法读取工作簿，请在值日安排中检查文件".to_owned(),
        ),
        Some(data) => {
            let preview = data.preview(day, "");
            let (state, summary) = if preview.is_unassigned() {
                (DayState::Empty, "未排班".to_owned())
            } else if preview.duty_text.is_some() {
                let names = data.preview(day, "{值日生}").duty_text.unwrap_or_default();
                (DayState::Assigned, names)
            } else if !preview.ambiguities.is_empty() {
                (DayState::Attention, "存在重名".to_owned())
            } else {
                (DayState::Attention, "待核对".to_owned())
            };
            (state, summary, describe(preview).replace('\n', "  ·  "))
        }
    };
    DayCell {
        date: day.to_string().into(),
        label: crate::review::day(day).into(),
        lines: if state == DayState::Assigned {
            name_lines(&summary).into()
        } else {
            Default::default()
        },
        summary: summary.into(),
        detail: detail.into(),
        state,
        today: day == today,
    }
}

pub fn refresh(w: &MainWindow, q: &Queue, cmd: Command) {
    if w.get_page() != PAGE {
        return;
    }
    let month = w.global::<MonthView>();
    // A watcher event arriving mid-navigation must reload the destination,
    // never reinterpret the old selection as a request to switch back.
    if (month.get_loading() || month.get_exporting()) && cmd == Command::Calendar {
        month.set_reload(true);
        return;
    }
    let selected = month
        .get_days()
        .row_data(month.get_selected() as usize)
        .map(|d| d.date)
        .unwrap_or_else(|| {
            let edited = w.get_edit_date();
            if edited.is_empty() {
                w.get_date()
            } else {
                edited
            }
        });
    let token = month.get_token().wrapping_add(1);
    month.set_token(token);
    month.set_loading(true);
    q.run(move |st| {
        let now = Local::now().naive_local();
        let target =
            manual_date(&selected).unwrap_or_else(|_| target_date(now, st.s.config().switch_hour));
        let current = anchor(target, cmd, now.date());
        let first = current.with_day(1).unwrap();
        let title = format!("{} 年 {} 月", current.year(), current.month());
        let offset = first.weekday().num_days_from_monday() as i32;
        let data = st.s.workbooks.roster().ok();
        let revision = data.as_ref().map(Roster::revision).unwrap_or_default();
        let draft = [Kind::Duty, Kind::Alias]
            .iter()
            .any(|k| st.s.workbooks.path(*k).with_extension("draft").exists());
        let days: Vec<_> = first
            .iter_days()
            .take_while(|d| d.month() == first.month())
            .map(|d| cell(data.as_ref(), d, now.date()))
            .collect();
        let scheduled = days
            .iter()
            .filter(|d| d.state == DayState::Assigned)
            .count() as i32;
        let issues = days
            .iter()
            .filter(|d| d.state == DayState::Attention)
            .count() as i32;
        ui(&st.w, move |w| {
            let m = w.global::<MonthView>();
            if w.get_page() != PAGE || m.get_token() != token {
                return;
            }
            m.set_title(title.into());
            m.set_revision(revision.into());
            m.set_offset(offset);
            m.set_selected(current.day0() as i32);
            m.set_earlier((first.year(), first.month()) != (1000, 1));
            m.set_later((first.year(), first.month()) != (9999, 12));
            m.set_draft(draft);
            m.set_scheduled(scheduled);
            m.set_issues(issues);
            m.set_days(model(days));
            m.set_loading(false);
            if m.get_reload() {
                m.set_reload(false);
                w.invoke_action(Command::Calendar);
            }
        });
        Ok(())
    });
}

pub fn export(w: &MainWindow, q: &Queue) {
    let month = w.global::<MonthView>();
    if w.get_page() != PAGE || month.get_loading() || month.get_exporting() {
        return;
    }
    if month.get_issues() != 0 {
        w.set_message("请先处理日历中待核对的日期，再导出月表".into());
        return;
    }
    let Some(first) = month
        .get_days()
        .row_data(0)
        .and_then(|d| manual_date(&d.date).ok())
    else {
        return;
    };
    let revision = month.get_revision().to_string();
    let token = month.get_token();
    month.set_exporting(true);
    w.set_message(Default::default());
    q.run(move |st| {
        let save = || -> autoduty_core::Result<String> {
            let name = format!("值日安排-{}.xlsx", first.format("%Y-%m"));
            let Some(mut path) = crate::editor::pick(Some(&name))? else {
                return Ok(String::new());
            };
            if path.extension().is_none() {
                path.set_extension("xlsx");
            }
            st.s.workbooks.export_month(first, &revision, &path)?;
            Ok(format!("已导出 {} 月表和每日分工", first.format("%Y-%m")))
        };
        let result = save().unwrap_or_else(|e| e);
        ui(&st.w, move |w| {
            let month = w.global::<MonthView>();
            if w.get_page() == PAGE && month.get_token() == token {
                month.set_exporting(false);
                w.set_message(result.into());
                if month.get_reload() {
                    month.set_reload(false);
                    w.invoke_action(Command::Calendar);
                }
            }
        });
        Ok(())
    });
}

#[test]
fn calendar_clamps_the_day_and_stays_within_input_boundaries() {
    let date = |s| manual_date(s).unwrap();
    let today = date("2026-12-31");
    let shift = |s, cmd| anchor(date(s), cmd, today);
    assert_eq!(shift("2027-01-31", Command::Later), date("2027-02-28"));
    assert_eq!(shift("2028-03-31", Command::Earlier), date("2028-02-29"));
    assert_eq!(shift("2027-01-31", Command::Earlier), today);
    assert_eq!(shift("9999-12-10", Command::Later), date("9999-12-10"));
    assert_eq!(shift("1000-01-10", Command::Earlier), date("1000-01-10"));
    assert_eq!(shift("1000-01-10", Command::Today), today);
}

#[test]
fn calendar_keeps_names_together_on_tall_tiles() {
    assert_eq!(name_lines("甲、乙，丙, 丁、戊"), "甲、乙\n丙、丁\n戊");
    assert_eq!(name_lines("Jane Doe、张三"), "Jane Doe、张三");
}
