use crate::{Ui, deliver, grid::err, ui};
use crate::{argument, send_arg};
use autoduty_core::{Config, ConfigPatch, Result, Service, Source};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::ComponentHandle;
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::Dialogs::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};
use windows_registry::{CLASSES_ROOT, CURRENT_USER, Key, Type};

static HANDLE_ID: AtomicIsize = AtomicIsize::new(0);
static TRAY_READY: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static APP: OnceLock<(Arc<Service>, Ui, tokio::runtime::Handle)> = OnceLock::new();
const EVENT: u32 = WM_APP + 8;
const LAUNCH: u32 = WM_APP + 9;
const APP_REGISTRY_NAME: &str = "AutoDuty";
const APP_CAPABILITIES: &str = r"Software\AutoDuty\Capabilities";
const PROTOCOL_PROG_ID: &str = "AutoDuty.URL";
const USER_CHOICE: &str =
    r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\duty\UserChoice";
// The lock belongs to one data directory. Direct launches to that same
// profile even when an isolated test or another profile is also running.
fn window_name(dir: &Path) -> HSTRING {
    let path = dir.canonicalize().unwrap_or_else(|_| dir.to_owned());
    let id = blake3::hash(path.as_os_str().as_encoded_bytes());
    HSTRING::from(format!("AutoDuty.Native.{id}"))
}

pub fn instance(dir: &Path) -> Result<Option<File>> {
    std::fs::create_dir_all(dir).map_err(err)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("native.lock"))
        .map_err(err)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => {
            if argument() != "--autostart" {
                let name = window_name(dir);
                let send = send_arg();
                for _ in 0..100 {
                    unsafe {
                        if let Ok(h) = FindWindowW(w!("AutoDuty.Native.Tray"), &name) {
                            if !send {
                                let mut pid = 0;
                                GetWindowThreadProcessId(h, Some(&mut pid));
                                if pid != 0 {
                                    let _ = AllowSetForegroundWindow(pid);
                                }
                            }
                            PostMessageW(Some(h), LAUNCH, WPARAM(send as usize), LPARAM(0))
                                .map_err(err)?;
                            return Ok(None);
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                return Err("程序正在启动，请稍后再试".into());
            }
            Ok(None)
        }
        Err(e) => Err(err(e)),
    }
}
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

pub fn protocol_conflict() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let command = match CURRENT_USER.open(USER_CHOICE) {
        Ok(choice) => choice
            .get_string("ProgId")
            .ok()
            .and_then(|prog_id| class_command(CLASSES_ROOT, &prog_id)),
        Err(_) => protocol_command(CLASSES_ROOT),
    };
    match command {
        Some(command) => command_executable(&command)
            .is_none_or(|handler| !same_executable(handler, &exe.to_string_lossy())),
        None => CLASSES_ROOT.open("duty").is_ok(),
    }
}

fn register_capabilities(exe: &Path) -> Result<()> {
    if registered_application_path()?.is_some_and(|path| path != APP_CAPABILITIES) {
        return Err("AutoDuty 的默认应用名称已被其他程序占用".into());
    }
    let capabilities = CURRENT_USER.create(APP_CAPABILITIES).map_err(err)?;
    capabilities
        .set_string("ApplicationName", APP_REGISTRY_NAME)
        .map_err(err)?;
    capabilities
        .set_string(
            "ApplicationDescription",
            "AutoDuty 值日安排与 duty:// 链接处理程序",
        )
        .map_err(err)?;
    capabilities
        .set_string("ApplicationIcon", format!("{},0", exe.display()))
        .map_err(err)?;
    capabilities
        .create("URLAssociations")
        .and_then(|associations| associations.set_string("duty", PROTOCOL_PROG_ID))
        .map_err(err)?;
    CURRENT_USER
        .create(r"Software\RegisteredApplications")
        .and_then(|applications| applications.set_string(APP_REGISTRY_NAME, APP_CAPABILITIES))
        .map_err(err)
}

