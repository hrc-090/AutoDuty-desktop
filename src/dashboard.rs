#[cfg(any(windows, target_os = "linux"))]
use crate::desktop;
use crate::{
    Command, DaySummary, HistoryRow, MainWindow, Queue, State, Ui, editor, grid::err, message,
    model, ui,
};
use autoduty_core::{
    Config, ConfigPatch, Expected, Kind, Options, Preview, Result, Service, Source, manual_date,
    notification_url, target_date,
};
use chrono::{Datelike, Days, Local, NaiveDate};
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

fn recipient(w: &MainWindow, cfg: &Config) {
    w.set_saved_url(cfg.api_url.as_str().into());
    w.set_configured(cfg.url_enabled && !cfg.api_url.is_empty());
    let label = notification_url(&cfg.api_url)
        .ok()
        .flatten()
        .map(|url| url.origin().ascii_serialization())
        .unwrap_or_default();
    w.set_recipient(label.into());
}

pub fn configure(w: &MainWindow, s: &Service) {
    let cfg = s.config();
    w.on_url_error(|value| notification_url(&value).err().unwrap_or_default().into());
    w.on_hour_error(|value| parse_hour(&value).err().unwrap_or_default().into());
    recipient(w, &cfg);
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
    w.set_auto_save(cfg.auto_save);
    w.set_url_enabled(cfg.url_enabled);
    w.set_desktop_notify(cfg.desktop_notify);
    w.set_close_to_tray(cfg.close_to_tray);
    w.set_automatic(cfg.auto_notify);
    w.set_startup(cfg.auto_start);
    w.set_hidden(cfg.start_hidden);
    w.set_updates(cfg.auto_update);
    w.set_protocol(cfg.register_protocol);
    #[cfg(windows)]
    w.set_protocol_conflict(desktop::protocol_conflict());
    #[cfg(not(windows))]
    w.set_protocol_conflict(false);
    w.invoke_remember_settings();
}

