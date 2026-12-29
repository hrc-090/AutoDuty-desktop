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
    for c in 1..=4 {
        g.command(Command::Edit, 0, c, "zs、李四").unwrap();
    }
    g.save(&s, Kind::Duty, None).unwrap();
    g.save(&s, Kind::Duty, Some(Edit::Fill)).unwrap();
    assert_eq!(g.choices.len(), 4);
    assert!(g.resolve("错误").is_err());
    for c in 1..=4 {
        assert_eq!(g.resolve("赵四").unwrap(), (0, c));
    }
    assert!(g.choices.is_empty());
    assert_eq!(s.workbooks.read(Kind::Duty).unwrap().rows[0][1], "zs、李四");
    assert_eq!(Grid::load(&s, Kind::Duty, false).unwrap().0.table, g.table);
    g.save(&s, Kind::Duty, None).unwrap();
    assert_eq!(
        s.workbooks.read(Kind::Duty).unwrap().rows[0][4],
        "赵四、李四"
    );
}
