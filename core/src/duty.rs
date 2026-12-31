//! Scheduling and message rendering are independent of disk, IPC and the system clock.
use crate::{Kind, Result, Span, excel};
use chrono::{Datelike, NaiveDate};
use pinyin::ToPinyin;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// A dry run includes the exact normalized workbook to save. The displayed
/// dates are inclusive calendar days, not the exclusive left Excel boundary.
#[derive(Debug)]
pub struct AssignmentPlan {
    pub table: Table,
    pub previous: Option<NaiveDate>,
    pub assignments: Vec<Assignment>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Assignment {
    pub row: usize,
    pub period: Span,
}

impl AssignmentPlan {
    /// Keep the plan's person summary consistent with notification task columns.
    pub fn people(&self, assignment: &Assignment) -> String {
        let Some(row) = self.table.rows.get(assignment.row) else {
            return String::new();
        };
        self.table
            .headers
            .iter()
            .zip(row)
            .filter(|(h, v)| task(h) && !v.is_empty())
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>()
            .join("、")
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Ambiguity {
    pub line: usize, // Excel line, including the header
    pub col: usize,  // zero-based column
    pub original: String,
    pub names: Vec<String>,
}

fn separator(c: char) -> bool {
    matches!(c, ',' | '，' | '、') || c.is_whitespace()
}

impl Ambiguity {
    /// Prepare a single cell edit, preserving every separator and unrelated name.
    /// The UI journals the result just like a manually typed replacement.
    pub fn replacement(&self, current: &str, selected: &str) -> Result<String> {
        if !self.names.iter().any(|name| name == selected) {
            return Err("请选择列表中的姓名".into());
        }
        let mut result = String::with_capacity(current.len());
        let mut found = false;
        for part in current.split_inclusive(separator) {
            let token = part.trim_end_matches(separator);
            if token == self.original {
                found = true;
                result.push_str(selected);
                result.push_str(&part[token.len()..]);
            } else {
                result.push_str(part);
            }
        }
        found
            .then_some(result)
            .ok_or("单元格内容已变化，请重新填充姓名".into())
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub target_date: String,
    pub duty_text: Option<String>,
    pub message: Option<String>,
    pub ambiguities: Vec<Ambiguity>,
}

impl Preview {
    pub fn is_unassigned(&self) -> bool {
        self.message.as_deref() == Some(UNASSIGNED)
    }

    pub(crate) fn unavailable(target: NaiveDate, reason: impl Into<String>) -> Self {
        Self {
            target_date: target.to_string(),
            duty_text: None,
            message: Some(reason.into()),
            ambiguities: vec![],
        }
    }
}

const UNASSIGNED: &str = "当天没有值日安排";

#[derive(Clone, Copy)]
pub(crate) enum Slot {
    Empty,
    Row(usize),
    Overlap(usize, usize),
}

impl Slot {
    pub(crate) fn row(self) -> Result<usize> {
        match self {
            Self::Row(i) => Ok(i),
            Self::Empty => Err(UNASSIGNED.into()),
            Self::Overlap(a, b) => Err(format!(
                "值日日期重叠，请检查 Excel 第 {}、{} 行",
                a + 2,
                b + 2
            )),
        }
    }
}

pub(crate) type Month = [Slot; 31];

pub(crate) fn date_index(headers: &[String]) -> Option<usize> {
    headers
        .iter()
        .position(|h| h == "值日日期")
        .or_else(|| headers.iter().position(|h| h.contains("日期")))
        .or_else(|| headers.iter().position(|h| h.contains("时间")))
}

pub(crate) fn task(header: &str) -> bool {
    !matches!(header, "" | "星期" | "组次" | "注" | "备注")
        && !header.contains("日期")
        && !header.contains("时间")
}

#[derive(Default)]
pub(crate) struct Aliases(HashMap<String, Vec<String>>);

impl Aliases {
    pub(crate) fn new(table: &Table) -> Self {
        let mut map = Self::default();
        for row in &table.rows {
            let Some(name) = row.first().filter(|name| !name.is_empty()) else {
                continue;
            };
            let mut full = String::new();
            let mut initials = String::new();
            for ch in name.chars() {
                if let Some(py) = ch.to_pinyin() {
                    full.push_str(py.plain());
                    initials.push(py.plain().chars().next().unwrap_or(ch));
                } else {
                    full.push(ch);
                    initials.push(ch);
                }
            }
            for key in [row.get(1).map_or("", String::as_str), &full, &initials] {
                if !key.is_empty() {
                    let names = map.0.entry(key.to_lowercase()).or_default();
                    if !names.contains(name) {
                        names.push(name.clone());
                    }
                }
            }
        }
        map
    }

    // Only normalize separators when a replacement is actually made.
    fn resolve(
        &self,
        headers: &[String],
        row: &mut [String],
        line: usize,
    ) -> (Vec<Ambiguity>, bool) {
        let mut choices = Vec::new();
        let mut replaced = false;
        for (col, (h, value)) in headers.iter().zip(row).enumerate() {
            if !task(h) || value.is_empty() {
                continue;
            }
            let mut changed = false;
            let mut resolved = Vec::new();
            for word in value.split(separator).filter(|s| !s.is_empty()) {
                let mut replacement = word;
                if let Some(names) = self.0.get(&word.to_lowercase())
                    && !names.iter().any(|n| n == word)
                {
                    if let [name] = names.as_slice() {
                        replacement = name;
                        changed = true;
                        replaced = true;
                    } else {
                        let choice = Ambiguity {
                            line,
                            col,
                            original: word.to_owned(),
                            names: names.clone(),
                        };
                        if !choices.contains(&choice) {
                            choices.push(choice);
                        }
                    }
                }
                resolved.push(replacement);
            }
            if changed {
                *value = resolved.join("、");
            }
        }
        (choices, replaced)
    }
}

impl Table {
    /// Keep user-defined header names intact for existing notification templates.
    pub fn date_first(&mut self) -> Result<()> {
        let index = self.date_index();
        if index == Some(0) {
            return Ok(());
        }
        if index.is_none() && self.headers.len() >= 16_384 {
            return Err("工作表已达列数上限，无法添加值日日期列".into());
        }
        if self.rows.iter().any(|r| r.len() != self.headers.len()) {
            return Err("行列数与表头不一致".into());
        }
        if let Some(i) = index {
            self.headers[..=i].rotate_right(1);
            for row in &mut self.rows {
                row[..=i].rotate_right(1);
            }
        } else {
            self.headers.insert(0, "值日日期".into());
            for row in &mut self.rows {
                row.insert(0, String::new());
            }
        }
        Ok(())
    }

    pub fn date_index(&self) -> Option<usize> {
        date_index(&self.headers)
    }

    pub(crate) fn validate_dates(&self, reference: NaiveDate) -> Result<Option<NaiveDate>> {
        let Some(index) = self.date_index() else {
            return Ok(None);
        };
        let mut periods = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            if row[index].is_empty() {
                continue;
            }
            let span = Span::parse(&row[index], reference)
                .ok_or_else(|| format!("Excel 第 {} 行日期无效，请检查日期和起止顺序", i + 2))?;
            periods.push((span, i + 2));
        }
        periods.sort_by_key(|(span, _)| span.first);
        for pair in periods.windows(2) {
            if pair[1].0.first <= pair[0].0.last {
                return Err(format!(
                    "Excel 第 {}、{} 行值日日期重叠",
                    pair[0].1, pair[1].1
                ));
            }
        }
        Ok(periods.last().map(|(span, _)| span.last))
    }

    /// Locate the matching zero-based data row in the editor's current table.
    /// Unsaved insertions and removals can change row numbers since the preview.
    pub fn assignment_row(&self, day: NaiveDate) -> Result<usize> {
        self.find_assignment(day)?.ok_or_else(|| UNASSIGNED.into())
    }

    /// Only a genuinely free day may be added from the calendar. An unreadable
    /// date, missing column or overlap must not be mistaken for a free day.
    pub fn find_assignment(&self, day: NaiveDate) -> Result<Option<usize>> {
        match self.month(day.with_day(1).unwrap())?[day.day0() as usize] {
            Slot::Empty => Ok(None),
            slot => slot.row().map(Some),
        }
    }

    pub fn first_task_index(&self) -> Option<usize> {
        self.headers.iter().position(|header| task(header))
    }

    /// The reference year and month disambiguate yearless Excel dates. Parse
    /// each row only once for the entire month, including adjacent handovers.
    pub(crate) fn month(&self, first: NaiveDate) -> Result<Month> {
        debug_assert_eq!(first.day(), 1);
        let index = self.date_index().ok_or("未找到值日日期列")?;
        let mut days = [Slot::Empty; 31];
        let last = first
            .checked_add_months(chrono::Months::new(1))
            .and_then(|d| d.pred_opt())
            .unwrap_or(NaiveDate::MAX);
        for (i, row) in self.rows.iter().enumerate() {
            let value = row
                .get(index)
                .ok_or_else(|| format!("Excel 第 {} 行缺少日期列", i + 2))?;
            if value.trim().is_empty() {
                continue;
            }
            let span = Span::parse(value, first)
                .ok_or_else(|| format!("Excel 第 {} 行日期无效，请检查表格", i + 2))?;
            if span.last < first || span.first > last {
                continue;
            }
            let start = span.first.max(first).day0() as usize;
            let end = span.last.min(last).day0() as usize;
            for day in &mut days[start..=end] {
                *day = match *day {
                    Slot::Empty => Slot::Row(i),
                    Slot::Row(previous) => Slot::Overlap(previous, i),
                    conflict => conflict,
                };
            }
        }
        Ok(days)
    }

    pub(crate) fn preview_row(
        &self,
        i: usize,
        aliases: &Aliases,
        target: NaiveDate,
        template: &str,
    ) -> Preview {
        let line = i + 2;
        let row = &self.rows[i];
        let mut resolved = row.clone();
        let (choices, _) = aliases.resolve(&self.headers, &mut resolved, line);
        if !choices.is_empty() {
            return Preview {
                ambiguities: choices,
                ..Preview::unavailable(
                    target,
                    format!("Excel 第 {line} 行存在重名，请在值日表中填入全名"),
                )
            };
        }
        match crate::template::render(&self.headers, &resolved, target, template) {
            Ok(text) => Preview {
                target_date: target.to_string(),
                duty_text: Some(text),
                message: None,
                ambiguities: vec![],
            },
            Err(reason) => Preview::unavailable(target, reason),
        }
    }

    pub(crate) fn fill(&mut self, aliases: &Aliases) -> (Vec<Ambiguity>, bool) {
        let mut choices = Vec::new();
        let mut changed = false;
        for (i, row) in self.rows.iter_mut().enumerate() {
            let (items, replaced) = aliases.resolve(&self.headers, row, i + 2);
            choices.extend(items);
            changed |= replaced;
        }
        (choices, changed)
    }

    /// Leave existing dates alone. Blank input continues immediately after the
    /// last duty day or starts on the dashboard's automatic date for a new sheet.
    pub fn plan_assignment(
        &self,
        weekdays: &[u8],
        today: NaiveDate,
        automatic: NaiveDate,
        first: Option<NaiveDate>,
    ) -> Result<AssignmentPlan> {
        let mut table = excel::normalize(Kind::Duty, self.clone())?;
        let previous = table.validate_dates(today)?;
        let start = match (first, previous) {
            (Some(start), Some(last)) if start <= last => {
                return Err(format!("已有安排截至 {last}，请从之后的日期开始"));
            }
            (Some(start), _) => start,
            (None, Some(last)) => last.succ_opt().ok_or("日期超出可排范围")?,
            (None, None) => automatic,
        };
        let boundary = start
            .pred_opt()
            .filter(|d| d.year() >= 1000)
            .ok_or("日期超出可排范围")?;
        let assignments = table.assign_after(weekdays, Some(boundary), today)?;
        if assignments.is_empty() {
            return Err("没有待分配日期的值日组，请先填写人员并留空日期".into());
        }
        Ok(AssignmentPlan {
            table,
            previous,
            assignments,
        })
    }

    pub(crate) fn assign(&mut self, weekdays: &[u8], today: NaiveDate) -> Result<usize> {
        let last = self.validate_dates(today)?;
        Ok(self.assign_after(weekdays, last, today)?.len())
    }

    fn assign_after(
        &mut self,
        weekdays: &[u8],
        last: Option<NaiveDate>,
        today: NaiveDate,
    ) -> Result<Vec<Assignment>> {
        let index = self.date_index().ok_or("未找到值日日期列")?;
        if weekdays.is_empty() || weekdays.iter().any(|n| !(1..=7).contains(n)) {
            return Err("请至少选择一个有效的交接日".into());
        }
        let next = |mut date: NaiveDate| -> Result<NaiveDate> {
            // At least one weekday has been validated, so this loop visits at most seven days.
            loop {
                date = date
                    .succ_opt()
                    .filter(|d| d.year() <= 9999)
                    .ok_or("日期超出可排范围")?;
                if weekdays.contains(&(date.weekday().number_from_monday() as u8)) {
                    return Ok(date);
                }
            }
        };
        let mut boundary = match last {
            Some(day) => day,
            None => next(today)?,
        };
        let mut assignments = Vec::new();
        let mut had_dates = false;
        for (i, row) in self.rows.iter_mut().enumerate() {
            if !row[index].is_empty() {
                had_dates = true;
                continue;
            }
            if !self
                .headers
                .iter()
                .zip(row.iter())
                .any(|(h, v)| task(h) && !v.trim().is_empty())
            {
                continue;
            }
            let until = next(boundary)?;
            row[index] = format!("{boundary}~{until}");
            assignments.push(Assignment {
                row: i,
                period: Span {
                    first: boundary.succ_opt().ok_or("日期超出可排范围")?,
                    last: until,
                },
            });
            boundary = until;
        }
        // A yearless Excel date repeats in the year being viewed. For example,
        // a previous "1.1" still occupies New Year's Day in next year's plan.
        // Check both ends as the calendar would. If a full year lies between
        // them, every recurring date also occurs in that year. Checking one
        // such year suffices even for schedules spanning many decades.
        if had_dates && let Some(first) = assignments.first() {
            let start = first.period.first;
            let check = |reference| {
                self.validate_dates(reference)
                    .map_err(|e| format!("{e}。跨年排班请在原日期中写明年份"))
            };
            check(start)?;
            if start.with_day(1) != boundary.with_day(1) {
                check(boundary)?;
            }
            if boundary.year() > start.year() + 1 {
                let middle =
                    NaiveDate::from_ymd_opt(start.year() + 1, 1, 1).ok_or("日期超出可排范围")?;
                check(middle)?;
            }
        }
        Ok(assignments)
    }
}
