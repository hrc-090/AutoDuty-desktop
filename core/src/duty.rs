//! Scheduling and message rendering are independent of disk, IPC and the system clock.
use crate::{Result, Span};
use chrono::{Datelike, NaiveDate};
use pinyin::ToPinyin;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::LazyLock};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Ambiguity {
    pub line: usize, // Excel line, including the header
    pub col: usize,  // original zero-based column before the UI sorts date first
    pub original: String,
    pub names: Vec<String>,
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
    pub(crate) fn unavailable(target: NaiveDate, reason: impl Into<String>) -> Self {
        Self {
            target_date: target.to_string(),
            duty_text: None,
            message: Some(reason.into()),
            ambiguities: vec![],
        }
    }
}

pub(crate) fn date_index(headers: &[String]) -> Option<usize> {
    headers
        .iter()
        .position(|h| h == "值日日期")
        .or_else(|| headers.iter().position(|h| h.contains("日期")))
        .or_else(|| headers.iter().position(|h| h.contains("时间")))
}

fn task(header: &str) -> bool {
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
    fn resolve(&self, headers: &[String], row: &mut [String], line: usize) -> Vec<Ambiguity> {
        let mut choices = Vec::new();
        for (col, (h, value)) in headers.iter().zip(row).enumerate() {
            if !task(h) || value.is_empty() {
                continue;
            }
            let mut changed = false;
            let mut resolved = Vec::new();
            for word in value
                .split(|c: char| matches!(c, ',' | '，' | '、') || c.is_whitespace())
                .filter(|s| !s.is_empty())
            {
                let mut replacement = word;
                if let Some(names) = self.0.get(&word.to_lowercase())
                    && !names.iter().any(|n| n == word)
                {
                    if let [name] = names.as_slice() {
                        replacement = name;
                        changed = true;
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
        choices
    }
}

fn render(headers: &[String], row: &[String], template: &str) -> Result<String> {
    let tasks: Vec<_> = headers
        .iter()
        .zip(row)
        .filter(|(h, v)| task(h) && !v.trim().is_empty())
        .collect();
    if tasks.is_empty() {
        return Err("没有值日人员，请检查表格".into());
    }
    if template.trim().is_empty() {
        return Ok(tasks
            .iter()
            .map(|(h, v)| format!("{h}：{v}"))
            .collect::<Vec<_>>()
            .join("、"));
    }

    static SLOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{([^{}]*)\}").unwrap());
    let mut result = String::new();
    let mut end = 0;
    let mut filled = false;
    for m in SLOT.captures_iter(template) {
        let slot = m.get(0).unwrap();
        let literal = &template[end..slot.start()];
        if literal.contains(['{', '}']) {
            return Err("请检查模板中的花括号".into());
        }
        result.push_str(literal);
        end = slot.end();
        let key = m[1].trim();
        if key == "值日生" {
            result.push_str(
                &tasks
                    .iter()
                    .map(|(_, v)| v.as_str())
                    .collect::<Vec<_>>()
                    .join("、"),
            );
            filled = true;
        } else {
            let mut matches = headers
                .iter()
                .enumerate()
                .filter(|(_, h)| h.as_str() == key);
            let idx = matches.next().map(|(i, _)| i).or_else(|| match key {
                "日期" | "时间" => date_index(headers),
                _ => None,
            });
            let Some(idx) = idx.filter(|_| !key.is_empty()) else {
                return Err(format!("模板中的 {{{key}}} 找不到对应表头"));
            };
            if matches.next().is_some() {
                return Err(format!("表头 {key} 重复，请先修改表头"));
            }
            let value = &row[idx];
            if task(&headers[idx]) && value.is_empty() {
                return Err(format!("模板引用的 {key} 没有值日人员"));
            }
            result.push_str(value);
            filled |= !value.is_empty();
        }
    }
    let tail = &template[end..];
    if tail.contains(['{', '}']) {
        return Err("请检查模板中的花括号".into());
    }
    result.push_str(tail);
    if (end != 0 && !filled) || result.trim().is_empty() {
        return Err("发送内容为空，请检查人员和模板".into());
    }
    Ok(result)
}

impl Table {
    pub fn date_index(&self) -> Option<usize> {
        date_index(&self.headers)
    }

    pub(crate) fn validate_dates(&self, reference: NaiveDate) -> Result<()> {
        let Some(index) = self.date_index() else {
            return Ok(());
        };
        let mut periods = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            if row[index].is_empty() {
                continue;
            }
            let span = Span::parse(&row[index], reference)
                .ok_or_else(|| format!("第 {} 行日期无效，请检查日期和起止顺序", i + 2))?;
            periods.push((span, i + 2));
        }
        periods.sort_by_key(|(span, _)| span.first);
        for pair in periods.windows(2) {
            if pair[1].0.first <= pair[0].0.last {
                return Err(format!("第 {}、{} 行值日日期重叠", pair[0].1, pair[1].1));
            }
        }
        Ok(())
    }

    pub(crate) fn preview(&self, aliases: &Aliases, target: NaiveDate, template: &str) -> Preview {
        let Some(index) = self.date_index() else {
            return Preview::unavailable(target, "未找到值日日期列");
        };
        let mut found = None;
        for (i, row) in self.rows.iter().enumerate() {
            if row[index].is_empty() {
                continue;
            }
            let Some(span) = Span::parse(&row[index], target) else {
                return Preview::unavailable(
                    target,
                    format!("第 {} 行日期无效，请检查表格", i + 2),
                );
            };
            if span.contains(target) {
                if let Some((line, _)) = found {
                    return Preview::unavailable(
                        target,
                        format!("值日日期重叠，请检查第 {line}、{} 行", i + 2),
                    );
                }
                found = Some((i + 2, row));
            }
        }
        let Some((line, row)) = found else {
            return Preview::unavailable(target, "当天没有值日安排");
        };
        let mut resolved = row.clone();
        let choices = aliases.resolve(&self.headers, &mut resolved, line);
        if !choices.is_empty() {
            return Preview {
                ambiguities: choices,
                ..Preview::unavailable(
                    target,
                    format!("第 {line} 行存在重名，请在值日表中填入全名"),
                )
            };
        }
        match render(&self.headers, &resolved, template) {
            Ok(text) => Preview {
                target_date: target.to_string(),
                duty_text: Some(text),
                message: None,
                ambiguities: vec![],
            },
            Err(reason) => Preview::unavailable(target, reason),
        }
    }

    pub(crate) fn fill(&mut self, aliases: &Aliases) -> Vec<Ambiguity> {
        self.rows
            .iter_mut()
            .enumerate()
            .flat_map(|(i, row)| aliases.resolve(&self.headers, row, i + 2))
            .collect()
    }

    pub(crate) fn assign(&mut self, weekdays: &[u8], today: NaiveDate) -> Result<usize> {
        let index = self.date_index().ok_or("未找到日期列")?;
        self.validate_dates(today)?;
        if weekdays.is_empty() || weekdays.iter().any(|n| !(1..=7).contains(n)) {
            return Err("请至少选择一个有效的交接日".into());
        }
        let mut last: Option<NaiveDate> = None;
        let mut targets = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            if let Some(span) = Span::parse(&row[index], today) {
                last = last.max(Some(span.last));
            } else if self
                .headers
                .iter()
                .zip(row)
                .any(|(h, v)| task(h) && !v.trim().is_empty())
            {
                targets.push(i);
            }
        }
        if targets.is_empty() {
            return Ok(0);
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
        for &i in &targets {
            let until = next(boundary)?;
            self.rows[i][index] = format!("{boundary}~{until}");
            boundary = until;
        }
        Ok(targets.len())
    }
}
