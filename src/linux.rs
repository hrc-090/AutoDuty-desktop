//! Per-user desktop integration. Desktop files belong to one executable, while
//! the lock and local command socket belong to one data directory.
use crate::{Ui, dashboard::deliver, grid::err, ui};
use autoduty_core::{Config, Result, Service, Source};
use slint::ComponentHandle;
use std::{
    env,
    fs::{self, File},
    io::{ErrorKind, Write},
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::UnixDatagram,
    },
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};
use tempfile::NamedTempFile;

const HANDLER: &str = "autoduty-url.desktop";
const SCHEME: &str = "x-scheme-handler/duty";

pub fn notify(text: &str) {
    let _ = Command::new("notify-send")
        .args(["--app-name=AutoDuty", "--", "AutoDuty", text])
        .status();
}

pub struct Instance {
    _lock: File,
    path: PathBuf,
    socket: UnixDatagram,
}
impl Drop for Instance {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Instance {
    pub fn listener(&self) -> Result<UnixDatagram> {
        self.socket.try_clone().map_err(err)
    }
}

pub fn listen(socket: UnixDatagram, service: Arc<Service>, w: Ui) {
    let rt = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        let mut buf = [0; 8];
        while let Ok(n) = socket.recv(&mut buf) {
            match &buf[..n] {
                b"send" if service.config().register_protocol => {
                    let s = service.clone();
                    let weak = w.clone();
                    rt.spawn_blocking(move || deliver(&s, &weak, None, Source::Protocol));
                }
                b"open" => ui(&w, |w| {
                    let _ = w.show();
                    w.window().set_minimized(false);
                    w.window().request_redraw();
                }),
                _ => (),
            }
        }
    });
}

pub fn instance(dir: &Path) -> Result<Option<Instance>> {
    let arg = crate::argument();
    let send = crate::send_arg();
    if !send
        && env::args_os().skip(1).any(|a| {
            a.to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("duty:")
        })
    {
        return Ok(None);
    }
    fs::create_dir_all(dir).map_err(err)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("native.lock"))
        .map_err(err)?;
    // Short paths keep the socket usable even under long home directory names.
    use std::os::fd::AsRawFd;
    let folder = File::open(dir).map_err(err)?;
    let socket_path = PathBuf::from(format!("/proc/self/fd/{}/native.sock", folder.as_raw_fd()));
    for _ in 0..100 {
        match lock.try_lock() {
            Ok(()) => {
                if send {
                    // No running window. Only deliver once, without starting a second clock.
                    let service = Service::new(dir.to_owned())?;
                    if service.config().register_protocol {
                        let result = service
                            .trigger(Source::Protocol)
                            .map(|entry| entry.message)
                            .unwrap_or_else(|e| e);
                        if service.config().desktop_notify {
                            notify(&result);
                        }
                    }
                    return Ok(None);
                }
                if let Ok(meta) = socket_path.symlink_metadata() {
                    if !meta.file_type().is_socket() {
                        return Err("本地通信路径已被占用".into());
                    }
                    fs::remove_file(&socket_path).map_err(err)?;
                }
                let socket = UnixDatagram::bind(&socket_path).map_err(err)?;
                fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))
                    .map_err(err)?;
                return Ok(Some(Instance {
                    _lock: lock,
                    path: dir.join("native.sock"),
                    socket,
                }));
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                if arg == "--autostart" {
                    return Ok(None);
                }
                let sender = UnixDatagram::unbound().map_err(err)?;
                sender.set_nonblocking(true).map_err(err)?;
                if sender
                    .send_to(if send { b"send" } else { b"open" }, &socket_path)
                    .is_ok()
                {
                    return Ok(None);
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => return Err(err(e)),
        }
    }
    Err("程序正在启动，请稍后再试".into())
}

fn xdg_path(key: &str, fallback: &str) -> Result<PathBuf> {
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(fallback))
        })
        .ok_or_else(|| "无法确定桌面设置目录".into())
}

