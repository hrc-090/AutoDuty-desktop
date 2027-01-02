use autoduty_core::{ConfigPatch, Edit, Expected, Kind, Options, Service, Source, Table};
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
use tempfile::{TempDir, tempdir};

fn new_service() -> (TempDir, Arc<Service>) {
    let dir = tempdir().unwrap();
    let service = Arc::new(Service::new(dir.path().into()).unwrap());
    (dir, service)
}

fn set_row(service: &Service, date: &str, name: &str) {
    let b = &service.workbooks;
    let data = Table {
        headers: vec!["值日日期".into(), "扫地".into()],
        rows: vec![vec![date.into(), name.into()]],
    };
    assert!(
        b.edit(
            Kind::Duty,
            Edit::Save(data),
            &b.version(Kind::Duty).unwrap()
        )
        .unwrap()
        .success
    );
}

fn manual(date: &str, text: &str) -> Options {
    Options {
        manual_date: Some(date.into()),
        template: Some("{值日生}".into()),
        expected: Expected {
            target_date: date.into(),
            duty_text: text.into(),
        },
    }
}

// A single loopback request. Keep it open until the test is ready to observe the response.
fn receiver(
    service: &Service,
    status: u16,
) -> (
    mpsc::Receiver<String>,
    mpsc::Sender<()>,
    thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/duty", listener.local_addr().unwrap());
    service
        .set_config(ConfigPatch {
            api_url: Some(url),
            ..Default::default()
        })
        .unwrap();
    let (body_tx, body_rx) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let handle = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(e) => panic!("loopback accept: {e}"),
            }
        };
        // A Windows socket can inherit the listener's nonblocking mode. The
        // test waits for the whole request using a blocking, timed reader.
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(8)))
            .unwrap();
        let mut reader = BufReader::new(&stream);
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert!(reader.read_line(&mut headers).unwrap() > 0);
        }
        let headers = headers.to_lowercase();
        assert!(headers.starts_with("post /duty http/1.1\r\n"));
        assert!(headers.contains("content-type: application/x-www-form-urlencoded\r\n"));
        let len = headers
            .lines()
            .find_map(|s| s.strip_prefix("content-length: "))
            .unwrap()
            .parse()
            .unwrap();
        let mut bytes = vec![0; len];
        reader.read_exact(&mut bytes).unwrap();
        body_tx.send(String::from_utf8(bytes).unwrap()).unwrap();
        wait.recv_timeout(Duration::from_secs(8)).unwrap();
        write!(
            stream,
            "HTTP/1.1 {status} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
    });
    (body_rx, release, handle)
}

