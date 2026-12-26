//! Import an Electron installation once. Never modify 1.x files or re-enable background actions.
use crate::{Config, Entry, Kind, Result, dates, excel, storage};
use serde_json::Value;
use std::{fs, path::Path};

/// Only an empty AutoDuty profile is eligible. An existing file is always authoritative,
/// including when a second process creates it while we are preparing a copy.
pub fn migrate_v1(old: &Path, new: &Path) -> Result<bool> {
    let duty = Kind::Duty.file_name();
    let alias = Kind::Alias.file_name();
    for name in ["config.json", duty, alias, "history.json"] {
        if new.join(name).try_exists().map_err(|e| e.to_string())? {
            return Ok(false);
        }
    }
    if !old.join(duty).try_exists().map_err(|e| e.to_string())? {
        return Ok(false);
    }

    let mut files = Vec::new();
    for kind in [Kind::Duty, Kind::Alias] {
        let name = kind.file_name();
        let path = old.join(name);
        if kind == Kind::Alias && !path.try_exists().map_err(|e| e.to_string())? {
            continue;
        }
        let bytes = fs::read(path).map_err(|e| format!("无法读取 {name}：{e}"))?;
        // Validate first, then preserve the workbook byte for byte, including other worksheets.
        excel::parse(kind, &bytes).map_err(|e| format!("{name}：{e}"))?;
        files.push((name, bytes));
    }

    let original =
        storage::read_json::<Value>(&old.join("autoduty-config.json"))?.unwrap_or_default();
    let mut config = Config::default();
    if let Some(hour) = original["switchHour"].as_u64().filter(|&hour| hour <= 23) {
        config.switch_hour = hour as u8;
    }
    if let Some(theme @ ("dark" | "light" | "system")) = original["theme"].as_str() {
        config.theme = theme.to_owned();
    }
    config.duty_template = original["dutyTemplate"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    config.api_url = original["apiUrl"].as_str().unwrap_or_default().to_owned();
    if config.validate().is_err() {
        config.api_url.clear();
    }
    if let Some(entries) = original["sendHistory"].as_array() {
        let history = entries
            .iter()
            .filter_map(|value| {
                let mut item: Entry = serde_json::from_value(value.clone()).ok()?;
                dates::manual_date(&item.target_date).ok()?;
                item.time?;
                // The old message was free-form and may contain names or a receiver address.
                item.message = if item.success {
                    "发送成功（1.x）"
                } else {
                    "发送失败（1.x）"
                }
                .into();
                Some(item)
            })
            .take(100)
            .collect::<Vec<_>>();
        if !history.is_empty() {
            files.push((
                "history.json",
                serde_json::to_vec_pretty(&history).map_err(|e| e.to_string())?,
            ));
        }
    }
    files.push((
        "config.json",
        serde_json::to_vec_pretty(&config).map_err(|e| e.to_string())?,
    ));

    fs::create_dir_all(new).map_err(|e| e.to_string())?;
    let staged = files
        .into_iter()
        .map(|(name, bytes)| {
            let path = new.join(name);
            let temp = storage::stage(&path, &bytes)?;
            Ok((path, temp))
        })
        .collect::<Result<Vec<_>>>()?;
    for (path, temp) in staged {
        temp.persist_noclobber(path)
            .map_err(|e| e.error.to_string())?;
    }
    Ok(true)
}
