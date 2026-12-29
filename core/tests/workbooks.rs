use autoduty_core::{Edit, EditRequest, Kind, Service, Table, Workbooks};
use rust_xlsxwriter::{Format, Workbook};
use serde_json::json;
use std::{
    fs,
    sync::{Arc, Barrier},
    thread,
};
use tempfile::{TempDir, tempdir};

fn fixture() -> (TempDir, Service) {
    let dir = tempdir().unwrap();
    let service = Service::new(dir.path().to_owned()).unwrap();
    (dir, service)
}

fn table(headers: &[&str], rows: &[&[&str]]) -> Table {
    let strings = |values: &[&str]| values.iter().map(|s| s.to_string()).collect();
    Table {
        headers: strings(headers),
        rows: rows.iter().map(|row| strings(row)).collect(),
    }
}

fn save(books: &Workbooks, kind: Kind, table: Table) -> String {
    let result = books
        .edit(kind, Edit::Save(table), &books.version(kind).unwrap())
        .unwrap();
    assert!(result.success, "{}", result.message);
    result.version
}

const DUTY: Kind = Kind::Duty;
const ALIAS: Kind = Kind::Alias;
const HEADERS: &[&str] = &["值日日期", "扫地"];

#[test]
fn adjacent_handover_dates_are_independent_of_row_order() {
    let (_dir, s) = fixture();
    let mut data = table(
        HEADERS,
        &[
            &["2026-06-01~2026-06-02", "甲"],
            &["2026-06-02~2026-06-03", "乙"],
        ],
    );
    for _ in 0..2 {
        save(&s.workbooks, DUTY, data.clone());
        for (date, expect) in [
            ("2026-06-01", None),
            ("2026-06-02", Some("甲")),
            ("2026-06-03", Some("乙")),
        ] {
            assert_eq!(
                s.preview(Some(date), Some("{扫地}"))
                    .unwrap()
                    .duty_text
                    .as_deref(),
                expect
            );
        }
        data.rows.reverse();
    }
    assert!(s.preview(Some("2026-02-29"), None).is_err());
    assert_eq!(
        s.preview(Some(""), None).unwrap(),
        s.preview(None, None).unwrap()
    );
}

#[test]
fn assignment_skips_blank_separator_and_remarks_and_keeps_previous_boundary() {
    let (_dir, s) = fixture();
    let books = &s.workbooks;
    let data = table(
        &["注", "扫地", "值日日期", "组次"],
        &[
            &["", "甲", "2026-06-01~2026-06-02", "1"],
            &["", "", "", ""],
            &["不排班", "", "", "2"],
            &["", "乙", "", "3"],
        ],
    );
    let id = save(books, DUTY, data.clone());
    for invalid in [vec![], vec![8], vec![0, 2]] {
        assert!(
            books
                .edit(DUTY, Edit::Assign { weekdays: invalid }, &id)
                .is_err()
        );
        assert_eq!(books.version(DUTY).unwrap(), id);
    }
    let result = books
        .edit(DUTY, Edit::Assign { weekdays: vec![5] }, &id)
        .unwrap();
    assert_eq!(result.assigned, 1);
    let after = books.snapshot(DUTY).unwrap();
    assert_eq!(after.date_index, Some(2));
    assert_eq!(&after.table.rows[..3], &data.rows[..3]);
    assert_eq!(after.table.rows[3][2], "2026-06-02~2026-06-05");
    assert_eq!(
        s.preview(Some("2026-06-03"), Some("{值日生}"))
            .unwrap()
            .duty_text
            .as_deref(),
        Some("乙")
    );
    assert!(
        !books
            .edit(DUTY, Edit::Assign { weekdays: vec![5] }, &after.version)
            .unwrap()
            .success
    );
    assert_eq!(books.version(DUTY).unwrap(), after.version);
}

