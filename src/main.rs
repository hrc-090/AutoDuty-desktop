#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
slint::include_modules!();
#[cfg(windows)]
mod desktop;
mod grid;
use autoduty_core::{
    ConfigPatch, Edit, Expected, Kind, Options, Result, Schedule, Service, Source,
};
use chrono::{Days, Local};
use grid::{Grid, err};
use notify::Watcher;
use slint::{ComponentHandle, Model, ModelRc, VecModel, Weak};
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
fn row(number: usize, cells: Vec<String>) -> Row {
    Row {
        number: number as i32,
        cells: model(cells.into_iter().map(Into::into).collect()),
    }
}

struct State {
    s: Arc<Service>,
    grid: Option<(Kind, Grid)>,
    w: Ui,
}
type Job = Box<dyn FnOnce(&mut State) -> Result<()> + Send>;
#[derive(Clone)]
struct Queue(mpsc::Sender<Job>);
impl Queue {
    fn run(&self, f: impl FnOnce(&mut State) -> Result<()> + Send + 'static) {
        let _ = self.0.send(Box::new(f));
    }
}
fn kind(page: i32) -> Kind {
    if page == 2 { Kind::Alias } else { Kind::Duty }
}
impl State {
    fn sheet(&mut self, k: Kind) -> Result<&mut Grid> {
        self.grid
            .as_mut()
            .filter(|(t, _)| *t == k)
            .map(|(_, g)| g)
            .ok_or("请先重载工作表".into())
    }
    fn render(
        &mut self,
        k: Kind,
        start: usize,
        count: usize,
        header: bool,
        selection: Option<(usize, usize)>,
    ) -> Result<()> {
        let g = self.sheet(k)?;
        let total = g.count();
        let data = (start..(start + count).min(total))
            .map(|i| {
                let r = g.number(i);
                (r, g.table.rows[r].clone())
            })
            .collect::<Vec<_>>();
        let columns = header.then(|| (g.table.headers.clone(), g.widths.clone()));
        let selected = selection.map(|(r, c)| {
            (
                r,
                c,
                g.table
                    .rows
                    .get(r)
                    .and_then(|v| v.get(c))
                    .cloned()
                    .unwrap_or_default(),
            )
        });
        ui(&self.w, move |w| {
            if kind(w.get_page()) != k {
                return;
            }
            if let Some((names, widths)) = columns {
                let mut offset = 0;
                w.set_columns(model(
                    names
                        .into_iter()
                        .zip(widths)
                        .map(|(name, size)| {
                            let x = offset;
                            offset += size;
                            Column {
                                name: name.into(),
                                size,
                                offset: x,
                            }
                        })
                        .collect(),
                ));
                w.set_span(offset);
            }
            w.set_total(total as i32);
            w.set_base(start as i32);
            w.set_rows(model(data.into_iter().map(|(i, v)| row(i, v)).collect()));
            if let Some((r, c, value)) = selected {
                w.set_r(r as i32);
                w.set_c(c as i32);
                w.set_cell(value.into());
            }
        });
        Ok(())
    }
    fn dashboard(&self, date: String, template: String) -> Result<()> {
        let now = Local::now().naive_local();
        let today = now.date();
        let cfg = self.s.config();
        let summary = |day: chrono::NaiveDate| -> Result<String> {
            let p = self.s.preview(Some(&day.to_string()), Some(""))?;
            Ok(p.duty_text.or(p.message).unwrap_or_default())
        };
        let a = summary(today)?;
        let b = summary(today + Days::new(1))?;
        let next = today.and_hms_opt(cfg.switch_hour.into(), 0, 0).unwrap();
        let next = if next <= now {
            next + Days::new(1)
        } else {
            next
        };
        let schedule = if !cfg.auto_notify {
            "自动发送已关闭".into()
        } else if cfg.api_url.is_empty() {
            "自动发送暂停 · 请设置接收地址".into()
        } else {
            format!("自动发送运行中   ·   下次 {}", next.format("%m-%d %H:%M"))
        };
        let latest = self
            .s
            .history()?
            .first()
            .map(|e| format!("最近  {}  {}", e.target_date, e.message))
            .unwrap_or_else(|| "暂无发送记录".into());
        let p = self.s.preview(Some(&date), Some(&template));
        ui(&self.w, move |w| {
            w.set_today(a.into());
            w.set_tomorrow(b.into());
            w.set_latest(latest.into());
            w.set_schedule(schedule.into());
            if date != w.get_date().as_str() || template != w.get_template().as_str() {
                return;
            }
            w.set_ready(false);
            match p {
                Ok(p) => {
                    w.set_target(p.target_date.into());
                    w.set_ready(p.duty_text.is_some());
                    w.set_preview(p.duty_text.or(p.message).unwrap_or_default().into());
                }
                Err(e) => {
                    w.set_target("".into());
                    w.set_preview(e.into());
                }
            }
        });
        Ok(())
    }
    fn check(&self) -> Result<()> {
        let val: serde_json::Value = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(err)?
            .get("https://api.github.com/repos/hrc-090/AutoDuty-desktop/releases/latest")
            .header("User-Agent", "AutoDuty")
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json())
            .map_err(err)?;
        message(
            &self.w,
            format!(
                "最新正式版 {}    本机 {}",
                val["tag_name"].as_str().ok_or("未找到版本")?,
                env!("CARGO_PKG_VERSION")
            ),
        );
        Ok(())
    }
}
fn action(w: &MainWindow, q: &Queue, cmd: &str) {
    let page = w.get_page();
    let k = kind(page);
    let (r, c) = (w.get_r() as usize, w.get_c() as usize);
    let start = (-w.get_scroll() / 34.) as usize;
    let count = w.get_count().max(5) as usize;
    let date = w.get_date().to_string();
    let template = w.get_template().to_string();
    let cmd = match (cmd, page) {
        ("page", 0) => "preview",
        ("page", 3) => "history",
        ("page", 4) => return,
        _ => cmd,
    };
    match cmd {
        "quit" => {
            let _ = slint::quit_event_loop();
        }
        "preview" => q.run(move |st| st.dashboard(date, template)),
        "history" => {
            let filter = w.get_filter();
            q.run(move |st| {
                let rows =
                    st.s.history()?
                        .into_iter()
                        .filter(|e| filter == 0 || e.success == (filter == 1))
                        .map(|e| {
                            let time = e
                                .time
                                .and_then(chrono::DateTime::from_timestamp_millis)
                                .map(|d| d.with_timezone(&Local).format("%m-%d %H:%M").to_string())
                                .unwrap_or_default();
                            let src = match e.source {
                                Source::Manual => "手动",
                                Source::Scheduled => "定时",
                                Source::Protocol => "协议",
                                Source::Tray => "托盘",
                            };
                            format!("{time}    {src}    {}    {}", e.target_date, e.message)
                        })
                        .collect::<Vec<_>>();
                ui(&st.w, move |w| {
                    w.set_history(model(rows.into_iter().map(Into::into).collect()))
                });
                Ok(())
            });
        }
        "settings" | "template" => {
            let patch = if cmd == "template" {
                ConfigPatch {
                    duty_template: Some(template.clone()),
                    ..Default::default()
                }
            } else {
                let Ok(hour) = w.get_hour().parse() else {
                    w.set_message("请输入 0 到 23 的整点".into());
                    return;
                };
                ConfigPatch {
                    api_url: Some(w.get_url().to_string()),
                    switch_hour: Some(hour),
                    auto_notify: Some(w.get_automatic()),
                    auto_start: Some(w.get_startup()),
                    start_hidden: Some(w.get_hidden()),
                    register_protocol: Some(w.get_protocol()),
                    auto_update: Some(w.get_updates()),
                    theme: Some(["system", "light", "dark"][w.get_theme() as usize].into()),
                    ..Default::default()
                }
            };
            q.run(move |st| {
                #[cfg(windows)]
                st.s.set_config_with(patch, desktop::apply)?;
                #[cfg(not(windows))]
                st.s.set_config(patch)?;
                message(&st.w, "已保存");
                st.dashboard(date, template)
            });
        }
        "send" => {
            if !w.get_ready() || !w.get_question().ends_with(w.get_preview().as_str()) {
                w.set_message("预览发生变化，请重新确认".into());
                return;
            }
            w.set_ready(false);
            let opts = Options {
                expected: Expected {
                    target_date: w.get_target().to_string(),
                    duty_text: w.get_preview().to_string(),
                },
                manual_date: Some(date),
                template: Some(template),
            };
            q.run(move |st| {
                let s = st.s.clone();
                let w = st.w.clone();
                tokio::task::spawn_blocking(move || deliver(&s, &w, Some(opts), Source::Manual));
                Ok(())
            });
        }
        "update" => q.run(|st| st.check()),
        "download" => q.run(|_| {
            open::that("https://github.com/hrc-090/AutoDuty-desktop/releases/latest").map_err(err)
        }),
        "external" => q.run(move |st| {
            let version = st.s.workbooks.version(k)?;
            if st.sheet(k)?.version != version {
                message(&st.w, "表格已在外部修改，保存将被阻止。请核对草稿后重载。")
            }
            Ok(())
        }),
        "open" => q.run(move |st| open::that(st.s.workbooks.path(k)).map_err(err)),
        "page" | "reload" => {
            w.set_rows(ModelRc::default());
            w.set_columns(ModelRc::default());
            w.set_scroll(0.);
            w.set_query("".into());
            let discard = cmd == "reload";
            q.run(move |st| {
                st.grid = None;
                let (g, msg) = Grid::load(&st.s, k, discard)?;
                st.grid = Some((k, g));
                message(&st.w, msg);
                st.render(k, 0, count, true, Some((0, 0)))
            });
        }
        "save" | "import" | "assign" | "fill" => {
            let days = w.get_days().to_string();
            let cmd = cmd.to_owned();
            q.run(move |st| {
                let s = st.s.clone();
                let g = st.sheet(k)?;
                let edit = match cmd.as_str() {
                    "assign" => Some(Edit::Assign {
                        weekdays: days
                            .chars()
                            .map(|d| d.to_digit(10).unwrap_or(0) as u8)
                            .collect(),
                    }),
                    "fill" => Some(Edit::Fill),
                    "import" => {
                        #[cfg(windows)]
                        {
                            let Some(path) = desktop::pick()? else {
                                return Ok(());
                            };
                            Some(Edit::Import(path))
                        }
                        #[cfg(not(windows))]
                        {
                            return Err("请在 Windows 上使用文件选择器".into());
                        }
                    }
                    _ => None,
                };
                if matches!(cmd.as_str(), "assign" | "fill") {
                    g.save(&s, k, None)?;
                }
                let result = g.save(&s, k, edit);
                ui(&st.w, |w| {
                    w.set_scroll(0.);
                    w.set_query("".into());
                });
                st.render(k, 0, count, true, Some((0, 0)))?;
                message(&st.w, result?);
                Ok(())
            });
        }
        _ => {
            let value = match cmd {
                "find" => w.get_query(),
                "copy" => w.get_extent(),
                _ => w.get_cell(),
            }
            .to_string();
            let cmd = cmd.to_owned();
            q.run(move |st| {
                let g = st.sheet(k)?;
                if cmd == "up" || cmd == "down" {
                    if g.count() == 0 {
                        return Ok(());
                    }
                    let pos = g
                        .index
                        .as_ref()
                        .and_then(|v| v.iter().position(|&x| x == r))
                        .unwrap_or(r);
                    let pos = if cmd == "up" {
                        pos.saturating_sub(1)
                    } else {
                        (pos + 1).min(g.count() - 1)
                    };
                    let idx = g.number(pos);
                    let val = g.table.rows[idx][c].clone();
                    ui(&st.w, move |w| {
                        w.set_r(idx as i32);
                        w.set_cell(val.into());
                        if pos < start || pos + 6 >= start + count {
                            w.set_scroll(-(pos as f32) * 34.);
                        }
                    });
                    return Ok(());
                }
                if g.count() == 0
                    && matches!(cmd.as_str(), "edit" | "delete" | "paste")
                    && g.index.is_some()
                {
                    return Err("请先清除筛选".into());
                }
                let pos = g.command(&cmd, r, c, &value)?;
                if cmd == "edit" {
                    let cells = g.table.rows[r].clone();
                    ui(&st.w, move |w| {
                        if kind(w.get_page()) == k {
                            let rows = w.get_rows();
                            if let Some(i) = (0..rows.row_count())
                                .find(|&i| rows.row_data(i).is_some_and(|x| x.number == r as i32))
                            {
                                rows.set_row_data(i, row(r, cells));
                            }
                        }
                    });
                    return Ok(());
                }
                if cmd == "copy" {
                    message(&st.w, "已复制");
                    return Ok(());
                }
                let first = if cmd == "find" {
                    0
                } else if cmd == "add" {
                    pos.saturating_sub(count.saturating_sub(7))
                } else {
                    start.min(g.count().saturating_sub(1))
                };
                let reset = g.index.is_none();
                ui(&st.w, move |w| {
                    if reset {
                        w.set_query("".into());
                    }
                    w.set_scroll(-(first as f32) * 34.);
                });
                st.render(k, first, count, false, Some((pos, c)))
            });
        }
    }
}
fn deliver(s: &Service, w: &Ui, options: Option<Options>, source: Source) {
    let text = match options {
        Some(o) => s.execute(o),
        None => s.trigger(source),
    }
    .map(|e| e.message)
    .unwrap_or_else(|e| e);
    #[cfg(windows)]
    desktop::notify(&text);
    message(w, text);
    ui(w, |w| w.invoke_action("preview".into()));
}
fn data_dir() -> Result<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or("无法确定应用数据目录")?;
    Ok(PathBuf::from(base).join("com.hrc090.autoduty"))
}
fn configure(w: &MainWindow, s: &Service) {
    let cfg = s.config();
    w.set_url(cfg.api_url.into());
    w.set_hour(cfg.switch_hour.to_string().into());
    w.set_template(cfg.duty_template.into());
    w.set_theme(match cfg.theme.as_str() {
        "light" => 1,
        "dark" => 2,
        _ => 0,
    });
    w.set_automatic(cfg.auto_notify);
    w.set_startup(cfg.auto_start);
    w.set_hidden(cfg.start_hidden);
    w.set_updates(cfg.auto_update);
    w.set_protocol(cfg.register_protocol);
}
fn watch(st: &State, dir: &std::path::Path) -> Result<notify::RecommendedWatcher> {
    let w = st.w.clone();
    let files = [
        st.s.workbooks.path(Kind::Duty),
        st.s.workbooks.path(Kind::Alias),
    ];
    let mut watcher = notify::recommended_watcher(move |ev: notify::Result<notify::Event>| {
        if let Ok(e) = ev
            && !e.kind.is_access()
            && e.paths.iter().any(|p| files.contains(p))
        {
            ui(&w, |w| {
                w.set_ready(false);
                if w.get_page() == 0 {
                    w.invoke_action("preview".into())
                } else if [1, 2].contains(&w.get_page()) {
                    w.invoke_action("external".into())
                }
            });
        }
    })
    .map_err(err)?;
    watcher
        .watch(dir, notify::RecursiveMode::NonRecursive)
        .map_err(err)?;
    Ok(watcher)
}
fn background(s: Arc<Service>, w: Ui) {
    let mut clock = Schedule::new(Local::now().naive_local(), &s.config());
    let mut date = Local::now().date_naive();
    loop {
        let now = Local::now().naive_local();
        let cfg = s.config();
        if clock.tick(now, &cfg) {
            deliver(&s, &w, None, Source::Scheduled);
        }
        if now.date() != date || now.time().format("%M").to_string() == "00" {
            date = now.date();
            ui(&w, |w| {
                if w.window().is_visible() {
                    w.invoke_action("preview".into())
                }
            });
        }
        let wait = 60000 - Local::now().timestamp_millis().rem_euclid(60000);
        std::thread::sleep(Duration::from_millis(wait as u64));
    }
}
fn desktop_log_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        use windows::Win32::UI::Shell::{CSIDL_DESKTOPDIRECTORY, SHGetFolderPathW};
        let mut buf = [0u16; 260];
        // Resolve the shell desktop, including OneDrive and redirected profiles.
        if unsafe { SHGetFolderPathW(None, CSIDL_DESKTOPDIRECTORY as i32, None, 0, &mut buf) }
            .is_ok()
            && let Some(n) = buf.iter().position(|&v| v == 0)
            && n > 0
        {
            return Some(
                PathBuf::from(std::ffi::OsString::from_wide(&buf[..n])).join("AutoDuty.log"),
            );
        }
    }
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(|home| PathBuf::from(home).join("Desktop").join("AutoDuty.log"))
}

