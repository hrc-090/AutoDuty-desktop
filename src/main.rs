#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();
mod calendar;
mod dashboard;
#[cfg(windows)]
mod desktop;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod desktop;
mod editor;
mod fonts;
mod grid;
mod monitor;
mod review;

use autoduty_core::{Kind, Result, Service};
#[cfg(windows)]
use dashboard::deliver;
use dashboard::{action, configure};
use grid::{Grid, err};
use monitor::{background, watch};
use slint::{ComponentHandle, ModelRc, VecModel, Weak};
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    time::Duration,
};

type Ui = Weak<MainWindow>;
fn ui(w: &Ui, f: impl FnOnce(MainWindow) + Send + 'static) {
    let _ = w.upgrade_in_event_loop(f);
}
fn message(w: &Ui, text: impl Into<String>) {
    let text = text.into();
    ui(w, move |w| w.set_message(text.into()));
}
fn model<T: 'static + Clone>(values: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(values))
}
struct State {
    s: Arc<Service>,
    grid: Option<(Kind, Grid)>,
    review: Option<review::Pending>,
    clock: mpsc::Sender<()>,
    w: Ui,
}
type Job = Box<dyn FnOnce(&mut State) -> Result<()> + Send>;
#[derive(Clone)]
struct Queue(mpsc::Sender<Option<Job>>);
impl Queue {
    fn run(&self, f: impl FnOnce(&mut State) -> Result<()> + Send + 'static) {
        #[cfg(windows)]
        if desktop::exiting() {
            return;
        }
        let _ = self.0.send(Some(Box::new(f)));
    }
}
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