#[test]
fn continuing_across_new_year_matches_one_batch() {
    let (_dir, s) = fixture();
    let books = &s.workbooks;
    let all = table(
        HEADERS,
        &[&["2026-12-30~2026-12-31", "甲"], &["", "乙"], &["", "丙"]],
    );
    let assign = |data| {
        let version = save(books, DUTY, data);
        books
            .edit(
                DUTY,
                Edit::Assign {
                    weekdays: vec![1, 2, 3, 4, 5],
                },
                &version,
            )
            .unwrap();
        books.read(DUTY).unwrap()
    };
    let expected = assign(all.clone());
    let mut partial = all;
    let last = partial.rows.pop().unwrap();
    let mut first = assign(partial);
    assert_eq!(first.rows[1][0], "2026-12-31~2027-01-01");
    first.rows.push(last);
    assert_eq!(assign(first), expected);
    assert_eq!(expected.rows[2][0], "2027-01-01~2027-01-04");
}

#[test]
fn template_columns_are_exact_and_empty_messages_stay_unsendable() {
    let (_dir, s) = fixture();
    let headers = &[
        "时间",
        "值日日期",
        "姓名1",
        "姓名2",
        "姓名3",
        "星期",
        "备注",
    ];
    save(
        &s.workbooks,
        DUTY,
        table(
            headers,
            &[
                &["早", "2026-06-01", "甲", "乙", "", "一", "外出"],
                &["晚", "2026-06-02", "", "", "", "二", "空班"],
            ],
        ),
    );
    let render = |tpl| s.preview(Some("2026-06-01"), Some(tpl)).unwrap().duty_text;
    assert_eq!(render("").unwrap(), "姓名1：甲、姓名2：乙");
    assert_eq!(
        render("{日期} {姓名2} {值日生} {姓名1} {姓名2}").unwrap(),
        "2026-06-01 乙 甲、乙 甲 乙"
    );
    for tpl in [
        "{姓名9}",
        "今日：{姓名3}",
        "{姓名}",
        "{姓名1",
        "{{姓名1}}",
        "{}",
        "值日：{未知}",
    ] {
        assert!(render(tpl).is_none(), "{tpl}");
    }
    for tpl in ["", "今日值日生：{值日生}", "固定文本"] {
        assert!(
            s.preview(Some("2026-06-02"), Some(tpl))
                .unwrap()
                .duty_text
                .is_none()
        );
    }
}

#[test]
fn duplicate_initials_block_only_affected_rows_and_fill_preserves_choices() {
    let (_dir, s) = fixture();
    let b = &s.workbooks;
    save(
        b,
        ALIAS,
        table(
            &["中文名", "别名"],
            &[
                &["张三", "小张"],
                &["赵四", ""],
                &["李四", "L4"],
                &["张三", ""],
            ],
        ),
    );
    let id = save(
        b,
        DUTY,
        table(
            &["值日日期", "扫地", "备注"],
            &[
                &["2026-06-01", "小张，L4 lisi", "zs"],
                &["2026-06-02", "zs、LS", "ls"],
            ],
        ),
    );
    let resolved = s.preview(Some("2026-06-01"), Some("{值日生}")).unwrap();
    assert_eq!(resolved.duty_text.as_deref(), Some("张三、李四、李四"));
    let ambiguous = s.preview(Some("2026-06-02"), Some("{值日生}")).unwrap();
    assert!(ambiguous.duty_text.is_none());
    assert_eq!(ambiguous.ambiguities.len(), 1);
    assert_eq!(b.version(DUTY).unwrap(), id);
    let request: EditRequest = serde_json::from_value(
        json!({"action":"fill","version":id,"name":"duty","data":{"weekdays":[1,2]}}),
    )
    .unwrap();
    let result = b.apply(request, || panic!("unexpected picker")).unwrap();
    assert!(result.success);
    assert_eq!(result.changed, 2);
    let choice = &result.ambiguities[0];
    assert_eq!(
        (choice.line, choice.col, choice.original.as_str()),
        (3, 1, "zs")
    );
    assert_eq!(choice.names, ["张三", "赵四"]);
    assert_eq!(
        b.read(DUTY).unwrap().rows[1],
        ["2026-06-02", "zs、李四", "ls"]
    );
    save(b, ALIAS, table(&["别名", "姓名"], &[&["zs", "张三"]]));
    assert_eq!(
        s.preview(Some("2026-06-02"), Some("{扫地}"))
            .unwrap()
            .duty_text
            .unwrap(),
        "张三、李四"
    );
}