fn register_protocol_classes(classes: &Key, exe: &Path) -> Result<()> {
    let cmd = format!("\"{}\" \"%1\"", exe.display());
    if classes.open(PROTOCOL_PROG_ID).is_ok()
        && class_command(classes, PROTOCOL_PROG_ID).as_deref() != Some(cmd.as_str())
    {
        return Err("AutoDuty 的协议处理程序标识已被其他程序占用".into());
    }
    let app = classes.create(PROTOCOL_PROG_ID).map_err(err)?;
    app.set_string("", "URL:AutoDuty").map_err(err)?;
    app.set_string("URL Protocol", "").map_err(err)?;
    app.create("shell")
        .and_then(|shell| shell.set_string("", "open"))
        .map_err(err)?;
    app.create(r"shell\open\command")
        .and_then(|command| command.set_string("", &cmd))
        .map_err(err)?;
    if let Ok(command) = app.open(r"shell\open\command") {
        let _ = command.remove_value("DelegateExecute");
    }

    let scheme = classes.create("duty").map_err(err)?;
    scheme.set_string("", "URL:AutoDuty").map_err(err)?;
    scheme.set_string("URL Protocol", "").map_err(err)?;
    scheme
        .create("shell")
        .and_then(|shell| shell.set_string("", "open"))
        .map_err(err)?;
    scheme
        .create(r"shell\open\command")
        .and_then(|command| command.set_string("", cmd))
        .map_err(err)?;
    if let Ok(command) = scheme.open(r"shell\open\command") {
        let _ = command.remove_value("DelegateExecute");
    }
    Ok(())
}

fn remove_capabilities() -> Result<()> {
    let registered_path = registered_application_path()?;
    if registered_path
        .as_deref()
        .is_some_and(|path| path != APP_CAPABILITIES)
    {
        return Ok(());
    }
    if registered_path.as_deref() == Some(APP_CAPABILITIES) {
        CURRENT_USER
            .open(r"Software\RegisteredApplications")
            .and_then(|applications| applications.remove_value(APP_REGISTRY_NAME))
            .map_err(err)?;
    }
    if CURRENT_USER.open(APP_CAPABILITIES).is_ok() {
        CURRENT_USER.remove_tree(APP_CAPABILITIES).map_err(err)?;
    }
    Ok(())
}

fn registered_application_path() -> Result<Option<String>> {
    let applications = match CURRENT_USER.open(r"Software\RegisteredApplications") {
        Ok(applications) => Some(applications),
        Err(error)
            if error.code() == ERROR_FILE_NOT_FOUND.to_hresult()
                || error.code() == ERROR_PATH_NOT_FOUND.to_hresult() =>
        {
            None
        }
        Err(error) => return Err(err(error)),
    };
    let registered_path = match applications.as_ref() {
        Some(applications) => match applications.get_string(APP_REGISTRY_NAME) {
            Ok(path) => Some(path),
            Err(error)
                if error.code() == ERROR_FILE_NOT_FOUND.to_hresult()
                    || error.code() == ERROR_PATH_NOT_FOUND.to_hresult() =>
            {
                None
            }
            Err(error) => return Err(err(error)),
        },
        None => None,
    };
    Ok(registered_path)
}

fn capabilities_registered() -> bool {
    registered_application_path().is_ok_and(|path| path.as_deref() == Some(APP_CAPABILITIES))
}

fn snapshot_value(
    backup: &Key,
    label: &str,
    source: Option<&Key>,
    source_name: &str,
) -> Result<()> {
    let value = source
        .and_then(|key| key.get_value(source_name).ok())
        .and_then(|value| {
            let ty = value.ty();
            String::try_from(value).ok().map(|value| (value, ty))
        });
    backup
        .set_u32(format!("{label}Present"), u32::from(value.is_some()))
        .map_err(err)?;
    if let Some((value, ty)) = value {
        backup.set_string(label, value).map_err(err)?;
        let value_type = if ty == Type::ExpandString {
            "ExpandString"
        } else {
            "String"
        };
        backup
            .set_string(format!("{label}Type"), value_type)
            .map_err(err)?;
    }
    Ok(())
}

