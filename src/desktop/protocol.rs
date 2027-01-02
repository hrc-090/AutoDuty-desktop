//! Current-user duty:// registration. Only an explicit, confirmed force action
//! may replace an existing handler or an older installation's application ID.
use crate::grid::err;
use autoduty_core::Result;
use std::path::Path;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows_registry::{CLASSES_ROOT, CURRENT_USER, Key, Type, Value};

const CLASSES: &str = r"Software\Classes";
const APPLICATIONS: &str = r"Software\RegisteredApplications";
const DUTY: &str = r"Software\Classes\duty";
const PROG_ID: &str = r"Software\Classes\AutoDuty.URL";
const APP_REGISTRY_NAME: &str = "AutoDuty";
const APP_CAPABILITIES: &str = r"Software\AutoDuty\Capabilities";
const PROTOCOL_PROG_ID: &str = "AutoDuty.URL";
const USER_CHOICE: &str =
    r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\duty\UserChoice";
const PROTOCOL_BACKUP: &str = r"Software\AutoDuty\ProtocolBackup";

fn class_command(root: &Key, prog_id: &str) -> Option<String> {
    let class = root.open(prog_id).ok()?;
    let shell = class.open("shell").ok();
    let verb = shell
        .as_ref()
        .and_then(|key| key.get_string("").ok())
        .filter(|verb| !verb.is_empty())
        .unwrap_or_else(|| "open".into());
    class
        .open(format!(r"shell\{verb}\command"))
        .and_then(|key| key.get_string(""))
        .ok()
}

fn protocol_command(root: &Key) -> Option<String> {
    class_command(root, "duty")
}

fn command_executable(command: &str) -> Option<&str> {
    let command = command.trim_start();
    if let Some(quoted) = command.strip_prefix('"') {
        return quoted.split_once('"').map(|(path, _)| path);
    }
    command.split_whitespace().next()
}

fn same_executable(left: &str, right: &str) -> bool {
    left.trim_matches('"')
        .replace('/', "\\")
        .eq_ignore_ascii_case(&right.trim_matches('"').replace('/', "\\"))
}

fn optional<T>(read: windows_registry::Result<T>) -> Result<Option<T>> {
    match read {
        Ok(value) => Ok(Some(value)),
        Err(e)
            if e.code() == ERROR_FILE_NOT_FOUND.to_hresult()
                || e.code() == ERROR_PATH_NOT_FOUND.to_hresult() =>
        {
            Ok(None)
        }
        Err(e) => Err(err(e)),
    }
}

fn choice(user: &Key) -> Option<String> {
    user.open(USER_CHOICE)
        .and_then(|key| key.get_string("ProgId"))
        .ok()
        .filter(|id| !id.is_empty())
}

fn command_line(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

// HKCR is a merged view. Look at the explicit per-user class first, including
// immediately after a write when Explorer may not yet have refreshed its cache.
fn conflicts(user: &Key, merged: &Key, exe: &Path) -> bool {
    let selected = choice(user);
    let id = selected.as_deref().unwrap_or("duty");
    let local = user.open(CLASSES).ok();
    let root = local
        .as_ref()
        .filter(|classes| classes.open(id).is_ok())
        .unwrap_or(merged);
    let Some(command) = class_command(root, id) else {
        return selected.is_some() || root.open(id).is_ok();
    };
    command_executable(&command).is_none_or(|path| !same_executable(path, &exe.to_string_lossy()))
        || root
            .open(format!(r"{id}\shell\open\command"))
            .is_ok_and(|command| command.get_value("DelegateExecute").is_ok())
}

pub fn protocol_conflict() -> bool {
    std::env::current_exe().is_ok_and(|exe| conflicts(CURRENT_USER, CLASSES_ROOT, &exe))
}

// Save only the values being changed. Failed repairs must restore the state
// immediately before this attempt. Keep the original uninstall backup intact.
struct Changes<'a> {
    user: &'a Key,
    previous: Vec<(String, String, Option<Value>)>,
    created: Vec<String>,
}

