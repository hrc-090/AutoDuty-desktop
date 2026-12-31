use crate::{Result, storage};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Mutex};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub api_url: String,
    pub switch_hour: u8,
    pub auto_save: bool,
    pub url_enabled: bool,
    pub desktop_notify: bool,
    pub close_to_tray: bool,
    pub auto_notify: bool,
    pub auto_start: bool,
    pub start_hidden: bool,
    pub register_protocol: bool,
    pub auto_update: bool,
    pub theme: String,
    pub duty_template: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            api_url: String::new(),
            switch_hour: 18,
            auto_save: true,
            url_enabled: true,
            desktop_notify: cfg!(windows),
            close_to_tray: true,
            auto_notify: false,
            auto_start: false,
            start_hidden: false,
            register_protocol: false,
            auto_update: false,
            theme: "system".into(),
            duty_template: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigPatch {
    pub api_url: Option<String>,
    pub switch_hour: Option<u8>,
    pub auto_save: Option<bool>,
    pub url_enabled: Option<bool>,
    pub desktop_notify: Option<bool>,
    pub close_to_tray: Option<bool>,
    pub auto_notify: Option<bool>,
    pub auto_start: Option<bool>,
    pub start_hidden: Option<bool>,
    pub register_protocol: Option<bool>,
    pub auto_update: Option<bool>,
    pub theme: Option<String>,
    pub duty_template: Option<String>,
}

/// Parse the saved webhook without connecting to it. Empty input disables delivery.
pub fn notification_url(value: &str) -> Result<Option<Url>> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let url = Url::parse(value)
        .ok()
        .filter(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
        })
        .ok_or("请输入有效的 HTTP 或 HTTPS 接收地址")?;
    Ok(Some(url))
}

impl Config {
    pub(crate) fn validate(&mut self) -> Result<()> {
        if self.switch_hour > 23 {
            return Err("切换时间必须在 0 到 23 之间".into());
        }
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            return Err("主题设置无效".into());
        }
        self.api_url = self.api_url.trim().into();
        notification_url(&self.api_url)?;
        Ok(())
    }

    fn patched(&self, patch: ConfigPatch) -> Result<Self> {
        let mut next = Self {
            api_url: patch.api_url.unwrap_or_else(|| self.api_url.clone()),
            switch_hour: patch.switch_hour.unwrap_or(self.switch_hour),
            auto_save: patch.auto_save.unwrap_or(self.auto_save),
            url_enabled: patch.url_enabled.unwrap_or(self.url_enabled),
            desktop_notify: patch.desktop_notify.unwrap_or(self.desktop_notify),
            close_to_tray: patch.close_to_tray.unwrap_or(self.close_to_tray),
            auto_notify: patch.auto_notify.unwrap_or(self.auto_notify),
            auto_start: patch.auto_start.unwrap_or(self.auto_start),
            start_hidden: patch.start_hidden.unwrap_or(self.start_hidden),
            register_protocol: patch.register_protocol.unwrap_or(self.register_protocol),
            auto_update: patch.auto_update.unwrap_or(self.auto_update),
            theme: patch.theme.unwrap_or_else(|| self.theme.clone()),
            duty_template: patch
                .duty_template
                .unwrap_or_else(|| self.duty_template.clone()),
        };
        next.validate()?;
        Ok(next)
    }
}

pub(crate) struct Settings {
    path: PathBuf,
    current: Mutex<Config>,
}

impl Settings {
    pub(crate) fn open(path: PathBuf) -> Result<Self> {
        let mut config = match storage::read_json::<Config>(&path)? {
            Some(value) => value,
            None => {
                let value = Config::default();
                storage::write_json(&path, &value)?;
                value
            }
        };
        config.validate()?;
        Ok(Self {
            path,
            current: Mutex::new(config),
        })
    }

    pub(crate) fn get(&self) -> Config {
        self.current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    // The host owns startup/protocol integration. Roll it back if the final rename fails.
    pub(crate) fn set(
        &self,
        patch: ConfigPatch,
        apply: impl Fn(&Config, &Config) -> Result<()>,
    ) -> Result<Config> {
        let mut old = self.current.lock().map_err(|_| "无法写入配置")?;
        let next = old.patched(patch)?;
        if *old == next {
            return Ok(next);
        }
        let data = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        let temp = storage::stage(&self.path, &data)?;
        apply(&old, &next)?;
        if let Err(e) = storage::commit(&self.path, temp) {
            apply(&next, &old).map_err(|rollback| format!("{e}，还原系统设置失败：{rollback}"))?;
            return Err(e);
        }
        *old = next.clone();
        Ok(next)
    }
}
