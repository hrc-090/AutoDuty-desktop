use crate::{Command, State, Ui, dashboard::deliver, grid::err, ui};
use autoduty_core::{Kind, Result, Schedule, Service, Source};
use chrono::{Local, Timelike};
use notify::Watcher;
use slint::ComponentHandle;
use std::{
    sync::{Arc, mpsc},
    time::Duration,
};

pub fn watch(st: &State, dir: &std::path::Path) -> Result<notify::RecommendedWatcher> {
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
                    w.invoke_action(Command::Preview)
                } else if w.get_page() == crate::calendar::PAGE {
                    w.invoke_action(Command::Calendar)
                } else if [1, 2].contains(&w.get_page()) {
                    w.invoke_action(Command::External)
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

/// Dropping the sender terminates the timer. Wake when notification settings
/// change, including if the user enables them just before the switch minute.
pub fn background(s: Arc<Service>, w: Ui) -> mpsc::Sender<()> {
    let (tx, rx) = mpsc::channel();
    let mut clock = Schedule::new(Local::now().naive_local(), &s.config());
    let rt = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        let mut previous = Local::now().naive_local();
        loop {
            let wait = 60000 - Local::now().timestamp_millis().rem_euclid(60000);
            if let Err(mpsc::RecvTimeoutError::Disconnected) =
                rx.recv_timeout(Duration::from_millis(wait as u64))
            {
                break;
            }
            let now = Local::now().naive_local();
            if clock.tick(now, &s.config()) {
                let service = s.clone();
                let weak = w.clone();
                rt.spawn_blocking(move || deliver(&service, &weak, None, Source::Scheduled));
            }
            if now.date() != previous.date() || now.hour() != previous.hour() {
                ui(&w, |w| {
                    if w.window().is_visible() {
                        match w.get_page() {
                            0 => w.invoke_action(Command::Preview),
                            crate::calendar::PAGE => w.invoke_action(Command::Calendar),
                            _ => {}
                        }
                    }
                });
            }
            previous = now;
        }
    });
    tx
}
