use autoduty_core::{Edit, Kind, Table, Workbooks, manual_date};
use calamine::{Reader, Xlsx, open_workbook};
use std::fs;
use tempfile::tempdir;

fn save(books: &Workbooks, kind: Kind, headers: &[&str], rows: &[&[&str]]) {
    let convert = |row: &[&str]| row.iter().map(|s| s.to_string()).collect();
    let table = Table {
        headers: convert(headers),
        rows: rows.iter().map(|r| convert(r)).collect(),
    };
    let latest = books.version(kind).unwrap();
    assert!(
        books
            .edit(kind, Edit::Save(table), &latest)
            .unwrap()
            .success
    );
}

#[test]
fn export_follows_the_calendar_across_six_weeks_and_preserves_both_sources() {
    let dir = tempdir().unwrap();
    let books = Workbooks::new(dir.path().into()).unwrap();
    save(
        &books,
        Kind::Duty,
        &["值日日期", "扫地", "拖地", "备注"],
        &[
            &["2026-07-30~2026-08-02", "zs", "=1+1", "不导出备注"],
            &[
                "2026-08-31",
                "甲乙丙丁戊己庚辛壬癸甲乙丙丁戊己庚辛壬癸",
                "",
                "",
            ],
            &["2026-09-01", "下个月的名单", "", ""],
        ],
    );
    let roster = books.roster().unwrap();
    let before = roster.revision();
    let copies = books.backups(Kind::Duty).unwrap().len();
    let path = dir.path().join("排班.XLSX");
    let draft = books.path(Kind::Duty).with_extension("draft");
    fs::write(&draft, "未保存草稿").unwrap();
    books
        .export_month(manual_date("2026-08-23").unwrap(), &before, &path)
        .unwrap();
    assert_eq!(books.roster().unwrap().revision(), before);
    assert_eq!(fs::read_to_string(draft).unwrap(), "未保存草稿");
    assert_eq!(copies, books.backups(Kind::Duty).unwrap().len());
    assert!(books.backups(Kind::Alias).unwrap().is_empty());
    let mut file: Xlsx<_> = open_workbook(&path).unwrap();
    assert_eq!(file.sheet_names(), ["排班日历", "每日分工"]);
    let grid = file.worksheet_range("排班日历").unwrap();
    assert_eq!(grid[(2, 5)].to_string(), "1");
    assert_eq!(grid[(3, 5)].to_string(), "张三、=1+1");
    assert_eq!(grid[(3, 6)].to_string(), "张三、=1+1");
    assert_eq!(grid[(5, 0)].to_string(), "未排班");
    assert_eq!(grid[(12, 0)].to_string(), "31");
    assert_eq!(grid[(13, 0)].to_string(), "详见每日分工");
    let list = file.worksheet_range("每日分工").unwrap();
    assert_eq!(list.get_size(), (33, 3));
    assert_eq!(list[(2, 0)].to_string(), "2026-08-01");
    assert_eq!(list[(2, 1)].to_string(), "星期六");
    assert_eq!(list[(2, 2)].to_string(), "扫地：张三、拖地：=1+1");
    assert_eq!(
        list[(32, 2)].to_string(),
        "扫地：甲乙丙丁戊己庚辛壬癸甲乙丙丁戊己庚辛壬癸"
    );
    for sheet in file.sheet_names() {
        assert!(file.worksheet_formula(&sheet).unwrap().is_empty());
        let cells = file.worksheet_range(&sheet).unwrap();
        for value in cells.cells().map(|(_, _, c)| c.to_string()) {
            for excluded in ["未保存草稿", "不导出备注", "下个月的名单", "zs", "lisi"]
            {
                assert!(!value.contains(excluded));
            }
        }
    }
}

