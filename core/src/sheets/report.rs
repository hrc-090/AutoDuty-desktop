//! Printable, value-only monthly rosters. Never copy the original workbook,
//! aliases, extra worksheets, comments, notification settings or drafts.
use super::{Kind, Roster, Workbooks};
use crate::storage;
use chrono::{Datelike, NaiveDate};
use rust_xlsxwriter::{Format, FormatAlign, FormatBorder, Workbook, Worksheet, XlsxError};
use std::path::Path;

const WEEKDAYS: [&str; 7] = [
    "星期一",
    "星期二",
    "星期三",
    "星期四",
    "星期五",
    "星期六",
    "星期日",
];
const CHANGED: &str = "排班或别名已变化，请刷新日历后再导出";
const EXISTS: &str = "同名文件已存在，请换一个文件名，原文件已保留";

struct Day {
    date: NaiveDate,
    people: String,
    details: String,
}

impl Roster {
    /// Both sources contribute to the names displayed by the calendar.
    pub fn revision(&self) -> String {
        format!(
            "{}:{}",
            self.duty.snapshot.version, self.aliases.snapshot.version
        )
    }

    fn days(&self, month: NaiveDate) -> crate::Result<Vec<Day>> {
        month
            .with_day(1)
            .unwrap()
            .iter_days()
            .take_while(|date| date.month() == month.month())
            .map(|date| {
                let preview = self.preview(date, "");
                if preview.is_unassigned() {
                    return Ok(Day {
                        date,
                        people: String::new(),
                        details: "未排班".into(),
                    });
                }
                let invalid = || format!("{date} 的排班需要核对，请处理后再导出");
                Ok(Day {
                    date,
                    people: self
                        .preview(date, "{值日生}")
                        .duty_text
                        .ok_or_else(invalid)?,
                    details: preview.duty_text.ok_or_else(invalid)?,
                })
            })
            .collect()
    }
}

impl Workbooks {
    /// Confirm the visible month still describes both saved files, including
    /// after the user leaves the save dialog open. Publish only a new file.
    pub fn export_month(&self, month: NaiveDate, expected: &str, path: &Path) -> crate::Result<()> {
        if !(1000..=9999).contains(&month.year()) {
            return Err("日期超出可导出范围".into());
        }
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx"))
        {
            return Err("请将月表另存为 .xlsx 文件".into());
        }
        if path.try_exists().map_err(|e| e.to_string())? {
            return Err(EXISTS.into());
        }
        let roster = self.roster()?;
        if expected != roster.revision() {
            return Err(CHANGED.into());
        }
        let days = roster.days(month)?;
        let bytes = encode(&days).map_err(|e| format!("无法生成月表：{e}"))?;
        let temp = storage::stage(path, &bytes)?;
        let _guard = self.cache.lock().map_err(|_| "无法核对工作簿")?;
        if self.version(Kind::Duty)? != roster.duty.snapshot.version
            || self.version(Kind::Alias)? != roster.aliases.snapshot.version
        {
            return Err(CHANGED.into());
        }
        temp.persist_noclobber(path)
            .map_err(|e| match e.error.kind() {
                std::io::ErrorKind::AlreadyExists => EXISTS.to_owned(),
                _ => format!("无法保存月表：{}", e.error),
            })?;
        Ok(())
    }
}

fn style(size: u8, ink: u32, background: u32) -> Format {
    Format::new()
        .set_font_name("Microsoft YaHei")
        .set_font_size(size)
        .set_font_color(ink)
        .set_background_color(background)
        .set_align(FormatAlign::VerticalCenter)
        .set_align(FormatAlign::Center)
}

fn heading(
    sheet: &mut Worksheet,
    title: &str,
    count: &str,
    split: u16,
    last: u16,
) -> Result<(), XlsxError> {
    sheet
        .set_paper_size(9)
        .set_print_center_horizontally(true)
        .set_screen_gridlines(false)
        .set_margins(0.3, 0.3, 0.35, 0.38, 0.15, 0.18);
    sheet.set_row_height(0, 42)?;
    let left = style(17, 0xffffff, 0x193031)
        .set_bold()
        .set_align(FormatAlign::Left)
        .set_indent(1);
    let right = style(11, 0xb0efd3, 0x193031)
        .set_align(FormatAlign::Right)
        .set_indent(1);
    sheet.merge_range(0, 0, 0, split - 1, title, &left)?;
    if split == last {
        sheet.write_string_with_format(0, last, count, &right)?;
    } else {
        sheet.merge_range(0, split, 0, last, count, &right)?;
    }
    sheet.set_row_height(1, 26)?;
    Ok(())
}

// A long list must not silently run into the next day on the printed grid.
// The second sheet keeps the complete assignments, including line breaks.
fn summary(names: &str) -> &str {
    if names.is_empty() {
        return "未排班";
    }
    let width = names
        .chars()
        .map(|c| if c.is_ascii() { 1 } else { 2 })
        .sum::<usize>();
    if names.contains(['\r', '\n']) || width > 36 {
        "详见每日分工"
    } else {
        names
    }
}