fn backup_user_protocol(classes: &Key) -> Result<()> {
    let active_backup = CURRENT_USER
        .open(PROTOCOL_BACKUP)
        .and_then(|key| key.get_u32("Active"))
        .ok()
        == Some(1);
    if active_backup {
        let exe = std::env::current_exe().map_err(err)?;
        let expected = format!("\"{}\" \"%1\"", exe.display());
        if protocol_command(classes).as_deref() == Some(expected.as_str()) {
            return Ok(());
        }
        CURRENT_USER.remove_tree(PROTOCOL_BACKUP).map_err(err)?;
    }
    let backup = CURRENT_USER.create(PROTOCOL_BACKUP).map_err(err)?;
    let duty = classes.open("duty").ok();
    let shell = duty.as_ref().and_then(|key| key.open("shell").ok());
    let open = shell.as_ref().and_then(|key| key.open("open").ok());
    let command = duty
        .as_ref()
        .and_then(|key| key.open(r"shell\open\command").ok());
    backup
        .set_u32("HadUserKey", u32::from(duty.is_some()))
        .map_err(err)?;
    backup
        .set_u32("HadShellKey", u32::from(shell.is_some()))
        .map_err(err)?;
    backup
        .set_u32("HadOpenKey", u32::from(open.is_some()))
        .map_err(err)?;
    backup
        .set_u32("HadCommandKey", u32::from(command.is_some()))
        .map_err(err)?;
    snapshot_value(&backup, "Description", duty.as_ref(), "")?;
    snapshot_value(&backup, "Verb", shell.as_ref(), "")?;
    snapshot_value(&backup, "UrlProtocol", duty.as_ref(), "URL Protocol")?;
    snapshot_value(&backup, "Command", command.as_ref(), "")?;
    snapshot_value(
        &backup,
        "DelegateExecute",
        command.as_ref(),
        "DelegateExecute",
    )?;
    backup.set_u32("Active", 1).map_err(err)?;
    Ok(())
}

fn restore_value(backup: &Key, target: &Key, label: &str, target_name: &str) -> Result<()> {
    if backup.get_u32(format!("{label}Present")).ok() == Some(1) {
        let value = backup.get_string(label).map_err(err)?;
        if backup
            .get_string(format!("{label}Type"))
            .is_ok_and(|kind| kind == "ExpandString")
        {
            target.set_expand_string(target_name, value).map_err(err)?;
        } else {
            target.set_string(target_name, value).map_err(err)?;
        }
    } else {
        let _ = target.remove_value(target_name);
    }
    Ok(())
}

fn restore_user_protocol(classes: &Key) -> Result<bool> {
    let Ok(backup) = CURRENT_USER.open(PROTOCOL_BACKUP) else {
        return Ok(false);
    };
    if backup.get_u32("Active").ok() != Some(1) {
        return Ok(false);
    }
    if backup.get_u32("HadUserKey").ok() != Some(1) {
        let _ = classes.remove_tree("duty");
        let _ = CURRENT_USER.remove_tree(PROTOCOL_BACKUP);
        return Ok(true);
    }

    let duty = classes.create("duty").map_err(err)?;
    let shell = duty.create("shell").map_err(err)?;
    let _open = shell.create("open").map_err(err)?;
    let command = duty.create(r"shell\open\command").map_err(err)?;
    restore_value(&backup, &duty, "Description", "")?;
    restore_value(&backup, &shell, "Verb", "")?;
    restore_value(&backup, &duty, "UrlProtocol", "URL Protocol")?;
    restore_value(&backup, &command, "Command", "")?;
    restore_value(&backup, &command, "DelegateExecute", "DelegateExecute")?;
    if backup.get_u32("HadCommandKey").ok() != Some(1) {
        let _ = duty.remove_tree(r"shell\open\command");
    }
    if backup.get_u32("HadOpenKey").ok() != Some(1) {
        let _ = duty.remove_tree(r"shell\open");
    }
    if backup.get_u32("HadShellKey").ok() != Some(1) {
        let _ = duty.remove_tree("shell");
    }
    let _ = CURRENT_USER.remove_tree(PROTOCOL_BACKUP);
    Ok(true)
}