impl Changes<'_> {
    fn writable(&mut self, path: &str) -> Result<Key> {
        if let Some(key) = optional(self.user.options().read().write().open(path))? {
            return Ok(key);
        }
        // Record intermediate keys too (e.g. shell\open). Leaving even an
        // empty class behind would make the next normal registration fail.
        if let Some((parent, _)) = path.rsplit_once('\\') {
            self.writable(parent)?;
        }
        let key = self.user.create(path).map_err(err)?;
        self.created.push(path.to_owned());
        Ok(key)
    }

    fn change(&mut self, path: &str, name: &str, value: Option<Value>) -> Result<()> {
        let old = optional(self.user.open(path).and_then(|key| key.get_value(name)))?;
        if value.is_none() && old.is_none() {
            return Ok(());
        }
        let key = self.writable(path)?;
        match &value {
            Some(data) => key.set_value(name, data),
            None => key.remove_value(name),
        }
        .map_err(err)?;
        self.previous.push((path.to_owned(), name.to_owned(), old));
        if optional(key.get_value(name))? != value {
            return Err(format!("注册表写入校验失败：{path} / {name}"));
        }
        Ok(())
    }

    fn set(&mut self, path: &str, name: &str, value: impl Into<Value>) -> Result<()> {
        self.change(path, name, Some(value.into()))
    }

    fn rollback(self) -> Result<()> {
        let mut failed = None;
        for (path, name, old) in self.previous.into_iter().rev() {
            let result = self.user.create(path).and_then(|key| match old {
                Some(data) => key.set_value(name, &data),
                None => key.remove_value(name),
            });
            if let Err(error) = result {
                failed = Some(err(error));
            }
        }
        for path in self.created.into_iter().rev() {
            if let Err(error) = remove_empty(self.user, &path) {
                failed = Some(error);
            }
        }
        failed.map_or(Ok(()), Err)
    }
}

fn remove_empty(user: &Key, path: &str) -> Result<()> {
    if let Some(key) = optional(user.open(path))?
        && key.values().map_err(err)?.next().is_none()
        && key.keys().map_err(err)?.next().is_none()
    {
        user.remove_tree(path).map_err(err)?;
    }
    Ok(())
}

fn register_class(changes: &mut Changes, path: &str, cmd: &str) -> Result<()> {
    let open = format!(r"{path}\shell\open");
    let command = format!(r"{open}\command");
    changes.set(path, "", "URL:AutoDuty")?;
    changes.set(path, "URL Protocol", "")?;
    changes.set(&format!(r"{path}\shell"), "", "open")?;
    changes.change(&open, "ExplorerCommandHandler", None)?;
    changes.set(&command, "", cmd)?;
    // The command key must be opened for WRITE. Key::open is read-only.
    changes.change(&command, "DelegateExecute", None)
}

fn register(changes: &mut Changes, exe: &Path, cmd: &str) -> Result<()> {
    register_class(changes, DUTY, cmd)?;
    register_class(changes, PROG_ID, cmd)?;
    changes.set(APP_CAPABILITIES, "ApplicationName", APP_REGISTRY_NAME)?;
    changes.set(
        APP_CAPABILITIES,
        "ApplicationDescription",
        "AutoDuty 值日安排与 duty:// 链接处理程序",
    )?;
    changes.set(
        APP_CAPABILITIES,
        "ApplicationIcon",
        format!("{},0", exe.display()).as_str(),
    )?;
    changes.set(
        &format!(r"{APP_CAPABILITIES}\URLAssociations"),
        "duty",
        PROTOCOL_PROG_ID,
    )?;
    changes.set(APPLICATIONS, APP_REGISTRY_NAME, APP_CAPABILITIES)
}

fn registered_path(user: &Key) -> Result<Option<String>> {
    optional(
        user.open(APPLICATIONS)
            .and_then(|apps| apps.get_string(APP_REGISTRY_NAME)),
    )
}

