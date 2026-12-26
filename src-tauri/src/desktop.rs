use super::{Backend, trigger, updates};
use autoduty_core::{Config, Kind, Schedule, Source};
use chrono::Local;
use std::{
    fs,
    sync::Mutex,
    thread,
    time::{Duration, SystemTime},
};
use tauri::{
    AppHandle, Emitter, Manager, WebviewWindowBuilder,
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

pub(crate) struct TrayActive;

pub(crate) fn report(app: &AppHandle, message: String) {
    app.dialog()
        .message(message)
        .title("AutoDuty Preview")
        .kind(MessageDialogKind::Error)
        .show(|_| {});
}

#[cfg(windows)]
pub(crate) fn theme(app: &AppHandle, value: &str) {
    if let Some(window) = app.get_webview_window("main") {
        let mode = match value {
            "dark" => Some(tauri::Theme::Dark),
            "light" => Some(tauri::Theme::Light),
            _ => None,
        };
        let _ = window.set_theme(mode);
    }
}

// Creating a WebView2 from a synchronous tray event can deadlock. Serialize creation
// on a worker so opening twice can never create two windows with the same label.
fn show(app: &AppHandle) {
    static OPEN: Mutex<()> = Mutex::new(());
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        let window = if let Some(window) = app.get_webview_window("main") {
            window
        } else {
            let config = &app.config().app.windows[0];
            match WebviewWindowBuilder::from_config(&app, config)
                .and_then(|builder| builder.build())
            {
                Ok(window) => window,
                Err(error) => {
                    report(
                        &app,
                        format!("无法打开主窗口，请检查 WebView 运行环境。{error}"),
                    );
                    return;
                }
            }
        };
        #[cfg(windows)]
        theme(&app, &app.state::<Backend>().config().theme);
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    });
}

#[derive(Debug, PartialEq)]
enum Launch {
    Show,
    Send,
    Background,
}

fn action(args: &[String], first: bool, config: &Config) -> Launch {
    // This is a dynamically registered Windows protocol. Accept only one exact URL.
    if let [_, arg] = args {
        if config.register_protocol {
            match arg.to_ascii_lowercase().as_str() {
                "duty://send" | "duty://send/" => return Launch::Send,
                "duty://show" | "duty://show/" => return Launch::Show,
                _ => {}
            }
        }
        if arg == "--autostart" && (!first || config.start_hidden) {
            return Launch::Background;
        }
    }
    if first && config.start_hidden {
        Launch::Background
    } else {
        Launch::Show
    }
}

pub(crate) fn launch(app: &AppHandle, args: &[String], first: bool) {
    let Some(service) = app.try_state::<Backend>() else {
        return;
    };
    let mut config = service.config();
    config.register_protocol &= cfg!(windows);
    match action(args, first, &config) {
        Launch::Show => show(app),
        Launch::Send => trigger(app, Source::Protocol),
        Launch::Background => {}
    }
}

fn auto_start(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let manager = app.autolaunch();
    (if enabled {
        manager.enable()
    } else {
        manager.disable()
    })
    .map_err(|e| format!("无法更改开机启动设置：{e}"))
}

