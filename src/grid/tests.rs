use super::*;

fn fixture() -> (tempfile::TempDir, Service, Grid) {
    let dir = tempfile::tempdir().unwrap();
    let s = Service::new(dir.path().into()).unwrap();
    let g = Grid::load(&s, Kind::Duty, false).unwrap().0;
    (dir, s, g)
}

#[test]
fn paste_grows_sheet_undo_redo_and_restart_preserve_it() {
    let (_dir, s, mut g) = fixture();
    let old = g.table.clone();
    g.change(
        Write(
            1,
            1,
            vec![vec!["甲".into(), "乙".into()], vec!["丙".into()]],
        ),
        Command::Paste,
    )
    .unwrap();
    let new = g.table.clone();
    g.command(Command::Undo, 0, 0, "").unwrap();
    assert_eq!(g.table, old);
    g.command(Command::Redo, 0, 0, "").unwrap();
    assert_eq!(g.table, new);
    let mut h = Grid::load(&s, Kind::Duty, false).unwrap().0;
    assert_eq!(h.table, new);
    assert!(h.command(Command::Edit, 0, 500, "x").is_err());
    h.save(&s, Kind::Duty, None).unwrap();
    assert_eq!(s.workbooks.read(Kind::Duty).unwrap(), new);
    assert!(!h.path.exists());
}

#[test]
fn repeated_paste_undo_redo_keeps_a_flat_replayable_journal() {
    let (_dir, service, mut grid) = fixture();
    let k = Kind::Duty;
    // Leave an earlier change in place so the entire undo log is persisted.
    grid.command(Command::Edit, 0, 1, "在前的编辑").unwrap();
    let before = grid.table.clone();
    grid.change(
        Write(
            1,
            2,
            vec![vec!["甲".into()], vec!["乙".into(), "丙".into()]],
        ),
        Command::Paste,
    )
    .unwrap();
    let after = grid.table.clone();
    for _ in 0..75 {
        grid.command(Command::Undo, 0, 0, "").unwrap();
        assert_eq!(grid.table, before);
        grid.command(Command::Redo, 0, 0, "").unwrap();
        assert_eq!(grid.table, after);
    }
    let log = fs::read_to_string(&grid.path).unwrap();
    assert!(
        log.lines()
            .all(|record| record.matches("\"Batch\"").count() <= 1)
    );
    let mut grid = Grid::load(&service, k, false).unwrap().0;
    assert_eq!(grid.table, after);
    grid.command(Command::Undo, 0, 0, "").unwrap();
    assert_eq!(grid.table, before);
    grid.command(Command::Undo, 0, 0, "").unwrap();
    assert!(!grid.dirty());
}

#[test]
fn conflict_survives_restart_and_overwrite_checks_the_confirmed_revision() {
    let (_dir, s, mut g) = fixture();
    let k = Kind::Duty;
    let mut other = g.table.clone();
    g.command(Command::Edit, 0, 1, "草稿").unwrap();
    other.rows[0][1] = "外部编辑".into();
    let first = s
        .workbooks
        .edit(k, Edit::Save(other.clone()), &g.version)
        .unwrap()
        .version;
    assert!(g.save(&s, k, None).is_err());
    let mut reopened = Grid::load(&s, k, false).unwrap().0;
    assert_eq!(reopened.table.rows[0][1], "草稿");
    assert_eq!(reopened.conflict.as_ref(), Some(&first));
    assert!(reopened.command(Command::Edit, 0, 1, "不可修改").is_err());
    other.rows[0][1] = "再次修改".into();
    let second = s
        .workbooks
        .edit(k, Edit::Save(other.clone()), &first)
        .unwrap()
        .version;
    assert!(reopened.overwrite(&s, k, &first).is_err());
    assert_eq!(s.workbooks.read(k).unwrap(), other);
    assert!(reopened.overwrite(&s, k, &first).is_err());
    reopened.overwrite(&s, k, &second).unwrap();
    assert_eq!(s.workbooks.read(k).unwrap(), g.table);
    assert!(!reopened.dirty());
}

#[test]
fn old_journal_replays_and_incomplete_tail_does_not_hide_prior_edits() {
    let (_dir, s, g) = fixture();
    let data = format!(
        "{}\n{}\n",
        g.version,
        serde_json::to_string(&Write(0, 1, vec![vec!["旧草稿".into()]])).unwrap()
    );
    fs::write(&g.path, format!("{data}{{\"Wr")).unwrap();
    let mut restored = Grid::load(&s, Kind::Duty, false).unwrap().0;
    assert_eq!(restored.table.rows[0][1], "旧草稿");
    assert_eq!(fs::read_to_string(&g.path).unwrap(), data);
    restored.command(Command::Edit, 1, 1, "新内容").unwrap();
    let reopened = Grid::load(&s, Kind::Duty, false).unwrap().0;
    assert_eq!(restored.table, reopened.table);
    let fresh = Grid::load(&s, Kind::Duty, true).unwrap().0;
    assert_eq!(fresh.table, g.table);
    assert!(!fresh.path.exists());
}