fn apply_to(user: &Key, merged: &Key, exe: &Path, enabled: bool, force: bool) -> Result<()> {
    let classes = user.create(CLASSES).map_err(err)?;
    let cmd = command_line(exe);
    if !enabled {
        return unregister(user, &classes, &cmd);
    }

    // All collision checks are advisory for the explicit force action. Do not
    // redirect a foreign ProgID referenced by the protected Windows UserChoice.
    if !force
        && (conflicts(user, merged, exe)
            || ["duty", PROTOCOL_PROG_ID].iter().any(|id| {
                classes.open(id).is_ok()
                    && class_command(&classes, id).as_deref() != Some(cmd.as_str())
            })
            || registered_path(user)?
                .is_some_and(|path| !path.eq_ignore_ascii_case(APP_CAPABILITIES)))
    {
        return Err("duty:// 已有其他注册，请使用「强制注册」覆盖".into());
    }

    let mut changes = Changes {
        user,
        previous: Vec::new(),
        created: Vec::new(),
    };
    let result = backup_user_protocol(&mut changes, &classes, &cmd)
        .and_then(|()| register(&mut changes, exe, &cmd));
    if let Err(error) = result {
        return match changes.rollback() {
            Ok(()) => Err(error),
            Err(rollback) => Err(format!("{error}，注册失败后的回滚未完成：{rollback}")),
        };
    }
    Ok(())
}

pub(super) fn apply(exe: &Path, enabled: bool, force: bool) -> Result<()> {
    apply_to(CURRENT_USER, CLASSES_ROOT, exe, enabled, force)
}

// Keep the names used by the 2.1.1/2.1.2 backup and by the NSIS uninstaller.
const FIELDS: &[(&str, &str, &str)] = &[
    ("Description", DUTY, ""),
    ("UrlProtocol", DUTY, "URL Protocol"),
    ("Verb", r"Software\Classes\duty\shell", ""),
    ("Command", r"Software\Classes\duty\shell\open\command", ""),
    (
        "DelegateExecute",
        r"Software\Classes\duty\shell\open\command",
        "DelegateExecute",
    ),
    (
        "ExplorerCommandHandler",
        r"Software\Classes\duty\shell\open",
        "ExplorerCommandHandler",
    ),
    ("RegisteredApp", APPLICATIONS, APP_REGISTRY_NAME),
];

fn backup_user_protocol(changes: &mut Changes, classes: &Key, cmd: &str) -> Result<()> {
    let user = changes.user;
    let current = protocol_command(classes);
    let active =
        optional(user.open(PROTOCOL_BACKUP))?.filter(|key| key.get_u32("Active").ok() == Some(1));
    // Repeated repair or moving a registered copy must not replace the original
    // pre-AutoDuty command with the previous path to AutoDuty itself.
    if let (Some(backup), Some(current)) = (&active, current.as_deref())
        && (current == cmd
            || match optional(backup.get_string("OwnerCommand"))? {
                Some(owner) => owner == current,
                None => {
                    class_command(classes, PROTOCOL_PROG_ID).as_deref() == Some(current)
                        && classes
                            .open("duty")
                            .and_then(|k| k.get_string(""))
                            .as_deref()
                            == Ok("URL:AutoDuty")
                }
            })
    {
        return changes.set(PROTOCOL_BACKUP, "OwnerCommand", cmd);
    }
    for (name, path) in [
        ("HadUserKey", "duty"),
        ("HadShellKey", r"duty\shell"),
        ("HadOpenKey", r"duty\shell\open"),
        ("HadCommandKey", r"duty\shell\open\command"),
    ] {
        // Older installs may have no backup. Re-registering this exact
        // command must not make it resurrect itself on disable.
        let existed = current.as_deref() != Some(cmd) && optional(classes.open(path))?.is_some();
        changes.set(PROTOCOL_BACKUP, name, u32::from(existed))?;
    }
    for &(label, path, name) in FIELDS {
        let data = optional(user.open(path).and_then(|key| key.get_value(name)))?;
        changes.set(
            PROTOCOL_BACKUP,
            &format!("{label}Present"),
            u32::from(data.is_some()),
        )?;
        if let Some(data) = data {
            let ty = if data.ty() == Type::ExpandString {
                "ExpandString"
            } else {
                "String"
            };
            changes.set(PROTOCOL_BACKUP, &format!("{label}Type"), ty)?;
            changes.set(PROTOCOL_BACKUP, label, data)?;
        }
    }
    changes.set(PROTOCOL_BACKUP, "OwnerCommand", cmd)?;
    changes.set(PROTOCOL_BACKUP, "Active", 1u32)
}