fn registry(protocol: bool, enabled: bool, force: bool) -> Result<()> {
    let exe = std::env::current_exe().map_err(err)?;
    if !protocol {
        let run = CURRENT_USER
            .create(r"Software\Microsoft\Windows\CurrentVersion\Run")
            .map_err(err)?;
        let cmd = format!("\"{}\" --autostart", exe.display());
        return set_startup(&run, &cmd, enabled);
    }
    let classes = CURRENT_USER.create(r"Software\Classes").map_err(err)?;
    let cmd = format!("\"{}\" \"%1\"", exe.display());
    if enabled {
        if protocol_conflict() && !force {
            return Err("duty:// 已由其他程序注册，请使用“强制注册”按钮接管".into());
        }
        let direct_handler_existed = protocol_command(&classes).as_deref() == Some(cmd.as_str());
        let app_handler_existed = classes.open(PROTOCOL_PROG_ID).is_ok();
        let capabilities_existed = capabilities_registered();
        backup_user_protocol(&classes)?;
        let registered: Result<()> = (|| {
            register_protocol_classes(&classes, &exe)?;
            register_capabilities(&exe)?;
            let command = classes
                .open(r"duty\shell\open\command")
                .and_then(|key| key.get_string(""))
                .map_err(err)?;
            if command != cmd {
                return Err("duty:// 注册表写入校验失败".into());
            }
            if class_command(&classes, PROTOCOL_PROG_ID).as_deref() != Some(cmd.as_str()) {
                return Err("AutoDuty 默认应用声明校验失败".into());
            }
            Ok(())
        })();
        if let Err(error) = registered {
            let rollback: Result<()> = (|| {
                if !direct_handler_existed
                    && !restore_user_protocol(&classes)?
                    && protocol_command(&classes).as_deref() == Some(cmd.as_str())
                {
                    classes.remove_tree("duty").map_err(err)?;
                }
                if !app_handler_existed
                    && class_command(&classes, PROTOCOL_PROG_ID).as_deref() == Some(cmd.as_str())
                {
                    classes.remove_tree(PROTOCOL_PROG_ID).map_err(err)?;
                }
                if !capabilities_existed {
                    remove_capabilities()?;
                }
                Ok(())
            })();
            return match rollback {
                Ok(()) => Err(error),
                Err(rollback_error) => {
                    Err(format!("{error}，注册失败后的回滚未完成：{rollback_error}"))
                }
            };
        }
    } else {
        if protocol_command(&classes).as_deref() == Some(cmd.as_str())
            && !restore_user_protocol(&classes)?
        {
            classes.remove_tree("duty").map_err(err)?;
        }
        let selected_prog_id = CURRENT_USER
            .open(USER_CHOICE)
            .ok()
            .and_then(|key| key.get_string("ProgId").ok());
        if selected_prog_id.as_deref() != Some(PROTOCOL_PROG_ID)
            && class_command(&classes, PROTOCOL_PROG_ID)
                .as_deref()
                .is_some_and(|command| command == cmd)
        {
            classes.remove_tree(PROTOCOL_PROG_ID).map_err(err)?;
        }
        remove_capabilities()?;
    }
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED,
            SHCNF_IDLIST | SHCNF_FLUSHNOWAIT,
            None,
            None,
        )
    };
    Ok(())
}