#[test]
fn malformed_edits_and_stale_versions_leave_original_bytes_untouched() {
    let (_dir, s) = fixture();
    let b = &s.workbooks;
    let id = save(b, DUTY, table(HEADERS, &[&["2026-06-01", "甲"]]));
    for bad in [
        table(HEADERS, &[&["2026-02-31", "甲"]]),
        table(
            HEADERS,
            &[&["2026-06-01", "甲"], &["2026-05-30~2026-06-01", "乙"]],
        ),
        table(HEADERS, &[&[]]),
        table(HEADERS, &[&["2026-06-02", "乙", "多余"]]),
        Table::default(),
    ] {
        assert!(b.edit(DUTY, Edit::Save(bad), &id).is_err());
        assert_eq!(b.version(DUTY).unwrap(), id);
    }
    let alias_id = b.version(ALIAS).unwrap();
    assert!(
        b.edit(
            ALIAS,
            Edit::Save(table(&["中文名", "别名"], &[&["", "zs"]])),
            &alias_id
        )
        .unwrap_err()
        .contains("中文名")
    );
    assert!(b.edit(ALIAS, Edit::Fill, &alias_id).is_err());
    assert_eq!(b.version(ALIAS).unwrap(), alias_id);
    let changed = save(b, DUTY, table(HEADERS, &[&["2026-06-01", "外部修改"]]));
    let conflict = b.edit(DUTY, Edit::Fill, &id).unwrap();
    assert!(conflict.conflict && !conflict.success);
    assert_eq!(conflict.version, changed);
    assert_eq!(b.read(DUTY).unwrap().rows[0][1], "外部修改");
}

#[test]
fn simultaneous_writers_cannot_both_commit_one_version() {
    let (_dir, s) = fixture();
    let b = Arc::new(s.workbooks);
    let id = b.version(DUTY).unwrap();
    let gate = Arc::new(Barrier::new(2));
    let writers = ["甲", "乙"].map(|name| {
        let b = b.clone();
        let gate = gate.clone();
        let id = id.clone();
        thread::spawn(move || {
            gate.wait();
            b.edit(
                DUTY,
                Edit::Save(table(HEADERS, &[&["2026-06-01", name]])),
                &id,
            )
            .unwrap()
        })
    });
    let results = writers.map(|t| t.join().unwrap());
    assert_eq!(results.iter().filter(|r| r.success).count(), 1);
    assert_eq!(results.iter().filter(|r| r.conflict).count(), 1);
    assert_eq!(results[0].version, results[1].version);
    let snapshot = b.snapshot(DUTY).unwrap();
    assert_eq!(snapshot.version, results[0].version);
    let value = serde_json::to_value(snapshot).unwrap();
    assert_eq!(value["dateIndex"], 0);
    assert_eq!(value["headers"], json!(HEADERS));
}

#[test]
fn picker_cancel_and_external_change_before_selection_are_respected() {
    let (dir, s) = fixture();
    let b = &s.workbooks;
    let version = b.version(DUTY).unwrap();
    let request = || {
        serde_json::from_value::<EditRequest>(json!({"name":"duty","version":version,"action":"import","data":{"file":"ignored.xlsx"}})).unwrap()
    };
    let cancel = b.apply(request(), || Ok(None)).unwrap();
    assert!(!cancel.success && cancel.canceled);
    assert_eq!(version, b.version(DUTY).unwrap());
    let other = Workbooks::new(dir.path().to_owned()).unwrap();
    let result = b
        .apply(request(), || {
            save(&other, DUTY, table(HEADERS, &[&["2026-06-01", "外部保存"]]));
            Ok(Some(dir.path().join("never-read.xlsx")))
        })
        .unwrap();
    assert!(result.conflict);
    assert_eq!(b.read(DUTY).unwrap().rows[0][1], "外部保存");
    for bad in [
        json!({"name":"duty","action":"fill","data":{}}),
        json!({"name":"duty","action":"assign","version":"x","data":{"weekdays":[257]}}),
        json!({"name":"other","action":"save","version":"x","data":{}}),
    ] {
        assert!(serde_json::from_value::<EditRequest>(bad).is_err());
    }
}

