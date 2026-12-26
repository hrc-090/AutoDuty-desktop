//! A build without both deployment values offers a manual Releases link only.
use autoduty_core::Result;
use serde_json::Value;
use tauri::AppHandle;

const NOT_CONFIGURED: &str = "尚未配置签名更新，请前往 GitHub 发布页";
const KEY: Option<&str> = option_env!("AUTODUTY_UPDATE_PUBLIC_KEY");
const ENDPOINT: Option<&str> = option_env!("AUTODUTY_UPDATE_ENDPOINT");

pub(crate) fn configured() -> bool {
    cfg!(windows)
        && KEY.is_some_and(|key| !key.trim().is_empty())
        && ENDPOINT.is_some_and(|url| {
            tauri::Url::parse(url).is_ok_and(|u| u.scheme() == "https" && u.has_host())
        })
}

#[cfg(windows)]
async fn fetch(app: &AppHandle) -> Result<Option<tauri_plugin_updater::Update>> {
    use tauri_plugin_updater::UpdaterExt;
    if !configured() {
        return Err(NOT_CONFIGURED.into());
    }
    let url = tauri::Url::parse(ENDPOINT.ok_or(NOT_CONFIGURED)?).map_err(|_| NOT_CONFIGURED)?;
    let updater = app
        .updater_builder()
        .pubkey(KEY.ok_or(NOT_CONFIGURED)?)
        .endpoints(vec![url])
        .map_err(|_| "更新地址无效")?
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|_| "无法初始化更新服务")?;
    updater
        .check()
        .await
        .map_err(|_| "检查更新失败，请稍后重试".into())
}

#[tauri::command]
pub(crate) async fn update_check(app: AppHandle) -> Result<Value> {
    #[cfg(windows)]
    {
        let update = fetch(&app).await?;
        let current = env!("CARGO_PKG_VERSION");
        Ok(serde_json::json!({
            "current":current, "hasUpdate":update.is_some(),
            "latest":update.as_ref().map_or(current,|u|u.version.as_str()),
            "note":update.as_ref().and_then(|u|u.body.as_deref())
        }))
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err(NOT_CONFIGURED.into())
    }
}

#[tauri::command]
pub(crate) async fn update_install(app: AppHandle, version: String) -> Result<()> {
    #[cfg(windows)]
    {
        let update = fetch(&app)
            .await?
            .filter(|u| u.version == version && u.download_url.scheme() == "https")
            .ok_or("更新信息已变化，请重新检查")?;
        update
            .download_and_install(|_, _| {}, || {})
            .await
            .map_err(|_| "下载、签名验证或安装失败，请检查发布包".into())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, version);
        Err(NOT_CONFIGURED.into())
    }
}
