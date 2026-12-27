use autoduty_core::{Config, Kind, Service, Source, Workbooks, migrate_v1};
use serde_json::json;
use std::fs;
use tempfile::tempdir;

#[test]
fn upgrades_copy_workbooks_and_safe_settings_only_once() {
    let dir = tempdir().unwrap();
    let old = dir.path().join("AutoDuty");
    let new = dir.path().join("com.hrc090.autoduty");
    let books = Workbooks::new(old.clone()).unwrap();
    let row = json!({"time":123456, "targetDate":"2026-06-01","source":"托盘","success":true,"message":"张三 https://example.invalid/private"});
    let original = json!({"apiUrl":"https://example.invalid/duty","switchHour":20,
        "theme":"dark","dutyTemplate":"今日：{值日生}","sendHistory":vec![row; 105],
        "registerProtocol":true,"autoNotify":true,"autoStart":true,"startHidden":true,"autoUpdate":true});
    let source = old.join("autoduty-config.json");
    fs::write(&source, original.to_string()).unwrap();
    assert!(migrate_v1(&old, &new).unwrap());
    let s = Service::new(new.clone()).unwrap();
    for kind in [Kind::Duty, Kind::Alias] {
        assert_eq!(
            s.workbooks.version(kind).unwrap(),
            books.version(kind).unwrap()
        );
    }
    assert_eq!(
        s.config(),
        Config {
            switch_hour: 20,
            api_url: "https://example.invalid/duty".into(),
            duty_template: "今日：{值日生}".into(),
            theme: "dark".into(),
            ..Config::default()
        }
    );
    let history = s.history().unwrap();
    assert_eq!(history.len(), 100);
    assert_eq!(history[0].source, Source::Tray);
    let stored = fs::read_to_string(new.join("history.json")).unwrap();
    assert!(!stored.contains("张三") && !stored.contains("https://"));
    assert_eq!(fs::read_to_string(&source).unwrap(), original.to_string());
    fs::write(&source, "{}").unwrap();
    assert!(!migrate_v1(&old, &new).unwrap());
    assert_eq!(Service::new(new).unwrap().config(), s.config());
}

#[test]
fn missing_corrupt_or_existing_files_never_overwrite_user_data() {
    let dir = tempdir().unwrap();
    let old = dir.path().join("AutoDuty");
    let new = dir.path().join("new");
    assert!(!migrate_v1(&old, &new).unwrap());
    let books = Workbooks::new(old.clone()).unwrap();
    let duty = books.version(Kind::Duty).unwrap();
    fs::write(books.path(Kind::Alias), b"broken").unwrap();
    assert!(migrate_v1(&old, &new).is_err());
    assert!(!new.exists());
    fs::create_dir_all(&new).unwrap();
    fs::write(new.join("值日表.xlsx"), b"existing").unwrap();
    assert!(!migrate_v1(&old, &new).unwrap());
    assert_eq!(fs::read(new.join("值日表.xlsx")).unwrap(), b"existing");
    assert_eq!(books.version(Kind::Duty).unwrap(), duty);
}

#[test]
fn unsafe_legacy_settings_do_not_block_valid_workbooks() {
    let dir = tempdir().unwrap();
    let old = dir.path().join("AutoDuty");
    let new = dir.path().join("new");
    Workbooks::new(old.clone()).unwrap();
    fs::write(
        old.join("autoduty-config.json"),
        json!({"apiUrl":"file:///private","theme":"unknown","switchHour":-2,"autoNotify":true,
        "sendHistory":[{"message":"sensitive"}]})
        .to_string(),
    )
    .unwrap();
    assert!(migrate_v1(&old, &new).unwrap());
    let s = Service::new(new).unwrap();
    assert_eq!(s.config(), Config::default());
    assert!(s.history().unwrap().is_empty());
}
