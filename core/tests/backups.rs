use autoduty_core::{Edit, Kind, Workbooks};
use rust_xlsxwriter::{Format, Workbook};
use std::fs;
use tempfile::tempdir;

const DUTY: Kind = Kind::Duty;
const ALIAS: Kind = Kind::Alias;

fn edit(books: &Workbooks, kind: Kind, name: &str) -> String {
    let mut old = books.snapshot(kind).unwrap();
    old.table.rows[0][if kind == DUTY { 1 } else { 0 }] = name.into();
    let result = books
        .edit(kind, Edit::Save(old.table), &old.version)
        .unwrap();
    assert!(result.success);
    result.version
}

#[test]
fn restore_preserves_the_entire_original_and_is_itself_reversible() {
    let dir = tempdir().unwrap();
    let books = Workbooks::new(dir.path().into()).unwrap();
    let mut original = Workbook::new();
    let sheet = original.add_worksheet();
    sheet.write_row(0, 0, ["值日日期", "值日生"]).unwrap();
    sheet
        .write_string_with_format(1, 1, "甲", &Format::new().set_bold())
        .unwrap();
    original
        .add_worksheet()
        .write_formula(0, 0, "=42+1")
        .unwrap();
    let bytes = original.save_to_buffer().unwrap();
    let path = books.path(DUTY);
    fs::write(&path, &bytes).unwrap();
    let replaced = edit(&books, DUTY, "乙");
    let newer = fs::read(&path).unwrap();
    assert_ne!(newer, bytes);
    let copies = books.backups(DUTY).unwrap();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].size(), bytes.len() as u64);
    assert!(books.backups(ALIAS).unwrap().is_empty());
    let result = books.restore(&copies[0], &replaced).unwrap();
    assert!(result.success);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(books.read(DUTY).unwrap().rows[0][1], "甲");
    let next = books.backups(DUTY).unwrap();
    assert_eq!(next.len(), 2);
    assert!(books.restore(&next[0], &result.version).unwrap().success);
    assert_eq!(fs::read(&path).unwrap(), newer);
}

#[test]
fn no_op_and_failed_edits_leave_history_and_current_file_untouched() {
    let dir = tempdir().unwrap();
    let books = Workbooks::new(dir.path().into()).unwrap();
    let old = books.snapshot(DUTY).unwrap();
    assert!(
        books
            .edit(DUTY, Edit::Save(old.table), &old.version)
            .unwrap()
            .success
    );
    assert!(books.backups(DUTY).unwrap().is_empty());
    fs::write(dir.path().join("backups"), b"occupied").unwrap();
    let mut draft = books.read(DUTY).unwrap();
    draft.rows[0][1] = "临时".into();
    assert!(
        books
            .edit(DUTY, Edit::Save(draft), &old.version)
            .unwrap_err()
            .contains("无法备份")
    );
    assert_eq!(books.version(DUTY).unwrap(), old.version);
    assert_eq!(fs::read(dir.path().join("backups")).unwrap(), b"occupied");
}

#[test]
fn restore_rejects_stale_selections_and_modified_backups() {
    let dir = tempdir().unwrap();
    let books = Workbooks::new(dir.path().into()).unwrap();
    let first = edit(&books, DUTY, "A");
    let backup = books.backups(DUTY).unwrap().remove(0);
    let path = fs::read_dir(books.backup_dir(DUTY))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let second = edit(&books, DUTY, "B");
    assert!(books.restore(&backup, &first).unwrap().conflict);
    assert_eq!(books.version(DUTY).unwrap(), second);
    fs::copy(books.path(ALIAS), &path).unwrap();
    assert_eq!(books.backups(DUTY).unwrap().len(), 1);
    assert!(books.restore(&backup, &second).is_err());
    assert_eq!(books.version(DUTY).unwrap(), second);
    for i in 0..6 {
        edit(&books, DUTY, &i.to_string());
    }
    assert!(path.exists(), "never prune an externally edited backup");
    assert_eq!(books.backups(DUTY).unwrap().len(), 5);
}

#[test]
fn automatic_retention_is_separate_per_book_and_skips_unrelated_files() {
    let dir = tempdir().unwrap();
    let books = Workbooks::new(dir.path().into()).unwrap();
    edit(&books, ALIAS, "李一");
    fs::create_dir_all(books.backup_dir(DUTY)).unwrap();
    let personal = books.backup_dir(DUTY).join("手动备份.xlsx");
    fs::write(&personal, b"example").unwrap();
    for i in 0..9 {
        edit(&books, DUTY, &i.to_string());
    }
    let copies = books.backups(DUTY).unwrap();
    assert_eq!(copies.len(), 5);
    assert!(
        copies
            .windows(2)
            .all(|p| p[0].created_micros() > p[1].created_micros())
    );
    assert_eq!(books.backups(ALIAS).unwrap().len(), 1);
    assert_eq!(fs::read(personal).unwrap(), b"example");
    fs::write(books.path(DUTY), b"broken").unwrap();
    let corrupt_id = books.version(DUTY).unwrap();
    assert!(books.restore(&copies[0], &corrupt_id).unwrap().success);
    assert_eq!(books.read(DUTY).unwrap().rows[0][1], "7");
}