fn desktop_entry(exe: &Path, protocol: bool) -> Result<String> {
    let path = exe
        .to_str()
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or("程序路径包含不支持的字符")?;
    // Desktop Entry string escaping precedes Exec argument unquoting.
    let mut quoted = String::new();
    for c in path.chars() {
        match c {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '$' | '\x60' => {
                quoted.push_str(r"\\");
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    let args = if protocol {
        format!("%u\nNoDisplay=true\nMimeType={SCHEME};")
    } else {
        "--autostart".into()
    };
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=AutoDuty\nTerminal=false\nExec=\"{quoted}\" {args}\n"
    ))
}

// Keep previous handlers in the fallback list, so disabling removes only our ID.
fn mime_defaults(original: &str, enabled: bool) -> Result<String> {
    let newline = if original.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines = original.lines().map(str::to_owned).collect::<Vec<_>>();
    let mut section = None;
    let mut in_defaults = false;
    let mut matching = None;
    for (i, line) in lines.iter().enumerate() {
        if line.trim().starts_with('[') {
            in_defaults = line.trim() == "[Default Applications]";
            if in_defaults && section.replace(i).is_some() {
                return Err("mimeapps.list 含重复的默认应用分组".into());
            }
        } else if in_defaults
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == SCHEME
            && matching.replace((i, value.to_owned())).is_some()
        {
            return Err("mimeapps.list 含重复的 duty 协议设置".into());
        }
    }
    if let Some((i, value)) = matching {
        let mut ids: Vec<_> = value
            .split(';')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .collect();
        if !enabled && !ids.contains(&HANDLER) {
            return Ok(original.into());
        }
        ids.retain(|&v| v != HANDLER);
        if enabled {
            ids.insert(0, HANDLER);
        }
        if ids.is_empty() {
            lines.remove(i);
        } else {
            lines[i] = format!("{SCHEME}={};", ids.join(";"));
        }
    } else if enabled {
        let pos = section.unwrap_or_else(|| {
            lines.push("[Default Applications]".into());
            lines.len() - 1
        });
        lines.insert(pos + 1, format!("{SCHEME}={HANDLER};"));
    } else {
        return Ok(original.into());
    }
    Ok(lines.join(newline) + newline)
}

struct Change {
    path: PathBuf,
    before: Option<String>,
    after: Option<String>,
}
fn read(path: &Path) -> Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Ok(meta) if meta.is_file() => fs::read_to_string(path).map(Some).map_err(err),
        Ok(_) => Err(format!("{} 不是普通文件", path.display())),
        Err(e) => Err(err(e)),
    }
}
impl Change {
    fn entry(path: PathBuf, content: String, enabled: bool) -> Result<Self> {
        let before = read(&path)?;
        if before.as_ref().is_some_and(|old| old != &content) {
            return Err(format!(
                "{} 已由其他程序或其他位置的 AutoDuty 使用",
                path.display()
            ));
        }
        Ok(Self {
            path,
            before,
            after: enabled.then_some(content),
        })
    }
    fn write(&self, reverse: bool) -> Result<()> {
        let (old, new) = if reverse {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        if old == new {
            return Ok(());
        }
        let dir = self.path.parent().ok_or("桌面路径无效")?;
        fs::create_dir_all(dir).map_err(err)?;
        let temp = if let Some(text) = new {
            let mut file = NamedTempFile::new_in(dir).map_err(err)?;
            file.write_all(text.as_bytes())
                .and_then(|_| file.as_file().sync_all())
                .map_err(err)?;
            Some(file)
        } else {
            None
        };
        if read(&self.path)? != *old {
            return Err("桌面配置已在外部更改".into());
        }
        match temp {
            Some(file) if old.is_none() => {
                file.persist_noclobber(&self.path).map_err(err)?;
            }
            Some(file) => {
                file.persist(&self.path).map_err(err)?;
            }
            None => fs::remove_file(&self.path).map_err(err)?,
        }
        Ok(())
    }
}

pub fn apply(old: &Config, new: &Config) -> Result<()> {
    if old.auto_start == new.auto_start && old.register_protocol == new.register_protocol {
        return Ok(());
    }
    let config = xdg_path("XDG_CONFIG_HOME", ".config")?;
    let data = xdg_path("XDG_DATA_HOME", ".local/share")?;
    let exe = env::current_exe().map_err(err)?;
    let mut changes = Vec::new();
    if old.auto_start != new.auto_start {
        changes.push(Change::entry(
            config.join("autostart/autoduty.desktop"),
            desktop_entry(&exe, false)?,
            new.auto_start,
        )?);
    }
    if old.register_protocol != new.register_protocol {
        let enabled = new.register_protocol;
        let entry = Change::entry(
            data.join("applications").join(HANDLER),
            desktop_entry(&exe, true)?,
            enabled,
        )?;
        let path = config.join("mimeapps.list");
        let before = read(&path)?;
        let after = mime_defaults(before.as_deref().unwrap_or_default(), enabled)?;
        let defaults = Change {
            path,
            before,
            after: (!after.is_empty()).then_some(after),
        };
        changes.extend(if enabled {
            [entry, defaults]
        } else {
            [defaults, entry]
        });
    }
    for (i, change) in changes.iter().enumerate() {
        if let Err(e) = change.write(false) {
            let mut error = format!("无法修改桌面设置。{e}");
            for applied in changes[..i].iter().rev() {
                if let Err(reason) = applied.write(true) {
                    error.push_str(&format!("，回滚失败。{reason}"));
                }
            }
            return Err(error);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserve_prior_handlers_and_unrelated_entries() {
        let original = "[Default Applications]\r\nx-scheme-handler/duty=previous.desktop;\r\ntext/plain=edit.desktop;\r\n[Added Associations]\r\nx-scheme-handler/duty=second.desktop;\r\n";
        let active = mime_defaults(original, true).unwrap();
        assert!(active.contains("autoduty-url.desktop;previous.desktop;"));
        assert_eq!(mime_defaults(&active, true).unwrap(), active);
        assert_eq!(mime_defaults(&active, false).unwrap(), original);
        assert_eq!(mime_defaults(original, false).unwrap(), original);
    }
    #[test]
    fn refuse_unowned_desktop_files_and_detect_changed_settings() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join(HANDLER);
        let entry = desktop_entry(Path::new("/opt/值日 表 %/autoduty"), true).unwrap();
        assert!(entry.contains("Exec=\"/opt/值日 表 %%/autoduty\" %u"));
        let change = Change::entry(path.clone(), entry.clone(), true).unwrap();
        change.write(false).unwrap();
        change.write(true).unwrap();
        assert!(!path.exists());
        fs::write(&path, "foreign").unwrap();
        assert!(change.write(false).is_err());
        assert!(Change::entry(path.clone(), entry, false).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "foreign");
    }
}
