//! All explicit exits (including a hidden tray-only launch) use the same
//! queue barrier. A native modal dialog can block either the UI or the worker.
use super::{APP, TRAY_THREAD, remove};
use crate::Queue;
use slint::ComponentHandle;
use std::{
    os::windows::io::AsRawHandle,
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::*,
        System::Threading::{GetCurrentThreadId, WaitForSingleObject},
        UI::WindowsAndMessaging::*,
    },
    core::BOOL,
};

static QUEUE: OnceLock<Queue> = OnceLock::new();
static EXITING: AtomicBool = AtomicBool::new(false);

pub(super) static PICKER: AtomicU32 = AtomicU32::new(0);
pub(super) static CONFIRM: AtomicU32 = AtomicU32::new(0);

pub(super) struct DialogGuard(&'static AtomicU32);
impl Drop for DialogGuard {
    fn drop(&mut self) {
        self.0.store(0, Ordering::SeqCst);
    }
}

pub(super) fn native_dialog(slot: &'static AtomicU32) -> Option<DialogGuard> {
    let guard = DialogGuard(slot);
    slot.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
    (!exiting()).then_some(guard)
}

pub fn bind_exit(queue: Queue) {
    let _ = QUEUE.set(queue);
}

pub fn exiting() -> bool {
    EXITING.load(Ordering::SeqCst)
}

pub fn request_exit() {
    if EXITING.swap(true, Ordering::SeqCst) {
        return;
    }
    // Do not wait for the Slint event loop to accept a quit event before
    // flushing edits. The tray window owns a separate Win32 message pump.
    remove();
    if let Some((_, window, _)) = APP.get() {
        let _ = window.upgrade_in_event_loop(|w| {
            let _ = w.hide();
        });
    }
    // Retry in case the picker was between entering its native call and
    // creating its HWND. Never synchronously send a message to another thread.
    for slot in [&PICKER, &CONFIRM] {
        let thread = slot.load(Ordering::SeqCst);
        if thread != 0 {
            let _ = std::thread::Builder::new()
                .name("AutoDuty dialog cancellation".into())
                .spawn(move || {
                    while slot.load(Ordering::SeqCst) == thread {
                        unsafe {
                            let _ = EnumThreadWindows(thread, Some(cancel_dialog), LPARAM(0));
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                });
        }
    }
    if let Some(queue) = QUEUE.get() {
        let _ = queue.0.send(None);
    }
}

unsafe extern "system" fn cancel_dialog(hwnd: HWND, _: LPARAM) -> BOOL {
    unsafe {
        const DIALOG_CLASS: u32 = 32770; // Windows dialog class #32770
        if GetClassLongW(hwnd, GCW_ATOM) == DIALOG_CLASS {
            // File pickers have Cancel. A Yes/No message box ignores WM_CLOSE.
            for id in [IDCANCEL, IDNO] {
                if let Ok(button) = GetDlgItem(Some(hwnd), id.0)
                    && IsWindowVisible(button).as_bool()
                {
                    let _ = PostMessageW(Some(button), BM_CLICK, WPARAM(0), LPARAM(0));
                    return BOOL(1);
                }
            }
            // Modern file pickers may not expose a standard Cancel button.
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    BOOL(1)
}

// Called by the join thread only after the worker has drained and leave_sheet
// has returned. A wedged native render loop must not keep the instance locked.
pub fn finish_exit() {
    // NIM_DELETE and DestroyWindow run on the tray thread. Let it finish
    // before Win32 process teardown, but never block the UI on Explorer.
    if let Some(thread) = TRAY_THREAD.get() {
        unsafe {
            let _ = WaitForSingleObject(HANDLE(thread.as_raw_handle()), 750);
        }
    }
    let _ = slint::quit_event_loop();
    std::thread::sleep(Duration::from_secs(4));
    std::process::exit(0);
}