// Installers and portable copies can share a profile. A stale preference must
// never remove or redirect another copy's startup entry.
fn set_startup(run: &windows_registry::Key, cmd: &str, enabled: bool) -> Result<()> {
    match run.get_string("AutoDuty") {
        Ok(existing) if existing != cmd => {
            if enabled {
                return Err(
                    "开机启动已由其他程序或其他位置的 AutoDuty 注册，请先在原程序中关闭".into(),
                );
            }
        }
        Ok(_) if !enabled => run.remove_value("AutoDuty").map_err(err)?,
        Ok(_) => {}
        Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => {
            if enabled {
                run.set_string("AutoDuty", cmd).map_err(err)?;
            }
        }
        Err(e) => return Err(err(e)),
    }
    Ok(())
}
pub fn apply(old: &Config, new: &Config) -> Result<()> {
    apply_with_force(old, new, false)
}

pub fn apply_force(old: &Config, new: &Config) -> Result<()> {
    apply_with_force(old, new, true)
}

fn apply_with_force(old: &Config, new: &Config, force: bool) -> Result<()> {
    let change = old.auto_start != new.auto_start;
    if change {
        registry(false, new.auto_start, false)?
    }
    if (old.register_protocol != new.register_protocol || (force && new.register_protocol))
        && let Err(e) = registry(true, new.register_protocol, force && new.register_protocol)
    {
        if change {
            registry(false, old.auto_start, false)?
        }
        return Err(e);
    }
    Ok(())
}

pub fn force_protocol(w: &crate::MainWindow) -> Result<()> {
    let Some((service, _, _)) = APP.get() else {
        return Err("桌面服务尚未准备好".into());
    };
    let service = service.clone();
    let weak = w.as_weak();
    std::thread::Builder::new()
        .name("AutoDuty protocol registration".into())
        .spawn(move || {
            let current = service.config();
            let result = if current.register_protocol {
                registry(true, true, true).map(|()| current)
            } else {
                service.set_config_with(
                    ConfigPatch {
                        register_protocol: Some(true),
                        ..Default::default()
                    },
                    apply_force,
                )
            };
            let conflict = protocol_conflict();
            match result {
                Ok(_) => {
                    let settings_opened = conflict
                        && open::that("ms-settings:defaultapps?registeredAppUser=AutoDuty")
                            .or_else(|_| open::that("ms-settings:defaultapps"))
                            .is_ok();
                    ui(&weak, move |w| {
                        w.set_protocol(true);
                        w.set_protocol_conflict(conflict);
                        w.invoke_remember_protocol();
                        w.set_settings_saving(false);
                        let message = if conflict && settings_opened {
                            "duty:// 已注册。请在默认应用设置中选择 AutoDuty 接管 duty://"
                        } else if conflict {
                            "duty:// 已注册。请在 Windows 默认应用设置中选择 AutoDuty 接管 duty://"
                        } else {
                            "duty:// 已由 AutoDuty 接管"
                        };
                        w.set_message(message.into());
                    });
                }
                Err(error) => {
                    ui(&weak, move |w| {
                        w.set_protocol_conflict(conflict);
                        w.set_settings_saving(false);
                        w.set_message(error.into());
                    });
                }
            }
        })
        .map_err(err)?;
    Ok(())
}

