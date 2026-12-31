//! Observe local wall time so suspended devices can cross a switch without losing today's run.
use crate::Config;
use chrono::{NaiveDate, NaiveDateTime};

pub struct Schedule {
    last_check: NaiveDateTime,
    last_fired: Option<NaiveDate>,
    hour: u8,
    enabled: bool,
}

impl Schedule {
    pub fn new(now: NaiveDateTime, config: &Config) -> Self {
        Self {
            last_check: now,
            last_fired: None,
            hour: config.switch_hour,
            enabled: config.url_enabled && config.auto_notify && !config.api_url.is_empty(),
        }
    }

    pub fn tick(&mut self, now: NaiveDateTime, config: &Config) -> bool {
        let previous = self.last_check;
        self.last_check = now;
        let enabled = config.url_enabled && config.auto_notify && !config.api_url.is_empty();
        if self.hour != config.switch_hour || self.enabled != enabled {
            self.hour = config.switch_hour;
            self.enabled = enabled;
            return false;
        }
        let Some(boundary) = now.date().and_hms_opt(self.hour.into(), 0, 0) else {
            return false;
        };
        if enabled
            && previous < boundary
            && now >= boundary
            && self.last_fired.is_none_or(|date| date < now.date())
        {
            self.last_fired = Some(now.date());
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: &str) -> NaiveDateTime {
        time.parse().unwrap()
    }

    #[test]
    fn resume_only_fires_once_even_if_clock_rewinds() {
        let config = Config {
            api_url: "http://localhost/".into(),
            auto_notify: true,
            ..Default::default()
        };
        let mut timer = Schedule::new(at("2026-12-31T17:59:59"), &config);
        for (time, expected) in [
            ("2026-12-31T18:00:00", true),
            ("2026-12-31T18:00:01", false),
            ("2026-12-31T17:58:00", false),
            ("2026-12-31T18:01:00", false),
            ("2027-01-01T21:00:00", true),
            ("2027-01-03T09:00:00", false),
        ] {
            assert_eq!(timer.tick(at(time), &config), expected);
        }
    }

    #[test]
    fn no_catch_up_when_launching_enabling_or_changing_hour() {
        let mut config = Config::default();
        let mut timer = Schedule::new(at("2026-06-01T17:00:00"), &config);
        config.auto_notify = true;
        assert!(!timer.tick(at("2026-06-01T18:00:00"), &config));
        config.api_url = "http://localhost/".into();
        assert!(!timer.tick(at("2026-06-01T18:01:00"), &config));
        config.switch_hour = 0;
        assert!(!timer.tick(at("2026-06-01T18:02:00"), &config));
        assert!(timer.tick(at("2026-06-02T00:00:00"), &config));
        let mut restarted = Schedule::new(at("2026-06-02T00:00:00"), &config);
        assert!(!restarted.tick(at("2026-06-02T00:10:00"), &config));
    }
}