#[test]
fn import_serials_only_in_date_column_then_import_undated_names() {
    let (dir, s) = fixture();
    let b = &s.workbooks;
    let path = dir.path().join("数据.xlsx");
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    let fmt = Format::new().set_num_format("yyyy-mm-dd");
    sheet.write_row(0, 0, ["扫地", "值日日期"]).unwrap();
    sheet.write_number_with_format(1, 0, 46174.0, &fmt).unwrap();
    sheet.write_number_with_format(1, 1, 46174.5, &fmt).unwrap();
    sheet.write_row(2, 0, ["甲", "46176.5"]).unwrap();
    sheet.write_string(3, 0, "乙").unwrap();
    sheet.write_number(3, 1, 6.2).unwrap();
    book.save(&path).unwrap();
    let import = || b.edit(DUTY, Edit::Import(path.clone()), &b.version(DUTY).unwrap());
    assert!(import().unwrap().success);
    let data = b.read(DUTY).unwrap();
    assert_eq!(data.rows[0], ["46174", "2026-06-01"]);
    assert_eq!(data.rows[1], ["甲", "2026-06-03"]);
    assert_eq!(data.rows[2], ["乙", "6.2"]);
    let mut roster = Workbook::new();
    roster
        .add_worksheet()
        .write_column(0, 0, ["扫地", "甲"])
        .unwrap();
    roster.save(&path).unwrap();
    assert!(import().unwrap().success);
    assert_eq!(b.read(DUTY).unwrap(), table(HEADERS, &[&["", "甲"]]));
    let id = b.version(DUTY).unwrap();
    fs::write(&path, b"corrupt").unwrap();
    assert!(import().is_err());
    assert_eq!(b.version(DUTY).unwrap(), id);
}

#[test]
fn resolving_a_name_preserves_separators_and_rejects_stale_or_invalid_selections() {
    let item = autoduty_core::Ambiguity {
        line: 2,
        col: 1,
        original: "zs".into(),
        names: vec!["张三".into(), "赵四".into()],
    };
    assert_eq!(
        item.replacement("zs， 李四、xzs, zs\tzs", "赵四").unwrap(),
        "赵四， 李四、xzs, 赵四\t赵四"
    );
    assert!(item.replacement("zs", "李四").is_err());
    assert!(item.replacement("xzs", "赵四").is_err());
}

#[test]
fn dashboard_uses_one_snapshot_but_subsequent_previews_recheck_both_books() {
    let (_dir, service) = fixture();
    let books = &service.workbooks;
    let day = "2026-06-01".parse().unwrap();
    save(books, DUTY, table(HEADERS, &[&["2026-06-01", "zs"]]));
    let roster = books.roster().unwrap();
    assert_eq!(roster.preview(day, "").duty_text.unwrap(), "扫地：张三");
    save(books, ALIAS, table(&["中文名", "别名"], &[&["赵四", "zs"]]));
    assert_eq!(roster.preview(day, "{值日生}").duty_text.unwrap(), "张三");
    assert_eq!(
        books.roster().unwrap().preview(day, "").duty_text.unwrap(),
        "扫地：赵四"
    );
    save(books, DUTY, table(HEADERS, &[&["2026-06-02", "zs"]]));
    assert!(books.roster().unwrap().preview(day, "").duty_text.is_none());
    assert_eq!(roster.preview(day, "{扫地}").duty_text.unwrap(), "张三");
}