pub fn confirm_force_protocol(w: &crate::MainWindow) -> bool {
    let text = HSTRING::from(
        "强制注册会接管当前用户的 duty:// 协议项，并将 AutoDuty 注册为可选默认应用。打开 duty://send 后，AutoDuty 会按已保存的排班直接发送，不会再弹出预览确认。若 Windows 当前仍使用其他默认应用，注册后会打开系统设置，请在那里选择 AutoDuty。\n\n继续接管吗？",
    );
    let parent = w
        .window()
        .window_handle()
        .window_handle()
        .ok()
        .and_then(|handle| match handle.as_raw() {
            RawWindowHandle::Win32(raw) => Some(HWND(raw.hwnd.get() as _)),
            _ => None,
        });
    unsafe {
        MessageBoxW(
            parent,
            &text,
            w!("AutoDuty"),
            MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2,
        ) == IDYES
    }
}
pub fn pick(save_as: Option<&str>) -> Result<Option<PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    let mut buf = [0u16; 32768];
    if let Some(name) = save_as {
        put(&mut buf, name);
    }
    let mut data = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_NOCHANGEDIR | OFN_EXPLORER | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    unsafe {
        let picked = if save_as.is_some() {
            data.lpstrFilter = w!("Excel 工作簿\0*.xlsx\0");
            data.lpstrDefExt = w!("xlsx");
            data.lpstrTitle = w!("导出月表到新文件");
            data.Flags |= OFN_NOTESTFILECREATE;
            GetSaveFileNameW(&mut data)
        } else {
            data.lpstrFilter = w!("Excel 工作簿\0*.xls;*.xlsx\0");
            data.lpstrTitle = w!("导入工作表");
            data.Flags |= OFN_FILEMUSTEXIST;
            GetOpenFileNameW(&mut data)
        };
        if !picked.as_bool() {
            return if CommDlgExtendedError().0 == 0 {
                Ok(None)
            } else {
                Err("无法打开文件选择器".into())
            };
        }
    }
    Ok(Some(
        std::ffi::OsString::from_wide(
            &buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())],
        )
        .into(),
    ))
}
pub fn error(text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("AutoDuty"), MB_ICONERROR);
    }
}
fn put(buf: &mut [u16], text: &str) {
    let n = buf.len() - 1;
    for (to, v) in buf.iter_mut().take(n).zip(text.encode_utf16()) {
        *to = v
    }
}
fn icon(h: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: 1,
        ..Default::default()
    }
}
pub fn notify(text: &str) {
    if !tray_ready() {
        return;
    }
    let h = HWND(HANDLE_ID.load(Ordering::Relaxed) as _);
    let mut data = icon(h);
    data.uFlags = NIF_INFO;
    put(&mut data.szInfoTitle, "AutoDuty");
    put(&mut data.szInfo, text);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

// winit may recreate the HWND when restoring from the tray. Apply both
// native icon slots after it exists, even when the Slint image is cached.
pub fn window_shown(w: &crate::MainWindow, restore: bool) {
    let weak = w.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(40), move || {
        if let Some(w) = weak.upgrade()
            && w.window().is_visible()
        {
            configure_window(&w, restore);
        }
    });
}

fn configure_window(w: &crate::MainWindow, restore: bool) {
    let provider = w.window().window_handle();
    if let Ok(handle) = provider.window_handle()
        && let RawWindowHandle::Win32(raw) = handle.as_raw()
    {
        let hwnd = HWND(raw.hwnd.get() as _);
        unsafe {
            for (slot, width, height) in [
                (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
                (ICON_BIG, SM_CXICON, SM_CYICON),
            ] {
                if let Ok(icon) = app_icon(width, height) {
                    SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(slot as usize)),
                        Some(LPARAM(icon.0 as isize)),
                    );
                }
            }
            if !restore {
                return;
            }
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            if GetForegroundWindow() != hwnd && !SetForegroundWindow(hwnd).as_bool() {
                // Windows can decline activation. Respect the foreground lock.
                let _ = FlashWindowEx(&FLASHWINFO {
                    cbSize: size_of::<FLASHWINFO>() as u32,
                    hwnd,
                    dwFlags: FLASHW_TRAY,
                    uCount: 3,
                    ..Default::default()
                });
            }
        }
    }
}

