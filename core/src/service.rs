use crate::{
    Config, ConfigPatch, Preview, Result, Workbooks, config::Settings, dates, notification_url,
    storage,
};
use chrono::{Local, NaiveDate, NaiveDateTime};
use reqwest::{Url, blocking::Client, header::CONTENT_TYPE, redirect::Policy};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::PathBuf, sync::Mutex, time::Duration};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Expected {
    pub target_date: String,
    pub duty_text: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub manual_date: Option<String>,
    pub template: Option<String>,
    pub expected: Expected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    #[serde(rename = "手动")]
    Manual,
    #[serde(rename = "托盘")]
    Tray,
    #[serde(rename = "协议")]
    Protocol,
    #[serde(rename = "定时")]
    Scheduled,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub time: Option<i64>,
    pub source: Source,
    pub target_date: String,
    pub success: bool,
    pub message: String,
}

#[derive(Default)]
struct Delivery {
    in_flight: HashSet<NaiveDate>,
    last_scheduled: Option<NaiveDate>,
}

pub struct Service {
    pub workbooks: Workbooks,
    settings: Settings,
    delivery: Mutex<Delivery>,
    history_path: PathBuf,
    history_lock: Mutex<()>,
}

fn target(date: Option<&str>, config: &Config, now: NaiveDateTime) -> Result<NaiveDate> {
    match date {
        None | Some("") => Ok(dates::target_date(now, config.switch_hour)),
        Some(value) => dates::manual_date(value),
    }
}

impl Service {
    pub fn new(dir: PathBuf) -> Result<Self> {
        Ok(Self {
            workbooks: Workbooks::new(dir.clone())?,
            settings: Settings::open(dir.join("config.json"))?,
            delivery: Mutex::default(),
            history_lock: Mutex::new(()),
            history_path: dir.join("history.json"),
        })
    }

    pub fn config(&self) -> Config {
        self.settings.get()
    }

    pub fn set_config(&self, patch: ConfigPatch) -> Result<Config> {
        self.set_config_with(patch, |_, _| Ok(()))
    }

    pub fn set_config_with(
        &self,
        patch: ConfigPatch,
        apply: impl Fn(&Config, &Config) -> Result<()>,
    ) -> Result<Config> {
        if let Some(template) = &patch.duty_template {
            self.workbooks.validate_template(template)?;
        }
        self.settings.set(patch, apply)
    }

    pub fn preview(&self, manual_date: Option<&str>, template: Option<&str>) -> Result<Preview> {
        let config = self.config();
        let date = target(manual_date, &config, Local::now().naive_local())?;
        self.workbooks
            .preview(date, template.unwrap_or(&config.duty_template))
    }

    pub fn history(&self) -> Result<Vec<Entry>> {
        let _lock = self.history_lock.lock().map_err(|_| "读取发送记录失败")?;
        self.read_history()
    }

    fn read_history(&self) -> Result<Vec<Entry>> {
        let mut entries = storage::read_json::<Vec<Entry>>(&self.history_path)?.unwrap_or_default();
        entries.truncate(100);
        Ok(entries)
    }

    fn remember(&self, entry: &Entry) -> Result<()> {
        let _lock = self.history_lock.lock().map_err(|_| "保存发送记录失败")?;
        let mut entries = self.read_history()?;
        entries.insert(0, entry.clone());
        entries.truncate(100);
        storage::write_json(&self.history_path, &entries)
    }

    // Only this entry point is exposed to the renderer. An expected preview is mandatory.
    pub fn execute(&self, options: Options) -> Result<Entry> {
        self.run(Source::Manual, Some(options), None)
    }

    /// Bind a manual confirmation to the exact saved address, including path
    /// and query. Only the origin is displayed, and neither is logged.
    pub fn execute_for(&self, options: Options, confirmed_url: &str) -> Result<Entry> {
        self.run(Source::Manual, Some(options), Some(confirmed_url))
    }

    pub fn trigger(&self, source: Source) -> Result<Entry> {
        if source == Source::Manual {
            return Err("手动发送需要先核对预览".into());
        }
        self.run(source, None, None)
    }