#[test]
fn decisions_are_journaled_and_never_guess_a_name() {
    let (_dir, s, mut g) = fixture();
    let mut aliases = s.workbooks.snapshot(Kind::Alias).unwrap();
    aliases.table.rows.push(vec!["赵四".into(), "zs".into()]);
    s.workbooks
        .edit(Kind::Alias, Edit::Save(aliases.table), &aliases.version)
        .unwrap();
    for c in 2..=5 {
        g.command(Command::Edit, 0, c, "zs、李四").unwrap();
    }
    g.save(&s, Kind::Duty, None).unwrap();
    g.save(&s, Kind::Duty, Some(Edit::Fill)).unwrap();
    assert_eq!(g.choices.len(), 4);
    assert!(g.resolve("错误").is_err());
    for c in 2..=5 {
        assert_eq!(g.resolve("赵四").unwrap(), (0, c));
    }
    assert!(g.choices.is_empty());
    assert_eq!(s.workbooks.read(Kind::Duty).unwrap().rows[0][2], "zs、李四");
    assert_eq!(Grid::load(&s, Kind::Duty, false).unwrap().0.table, g.table);
    g.save(&s, Kind::Duty, None).unwrap();
    assert_eq!(
        s.workbooks.read(Kind::Duty).unwrap().rows[0][5],
        "赵四、李四"
    );
}

#[test]
fn partial_undo_survives_restart_and_a_full_undo_clears_the_draft() {
    let (_dir, s, mut g) = fixture();
    let original = g.table.clone();
    g.command(Command::Edit, 0, 1, "甲").unwrap();
    let first = g.table.clone();
    g.command(Command::Edit, 1, 2, "乙").unwrap();
    let second = g.table.clone();
    g.command(Command::Undo, 0, 1, "").unwrap();
    let mut g = Grid::load(&s, Kind::Duty, false).unwrap().0;
    assert!(g.can_undo() && g.can_redo());
    assert_eq!(g.table, first);
    g.command(Command::Undo, 0, 1, "").unwrap();
    assert_eq!(g.table, original);
    assert!(!g.dirty() && !g.path.exists() && !g.can_undo() && g.can_redo());
    g.command(Command::Redo, 0, 1, "").unwrap();
    assert_eq!(g.table, first);
    g.command(Command::Redo, 0, 1, "").unwrap();
    let mut g = Grid::load(&s, Kind::Duty, false).unwrap().0;
    assert_eq!(g.table, second);
    assert!(!g.can_redo());
    g.command(Command::Undo, 0, 1, "").unwrap();
    assert_eq!(g.table, first);
    g.command(Command::Edit, 0, 1, "丙").unwrap();
    let g = Grid::load(&s, Kind::Duty, false).unwrap().0;
    assert!(!g.can_redo());
    assert_eq!(g.table.rows[0][1], "丙");
}

#[test]
fn replacing_a_draft_with_same_length_never_overwrites_it_or_the_workbook() {
    let (_dir, s, mut g) = fixture();
    let k = Kind::Duty;
    g.command(Command::Edit, 0, 1, "original").unwrap();
    let existing = fs::read_to_string(&g.path).unwrap();
    let external = existing.replace("original", "external");
    assert_ne!(existing, external);
    assert_eq!(existing.len(), external.len());
    fs::write(&g.path, &external).unwrap();
    let previous = g.table.clone();
    assert!(g.save(&s, k, None).unwrap_err().contains("外部改变"));
    assert!(g.command(Command::Undo, 0, 1, "").is_err());
    assert_eq!(g.table, previous);
    assert_eq!(fs::read_to_string(&g.path).unwrap(), external);
    assert_eq!(s.workbooks.version(k).unwrap(), g.version);
    assert!(s.workbooks.backups(k).unwrap().is_empty());
}