// Native popup menus use the system menu font, outside Slint's font fallback.
// Missing labels would make the send action indistinguishable from exit.
fn chinese_menu() -> bool {
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateFontIndirectW, DeleteDC, DeleteObject,
        GGI_MARK_NONEXISTING_GLYPHS, GetGlyphIndicesW, SelectObject,
    };
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    unsafe {
        if SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            Some(std::ptr::from_mut(&mut metrics).cast()),
            Default::default(),
        )
        .is_err()
        {
            return false;
        }
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return false;
        }
        let font = CreateFontIndirectW(&metrics.lfMenuFont);
        if font.is_invalid() {
            let _ = DeleteDC(dc);
            return false;
        }
        let old = SelectObject(dc, font.into());
        let mut glyphs = [0u16; 8];
        let supported = !old.is_invalid()
            && GetGlyphIndicesW(
                dc,
                w!("打开立即发送退出"),
                glyphs.len() as i32,
                glyphs.as_mut_ptr(),
                GGI_MARK_NONEXISTING_GLYPHS,
            ) == glyphs.len() as u32
            && !glyphs.contains(&u16::MAX);
        if !old.is_invalid() {
            SelectObject(dc, old);
        }
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        supported
    }
}

fn launch(source: Option<Source>) {
    if let Some((s, w, rt)) = APP.get() {
        if let Some(src) = source
            && (src != Source::Protocol || s.config().register_protocol)
        {
            rt.spawn_blocking(move || deliver(s, w, None, src));
        } else {
            ui(w, |w| {
                if let Err(e) = w.show() {
                    error(&format!("无法恢复主窗口：{e}"));
                    return;
                }
                w.window().set_minimized(false);
                window_shown(&w, true);
                if w.get_page() == 0 {
                    w.invoke_action(crate::Command::Preview);
                }
            });
        }
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            id if id != 0 && id == TASKBAR_CREATED.load(Ordering::Relaxed) => {
                register_icon(h);
                if !tray_ready() {
                    launch(None);
                }
            }
            LAUNCH => launch((a.0 == 1).then_some(Source::Protocol)),
            EVENT if b.0 as u32 == WM_LBUTTONUP => launch(None),
            EVENT if b.0 as u32 == WM_RBUTTONUP => {
                if let Ok(menu) = CreatePopupMenu() {
                    let (open, send, exit, confirm) = if chinese_menu() {
                        (
                            w!("打开 AutoDuty"),
                            w!("立即发送"),
                            w!("退出"),
                            w!("按当前排班和已保存模板发送？"),
                        )
                    } else {
                        (
                            w!("Open AutoDuty"),
                            w!("Send now"),
                            w!("Exit"),
                            w!("Send using the current schedule and saved template?"),
                        )
                    };
                    let _ = AppendMenuW(menu, MF_STRING, 1, open);
                    let enabled = APP.get().is_some_and(|(s, _, _)| s.config().url_enabled);
                    let _ = AppendMenuW(menu, if enabled { MF_STRING } else { MF_GRAYED }, 2, send);
                    let _ = AppendMenuW(menu, MF_STRING, 3, exit);
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    let _ = SetForegroundWindow(h);
                    let cmd = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON,
                        p.x,
                        p.y,
                        None,
                        h,
                        None,
                    )
                    .0;
                    let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
                    let _ = DestroyMenu(menu);
                    match cmd {
                        1 => launch(None),
                        2 => {
                            if MessageBoxW(
                                Some(h),
                                confirm,
                                w!("AutoDuty"),
                                MB_YESNO | MB_DEFBUTTON2,
                            ) == IDYES
                            {
                                launch(Some(Source::Tray))
                            }
                        }
                        3 => {
                            let _ = slint::quit_event_loop();
                        }
                        _ => {}
                    }
                }
            }
            WM_CLOSE => {
                TRAY_READY.store(false, Ordering::Release);
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon(h));
                let _ = DestroyWindow(h);
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(h, msg, a, b),
        }
        LRESULT(0)
    }
}

// The system owns these shared resource handles for the process lifetime.
fn app_icon(
    width: SYSTEM_METRICS_INDEX,
    height: SYSTEM_METRICS_INDEX,
) -> windows::core::Result<HICON> {
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        let resource = PCWSTR(1 as _);
        LoadImageW(
            Some(module),
            resource,
            IMAGE_ICON,
            GetSystemMetrics(width),
            GetSystemMetrics(height),
            LR_SHARED,
        )
        .map(|handle| HICON(handle.0))
        .or_else(|_| LoadIconW(Some(module), resource))
    }
}