    fn run(
        &self,
        source: Source,
        options: Option<Options>,
        confirmed_url: Option<&str>,
    ) -> Result<Entry> {
        let config = self.config();
        check_switches(&config, &source)?;
        if confirmed_url.is_some_and(|url| url != config.api_url) {
            return Err("接收地址已变化，请重新确认".into());
        }
        let date = target(
            options.as_ref().and_then(|o| o.manual_date.as_deref()),
            &config,
            Local::now().naive_local(),
        )?;
        let mut entry = Entry {
            time: None,
            source,
            target_date: date.to_string(),
            success: false,
            message: String::new(),
        };
        {
            let mut state = self.delivery.lock().map_err(|_| "无法开始发送")?;
            if state.in_flight.contains(&date) {
                entry.message = "该日期正在发送，请稍候".into();
                return Ok(entry);
            }
            if entry.source == Source::Scheduled {
                if !config.auto_notify || config.api_url.is_empty() {
                    entry.message = "未启用定时通知或未填写接收地址".into();
                    return Ok(entry);
                }
                if state.last_scheduled == Some(date) {
                    entry.message = "该日期已触发定时发送".into();
                    return Ok(entry);
                }
                state.last_scheduled = Some(date);
            }
            state.in_flight.insert(date);
        }
        // Do not hold a lock while reading workbooks or waiting on the network.
        let result = self.deliver(date, &config, options.as_ref(), &entry.source);
        self.delivery
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .in_flight
            .remove(&date);
        entry.time = Some(Local::now().timestamp_millis());
        entry.success = result.is_ok();
        entry.message = result.unwrap_or_else(|error| error);
        if self.remember(&entry).is_err() {
            entry.message.push_str("（记录未保存）");
        }
        Ok(entry)
    }

    fn deliver(
        &self,
        date: NaiveDate,
        config: &Config,
        manual: Option<&Options>,
        source: &Source,
    ) -> Result<String> {
        let template = manual
            .and_then(|o| o.template.as_deref())
            .unwrap_or(&config.duty_template);
        let preview = self
            .workbooks
            .preview(date, template)
            .map_err(|_| "无法读取表格，请检查文件和日期")?;
        // Keep preview details (e.g. template keys and ambiguous names) out of the history.
        let Some(text) = preview.duty_text else {
            let message = match preview.message.as_deref() {
                Some("当天没有值日安排") => "当天没有值日安排",
                Some("未找到值日日期列") => "未找到值日日期列",
                _ if !preview.ambiguities.is_empty() => "存在重名，请在值日表中确认",
                _ => "安排或模板无效，请核对预览",
            };
            return Err(message.into());
        };
        if let Some(options) = manual
            && (options.expected.target_date != preview.target_date
                || options.expected.duty_text != text)
        {
            return Err("安排已变化，请核对新预览后再次发送".into());
        }
        let url = notification_url(&config.api_url)?.ok_or("请先在设置中填写接收地址")?;
        let latest = self.config();
        check_switches(&latest, source)?;
        if *source == Source::Scheduled && !latest.auto_notify {
            return Err("定时发送已关闭".into());
        }
        if latest.api_url != config.api_url {
            return Err("接收地址已变化，请重新确认".into());
        }
        post(url, text)
    }
}

fn check_switches(config: &Config, source: &Source) -> Result<()> {
    if !config.url_enabled {
        return Err("URL 发送已关闭，请在系统设置中开启".into());
    }
    if *source == Source::Protocol && !config.register_protocol {
        return Err("duty:// 调用已关闭".into());
    }
    Ok(())
}

// The original receiver consumes raw UTF-8 despite its legacy form content type.
// An HTTP redirect must not forward a roster to another endpoint.
fn post(url: Url, text: String) -> Result<String> {
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(Policy::none())
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| "无法初始化网络连接")?;
    let response = client
        .post(url)
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(text)
        .send()
        .map_err(|error| {
            if error.is_timeout() {
                "请求超时，请先核对接收端记录"
            } else {
                "发送失败，请检查网络和 API 地址"
            }
        })?;
    let status = response.status();
    if status.is_success() {
        Ok(format!("发送成功 · HTTP {}", status.as_u16()))
    } else if status.is_redirection() {
        Err(format!("发送失败：HTTP {}，未跟随重定向", status.as_u16()))
    } else {
        Err(format!("发送失败：HTTP {}", status.as_u16()))
    }
}