fn restore_value(backup: &Key, target: &Key, label: &str, name: &str) -> Result<()> {
    match optional(backup.get_u32(format!("{label}Present")))? {
        Some(1) => {
            let mut value = backup.get_value(label).map_err(err)?;
            if backup
                .get_string(format!("{label}Type"))
                .is_ok_and(|ty| ty == "ExpandString")
            {
                value.set_ty(Type::ExpandString);
            }
            target.set_value(name, &value).map_err(err)
        }
        Some(_) => optional(target.remove_value(name)).map(|_| ()),
        None => Ok(()), // value not changed by an older version
    }
}

fn unregister(user: &Key, classes: &Key, cmd: &str) -> Result<()> {
    let backup =
        optional(user.open(PROTOCOL_BACKUP))?.filter(|key| key.get_u32("Active").ok() == Some(1));
    let owns_scheme = protocol_command(classes).as_deref() == Some(cmd);
    let owns_app = class_command(classes, PROTOCOL_PROG_ID).as_deref() == Some(cmd);
    if owns_scheme {
        if let Some(backup) = &backup
            && backup.get_u32("HadUserKey").map_err(err)? == 1
        {
            for &(label, path, name) in FIELDS {
                if path != APPLICATIONS {
                    restore_value(backup, &user.create(path).map_err(err)?, label, name)?;
                }
            }
            for (name, path) in [
                ("HadCommandKey", r"duty\shell\open\command"),
                ("HadOpenKey", r"duty\shell\open"),
                ("HadShellKey", r"duty\shell"),
            ] {
                if backup.get_u32(name).map_err(err)? == 0 {
                    remove_empty(classes, path)?;
                }
            }
        } else {
            classes.remove_tree("duty").map_err(err)?;
        }
    }
    // A different installed or portable copy may have taken over. Leave
    // that copy's class and capabilities intact when disabling this one.
    if owns_app {
        if registered_path(user)?.is_some_and(|path| path.eq_ignore_ascii_case(APP_CAPABILITIES)) {
            let apps = user.create(APPLICATIONS).map_err(err)?;
            if let Some(backup) = &backup
                && backup.get_u32("RegisteredAppPresent").ok() == Some(1)
                && !backup
                    .get_string("RegisteredApp")
                    .is_ok_and(|s| s.eq_ignore_ascii_case(APP_CAPABILITIES))
            {
                restore_value(backup, &apps, "RegisteredApp", APP_REGISTRY_NAME)?;
            } else {
                apps.remove_value(APP_REGISTRY_NAME).map_err(err)?;
            }
            optional(user.remove_tree(APP_CAPABILITIES))?;
        }
        if !choice(user).is_some_and(|id| id.eq_ignore_ascii_case(PROTOCOL_PROG_ID)) {
            classes.remove_tree(PROTOCOL_PROG_ID).map_err(err)?;
        }
    }
    if owns_scheme && backup.is_some() {
        user.remove_tree(PROTOCOL_BACKUP).map_err(err)?;
    }
    Ok(())
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Neither the real protocol classes nor the actual UserChoice are touched.
    struct Registry {
        path: String,
        user: Key,
        merged: Key,
    }

    impl Registry {
        fn new() -> Self {
            static ID: AtomicUsize = AtomicUsize::new(0);
            let path = format!(
                r"Software\AutoDuty-Tests-{}-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let root = CURRENT_USER.create(&path).unwrap();
            Self {
                path,
                user: root.create("user").unwrap(),
                merged: root.create("merged").unwrap(),
            }
        }
        fn apply(&self, exe: &str, enable: bool, force: bool) -> Result<()> {
            apply_to(&self.user, &self.merged, Path::new(exe), enable, force)
        }
    }
    impl Drop for Registry {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.path);
        }
    }
    const EXE: &str = r"C:\值日 表\AutoDuty.exe";
    const OTHER: &str = r"C:\Old Install\AutoDuty.exe";
    const OLD_COMMAND: &str = r#""%LOCALAPPDATA%\Old.exe" /url "%1""#;

    #[test]
    fn force_overwrites_all_user_handlers_and_repeated_repairs_keep_the_original() {
        let db = Registry::new();
        let classes = db.user.create(CLASSES).unwrap();
        for id in ["duty", PROTOCOL_PROG_ID] {
            let root = classes.create(id).unwrap();
            root.set_string("", "Prior handler").unwrap();
            root.create("shell")
                .unwrap()
                .set_string("", "custom")
                .unwrap();
            root.create(r"shell\custom\command")
                .unwrap()
                .set_string("", "custom.exe")
                .unwrap();
            root.create(r"shell\open")
                .unwrap()
                .set_string("ExplorerCommandHandler", "old")
                .unwrap();
            let key = root.create(r"shell\open\command").unwrap();
            key.set_expand_string("", OLD_COMMAND).unwrap();
            key.set_string("DelegateExecute", "old").unwrap();
        }
        let apps = db.user.create(APPLICATIONS).unwrap();
        apps.set_string(APP_REGISTRY_NAME, r"Software\Old\Capabilities")
            .unwrap();
        apps.set_string("Unrelated", "keep").unwrap();
        assert!(db.apply(EXE, true, false).is_err());
        assert_eq!(protocol_command(&classes).unwrap(), "custom.exe");
        assert!(db.user.open(PROTOCOL_BACKUP).is_err());

        for exe in [OTHER, EXE, EXE] {
            db.apply(exe, true, true).unwrap();
            assert!(!conflicts(&db.user, &db.merged, Path::new(exe)));
            assert_eq!(
                registered_path(&db.user).unwrap().unwrap(),
                APP_CAPABILITIES
            );
            assert_eq!(
                db.user
                    .open(APP_CAPABILITIES)
                    .unwrap()
                    .open("URLAssociations")
                    .unwrap()
                    .get_string("duty")
                    .unwrap(),
                PROTOCOL_PROG_ID
            );
            for id in ["duty", PROTOCOL_PROG_ID] {
                let root = classes.open(id).unwrap();
                assert_eq!(root.get_string("URL Protocol").unwrap(), "");
                assert_eq!(
                    class_command(&classes, id).unwrap(),
                    command_line(Path::new(exe))
                );
                let open = root.open(r"shell\open").unwrap();
                assert!(open.get_value("ExplorerCommandHandler").is_err());
                assert!(
                    open.open("command")
                        .unwrap()
                        .get_value("DelegateExecute")
                        .is_err()
                );
            }
        }
        db.apply(OTHER, false, false).unwrap();
        assert_eq!(
            registered_path(&db.user).unwrap().unwrap(),
            APP_CAPABILITIES
        );
        assert_eq!(
            protocol_command(&classes).unwrap(),
            command_line(Path::new(EXE))
        );
        db.apply(EXE, false, false).unwrap();
        assert_eq!(protocol_command(&classes).unwrap(), "custom.exe");
        let cmd = classes.open(r"duty\shell\open\command").unwrap();
        assert_eq!(cmd.get_string("").unwrap(), OLD_COMMAND);
        assert_eq!(cmd.get_type("").unwrap(), Type::ExpandString);
        assert_eq!(cmd.get_string("DelegateExecute").unwrap(), "old");
        assert_eq!(
            classes
                .open(r"duty\shell\open")
                .unwrap()
                .get_string("ExplorerCommandHandler")
                .unwrap(),
            "old"
        );
        assert_eq!(
            apps.get_string(APP_REGISTRY_NAME).unwrap(),
            r"Software\Old\Capabilities"
        );
        assert_eq!(apps.get_string("Unrelated").unwrap(), "keep");
        assert!(db.user.open(PROTOCOL_BACKUP).is_err());
    }

    #[test]
    fn force_repairs_missing_scheme_when_the_application_id_is_stale() {
        let db = Registry::new();
        let old = db
            .user
            .create(PROG_ID)
            .unwrap()
            .create(r"shell\open\command")
            .unwrap();
        old.set_string("", OLD_COMMAND).unwrap();
        assert!(db.apply(EXE, true, false).is_err());
        assert!(db.user.open(DUTY).is_err());
        db.apply(EXE, true, true).unwrap();
        assert_eq!(old.get_string("").unwrap(), command_line(Path::new(EXE)));
        db.apply(EXE, false, false).unwrap();
        assert!(db.user.open(DUTY).is_err());
        assert!(db.user.open(PROG_ID).is_err());
        assert!(registered_path(&db.user).unwrap().is_none());
    }

    #[test]
    fn already_selected_other_program_is_not_rewritten_or_reported_as_ours() {
        let db = Registry::new();
        db.user
            .create(USER_CHOICE)
            .unwrap()
            .set_string("ProgId", "SharedApp")
            .unwrap();
        let shared = db.merged.create(r"SharedApp\shell\open\command").unwrap();
        shared.set_string("", OLD_COMMAND).unwrap();
        assert!(db.apply(EXE, true, false).is_err());
        db.apply(EXE, true, true).unwrap();
        assert!(conflicts(&db.user, &db.merged, Path::new(EXE)));
        assert_eq!(shared.get_string("").unwrap(), OLD_COMMAND);
        db.user
            .create(USER_CHOICE)
            .unwrap()
            .set_string("ProgId", PROTOCOL_PROG_ID)
            .unwrap();
        assert!(!conflicts(&db.user, &db.merged, Path::new(EXE)));
    }

    #[test]
    fn failed_registration_rolls_back_the_current_attempt_including_the_backup() {
        let db = Registry::new();
        let classes = db.user.create(CLASSES).unwrap();
        let apps = db.user.create(APPLICATIONS).unwrap();
        apps.set_string(APP_REGISTRY_NAME, "before").unwrap();
        let old = classes.create(r"duty\shell\open\command").unwrap();
        old.set_expand_string("", OLD_COMMAND).unwrap();
        old.set_string("DelegateExecute", "delegate").unwrap();
        let mut changes = Changes {
            user: &db.user,
            previous: Vec::new(),
            created: Vec::new(),
        };
        let cmd = command_line(Path::new(EXE));
        backup_user_protocol(&mut changes, &classes, &cmd).unwrap();
        register(&mut changes, Path::new(EXE), &cmd).unwrap();
        changes.rollback().unwrap();
        assert_eq!(old.get_string("").unwrap(), OLD_COMMAND);
        assert_eq!(old.get_type("").unwrap(), Type::ExpandString);
        assert_eq!(old.get_string("DelegateExecute").unwrap(), "delegate");
        assert_eq!(apps.get_string(APP_REGISTRY_NAME).unwrap(), "before");
        for path in [PROG_ID, APP_CAPABILITIES, PROTOCOL_BACKUP] {
            assert!(db.user.open(path).is_err(), "{path} left behind");
        }
    }

    #[test]
    fn unregister_preserves_a_newer_handlers_command() {
        let db = Registry::new();
        db.apply(EXE, true, false).unwrap();
        let cmd = db
            .user
            .create(DUTY)
            .unwrap()
            .create(r"shell\open\command")
            .unwrap();
        cmd.set_string("", OLD_COMMAND).unwrap();
        db.apply(EXE, false, false).unwrap();
        assert_eq!(cmd.get_string("").unwrap(), OLD_COMMAND);
        db.apply(EXE, true, true).unwrap();
        db.apply(EXE, false, false).unwrap();
        assert_eq!(cmd.get_string("").unwrap(), OLD_COMMAND);
    }

    #[test]
    fn reads_quoted_protocol_commands_with_spaces() {
        assert_eq!(
            command_executable(r#""C:\Program Files\AutoDuty\AutoDuty.exe" "%1""#),
            Some(r"C:\Program Files\AutoDuty\AutoDuty.exe")
        );
    }

    #[test]
    fn reads_unquoted_protocol_commands() {
        assert_eq!(
            command_executable(r"C:\AutoDuty.exe %1"),
            Some(r"C:\AutoDuty.exe")
        );
        assert_eq!(command_executable("  "), None);
    }
}