fn append_log(path: &std::path::Path, message: &str) -> std::io::Result<()> {
    use std::io::Write;
    let line = format!(
        "{} [{}] {}\r\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"),
        std::process::id(),
        message.replace(['\r', '\n'], " ")
    );
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}
fn log_file(message: impl AsRef<str>) {
    static PATH: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    if let Some(path) = PATH.get_or_init(desktop_log_path) {
        let _ = append_log(path, message.as_ref());
    }
}
#[test]
fn desktop_log_appends_utf8_to_one_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("AutoDuty.log");
    append_log(&path, "启动").unwrap();
    append_log(&path, "主窗口\n显示").unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert!(text.lines().next().unwrap().ends_with("启动"));
    assert!(text.ends_with("主窗口 显示\r\n"));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}
fn start() -> Result<()> {
    log_file("启动开始");
    tracing_subscriber::fmt().with_ansi(false).init();
    let dir = data_dir().inspect_err(|e| log_file(format!("数据目录失败：{e}")))?;
    log_file("检查单实例状态");
    #[cfg(windows)]
    let instance = desktop::instance(&dir)?;
    #[cfg(windows)]
    if instance.is_none() {
        log_file("已有实例，当前进程退出");
        return Ok(());
    }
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
    let (tx, rx) = mpsc::channel::<Job>();
    let q = Queue(tx);
    let jobs = q.clone();
    let w = weak.clone();
    window.on_action(move |cmd| {
        if let Some(w) = w.upgrade() {
            action(&w, &jobs, &cmd)
        }
    });
    let jobs = q.clone();
    let w = weak.clone();
    window.on_view(move |first, num| {
        if let Some(w) = w.upgrade()
            && [1, 2].contains(&w.get_page())
        {
            let k = kind(w.get_page());
            jobs.run(move |st| {
                if st.grid.is_some() {
                    st.render(k, first.max(0) as usize, num.max(1) as usize, false, None)?
                }
                Ok(())
            })
        }
    });
    let jobs = q.clone();
    let w = weak.clone();
    window.on_resize(move |col, size| {
        if let Some(w) = w.upgrade() {
            let k = kind(w.get_page());
            let first = w.get_base();
            let count = w.get_count();
            jobs.run(move |st| {
                if let Some(v) = st.sheet(k)?.widths.get_mut(col as usize) {
                    *v = size.clamp(65, 600);
                }
                st.render(k, first as usize, count as usize, true, None)
            })
        }
    });
    let w = weak.clone();
    window.window().on_close_requested(move || {
        if let Some(w) = w.upgrade() {
            let p = w.window().position();
            let sz = w.window().size();
            q.run(move |st| {
                let path =
                    st.s.workbooks
                        .path(Kind::Duty)
                        .with_file_name("window.json");
                fs_write(&path, [p.x, p.y, sz.width as i32, sz.height as i32])?;
                st.grid = None;
                Ok(())
            });
            w.set_page(0);
            w.set_rows(ModelRc::default());
            w.set_history(ModelRc::default());
            w.set_confirm("".into());
        }
        #[cfg(windows)]
        if !desktop::tray_ready() {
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
            w: weak.clone(),
        };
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
                log_file("主窗口显示调用成功");
                w.invoke_action("preview".into());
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
            let service = s.clone();
            handle.spawn_blocking(move || {
                let st = State {
                    s: service,
                    grid: None,
                    w,
                };
                if let Err(e) = st.check() {
                    message(&st.w, e)
                }
            });
        }
        std::thread::spawn(move || background(s, weak));
        for job in rx {
            if let Err(e) = job(&mut st) {
                tracing::warn!("{}", e);
                message(&st.w, e);
            }
        }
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
    drop(window);
    runtime.shutdown_timeout(Duration::from_secs(16));
    rx.recv_timeout(Duration::from_secs(2)).unwrap_or(Ok(()))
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
