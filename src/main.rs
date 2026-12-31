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
mod log;
mod monitor;
mod review;

use autoduty_core::{Kind, Result, Service};
#[cfg(windows)]
use dashboard::deliver;
use dashboard::{action, configure};
use grid::{Grid, err};
use log::log_file;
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
    log_file("启动开始");
    tracing_subscriber::fmt().with_ansi(false).init();
    let dir = data_dir().inspect_err(|e| log_file(format!("数据目录失败：{e}")))?;
    log_file("检查单实例状态");
    #[cfg(any(windows, target_os = "linux"))]
    let Some(instance) = desktop::instance(&dir)? else {
        log_file("已有实例，当前进程退出");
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
    log_file(if safe {
        "请求软件渲染"
    } else {
        "使用默认渲染配置"
    });
    fonts::install()?;
    if safe {
        slint::BackendSelector::new()
            .backend_name("winit".into())
            .renderer_name("software".into())
            .select()
            .map_err(err)?;
    }
    log_file("初始化运行时");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()
        .map_err(err)?;
    log_file("创建 Slint 主窗口");
    let window = MainWindow::new().map_err(|e| {
        log_file(format!("创建主窗口失败：{e}"));
        err(e)
    })?;
    log_file("Slint 主窗口已创建");
    let weak = window.as_weak();
    let (tx, rx) = mpsc::channel::<Option<Job>>();
    let q = Queue(tx);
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
            let _ = slint::quit_event_loop();
        }
        slint::CloseRequestResponse::HideWindow
    });
    let handle = runtime.handle().clone();
    let worker = std::thread::spawn(move || -> Result<()> {
        let _guard = handle.enter();
        #[cfg(windows)]
        let migration = autoduty_core::migrate_v1(&dir.with_file_name("AutoDuty"), &dir);
        log_file("打开业务服务");
        let s = Arc::new(
            Service::new(dir.clone())
                .inspect_err(|e| log_file(format!("打开业务服务失败：{e}")))?,
        );
        log_file("业务服务已打开");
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
            log_file(format!("托盘初始化失败：{e}"));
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
            if hidden {
                log_file("按启动参数隐藏至托盘");
            } else {
                log_file("请求显示主窗口");
                if let Err(e) = w.show() {
                    log_file(format!("显示主窗口失败：{e}"));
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
                log_file("主窗口显示调用成功");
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
            log_file(format!("后台线程失败：{e}"));
            message(&w, e.clone());
            let _ = slint::quit_event_loop();
        }
        let _ = tx.send(result);
    });
    #[cfg(not(windows))]
    window.show().map_err(err)?;
    #[cfg(windows)]
    slint::run_event_loop_until_quit().map_err(err)?;
    #[cfg(not(windows))]
    slint::run_event_loop().map_err(err)?;
    #[cfg(windows)]
    desktop::remove();
    // Even a tray exit can race with a queued edit. Wait for its save before
    // releasing the profile lock or tearing down the runtime.
    // Window callbacks can retain queue senders after Slint stops dispatching.
    // An explicit end marker drains the queue even if the window stays alive.
    let _ = shutdown.0.send(None);
    let result = rx.recv().map_err(|_| "后台线程异常退出")?;
    drop(window);
    runtime.shutdown_timeout(Duration::from_secs(16));
    result
}
fn fs_write(path: &std::path::Path, v: [i32; 4]) -> Result<()> {
    std::fs::write(path, serde_json::to_vec(&v).map_err(err)?).map_err(err)
}
fn main() {
    log_file(concat!("启动 AutoDuty ", env!("CARGO_PKG_VERSION")));
    #[cfg(windows)]
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        log_file(format!("程序异常：{location}"));
        desktop::error(&format!(
            "程序发生异常 {location}。请尝试开始菜单中的软件渲染模式。"
        ));
    }));
    if let Err(e) = start() {
        log_file(format!("启动失败：{e}"));
        eprintln!("{e}");
        #[cfg(windows)]
        desktop::error(&e);
    } else {
        log_file("进程结束");
    }
}