#[test]
fn filter_guards_invisible_rows_and_survives_save() {
    let (_dir, s, mut g) = fixture();
    let k = Kind::Duty;
    let old = g.table.clone();
    g.command(Command::Find, 0, 0, "no matches").unwrap();
    for command in [
        Command::Delete,
        Command::Edit,
        Command::Copy,
        Command::Paste,
    ] {
        assert!(g.command(command, 0, 0, "x").is_err());
    }
    assert!(!g.dirty());
    assert_eq!(g.table, old);
    assert_eq!(g.command(Command::Find, 0, 1, "#2").unwrap(), 1);
    assert!(g.command(Command::Edit, 0, 1, "x").is_err());
    g.command(Command::Edit, 1, 2, "钱七").unwrap();
    assert!(!g.dirty());
    g.command(Command::Edit, 1, 1, "改动").unwrap();
    g.save(&s, k, None).unwrap();
    assert_eq!(g.index, Some(vec![1]));
    assert_eq!(g.table.rows[1][1], "改动");
    assert_eq!(g.table.rows[0], old.rows[0]);
}

#[test]
fn saving_reapplies_the_filter_after_row_compaction_and_renames() {
    let (_dir, s, _) = fixture();
    let k = Kind::Alias;
    let mut g = Grid::load(&s, k, false).unwrap().0;
    g.command(Command::Edit, 0, 0, "").unwrap();
    g.command(Command::Edit, 0, 1, "").unwrap();
    assert_eq!(g.command(Command::Find, 0, 0, "lisi").unwrap(), 1);
    g.save(&s, k, None).unwrap();
    assert_eq!(g.index, Some(vec![0]));
    assert_eq!(g.table.rows[g.number(0)][0], "李四");
    g.command(Command::Edit, 0, 1, "ls").unwrap();
    g.save(&s, k, None).unwrap();
    assert_eq!(g.count(), 0);
    for query in ["#0", "#2"] {
        g.command(Command::Find, 0, 0, query).unwrap();
        assert_eq!(g.count(), 0);
        assert!(g.command(Command::Delete, 0, 0, "").is_err());
    }
}

#[test]
fn calendar_insertion_is_one_undo_step_and_reuses_recovered_drafts() {
    let (_dir, s, mut g) = fixture();
    let day = autoduty_core::manual_date("2028-02-29").unwrap();
    let original = g.table.clone();
    let n = original.rows.len();
    let date = original.date_index().unwrap();
    assert!(g.select_day(day, false).is_err());
    assert!(!g.path.exists());
    assert_eq!(g.select_day(day, true).unwrap(), (n, 2));
    assert_eq!(g.table.rows[n][date], day.to_string());
    assert_eq!(g.table.rows[n].iter().filter(|s| !s.is_empty()).count(), 1);
    let inserted = g.table.clone();
    g.command(Command::Undo, n, 1, "").unwrap();
    assert_eq!(g.table, original);
    assert!(!g.path.exists());
    g.command(Command::Redo, n, 1, "").unwrap();
    let mut restored = Grid::load(&s, Kind::Duty, false).unwrap().0;
    let before = fs::read(&restored.path).unwrap();
    assert_eq!(restored.select_day(day, true).unwrap(), (n, date));
    assert_eq!(restored.table, inserted);
    assert_eq!(fs::read(&restored.path).unwrap(), before);
    assert_eq!(s.workbooks.read(Kind::Duty).unwrap(), original);
    restored.command(Command::Edit, n, 2, "甲").unwrap();
    restored.save(&s, Kind::Duty, None).unwrap();
    assert_eq!(
        s.preview(Some("2028-02-29"), None)
            .unwrap()
            .duty_text
            .as_deref(),
        Some("扫：甲")
    );
}

#[test]
fn calendar_respects_handovers_errors_and_external_conflicts() {
    let (_dir, s, mut g) = fixture();
    let day = autoduty_core::manual_date("2027-01-01").unwrap();
    let date = g.table.date_index().unwrap();
    g.command(Command::Edit, 0, date, "2026-12-31~2027-01-02")
        .unwrap();
    assert_eq!(g.select_day(day, true).unwrap(), (0, date));
    for text in ["2027-01-01", "2027-02-30"] {
        g.command(Command::Edit, 1, date, text).unwrap();
        let before = fs::read(&g.path).unwrap();
        assert!(g.select_day(day, true).is_err());
        assert_eq!(fs::read(&g.path).unwrap(), before);
    }
    g.command(Command::Edit, 1, date, "").unwrap();
    let before = fs::read(&g.path).unwrap();
    let mut other = s.workbooks.read(Kind::Duty).unwrap();
    other.rows[0][1] = "另存".into();
    assert!(
        s.workbooks
            .edit(Kind::Duty, Edit::Save(other), &g.version)
            .unwrap()
            .success
    );
    let mut conflicted = Grid::load(&s, Kind::Duty, false).unwrap().0;
    assert!(
        conflicted
            .select_day(day.pred_opt().unwrap(), true)
            .unwrap_err()
            .contains("冲突")
    );
    assert_eq!(fs::read(&g.path).unwrap(), before);
}

