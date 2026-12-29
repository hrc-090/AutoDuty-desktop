#[cfg(windows)]
use crate::desktop;
use crate::{Command, MainWindow, Queue, State, Ui, editor, grid::err, message, model, ui};
use autoduty_core::{
    ConfigPatch, Expected, Kind, Options, Preview, Result, Service, Source, manual_date,
    target_date,
};
use chrono::{Days, Local};
use slint::ComponentHandle;
use std::time::Duration;

pub fn check(w: &Ui) -> Result<()> {
    let val: serde_json::Value = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(err)?
        .get("https://api.github.com/repos/hrc-090/AutoDuty-desktop/releases/latest")
        .header("User-Agent", "AutoDuty")
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json())
        .map_err(err)?;
    message(
        w,
        format!(
            "最新正式版 {}    本机 {}",
            val["tag_name"].as_str().ok_or("未找到版本")?,
            env!("CARGO_PKG_VERSION")
        ),
    );
    Ok(())
}

pub fn configure(w: &MainWindow, s: &Service) {
    let cfg = s.config();
    w.set_url(cfg.api_url.into());
    w.set_hour(cfg.switch_hour.to_string().into());
    w.set_template(cfg.duty_template.as_str().into());
    w.set_saved_template(cfg.duty_template.into());
    w.set_windows_host(cfg!(windows));
    w.set_version(env!("CARGO_PKG_VERSION").into());
    w.set_theme(match cfg.theme.as_str() {
        "light" => 1,
        "dark" => 2,
        _ => 0,
    });
    w.set_automatic(cfg.auto_notify);
    w.set_startup(cfg.auto_start);
    w.set_hidden(cfg.start_hidden);
    w.set_updates(cfg.auto_update);
    w.set_protocol(cfg.register_protocol);
}

fn describe(p: Preview) -> String {
    let mut text = p.duty_text.or(p.message).unwrap_or_default();
    for item in p.ambiguities {
        text.push_str(&format!(
            "\n{} 可能是 {}",
            item.original,
            item.names.join("、")
        ));
    }
    text
}

impl State {
    fn dashboard(&self, date: String, template: String) {
        let now = Local::now().naive_local();
        let today = now.date();
        let cfg = self.s.config();
        let roster = self.s.workbooks.roster();
        let summary = |day| match &roster {
            Ok(data) => describe(data.preview(day, "")),
            Err(_) => "暂时无法读取工作簿".into(),
        };
        let a = summary(today);
        let b = summary(today + Days::new(1));
        let next = today.and_hms_opt(cfg.switch_hour.into(), 0, 0).unwrap();
        let next = if next <= now {
            next + Days::new(1)
        } else {
            next
        };
        let schedule = if !cfg.auto_notify {
            format!("每天 {:02}:00 交接   ·   自动发送已关闭", cfg.switch_hour)
        } else if cfg.api_url.is_empty() {
            "自动发送暂停 · 请设置接收地址".into()
        } else {
            format!("自动发送运行中   ·   下次 {}", next.format("%m-%d %H:%M"))
        };
        let latest = match self.s.history() {
            Ok(log) => log
                .first()
                .map(|e| format!("最近  {}  {}", e.target_date, e.message))
                .unwrap_or_else(|| "暂无发送记录".into()),
            Err(_) => "无法读取发送记录，请检查 history.json".into(),
        };
        let target = if date.is_empty() {
            Ok(target_date(now, cfg.switch_hour))
        } else {
            manual_date(&date)
        };
        let preview = roster.and_then(|data| target.map(|d| data.preview(d, &template)));
        let draft = [Kind::Duty, Kind::Alias]
            .iter()
            .any(|k| self.s.workbooks.path(*k).with_extension("draft").exists());
        ui(&self.w, move |w| {
            w.set_today(a.into());
            w.set_tomorrow(b.into());
            w.set_latest(latest.into());
            w.set_schedule(schedule.into());
            w.set_has_draft(draft);
            w.set_saved_template(cfg.duty_template.into());
            if date != w.get_date().as_str() || template != w.get_template().as_str() {
                return;
            }
            w.set_ready(false);
            match preview {
                Ok(p) => {
                    w.set_target(p.target_date.as_str().into());
                    w.set_ready(p.duty_text.is_some());
                    w.set_preview(describe(p).into());
                }
                Err(e) => {
                    w.set_target("".into());
                    w.set_preview(e.into());
                }
            }
        });
    }

