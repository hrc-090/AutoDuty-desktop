use std::path::PathBuf;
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
pub fn log_file(message: impl AsRef<str>) {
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
