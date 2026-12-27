#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
slint::include_modules!();
use autoduty_core::{Expected, Options, Service};
use slint::{ComponentHandle, SharedString};
use std::{path::PathBuf, sync::Arc, thread};
use tracing::info;

fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap())
        .join("com.hrc090.autoduty")
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter("autoduty=info")
        .init();
    let service = Arc::new(Service::new(data_dir())?);
    let window = MainWindow::new()?;
    if let Ok(p) = service.preview(None, None) {
        window.set_preview(
            p.duty_text
                .clone()
                .unwrap_or_else(|| p.message.clone().unwrap_or_else(|| "暂无预览".into()))
                .into(),
        );
        window.set_today(p.duty_text.unwrap_or_else(|| "暂无安排".into()).into());
    }
    {
        let w = window.clone_strong();
        window.on_navigate(move |p| w.set_page(p));
    }
    {
        let w = window.clone_strong();
        let s = service.clone();
        window.on_preview_requested(move || {
            let w = w.clone();
            let s = s.clone();
            thread::spawn(move || {
                let p = s.preview(None, None).ok();
                let _ = w.invoke_from_event_loop(move || {
                    w.set_preview(
                        p.and_then(|x| x.duty_text.or(x.message))
                            .unwrap_or_else(|| "暂无预览".into())
                            .into(),
                    );
                });
            });
        });
    }
    {
        let w = window.clone_strong();
        let s = service.clone();
        window.on_send_requested(move || {
            let Ok(p) = s.preview(None, None) else {
                w.set_message("无法读取值日安排".into());
                return;
            };
            let Some(text) = p.duty_text else {
                w.set_message(p.message.unwrap_or_else(|| "暂无安排".into()).into());
                return;
            };
            let o = Options {
                manual_date: None,
                template: None,
                expected: Expected {
                    target_date: p.target_date,
                    duty_text: text,
                },
            };
            let w = w.clone();
            let s = s.clone();
            thread::spawn(move || {
                let r = s.execute(o);
                let _ = w.invoke_from_event_loop(move || match r {
                    Ok(e) => w.set_result(
                        format!(
                            "{}：{}",
                            if e.success {
                                "发送成功"
                            } else {
                                "发送失败"
                            },
                            e.message
                        )
                        .into(),
                    ),
                    Err(e) => w.set_message(e.into()),
                });
            });
        });
    }
    info!("AutoDuty native UI started");
    window.run()?;
    Ok(())
}
