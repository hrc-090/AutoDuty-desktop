use crate::{Ui, deliver, grid::err, ui};
use autoduty_core::{Config, Result, Service, Source};
use slint::ComponentHandle;
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicIsize, Ordering},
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
use windows_registry::CURRENT_USER;

static HANDLE_ID: AtomicIsize = AtomicIsize::new(0);
static APP: OnceLock<(Arc<Service>, Ui, tokio::runtime::Handle)> = OnceLock::new();
const EVENT: u32 = WM_APP + 8;
const LAUNCH: u32 = WM_APP + 9;
fn argument() -> String {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() == 2 {
        args[1].to_string_lossy().to_ascii_lowercase()
    } else {
        String::new()
    }
}
fn send_arg() -> bool {
    matches!(argument().as_str(), "duty://send" | "duty://send/")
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
                for _ in 0..40 {
                    unsafe {
                        if let Ok(h) = FindWindowW(w!("AutoDuty.Native.Tray"), PCWSTR::null()) {
                            PostMessageW(Some(h), LAUNCH, WPARAM(send_arg() as usize), LPARAM(0))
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
fn registry(protocol: bool, enabled: bool) -> Result<()> {
    let exe = std::env::current_exe().map_err(err)?;
    let run = CURRENT_USER
        .create(r"Software\Microsoft\Windows\CurrentVersion\Run")
        .map_err(err)?;
    if !protocol {
        if enabled {
            run.set_string("AutoDuty", format!("\"{}\" --autostart", exe.display()))
                .map_err(err)?
        } else if run.get_string("AutoDuty").is_ok() {
            run.remove_value("AutoDuty").map_err(err)?
        }
        return Ok(());
    }
    let classes = CURRENT_USER.create(r"Software\Classes").map_err(err)?;
    let cmd = format!("\"{}\" \"%1\"", exe.display());
    if let Ok(key) = classes.open("duty")
        && key
            .open(r"shell\open\command")
            .and_then(|k| k.get_string(""))
            .ok()
            .as_ref()
            != Some(&cmd)
    {
        return Err("duty:// 已由其他程序注册，请先在原程序中关闭".into());
    }
    if enabled {
        let key = classes.create("duty").map_err(err)?;
        key.set_string("", "URL:AutoDuty").map_err(err)?;
        key.set_string("URL Protocol", "").map_err(err)?;
        key.create(r"shell\open\command")
            .and_then(|k| k.set_string("", cmd))
            .map_err(err)?;
    } else if classes.open("duty").is_ok() {
        classes.remove_tree("duty").map_err(err)?
    }
    Ok(())
}
pub fn apply(old: &Config, new: &Config) -> Result<()> {
    let change = old.auto_start != new.auto_start;
    if change {
        registry(false, new.auto_start)?
    }
    if old.register_protocol != new.register_protocol
        && let Err(e) = registry(true, new.register_protocol)
    {
        if change {
            registry(false, old.auto_start)?
        }
        return Err(e);
    }
    Ok(())
}
pub fn pick() -> Result<Option<PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    let mut buf = [0u16; 32768];
    let mut data = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrFilter: w!("Excel 工作簿\0*.xls;*.xlsx\0"),
        lpstrTitle: w!("导入工作表"),
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    unsafe {
        if !GetOpenFileNameW(&mut data).as_bool() {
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
    let h = HWND(HANDLE_ID.load(Ordering::Relaxed) as _);
    let mut data = icon(h);
    data.uFlags = NIF_INFO;
    put(&mut data.szInfoTitle, "AutoDuty");
    put(&mut data.szInfo, text);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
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
                crate::log_file("请求恢复主窗口");
                if let Err(e) = w.show() {
                    crate::log_file(format!("恢复主窗口失败：{e}"));
                    error(&format!("无法恢复主窗口：{e}"));
                    return;
                }
                w.window().set_minimized(false);
                w.invoke_action(crate::Command::Preview);
            });
        }
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            LAUNCH => launch((a.0 == 1).then_some(Source::Protocol)),
            EVENT if b.0 as u32 == WM_LBUTTONUP => launch(None),
            EVENT if b.0 as u32 == WM_RBUTTONUP => {
                if let Ok(menu) = CreatePopupMenu() {
                    let _ = AppendMenuW(menu, MF_STRING, 1, w!("打开 AutoDuty"));
                    let _ = AppendMenuW(menu, MF_STRING, 2, w!("立即发送"));
                    let _ = AppendMenuW(menu, MF_STRING, 3, w!("退出"));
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
                    let _ = DestroyMenu(menu);
                    match cmd {
                        1 => launch(None),
                        2 => {
                            if MessageBoxW(
                                Some(h),
                                w!("按当前排班和已保存模板发送？"),
                                w!("AutoDuty"),
                                MB_YESNO,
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
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon(h));
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(h, msg, a, b),
        }
        LRESULT(0)
    }
}
fn tray() -> Result<isize> {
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
        let h = CreateWindowExW(
            Default::default(),
            class,
            w!("AutoDuty"),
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
        let mut d = icon(h);
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = EVENT;
        d.hIcon = LoadIconW(Some(module), PCWSTR(1 as _))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .map_err(err)?;
        put(&mut d.szTip, "AutoDuty · 值日安排");
        if !Shell_NotifyIconW(NIM_ADD, &d).as_bool() {
            return Err("无法添加系统托盘图标".into());
        }
        Ok(h.0 as isize)
    }
}
pub fn install(s: Arc<Service>, w: Ui) -> Result<bool> {
    let cfg = s.config();
    let _ = APP.set((s, w, tokio::runtime::Handle::current()));
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = tray();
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
    crate::log_file("系统托盘已就绪");
    if send_arg() && cfg.register_protocol {
        launch(Some(Source::Protocol));
        return Ok(true);
    }
    Ok(argument() == "--autostart" && cfg.start_hidden)
}
pub fn tray_ready() -> bool {
    HANDLE_ID.load(Ordering::Relaxed) != 0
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
    if !tray_ready() {
        return;
    }
    let h = HWND(HANDLE_ID.load(Ordering::Relaxed) as _);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &icon(h));
    }
}