#[test]
fn export_never_replaces_files_or_uses_stale_names() {
    let dir = tempdir().unwrap();
    let books = Workbooks::new(dir.path().into()).unwrap();
    let month = manual_date("2028-02-29").unwrap();
    let path = dir.path().join("二月.xlsx");
    let before = books.roster().unwrap().revision();
    let export = |revision: &str| books.export_month(month, revision, &path);
    assert!(
        books
            .export_month(month, &before, &path.with_extension("xls"))
            .is_err()
    );
    fs::write(&path, b"existing").unwrap();
    assert!(export(&before).unwrap_err().contains("同名"));
    assert_eq!(fs::read(&path).unwrap(), b"existing");
    fs::remove_file(&path).unwrap();
    save(
        &books,
        Kind::Duty,
        &["值日日期", "擦窗"],
        &[&["2028-02-29", "zs"]],
    );
    assert!(export(&before).unwrap_err().contains("变化"));
    let updated = books.roster().unwrap().revision();
    save(
        &books,
        Kind::Alias,
        &["中文名", "别名"],
        &[&["张三", "zs"], &["赵四", "zs"]],
    );
    assert!(export(&updated).unwrap_err().contains("变化"));
    assert!(
        export(&books.roster().unwrap().revision())
            .unwrap_err()
            .contains("2028-02-29")
    );
    assert!(!path.exists());
    save(&books, Kind::Alias, &["中文名", "别名"], &[&["赵四", "zs"]]);
    export(&books.roster().unwrap().revision()).unwrap();
    let mut file: Xlsx<_> = open_workbook(&path).unwrap();
    let details = file.worksheet_range("每日分工").unwrap();
    assert_eq!(details.get_size(), (31, 3));
    assert_eq!(details[(30, 2)].to_string(), "擦窗：赵四");
}

#[test]
fn lengthy_assignments_continue_on_printable_rows_without_losing_text() {
    let dir = tempdir().unwrap();
    let books = Workbooks::new(dir.path().into()).unwrap();
    let people = "姓名甲、姓名乙、姓名丙、".repeat(65) + &"\n下一位".repeat(40) + "、最后一位";
    save(
        &books,
        Kind::Duty,
        &["值日日期", "整理"],
        &[["2026-08-01", &people].as_slice()],
    );
    let path = dir.path().join("长名单.xlsx");
    books
        .export_month(
            manual_date("2026-08-01").unwrap(),
            &books.roster().unwrap().revision(),
            &path,
        )
        .unwrap();
    let mut file: Xlsx<_> = open_workbook(&path).unwrap();
    let grid = file.worksheet_range("排班日历").unwrap();
    assert_eq!(grid[(3, 5)].to_string(), "详见每日分工");
    let list = file.worksheet_range("每日分工").unwrap();
    let first_day = list
        .rows()
        .skip(2)
        .take_while(|r| r[0] == "2026-08-01")
        .collect::<Vec<_>>();
    assert!(first_day.len() > 1);
    assert!(
        first_day
            .iter()
            .all(|r| r[1] == "星期六" && r[2].to_string().lines().count() <= 20)
    );
    assert_eq!(
        first_day
            .iter()
            .map(|r| r[2].to_string())
            .collect::<String>(),
        format!("整理：{people}")
    );
    assert_eq!(list.get_size().0, first_day.len() + 32);
    assert_eq!(list.rows().next_back().unwrap()[0], "2026-08-31");
}

#[test]
fn blank_calendar_is_a_printable_template_for_the_requested_month() {
    let dir = tempdir().unwrap();
    let books = Workbooks::new(dir.path().into()).unwrap();
    let revision = books.roster().unwrap().revision();
    for (day, n) in [("2027-02-01", 28), ("9999-12-31", 31)] {
        let path = dir.path().join(format!("{day}.xlsx"));
        books
            .export_month(manual_date(day).unwrap(), &revision, &path)
            .unwrap();
        let mut file: Xlsx<_> = open_workbook(&path).unwrap();
        let details = file.worksheet_range("每日分工").unwrap();
        assert_eq!(details.get_size(), (n + 2, 3));
        assert!(details.rows().skip(2).all(|r| r[2] == "未排班"));
    }
}