// An Excel row can't grow past 409 points. Keep each printed record well
// below that limit and put the date on every continuation in case of a page
// break. Prefer a name separator, retaining the exact text and line breaks.
fn detail_rows(mut text: &str) -> impl Iterator<Item = (&str, u32)> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let (mut lines, mut column) = (1, 0);
        let mut end = text.len();
        for (offset, ch) in text.char_indices() {
            if column == 26 && ch != '\n' {
                if lines == 16 {
                    end = offset;
                    break;
                }
                lines += 1;
                column = 0;
            }
            if lines >= 14 && matches!(ch, '、' | ',' | '，' | '\n') {
                end = offset + ch.len_utf8();
                break;
            }
            if ch == '\n' {
                column = 0;
                lines += 1;
            } else {
                column += 1;
            }
        }
        let (part, rest) = text.split_at(end);
        text = rest;
        Some((part, lines))
    })
}

fn encode(days: &[Day]) -> Result<Vec<u8>, XlsxError> {
    let mut workbook = Workbook::new();
    let first = days[0].date;
    let month = format!("{} 年 {} 月", first.year(), first.month());
    let assigned = days.iter().filter(|day| !day.people.is_empty()).count();
    let stats = format!("已排 {assigned} 天      未排 {} 天", days.len() - assigned);
    let offset = first.weekday().num_days_from_monday() as usize;
    let weeks = (offset + days.len()).div_ceil(7);
    let sheet = workbook.add_worksheet();
    sheet
        .set_name("排班日历")?
        .set_landscape()
        .set_print_center_vertically(true)
        .set_print_fit_to_pages(1, 1);
    heading(sheet, &format!("{month}    值日安排"), &stats, 4, 6)?;
    let head = style(11, 0x193031, 0xe0efe8).set_bold();
    let line = 0xcfdcd6;
    let outside = style(10, 0x536d68, 0xf0f3f1)
        .set_border(FormatBorder::Thin)
        .set_border_color(line);
    let label = style(14, 0x00614e, 0xffffff)
        .set_bold()
        .set_border(FormatBorder::Thin)
        .set_border_bottom(FormatBorder::None)
        .set_border_color(line);
    let text = style(11, 0x193031, 0xffffff)
        .set_border(FormatBorder::Thin)
        .set_border_top(FormatBorder::None)
        .set_border_color(line)
        .set_text_wrap();
    for (column, name) in WEEKDAYS.into_iter().enumerate() {
        let col = column as u16;
        sheet.set_column_width(col, 20)?;
        let weekend = column >= 5;
        let tint = if weekend { 0xf0f8f4 } else { 0xffffff };
        let weekday = if weekend {
            style(11, 0xffffff, 0x146a4e).set_bold()
        } else {
            head.clone()
        };
        sheet.write_string_with_format(1, col, name, &weekday)?;
        let number = label.clone().set_background_color(tint);
        let content = text.clone().set_background_color(tint);
        let muted = content.clone().set_font_color(0x647a74);
        for w in 0..weeks {
            let row = 2 + 2 * w as u32;
            if col == 0 {
                sheet.set_row_height(row, 30)?;
                sheet.set_row_height(row + 1, 550.0 / weeks as f64 - 30.0)?;
            }
            let day = (w * 7 + column)
                .checked_sub(offset)
                .and_then(|n| days.get(n));
            if let Some(day) = day {
                sheet.write_number_with_format(row, col, day.date.day(), &number)?;
                let style = if day.people.is_empty() {
                    &muted
                } else {
                    &content
                };
                sheet.write_string_with_format(row + 1, col, summary(&day.people), style)?;
            } else {
                sheet.merge_range(row, col, row + 1, col, "", &outside)?;
            }
        }
    }
    let last = 2 + 2 * weeks as u32;
    sheet.set_row_height(last, 25)?.merge_range(
        last,
        0,
        last,
        6,
        "具体岗位与完整名单请查看「每日分工」工作表",
        &style(10, 0x526763, 0xf0f3f1),
    )?;
    sheet.set_print_area(0, 0, last, 6)?;

    let sheet = workbook.add_worksheet();
    sheet
        .set_name("每日分工")?
        .set_portrait()
        .set_print_fit_to_pages(1, 0);
    heading(sheet, &format!("{month}   每日分工"), &stats, 2, 2)?;
    sheet
        .set_freeze_panes(2, 0)?
        .set_repeat_rows(0, 1)?
        .set_footer("&C&P / &N")
        .set_column_width(0, 20)?
        .set_column_width(1, 16)?
        .set_column_width(2, 62)?;
    for (i, name) in ["值日日期", "星期", "当天分工"].into_iter().enumerate() {
        sheet.write_string_with_format(1, i as u16, name, &head)?;
    }
    let mut row = 2;
    for (i, day) in days.iter().enumerate() {
        let weekday = day.date.weekday().num_days_from_monday() as usize;
        let color = if day.people.is_empty() {
            0x647a74
        } else {
            0x193031
        };
        let background = if weekday >= 5 {
            0xeaf5ef
        } else if i % 2 == 0 {
            0xffffff
        } else {
            0xf5f7f5
        };
        let cell = style(10, color, background);
        let detail = cell
            .clone()
            .set_align(FormatAlign::Left)
            .set_indent(1)
            .set_text_wrap();
        for (part, lines) in detail_rows(&day.details) {
            sheet.set_row_height(row, 8.0 + 17.0 * f64::from(lines))?;
            sheet.write_string_with_format(row, 0, day.date.to_string(), &cell)?;
            sheet.write_string_with_format(row, 1, WEEKDAYS[weekday], &cell)?;
            sheet.write_string_with_format(row, 2, part, &detail)?;
            row += 1;
        }
    }
    sheet.set_print_area(0, 0, row - 1, 2)?;
    workbook.save_to_buffer()
}
