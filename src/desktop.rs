use crate::{Ui, deliver, grid::err, ui};
use crate::{argument, send_arg};
use autoduty_core::{Config, Result, Service, Source};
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
use windows_registry::CURRENT_USER;

static HANDLE_ID: AtomicIsize = AtomicIsize::new(0);
static TRAY_READY: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static APP: OnceLock<(Arc<Service>, Ui, tokio::runtime::Handle)> = OnceLock::new();
const EVENT: u32 = WM_APP + 8;
const LAUNCH: u32 = WM_APP + 9;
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
fn registry(protocol: bool, enabled: bool) -> Result<()> {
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
                crate::log_file("请求恢复主窗口");
                if let Err(e) = w.show() {
                    crate::log_file(format!("恢复主窗口失败：{e}"));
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
    if let Err(e) = result {
        crate::log_file(format!("系统托盘不可用：{e}"));
        if let Some((_, w, _)) = APP.get() {
            crate::message(w, "系统托盘不可用，关闭窗口将退出程序");
        }
    } else {
        crate::log_file("系统托盘已就绪");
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
        if TRAY_READY.swap(false, Ordering::AcqRel) {
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon(h));
        }
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}