    fn history(&self, filter: i32) -> Result<()> {
        let rows = self
            .s
            .history()?
            .into_iter()
            .filter(|e| filter == 0 || e.success == (filter == 1))
            .map(|e| {
                let time = e
                    .time
                    .and_then(chrono::DateTime::from_timestamp_millis)
                    .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_default();
                let src = match e.source {
                    Source::Manual => "手动",
                    Source::Scheduled => "定时",
                    Source::Protocol => "协议",
                    Source::Tray => "托盘",
                };
                format!("{time}    {src}    {}    {}", e.target_date, e.message)
            })
            .collect::<Vec<_>>();
        ui(&self.w, move |w| {
            if w.get_page() == 3 && filter == w.get_filter() {
                w.set_history(model(rows.into_iter().map(Into::into).collect()));
            }
        });
        Ok(())
    }
}

fn settings(w: &MainWindow) -> Result<ConfigPatch> {
    let hour = w
        .get_hour()
        .trim()
        .parse()
        .map_err(|_| "请输入 0 到 23 的整点")?;
    Ok(ConfigPatch {
        api_url: Some(w.get_url().to_string()),
        switch_hour: Some(hour),
        auto_notify: Some(w.get_automatic()),
        auto_start: Some(w.get_startup()),
        start_hidden: Some(w.get_hidden()),
        register_protocol: Some(w.get_protocol()),
        auto_update: Some(w.get_updates()),
        theme: Some(
            ["system", "light", "dark"]
                .get(w.get_theme() as usize)
                .ok_or("主题设置无效")?
                .to_string(),
        ),
        ..Default::default()
    })
}

pub fn action(w: &MainWindow, q: &Queue, cmd: Command) {
    use Command::*;
    let page = w.get_page();
    let cmd = if cmd == Page {
        editor::reset(w);
        w.set_ready(false);
        if !matches!(page, 1 | 2) {
            q.run(|st| {
                st.grid = None;
                Ok(())
            });
        }
        match page {
            0 => Preview,
            3 => History,
            4 => return,
            _ => Page,
        }
    } else {
        cmd
    };
    match cmd {
        Quit => {
            let _ = slint::quit_event_loop();
        }
        Preview => {
            let date = w.get_date().to_string();
            let template = w.get_template().to_string();
            q.run(move |st| {
                st.dashboard(date, template);
                Ok(())
            });
        }
        History => {
            let filter = w.get_filter();
            q.run(move |st| st.history(filter));
        }
        Settings | Template => {
            let date = w.get_date().to_string();
            let template = w.get_template().to_string();
            let patch = if cmd == Template {
                ConfigPatch {
                    duty_template: Some(template.clone()),
                    ..Default::default()
                }
            } else {
                match settings(w) {
                    Ok(patch) => patch,
                    Err(e) => {
                        w.set_message(e.into());
                        return;
                    }
                }
            };
            q.run(move |st| {
                #[cfg(windows)]
                st.s.set_config_with(patch, desktop::apply)?;
                #[cfg(not(windows))]
                st.s.set_config(patch)?;
                let _ = st.clock.send(());
                message(
                    &st.w,
                    if cmd == Template {
                        "模板已保存，定时发送将使用此模板"
                    } else {
                        "设置已保存"
                    },
                );
                st.dashboard(date, template);
                Ok(())
            });
        }
        Send => {
            if !w.get_ready()
                || w.get_sending()
                || w.get_confirmed_date() != w.get_target()
                || w.get_confirmed_text() != w.get_preview()
            {
                w.set_message("预览发生变化，请重新确认".into());
                return;
            }
            w.set_ready(false);
            w.set_sending(true);
            let opts = Options {
                expected: Expected {
                    target_date: w.get_confirmed_date().to_string(),
                    duty_text: w.get_confirmed_text().to_string(),
                },
                manual_date: Some(w.get_date().to_string()),
                template: Some(w.get_template().to_string()),
            };
            q.run(move |st| {
                let s = st.s.clone();
                let w = st.w.clone();
                tokio::task::spawn_blocking(move || deliver(&s, &w, Some(opts), Source::Manual));
                Ok(())
            });
        }
        Update => q.run(|st| {
            let w = st.w.clone();
            tokio::task::spawn_blocking(move || {
                if let Err(e) = check(&w) {
                    message(&w, e);
                }
            });
            Ok(())
        }),
        Download => q.run(|_| {
            open::that("https://github.com/hrc-090/AutoDuty-desktop/releases/latest").map_err(err)
        }),
        Idle => {}
        _ => editor::action(w, q, cmd),
    }
}

pub fn deliver(s: &Service, w: &Ui, options: Option<Options>, source: Source) {
    let manual = options.is_some();
    let text = match options {
        Some(o) => s.execute(o),
        None => s.trigger(source),
    }
    .map(|e| e.message)
    .unwrap_or_else(|e| e);
    #[cfg(windows)]
    desktop::notify(&text);
    ui(w, move |w| {
        if manual {
            w.set_sending(false);
        }
        w.set_message(text.into());
        if w.window().is_visible() {
            w.invoke_action(if w.get_page() == 3 {
                Command::History
            } else {
                Command::Preview
            });
        }
    });
}