#[test]
fn automatic_commits_preserve_undo_redo_and_branching() {
    let (_dir, s, mut g) = fixture();
    let k = Kind::Duty;
    let original = g.table.clone();
    g.command(Command::Edit, 0, 2, "乐").unwrap();
    g.command(Command::Edit, 0, 2, "乐乐").unwrap();
    g.autosave(&s, k).unwrap();
    assert!(!g.pending && !g.dirty() && g.can_undo());
    assert_eq!(s.workbooks.read(k).unwrap(), g.table);
    assert_eq!(s.workbooks.backups(k).unwrap().len(), 1);
    g.command(Command::Undo, 0, 2, "").unwrap();
    assert!(g.dirty());
    assert_eq!(Grid::load(&s, k, false).unwrap().0.table, g.table);
    g.command(Command::Redo, 0, 2, "").unwrap();
    assert!(!g.dirty());
    g.command(Command::Undo, 0, 2, "").unwrap();
    g.command(Command::Edit, 0, 2, "新分支").unwrap();
    g.command(Command::Undo, 0, 2, "").unwrap();
    g.command(Command::Undo, 0, 2, "").unwrap();
    assert!(g.dirty() && !g.can_undo());
    g.autosave(&s, k).unwrap();
    assert_eq!(s.workbooks.read(k).unwrap(), original);
    g.command(Command::Redo, 0, 2, "").unwrap();
    g.autosave(&s, k).unwrap();
    assert_eq!(s.workbooks.read(k).unwrap().rows[0][2], "乐");
}

#[test]
fn autosave_waits_for_valid_dates_and_never_overwrites_external_changes() {
    let (_dir, s, mut g) = fixture();
    let k = Kind::Duty;
    let original = g.version.clone();
    g.command(Command::Edit, 0, 0, "2027-02-29").unwrap();
    assert!(g.autosave(&s, k).is_err());
    assert!(g.dirty() && !g.pending);
    assert_eq!(s.workbooks.version(k).unwrap(), original);
    g.command(Command::Edit, 0, 0, "2028-02-29").unwrap();
    let mut external = s.workbooks.read(k).unwrap();
    external.rows[0][2] = "外部".into();
    s.workbooks
        .edit(k, Edit::Save(external.clone()), &original)
        .unwrap();
    assert!(g.autosave(&s, k).is_err());
    assert!(g.conflict.is_some() && g.path.exists());
    assert_eq!(s.workbooks.read(k).unwrap(), external);
}

#[test]
fn legacy_draft_maps_paste_insert_and_subsequent_edits_without_touching_excel() {
    let (_dir, s, g) = fixture();
    let k = Kind::Duty;
    let originals = fs::read(s.workbooks.path(k)).unwrap();
    let head = serde_json::json!({"version":g.version,"table":{"headers":["扫","值日日期","拖"],"rows":[["甲","2026-01-02","乙"]]}});
    fs::write(
        &g.path,
        format!(
            "{head}\n{}\n{}\n",
            serde_json::json!({"Write":[0,0,[["丙","2026-01-03","丁"]]]}),
            serde_json::json!({"Insert":[1,["戊","2026-01-04","己"]]})
        ),
    )
    .unwrap();
    let mut h = Grid::load(&s, k, false).unwrap().0;
    assert_eq!(h.table.headers, ["值日日期", "扫", "拖"]);
    assert_eq!(h.table.rows[0], ["2026-01-03", "丙", "丁"]);
    assert_eq!(h.table.rows[1], ["2026-01-04", "戊", "己"]);
    h.command(Command::Edit, 0, 1, "改").unwrap();
    h.autosave(&s, k).unwrap();
    assert_eq!(fs::read(s.workbooks.path(k)).unwrap(), originals);
    let mut reopened = Grid::load(&s, k, false).unwrap().0;
    assert_eq!(reopened.table, h.table);
    reopened.command(Command::Undo, 0, 1, "").unwrap();
    reopened.command(Command::Undo, 0, 1, "").unwrap();
    assert_eq!(reopened.table.rows.len(), 1);
    assert_eq!(reopened.table.rows[0], ["2026-01-03", "丙", "丁"]);
    reopened.save(&s, k, None).unwrap();
    assert_eq!(s.workbooks.read(k).unwrap(), reopened.table);
}