pub(crate) fn describe(p: Preview) -> String {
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
        let summary = |day: NaiveDate| {
            let weekday = ["一", "二", "三", "四", "五", "六", "日"]
                [day.weekday().num_days_from_monday() as usize];
            let p = roster.as_ref().ok().map(|data| data.preview(day, ""));
            DaySummary {
                date: day.to_string().into(),
                label: format!("星期{weekday}").into(),
                number: format!("{:02}", day.day()).into(),
                month: format!("{}月", day.month()).into(),
                available: p.as_ref().is_some_and(|p| p.duty_text.is_some()),
                summary: p
                    .map(describe)
                    .unwrap_or_else(|| "暂时无法读取工作簿".into())
                    .into(),
            }
        };
        let a = summary(today);
        let b = summary(today + Days::new(1));
        let next = today.and_hms_opt(cfg.switch_hour.into(), 0, 0).unwrap();
        let next = if next <= now {
            next + Days::new(1)
        } else {
            next
        };
        let schedule = if !cfg.url_enabled {
            "URL 发送已关闭   ·   仍可预览和复制".into()
        } else if !cfg.auto_notify {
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
        let template_error = match &roster {
            Ok(data) => data.validate_template(&template).err().unwrap_or_default(),
            Err(_) if !template.trim().is_empty() => "暂时无法核对表头".into(),
            Err(_) => String::new(),
        };
        let template_hint = roster
            .as_ref()
            .ok()
            .and_then(|data| data.example_field())
            .map(|h| format!("可用 {{目标日期}}、{{值日生}}、{{{h}}} 等字段"))
            .unwrap_or_else(|| "可用 {目标日期}、{值日生} 或 {表头名称}".into());
        let preview = roster.and_then(|data| target.map(|d| data.preview(d, &template)));
        let draft = [Kind::Duty, Kind::Alias]
            .iter()
            .any(|k| self.s.workbooks.path(*k).with_extension("draft").exists());
        ui(&self.w, move |w| {
            w.set_today(a);
            w.set_tomorrow(b);
            recipient(&w, &cfg);
            w.set_latest(latest.into());
            w.set_schedule(schedule.into());
            w.set_has_draft(draft);
            w.set_saved_template(cfg.duty_template.into());
            if date != w.get_date().as_str() || template != w.get_template().as_str() {
                return;
            }
            w.set_ready(false);
            w.set_loading(false);
            w.set_template_error(template_error.into());
            w.set_template_hint(template_hint.into());
            match preview {
                Ok(p) => {
                    w.set_target(p.target_date.as_str().into());
                    w.set_unassigned(p.is_unassigned());
                    w.set_ready(p.duty_text.is_some());
                    w.set_preview(describe(p).into());
                }
                Err(e) => {
                    w.set_unassigned(false);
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
                HistoryRow {
                    time: time.into(),
                    source: src.into(),
                    date: e.target_date.into(),
                    result: e.message.into(),
                    success: e.success,
                }
            })
            .collect::<Vec<_>>();
        ui(&self.w, move |w| {
            if w.get_page() == 3 && filter == w.get_filter() {
                w.set_history(model(rows));
            }
        });
        Ok(())
    }
}

fn parse_hour(input: &str) -> Result<u8> {
    input
        .trim()
        .parse()
        .ok()
        .filter(|hour| *hour <= 23)
        .ok_or_else(|| "交接时间需填写 0–23 的整数".into())
}

fn settings(w: &MainWindow) -> Result<ConfigPatch> {
    let hour = parse_hour(&w.get_hour())?;
    Ok(ConfigPatch {
        api_url: Some(w.get_url().to_string()),
        switch_hour: Some(hour),
        auto_save: Some(w.get_auto_save()),
        url_enabled: Some(w.get_url_enabled()),
        desktop_notify: Some(w.get_desktop_notify()),
        close_to_tray: Some(w.get_close_to_tray()),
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
    let dialog = w.get_confirm();
    if dialog != Idle
        && cmd != dialog
        && !matches!(cmd, External | Preview)
        && !(dialog == Restore && cmd == OpenBackups)
    {
        return;
    }
    let page = w.get_page();
    let cmd = if cmd == Page {
        editor::reset(w);
        crate::calendar::clear(w);
        w.set_ready(false);
        if !matches!(page, 1 | 2) {
            q.run(|st| {
                st.leave_sheet();
                Ok(())
            });
        }
        match page {
            0 => Preview,
            3 => History,
            4 => {
                #[cfg(windows)]
                w.set_protocol_conflict(desktop::protocol_conflict());
                return;
            }
            crate::calendar::PAGE => Calendar,
            _ => Page,
        }
    } else {
        cmd
    };
    match cmd {
        ForceProtocol => {
            #[cfg(windows)]
            {
                if w.get_settings_saving() || !desktop::confirm_force_protocol(w) {
                    return;
                }
                w.set_settings_saving(true);
                q.run(|st| {
                    let current = st.s.config();
                    let result = if current.register_protocol {
                        desktop::force_protocol().map(|()| current)
                    } else {
                        st.s.set_config_with(
                            ConfigPatch {
                                register_protocol: Some(true),
                                ..Default::default()
                            },
                            desktop::apply_force,
                        )
                    };
                    match result {
                        Ok(_) => {
                            let conflict = desktop::protocol_conflict();
                            ui(&st.w, move |w| {
                                w.set_protocol(true);
                                w.set_protocol_conflict(conflict);
                                w.invoke_remember_protocol();
                                w.set_settings_saving(false);
                                w.set_message(if conflict {
                                    "已注册 duty://，请在 Windows 默认应用设置中确认当前处理程序"
                                        .into()
                                } else {
                                    "duty:// 已由 AutoDuty 接管".into()
                                });
                            });
                        }
                        Err(error) => {
                            ui(&st.w, move |w| {
                                w.set_protocol_conflict(desktop::protocol_conflict());
                                w.set_settings_saving(false);
                            });
                            return Err(error);
                        }
                    }
                    Ok(())
                });
            }
        }
        Quit => {
            let _ = slint::quit_event_loop();
        }
        Preview => {
            w.set_loading(true);
            w.set_ready(false);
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
        Calendar | Earlier | Later | Today => crate::calendar::refresh(w, q, cmd),
        ExportMonth => crate::calendar::export(w, q),
        Settings | Template => {
            let date = w.get_date().to_string();
            let template = w.get_template().to_string();
            let patch = if cmd == Template {
                if w.get_template_saving() || w.get_template() == w.get_saved_template() {
                    return;
                }
                w.set_template_saving(true);
                ConfigPatch {
                    duty_template: Some(template.clone()),
                    ..Default::default()
                }
            } else {
                if w.get_settings_saving() {
                    return;
                }
                match settings(w) {
                    Ok(patch) => {
                        w.set_settings_saving(true);
                        patch
                    }
                    Err(e) => {
                        w.set_message(e.into());
                        return;
                    }
                }
            };
            q.run(move |st| {
                #[cfg(any(windows, target_os = "linux"))]
                let save = st.s.set_config_with(patch, desktop::apply);
                #[cfg(not(any(windows, target_os = "linux")))]
                let save = st.s.set_config(patch);
                let config = match save {
                    Ok(config) => config,
                    Err(error) => {
                        if cmd == Settings {
                            #[cfg(windows)]
                            let protocol_conflict = desktop::protocol_conflict();
                            ui(&st.w, move |w| {
                                w.set_settings_saving(false);
                                #[cfg(windows)]
                                w.set_protocol_conflict(protocol_conflict);
                            });
                        } else {
                            ui(&st.w, |w| w.set_template_saving(false));
                        }
                        return Err(error);
                    }
                };
                if cmd == Settings {
                    #[cfg(windows)]
                    let protocol_conflict = desktop::protocol_conflict();
                    ui(&st.w, move |w| {
                        recipient(&w, &config);
                        w.set_url(config.api_url.into());
                        w.set_hour(config.switch_hour.to_string().into());
                        #[cfg(windows)]
                        w.set_protocol_conflict(protocol_conflict);
                        w.invoke_remember_settings();
                        w.set_settings_saving(false);
                    });
                } else {
                    ui(&st.w, move |w| {
                        w.set_saved_template(config.duty_template.into());
                        w.set_template_saving(false);
                    });
                }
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
                || !w.get_configured()
                || w.get_sending()
                || w.get_confirmed_url() != w.get_saved_url()
                || w.get_confirmed_date() != w.get_target()
                || w.get_confirmed_text() != w.get_preview()
            {
                w.set_message("预览发生变化，请重新确认".into());
                return;
            }
            w.set_ready(false);
            w.set_sending(true);
            let recipient = w.get_confirmed_url().to_string();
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
                tokio::task::spawn_blocking(move || {
                    deliver(&s, &w, Some((opts, recipient)), Source::Manual)
                });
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

pub fn deliver(s: &Service, w: &Ui, options: Option<(Options, String)>, source: Source) {
    let manual = options.is_some();
    let text = match options {
        Some((o, address)) => s.execute_for(o, &address),
        None => s.trigger(source),
    }
    .map(|e| e.message)
    .unwrap_or_else(|e| e);
    #[cfg(any(windows, target_os = "linux"))]
    if s.config().desktop_notify {
        desktop::notify(&text);
    }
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