#[test]
fn config_validation_or_host_errors_never_partially_apply() {
    let (dir, s) = new_service();
    let old = s.config();
    assert!(!old.auto_notify && !old.auto_start && !old.register_protocol);
    let file = dir.path().join("config.json");
    let initial = fs::read(&file).unwrap();
    for patch in [
        json!({"apiUrl":"http://localhost","switchHour":24}),
        json!({"switchHour":12,"theme":"broken"}),
        json!({"apiUrl":"file:///tmp/test"}),
        json!({"apiUrl":"https://user:password@example.invalid"}),
    ] {
        assert!(
            s.set_config(serde_json::from_value(patch).unwrap())
                .is_err()
        );
        assert_eq!(old, s.config());
    }
    let failure = s.set_config_with(
        ConfigPatch {
            auto_start: Some(true),
            ..Default::default()
        },
        |_, _| Err("未授权".into()),
    );
    assert_eq!(failure.unwrap_err(), "未授权");
    assert_eq!(old, s.config());
    assert_eq!(fs::read(&file).unwrap(), initial);
    let updated = s
        .set_config(ConfigPatch {
            switch_hour: Some(19),
            api_url: Some("  http://localhost/duty  ".into()),
            theme: Some("dark".into()),
            duty_template: Some("值日：{值日生}".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(updated.api_url, "http://localhost/duty");
    assert_eq!(
        updated,
        Service::new(dir.path().to_owned()).unwrap().config()
    );
    fs::write(&file, b"broken").unwrap();
    assert!(Service::new(dir.path().to_owned()).is_err());
    assert_eq!(fs::read(file).unwrap(), b"broken");
}

#[test]
fn manual_preview_matches_original_post_and_ignores_empty_saved_override() {
    let (_dir, s) = new_service();
    let date = "2026-06-02";
    set_row(&s, date, "zs");
    s.set_config(ConfigPatch {
        duty_template: Some("今日：{值日生}".into()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        s.preview(Some(date), None).unwrap().duty_text.unwrap(),
        "今日：张三"
    );
    assert_eq!(
        s.preview(Some(date), Some("")).unwrap().duty_text.unwrap(),
        "扫地：张三"
    );
    let (body, release, handle) = receiver(&s, 204);
    release.send(()).unwrap();
    let options = json!({"manualDate":date,"template":"{值日生}",
        "expected":{"targetDate":date,"dutyText":"张三"}});
    assert!(
        s.execute(serde_json::from_value(options).unwrap())
            .unwrap()
            .success
    );
    handle.join().unwrap();
    assert_eq!(body.recv().unwrap(), "张三");
    assert_eq!(s.workbooks.read(Kind::Duty).unwrap().rows[0][1], "zs");
    assert!(serde_json::from_value::<Options>(json!({"manualDate":date})).is_err());
    let mut stale = manual(date, "张三");
    stale.expected.target_date = "2026-06-01".into();
    assert!(s.execute(stale).unwrap().message.contains("已变化"));
    set_row(&s, date, "新安排");
    assert!(
        s.execute(manual(date, "张三"))
            .unwrap()
            .message
            .contains("已变化")
    );
    assert!(!s.execute(manual("2026-06-03", "新安排")).unwrap().success);
    assert_eq!(s.history().unwrap().len(), 4);
}

#[test]
fn concurrent_triggers_share_lock_scheduled_runs_deduplicate_and_history_is_private() {
    let (dir, s) = new_service();
    let date = s.preview(None, None).unwrap().target_date;
    set_row(&s, &date, "测试人员");
    s.set_config(ConfigPatch {
        auto_notify: Some(true),
        register_protocol: Some(true),
        duty_template: Some("名单：{值日生}".into()),
        ..Default::default()
    })
    .unwrap();
    let (body, release, server) = receiver(&s, 200);
    let worker = s.clone();
    let scheduled = thread::spawn(move || worker.trigger(Source::Scheduled).unwrap());
    assert_eq!(
        body.recv_timeout(Duration::from_secs(8)).unwrap(),
        "名单：测试人员"
    );
    for duplicate in [
        s.trigger(Source::Tray),
        s.trigger(Source::Protocol),
        s.execute(manual(&date, "测试人员")),
    ] {
        let duplicate = duplicate.unwrap();
        assert!(duplicate.time.is_none() && duplicate.message.contains("正在发送"));
    }
    assert!(s.history().unwrap().is_empty());
    release.send(()).unwrap();
    server.join().unwrap();
    assert!(scheduled.join().unwrap().success);
    assert!(s.trigger(Source::Scheduled).unwrap().time.is_none());
    let history = s.history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].source, Source::Scheduled);
    let history_file = dir.path().join("history.json");
    let raw = fs::read_to_string(&history_file).unwrap();
    for private in ["测试人员", "名单", "http", "127.0.0.1", "值日生"] {
        assert!(!raw.contains(private));
    }
    fs::write(
        &history_file,
        serde_json::to_vec(&vec![history[0].clone(); 100]).unwrap(),
    )
    .unwrap();
    let mut invalid = manual(&date, "测试人员");
    invalid.template = Some("名单：{测试人员}".into());
    assert!(!s.execute(invalid).unwrap().success);
    let entries = s.history().unwrap();
    assert_eq!(entries.len(), 100);
    assert!(!entries[0].success);
    assert!(
        !fs::read_to_string(history_file)
            .unwrap()
            .contains("测试人员")
    );
}

#[test]
fn tray_protocol_http_error_and_failed_history_write() {
    let (dir, s) = new_service();
    let date = s.preview(None, None).unwrap().target_date;
    set_row(&s, &date, "李四");
    assert!(s.trigger(Source::Manual).is_err());
    assert!(s.trigger(Source::Scheduled).unwrap().time.is_none());
    let (body, release, handle) = receiver(&s, 503);
    release.send(()).unwrap();
    let response = s.trigger(Source::Tray).unwrap();
    handle.join().unwrap();
    assert_eq!(body.recv().unwrap(), "扫地：李四");
    assert!(!response.success && response.message.contains("503"));
    let path = dir.path().join("history.json");
    fs::write(&path, b"broken").unwrap();
    let (body, release, handle) = receiver(&s, 200);
    release.send(()).unwrap();
    s.set_config(ConfigPatch {
        register_protocol: Some(true),
        ..Default::default()
    })
    .unwrap();
    let response = s.trigger(Source::Protocol).unwrap();
    handle.join().unwrap();
    assert_eq!(body.recv().unwrap(), "扫地：李四");
    assert!(response.success && response.message.contains("记录未保存"));
    assert_eq!(fs::read(path).unwrap(), b"broken");
}

#[test]
fn simultaneous_distinct_dates_preserve_both_history_rows() {
    let (_dir, s) = new_service();
    let workers = ["2026-06-01", "2026-06-02"].map(|date| {
        let s = s.clone();
        thread::spawn(move || s.execute(manual(date, "未知")).unwrap())
    });
    for worker in workers {
        assert!(!worker.join().unwrap().success);
    }
    let history = s.history().unwrap();
    assert_eq!(history.len(), 2);
    assert_ne!(history[0].target_date, history[1].target_date);
}

#[test]
fn template_checks_headers_without_requiring_an_assignment_or_changing_other_settings() {
    let (dir, s) = new_service();
    let set = |value: &str| {
        s.set_config(ConfigPatch {
            duty_template: Some(value.into()),
            ..Default::default()
        })
    };
    for allowed in [
        "",
        "固定文本",
        "{目标日期} {目标星期}",
        "{日期} {值日生} { 扫 }",
    ] {
        assert_eq!(set(allowed).unwrap().duty_template, allowed);
    }
    let path = dir.path().join("config.json");
    let previous = fs::read(&path).unwrap();
    for bad in ["{扫", "{{扫}}", "{日期}}", "{}", "{未知}"] {
        assert!(set(bad).is_err());
        assert_eq!(fs::read(&path).unwrap(), previous);
    }
    let b = &s.workbooks;
    let mut book = b.snapshot(Kind::Duty).unwrap();
    book.table.headers[3] = "扫".into();
    b.edit(Kind::Duty, Edit::Save(book.table), &book.version)
        .unwrap();
    assert!(set("{扫}").unwrap_err().contains("重复"));
    // A legacy or newly mismatched template must not block unrelated settings.
    s.set_config(ConfigPatch {
        switch_hour: Some(9),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        Service::new(dir.path().into())
            .unwrap()
            .config()
            .switch_hour,
        9
    );
    assert_eq!(set("").unwrap().duty_template, "");
}

#[test]
fn changed_recipient_with_same_host_prevents_manual_delivery() {
    let (_dir, s) = new_service();
    let date = "2026-06-02";
    set_row(&s, date, "甲");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}/duty", listener.local_addr().unwrap());
    s.set_config(ConfigPatch {
        api_url: Some(format!("{base}?slot=2")),
        ..Default::default()
    })
    .unwrap();
    let error = s
        .execute_for(manual(date, "甲"), &format!("{base}?slot=1"))
        .unwrap_err();
    assert_eq!(error, "接收地址已变化，请重新确认");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(s.history().unwrap().is_empty());
}

#[test]
fn url_switch_blocks_all_sources_and_keeps_address_across_restarts() {
    let (dir, s) = new_service();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/test", listener.local_addr().unwrap());
    let date = s.preview(None, None).unwrap().target_date;
    set_row(&s, &date, "甲");
    s.set_config(ConfigPatch {
        api_url: Some(url.clone()),
        auto_notify: Some(true),
        register_protocol: Some(true),
        url_enabled: Some(false),
        auto_save: Some(false),
        ..Default::default()
    })
    .unwrap();
    let s = Service::new(dir.path().into()).unwrap();
    assert!(!s.config().auto_save && !s.config().url_enabled);
    assert_eq!(s.config().api_url, url);
    for response in [
        s.execute_for(manual(&date, "甲"), &url),
        s.trigger(Source::Scheduled),
        s.trigger(Source::Tray),
        s.trigger(Source::Protocol),
    ] {
        assert!(response.unwrap_err().contains("URL 发送已关闭"));
    }
    s.set_config(ConfigPatch {
        url_enabled: Some(true),
        register_protocol: Some(false),
        ..Default::default()
    })
    .unwrap();
    assert!(s.trigger(Source::Protocol).unwrap_err().contains("duty://"));
    assert!(s.history().unwrap().is_empty());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
