mod desktop;
mod updates;

use autoduty_core::{
    Config, ConfigPatch, EditRequest, EditResult, Entry, Kind, Options, Preview, Result, Service,
    Snapshot, Source,
};
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

type Backend = Arc<Service>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    #[serde(flatten)]
    config: Config,
    current_version: &'static str,
    supports_protocol: bool,
    signed_updates: bool,
}

// IPC futures only orchestrate. Excel, native file selection and blocking HTTP run off the event loop.
async fn worker<T: Send + 'static>(
    service: &Backend,
    work: impl FnOnce(Backend) -> Result<T> + Send + 'static,
) -> Result<T> {
    let service = Arc::clone(service);
    tauri::async_runtime::spawn_blocking(move || work(service))
        .await
        .map_err(|_| "后台操作未能完成".to_string())?
}

#[tauri::command]
async fn config_get(service: State<'_, Backend>) -> Result<SettingsView> {
    worker(&service, |service| {
        Ok(SettingsView {
            config: service.config(),
            current_version: env!("CARGO_PKG_VERSION"),
            supports_protocol: cfg!(windows),
            signed_updates: updates::configured(),
        })
    })
    .await
}

#[tauri::command]
async fn config_set(
    app: AppHandle,
    service: State<'_, Backend>,
    patch: ConfigPatch,
) -> Result<Config> {
    worker(&service, move |service| {
        #[cfg(windows)]
        let change_theme = patch.theme.is_some();
        let config =
            service.set_config_with(patch, |old, next| desktop::apply_settings(&app, old, next))?;
        #[cfg(windows)]
        if change_theme {
            desktop::theme(&app, &config.theme);
        }
        Ok(config)
    })
    .await
}

#[tauri::command]
async fn duty_preview(
    service: State<'_, Backend>,
    manual_date: Option<String>,
    template: Option<String>,
) -> Result<Preview> {
    worker(&service, move |service| {
        service.preview(manual_date.as_deref(), template.as_deref())
    })
    .await
}

#[tauri::command]
async fn duty_history(service: State<'_, Backend>) -> Result<Vec<Entry>> {
    worker(&service, |service| service.history()).await
}

fn announce(app: &AppHandle, entry: &Entry) {
    if entry.time.is_some() {
        let _ = app.emit("duty:result", entry);
    }
}

#[tauri::command]
async fn duty_execute(
    app: AppHandle,
    service: State<'_, Backend>,
    options: Options,
) -> Result<Entry> {
    let entry = worker(&service, move |service| service.execute(options)).await?;
    announce(&app, &entry);
    Ok(entry)
}

fn trigger(app: &AppHandle, source: Source) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Ok(entry) = app.state::<Backend>().trigger(source) {
            announce(&app, &entry);
        }
    });
}

#[tauri::command]
async fn table_get(service: State<'_, Backend>, name: Kind) -> Result<Snapshot> {
    worker(&service, move |service| service.workbooks.snapshot(name)).await
}

#[tauri::command]
async fn table_edit(
    app: AppHandle,
    service: State<'_, Backend>,
    request: EditRequest,
) -> Result<EditResult> {
    worker(&service, move |service| {
        service.workbooks.apply(request, || {
            let file = app
                .dialog()
                .file()
                .set_title("导入 Excel 工作表")
                .add_filter("Excel", &["xlsx", "xls"])
                .blocking_pick_file();
            file.map(|file| file.into_path().map_err(|_| "无法读取所选路径".to_owned()))
                .transpose()
        })
    })
    .await
}

#[tauri::command]
async fn table_open_local(service: State<'_, Backend>, name: Kind) -> Result<serde_json::Value> {
    worker(&service, move |service| {
        open::that(service.workbooks.path(name)).map_err(|e| format!("打开失败：{e}"))?;
        Ok(serde_json::json!({"success":true, "message":"已用默认程序打开，保存后自动同步"}))
    })
    .await
}

#[tauri::command]
async fn open_releases() -> Result<()> {
    tauri::async_runtime::spawn_blocking(|| {
        open::that("https://github.com/hrc-090/AutoDuty-desktop/releases/latest")
    })
    .await
    .map_err(|_| "无法启动浏览器")?
    .map_err(|e| e.to_string())
}

pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            desktop::launch(app, &args, false)
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name("AutoDuty")
                .arg("--autostart")
                .build(),
        );
    #[cfg(windows)]
    let builder = {
        let builder = builder.plugin(tauri_plugin_deep_link::init());
        if updates::configured() {
            builder.plugin(tauri_plugin_updater::Builder::new().build())
        } else {
            builder
        }
    };
    builder
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            #[cfg(windows)]
            let migration = autoduty_core::migrate_v1(&app.path().data_dir()?.join("AutoDuty"), &dir);
            let service = match Service::new(dir.clone()) {
                Ok(service) => Arc::new(service),
                Err(error) => {
                    let handle = app.handle().clone();
                    app.dialog()
                        .message(format!("无法打开本地数据。{error}\n{}", dir.display()))
                        .title("AutoDuty")
                        .kind(tauri_plugin_dialog::MessageDialogKind::Error)
                        .show(move |_| handle.exit(1));
                    return Ok(());
                }
            };
            app.manage(service.clone());
            desktop::setup(app.handle(), service)?;
            #[cfg(windows)]
            match migration {
                Ok(false) => {}
                Ok(true) => {
                    app.dialog()
                        .message("已复制 1.x 的值日数据，旧版文件保持不变。请核对表格、模板和接收地址。定时发送与开机启动默认关闭，启用前请先退出旧版并关闭旧版自启动。")
                        .title("AutoDuty · 升级完成")
                        .show(|_| {});
                }
                Err(error) => {
                    desktop::report(app.handle(), format!("未能完整导入 1.x 数据。{error}\n旧版文件保持不变，请在核对表格和设置后再发送。"));
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            config_get,
            config_set,
            duty_preview,
            duty_history,
            duty_execute,
            table_get,
            table_edit,
            table_open_local,
            open_releases,
            updates::update_check,
            updates::update_install
        ])
        .build(tauri::generate_context!())
        .expect("AutoDuty 启动失败")
        .run(|app, event| {
            // Closing releases the WebView. Only the tray and scheduler stay alive.
            // Explicit tray exit and updater restarts supply an exit code.
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = event
                && app.try_state::<desktop::TrayActive>().is_some()
            {
                api.prevent_exit();
            }
        });
}