fn add_icon(h: HWND) -> Result<()> {
    unsafe {
        let mut d = icon(h);
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = EVENT;
        d.hIcon = app_icon(SM_CXSMICON, SM_CYSMICON)
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .map_err(err)?;
        put(&mut d.szTip, "AutoDuty · 值日安排");
        if !Shell_NotifyIconW(NIM_ADD, &d).as_bool() && !Shell_NotifyIconW(NIM_MODIFY, &d).as_bool()
        {
            return Err("无法添加系统托盘图标".into());
        }
        Ok(())
    }
}

fn register_icon(h: HWND) {
    let result = add_icon(h);
    TRAY_READY.store(result.is_ok(), Ordering::Release);
    if result.is_err()
        && let Some((_, w, _)) = APP.get()
    {
        crate::message(w, "系统托盘不可用，关闭窗口将退出程序");
    }
}

fn tray(name: HSTRING) -> Result<isize> {
    unsafe {
        let class = w!("AutoDuty.Native.Tray");
        let module = GetModuleHandleW(None).map_err(err)?.into();
        let wc = WNDCLASSW {
            lpszClassName: class,
            lpfnWndProc: Some(proc),
            hInstance: module,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err("无法注册托盘窗口".into());
        }
        TASKBAR_CREATED.store(
            RegisterWindowMessageW(w!("TaskbarCreated")),
            Ordering::Relaxed,
        );
        let h = CreateWindowExW(
            Default::default(),
            class,
            &name,
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module),
            None,
        )
        .map_err(err)?;
        // Keep this hidden receiver alive even if Explorer is unavailable.
        register_icon(h);
        Ok(h.0 as isize)
    }
}
pub fn install(s: Arc<Service>, w: Ui) -> Result<bool> {
    let cfg = s.config();
    let name = window_name(&crate::data_dir()?);
    let _ = APP.set((s, w, tokio::runtime::Handle::current()));
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = tray(name);
        let ok = result.is_ok();
        let _ = tx.send(result);
        if ok {
            unsafe {
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                    DispatchMessageW(&m);
                }
            }
        }
    });
    let id = rx.recv().map_err(err)??;
    HANDLE_ID.store(id, Ordering::Relaxed);
    if send_arg() && cfg.register_protocol {
        launch(Some(Source::Protocol));
        return Ok(tray_ready());
    }
    Ok(tray_ready() && argument() == "--autostart" && cfg.start_hidden)
}
pub fn tray_ready() -> bool {
    TRAY_READY.load(Ordering::Acquire)
}
pub fn remote_or_basic() -> bool {
    use windows::Win32::Graphics::Gdi::{
        DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, EnumDisplayDevicesW,
    };
    unsafe {
        if GetSystemMetrics(SM_REMOTESESSION) != 0 {
            return true;
        }
        let mut device = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        for i in 0..32 {
            if !EnumDisplayDevicesW(PCWSTR::null(), i, &mut device, 0).as_bool() {
                break;
            }
            if device.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE
                != windows::Win32::Graphics::Gdi::DISPLAY_DEVICE_STATE_FLAGS(0)
            {
                let name = String::from_utf16_lossy(&device.DeviceString).to_ascii_lowercase();
                return [
                    "basic display",
                    "remote display",
                    "基本显示",
                    "远程显示",
                    "qxl",
                    "virtio",
                    "virtualbox",
                    "vmware",
                    "hyper-v",
                ]
                .iter()
                .any(|s| name.contains(s));
            }
        }
        true
    }
}
pub fn remove() {
    let id = HANDLE_ID.swap(0, Ordering::AcqRel);
    if id == 0 {
        return;
    }
    let h = HWND(id as _);
    unsafe {
        TRAY_READY.store(false, Ordering::Release);
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

#[cfg(test)]
mod protocol_tests {
    use super::command_executable;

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
