//! Parse placeholders independently of the selected date. A template can be
//! checked before any assignments exist, with exactly the same rules as delivery.
use crate::{
    Result,
    duty::{date_index, task},
};
use chrono::{Datelike, NaiveDate};
use regex::Regex;
use std::sync::LazyLock;

enum Part<'a> {
    Literal(&'a str),
    People,
    TargetDate,
    TargetWeekday,
    Column(usize),
}

fn parse<'a>(headers: &[String], template: &'a str) -> Result<Vec<Part<'a>>> {
    static SLOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{([^{}]*)\}").unwrap());
    let mut parts = Vec::new();
    let mut end = 0;
    for m in SLOT.captures_iter(template) {
        let slot = m.get(0).unwrap();
        let literal = &template[end..slot.start()];
        if literal.contains(['{', '}']) {
            return Err("请检查模板中的花括号".into());
        }
        parts.push(Part::Literal(literal));
        end = slot.end();
        let key = m[1].trim();
        if key == "值日生" {
            parts.push(Part::People);
            continue;
        }
        let mut matches = headers
            .iter()
            .enumerate()
            .filter(|(_, h)| h.as_str() == key);
        // Existing templates may reference a column of the same name. Keep
        // exact matches first, including the legacy date/range placeholders.
        let idx = match (matches.next(), key) {
            (Some((i, _)), _) => Some(i),
            (None, "目标日期") => {
                parts.push(Part::TargetDate);
                continue;
            }
            (None, "目标星期") => {
                parts.push(Part::TargetWeekday);
                continue;
            }
            (None, "日期" | "时间") => date_index(headers),
            _ => None,
        };
        let Some(idx) = idx.filter(|_| !key.is_empty()) else {
            return Err(format!("模板中的 {{{key}}} 找不到对应表头"));
        };
        if matches.next().is_some() {
            return Err(format!("表头 {key} 重复，请先修改表头"));
        }
        parts.push(Part::Column(idx));
    }
    let tail = &template[end..];
    if tail.contains(['{', '}']) {
        return Err("请检查模板中的花括号".into());
    }
    parts.push(Part::Literal(tail));
    Ok(parts)
}

pub(crate) fn validate(headers: &[String], template: &str) -> Result<()> {
    parse(headers, template).map(|_| ())
}

pub(crate) fn render(
    headers: &[String],
    row: &[String],
    target: NaiveDate,
    template: &str,
) -> Result<String> {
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

    let mut result = String::new();
    let mut used_slot = false;
    let mut filled = false;
    for part in parse(headers, template)? {
        used_slot |= !matches!(part, Part::Literal(_));
        match part {
            Part::Literal(text) => result.push_str(text),
            Part::TargetDate => {
                result.push_str(&target.to_string());
                filled = true;
            }
            Part::TargetWeekday => {
                let index = target.weekday().num_days_from_monday() as usize;
                result.push_str(
                    [
                        "星期一",
                        "星期二",
                        "星期三",
                        "星期四",
                        "星期五",
                        "星期六",
                        "星期日",
                    ][index],
                );
                filled = true;
            }
            Part::People => {
                result.push_str(
                    &tasks
                        .iter()
                        .map(|(_, v)| v.as_str())
                        .collect::<Vec<_>>()
                        .join("、"),
                );
                filled = true;
            }
            Part::Column(idx) => {
                let value = &row[idx];
                if task(&headers[idx]) && value.is_empty() {
                    return Err(format!("模板引用的 {} 没有值日人员", headers[idx]));
                }
                result.push_str(value);
                filled |= !value.is_empty();
            }
        }
    }
    if (used_slot && !filled) || result.trim().is_empty() {
        return Err("发送内容为空，请检查人员和模板".into());
    }
    Ok(result)
}
