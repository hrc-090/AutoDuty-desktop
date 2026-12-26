use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};
use regex::Regex;
use std::sync::LazyLock;

use crate::Result;

// All dates are local calendar days. A handover A~B covers target dates (A, B].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub first: NaiveDate,
    pub last: NaiveDate,
}

pub fn target_date(now: NaiveDateTime, switch_hour: u8) -> NaiveDate {
    let today = now.date();
    if now.hour() >= u32::from(switch_hour) {
        today.succ_opt().unwrap_or(today)
    } else {
        today
    }
}

pub(crate) fn manual_date(value: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()
        .filter(|d| d.year() >= 1000 && d.year() <= 9999 && d.to_string() == value)
        .ok_or_else(|| "目标日期无效".into())
}

struct Parts {
    year: Option<i32>,
    month: u32,
    day: u32,
}

impl Parts {
    fn parse(text: &str) -> Option<Self> {
        static DATE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^(?:([0-9]{4}|[0-9]{2})[-/.年])?([0-9]{1,2})[-/.月]([0-9]{1,2})日?$")
                .unwrap()
        });
        let c = DATE.captures(text)?;
        let year = if let Some(y) = c.get(1) {
            Some(y.as_str().parse::<i32>().ok()? + if y.len() == 2 { 2000 } else { 0 })
        } else {
            None
        };
        Some(Self {
            year,
            month: c[2].parse().ok()?,
            day: c[3].parse().ok()?,
        })
    }

    fn date(&self, year: i32) -> Option<NaiveDate> {
        if !(1000..=9999).contains(&year) {
            return None;
        }
        NaiveDate::from_ymd_opt(year, self.month, self.day)
    }
}

impl Span {
    pub fn parse(value: &str, reference: NaiveDate) -> Option<Self> {
        // A single dash in 6.1-2 separates dates but the dashes in 26-06-01 do not.
        static DASH_RANGE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"^((?:[0-9]{4}[./])?[0-9]{1,2}[./][0-9]{1,2})-",
                r"((?:(?:[0-9]{4}[./])?[0-9]{1,2}[./])?[0-9]{1,2})$",
                r"|^([0-9]{4}-[0-9]{1,2}-[0-9]{1,2})-([0-9]{4}-[0-9]{1,2}-[0-9]{1,2})$"
            ))
            .unwrap()
        });
        let text: String = value.split_whitespace().collect();
        let (left, right) = if let Some(pair) = text.split_once(['~', '～', '至', '—']) {
            pair
        } else if let Some(c) = DASH_RANGE.captures(&text) {
            (
                c.get(1).or(c.get(3))?.as_str(),
                c.get(2).or(c.get(4))?.as_str(),
            )
        } else {
            let single = Parts::parse(&text)?;
            let d = single.date(single.year.unwrap_or(reference.year()))?;
            return Some(Self { first: d, last: d });
        };

        let a = Parts::parse(left)?;
        let b = if right.len() <= 2 && right.bytes().all(|c| c.is_ascii_digit()) {
            Parts {
                year: None,
                month: a.month,
                day: right.parse().ok()?,
            }
        } else {
            Parts::parse(right)?
        };
        let rollover = i32::from(b.month < a.month);
        let year = a.year.unwrap_or_else(|| {
            if let Some(y) = b.year {
                y - rollover
            } else if reference.month() <= b.month {
                reference.year() - rollover
            } else {
                reference.year()
            }
        });
        let first = a.date(year)?.succ_opt()?;
        let last = b.date(b.year.unwrap_or(year + rollover))?;
        (first <= last).then_some(Self { first, last })
    }

    pub fn contains(&self, date: NaiveDate) -> bool {
        (self.first..=self.last).contains(&date)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(date: &str) -> NaiveDate {
        manual_date(date).unwrap()
    }

    #[test]
    fn handovers_are_right_inclusive() {
        let june = d("2026-06-01");
        for sample in [
            "6.1-2",
            "6/1-6/2",
            "6.1 ～ 6.2",
            "2026-06-01-2026-06-02",
            "6月1日至6月2日",
        ] {
            let span = Span::parse(sample, june).unwrap();
            assert_eq!(span.first, d("2026-06-02"));
            assert_eq!(span.last, span.first);
            assert!(!span.contains(june));
        }
        assert_eq!(target_date(june.and_hms_opt(17, 59, 59).unwrap(), 18), june);
        assert_eq!(
            target_date(june.and_hms_opt(18, 0, 0).unwrap(), 18),
            d("2026-06-02")
        );
        assert_eq!(
            target_date(d("2026-12-31").and_hms_opt(0, 0, 0).unwrap(), 0),
            d("2027-01-01")
        );
    }

    #[test]
    fn years_and_invalid_dates() {
        let june = d("2026-06-01");
        for value in ["6.1", "6/1", "26-06-01", "2026年6月1日", "2026-06-01"] {
            assert_eq!(Span::parse(value, june).unwrap().first, june);
        }
        for value in [
            "",
            "2026-04-31",
            "2026-02-29",
            "6.3-1",
            "6.1~6.1",
            "6.1~6.2~6.3",
            "2026-06-03~2026-06-02",
            "2026--6-2",
        ] {
            assert!(Span::parse(value, june).is_none(), "{value}");
        }
        assert!(Span::parse("2024/2/29", june).is_some());
        assert!(manual_date("2026-6-1").is_err());
        for date in [d("2026-12-28"), d("2027-01-01")] {
            let span = Span::parse("12.31-1.1", date).unwrap();
            assert_eq!(span.first, d("2027-01-01"));
            assert_eq!(span.first, span.last);
        }
    }
}