#[cfg(windows)]
fn protocol(app: &AppHandle, enabled: bool) -> Result<(), String> {
    use tauri_plugin_deep_link::DeepLinkExt;
    use windows_registry::{CLASSES_ROOT, CURRENT_USER};
    let handler = app.deep_link();
    let ours = handler
        .is_registered("duty")
        .map_err(|e| format!("无法检查协议设置：{e}"))?;
    if enabled && !ours {
        match CLASSES_ROOT.open("duty") {
            Ok(_) => return Err("duty:// 已由其他程序注册。请先在原程序中关闭协议注册。".into()),
            Err(err) if err.code().0 as u32 == 0x80070002 => {} // ERROR_FILE_NOT_FOUND
            Err(err) => return Err(format!("无法读取协议设置：{err}")),
        }
        handler
            .register("duty")
            .map_err(|e| format!("无法注册协议：{e}"))?;
    } else if !enabled && ours {
        // Do not remove any machine-wide registration or another program's handler.
        let path = r"Software\Classes\duty";
        if CURRENT_USER
            .open(path)
            .and_then(|k| k.get_string(""))
            .is_ok_and(|value| value == format!("URL:{} protocol", app.config().identifier))
        {
            CURRENT_USER
                .remove_tree(path)
                .map_err(|e| format!("无法移除协议注册：{e}"))?;
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn protocol(_: &AppHandle, enabled: bool) -> Result<(), String> {
    if enabled {
        Err("当前平台未启用协议注册".into())
    } else {
        Ok(())
    }
}

pub(crate) fn apply_settings(app: &AppHandle, old: &Config, next: &Config) -> Result<(), String> {
    let changed = old.auto_start != next.auto_start;
    if changed {
        auto_start(app, next.auto_start)?;
    }
    if old.register_protocol != next.register_protocol
        && let Err(err) = protocol(app, next.register_protocol)
    {
        if changed {
            auto_start(app, old.auto_start)
                .map_err(|e| format!("{err}，且还原开机启动设置失败：{e}"))?;
        }
        return Err(err);
    }
    Ok(())
}

fn stamp(service: &Backend, kind: Kind) -> Option<(SystemTime, u64)> {
    let metadata = fs::metadata(service.workbooks.path(kind)).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

fn monitor(app: AppHandle, service: Backend) {
    let mut schedule = Schedule::new(Local::now().naive_local(), &service.config());
    let kinds = [Kind::Duty, Kind::Alias];
    let mut stamps = kinds.map(|k| stamp(&service, k));
    loop {
        thread::sleep(Duration::from_secs(1));
        if schedule.tick(Local::now().naive_local(), &service.config()) {
            trigger(&app, Source::Scheduled);
        }
        if app.get_webview_window("main").is_none() {
            continue;
        }
        for (kind, previous) in kinds.iter().zip(&mut stamps) {
            let next = stamp(&service, *kind);
            if next != *previous {
                *previous = next;
                let _ = app.emit("duty:externalChange", kind);
            }
        }
    }
}

pub(crate) fn setup(app: &AppHandle, service: Backend) -> Result<(), Box<dyn std::error::Error>> {
    let menu = MenuBuilder::new(app)
        .text("show", "打开主界面")
        .text("execute", "立即发送")
        .separator()
        .text("quit", "退出")
        .build()?;
    let icon = app.default_window_icon().ok_or("没有找到托盘图标")?.clone();
    let tray = TrayIconBuilder::with_id("main")
        .icon(icon)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("AutoDuty Preview")
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show(app),
            "execute" => trigger(app, Source::Tray),
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app);
    if tray.is_ok() {
        app.manage(TrayActive);
    }
    let args = std::env::args_os()
        .map(|s| s.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    if let Err(e) = tray {
        // Never leave the user with a hidden app and no way to open it.
        show(app);
        report(app, format!("系统托盘不可用，关闭窗口将退出程序。{e}"));
    } else {
        launch(app, &args, true);
    }
    if service.config().auto_update && updates::configured() {
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Ok(info) = updates::update_check(handle.clone()).await
                && info["hasUpdate"] == true
            {
                let _ = handle.emit("update:available", info);
            }
        });
    }
    let handle = app.clone();
    thread::Builder::new()
        .name("schedule".into())
        .spawn(move || monitor(handle, service))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_opt_in_and_strict() {
        let mut cfg = Config::default();
        let args = |arg: &str| vec!["autoduty".to_string(), arg.to_owned()];
        assert_eq!(action(&args("duty://send"), true, &cfg), Launch::Show);
        cfg.register_protocol = true;
        for arg in ["duty://send", "DUTY://SEND/"] {
            assert_eq!(action(&args(arg), false, &cfg), Launch::Send);
        }
        for arg in [
            "duty://send?target=x",
            "duty://send/path",
            "duty://sender",
            "duty://other",
        ] {
            assert_eq!(action(&args(arg), false, &cfg), Launch::Show);
        }
        cfg.start_hidden = true;
        assert_eq!(action(&args("--autostart"), true, &cfg), Launch::Background);
        assert_eq!(action(&args("duty://show/"), true, &cfg), Launch::Show);
        assert_eq!(action(&[], false, &cfg), Launch::Show);
    }
}