fn data_dir() -> Result<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or("无法确定应用数据目录")?;
    Ok(PathBuf::from(base).join("com.hrc090.autoduty"))
}
fn start() -> Result<()> {
    tracing_subscriber::fmt().with_ansi(false).init();
    let dir = data_dir()?;
    #[cfg(any(windows, target_os = "linux"))]
    let Some(instance) = desktop::instance(&dir)? else {
        return Ok(());
    };
    #[cfg(target_os = "linux")]
    let listener = instance.listener()?;
    #[cfg(any(windows, target_os = "linux"))]
    let _instance = instance;
    let safe = std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == "--software");
    #[cfg(windows)]
    let safe = safe || (std::env::var_os("SLINT_BACKEND").is_none() && desktop::remote_or_basic());
    fonts::install()?;
    if safe {
        slint::BackendSelector::new()
            .backend_name("winit".into())
            .renderer_name("software".into())
            .select()
            .map_err(err)?;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()
        .map_err(err)?;
    let window = MainWindow::new().map_err(err)?;
    window.set_windows_host(cfg!(windows));
    let weak = window.as_weak();
    let (tx, rx) = mpsc::channel::<Option<Job>>();
    let q = Queue(tx);
    #[cfg(windows)]
    desktop::bind_exit(q.clone());
    #[cfg(not(windows))]
    let shutdown = q.clone();
    let jobs = q.clone();
    let w = weak.clone();
    window.on_action(move |cmd| {
        if let Some(w) = w.upgrade() {
            action(&w, &jobs, cmd)
        }
    });
    editor::bind(&window, &q);
    review::bind(&window, &q);
    let w = weak.clone();
    window.window().on_close_requested(move || {
        if let Some(w) = w.upgrade() {
            let p = w.window().position();
            let sz = w.window().size();
            q.run(move |st| {
                st.leave_sheet();
                let path =
                    st.s.workbooks
                        .path(Kind::Duty)
                        .with_file_name("window.json");
                fs_write(&path, [p.x, p.y, sz.width as i32, sz.height as i32])?;
                Ok(())
            });
            w.set_page(0);
            editor::reset(&w);
            w.set_history(ModelRc::default());
            calendar::clear(&w);
            w.set_confirm(Command::Idle);
        }
        #[cfg(windows)]
        if !desktop::tray_ready() || !w.upgrade().is_some_and(|win| win.get_minimize_on_close()) {
            desktop::request_exit();
        }
        slint::CloseRequestResponse::HideWindow
    });
    let handle = runtime.handle().clone();
    let worker = std::thread::spawn(move || -> Result<()> {
        let _guard = handle.enter();
        #[cfg(windows)]
        let migration = autoduty_core::migrate_v1(&dir.with_file_name("AutoDuty"), &dir);
        let s = Arc::new(Service::new(dir.clone())?);
        let mut st = State {
            s: s.clone(),
            grid: None,
            review: None,
            clock: background(s.clone(), weak.clone()),
            w: weak.clone(),
        };
        #[cfg(target_os = "linux")]
        desktop::listen(listener, s.clone(), weak.clone());
        let geometry = std::fs::read(dir.join("window.json"))
            .ok()
            .and_then(|v| serde_json::from_slice::<[i32; 4]>(&v).ok());
        #[cfg(windows)]
        let hidden = desktop::install(s.clone(), weak.clone()).unwrap_or_else(|e| {
            message(&weak, format!("系统托盘不可用，关闭窗口将退出程序。{e}"));
            false
        });
        #[cfg(not(windows))]
        let hidden = false;
        let service = s.clone();
        ui(&weak, move |w| {
            configure(&w, &service);
            if !safe
                && let Some([x, y, a, b]) = geometry
                && a >= 800
                && b >= 560
                && x >= 0
                && y >= 0
            {
                w.window()
                    .set_size(slint::PhysicalSize::new(a as u32, b as u32));
                w.window().set_position(slint::PhysicalPosition::new(x, y));
            }
            if !hidden {
                if let Err(e) = w.show() {
                    #[cfg(windows)]
                    desktop::error(&format!(
                        "无法显示主窗口：{e}。请尝试开始菜单中的软件渲染模式。"
                    ));
                    eprintln!("{e}");
                    let _ = slint::quit_event_loop();
                    return;
                }
                #[cfg(windows)]
                desktop::window_shown(&w, false);
                w.invoke_action(Command::Preview);
            }
            #[cfg(windows)]
            match migration {
                Ok(true) => w.set_message("已迁移旧数据，请检查接收地址和排班".into()),
                Err(e) => w.set_message(e.into()),
                _ => {}
            }
        });
        let _watch = watch(&st, &dir).map_err(|e| message(&weak, e));
        if s.config().auto_update {
            let w = weak.clone();
            handle.spawn_blocking(move || {
                if let Err(e) = dashboard::check(&w) {
                    message(&w, e)
                }
            });
        }

        while let Ok(Some(job)) = rx.recv() {
            if let Err(e) = job(&mut st) {
                // Errors may contain template fields, workbook or clipboard values.
                tracing::warn!("后台操作失败，详细信息已显示在窗口中");
                message(&st.w, e);
            }
        }
        st.leave_sheet();
        Ok(())
    });
    let w = window.as_weak();
    let done = worker.is_finished();
    if done {
        return worker.join().map_err(|_| "初始化失败")?;
    }
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = worker
            .join()
            .unwrap_or_else(|_| Err("工作线程异常退出".into()));
        if let Err(e) = &result {
            message(&w, e.clone());
            let _ = slint::quit_event_loop();
        }
        #[cfg(windows)]
        let saved = result.is_ok();
        let _ = tx.send(result);
        #[cfg(windows)]
        if saved && desktop::exiting() {
            desktop::finish_exit();
        }
    });
    #[cfg(not(windows))]
    window.show().map_err(err)?;
    #[cfg(windows)]
    let event_loop = slint::run_event_loop_until_quit();
    #[cfg(not(windows))]
    slint::run_event_loop().map_err(err)?;
    // A failed or externally stopped event loop must also drain queued edits
    // before the profile lock is released.
    #[cfg(windows)]
    desktop::request_exit();
    #[cfg(not(windows))]
    let _ = shutdown.0.send(None);
    let result = rx.recv().map_err(|_| "后台线程异常退出")?;
    drop(window);
    #[cfg(windows)]
    {
        // Workbook and configuration writes have finished. Network requests
        // must not hold the profile open for their full 12–15 second timeout.
        runtime.shutdown_timeout(Duration::from_millis(750));
        event_loop.map_err(err)?;
    }
    #[cfg(not(windows))]
    runtime.shutdown_timeout(Duration::from_secs(16));
    result
}
fn fs_write(path: &std::path::Path, v: [i32; 4]) -> Result<()> {
    std::fs::write(path, serde_json::to_vec(&v).map_err(err)?).map_err(err)
}
fn main() {
    #[cfg(windows)]
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        desktop::error(&format!(
            "程序发生异常 {location}。请尝试开始菜单中的软件渲染模式。"
        ));
    }));
    if let Err(e) = start() {
        eprintln!("{e}");
        #[cfg(windows)]
        desktop::error(&e);
    }
}
