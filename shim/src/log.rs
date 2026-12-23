//! Shim log: stderr plus an optional append-only file (--log), each line with a local timestamp.
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::{Mutex, OnceLock};

static FILE: OnceLock<Mutex<File>> = OnceLock::new();

/// Opens the log file (appending) and writes a run header.
pub fn init(path: &std::path::Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
    }
    let f = OpenOptions::new().create(true).append(true).open(path)?;
    let _ = FILE.set(Mutex::new(f));
    line(&format!("===== authsorter-shim {} started (pid {}) =====", env!("CARGO_PKG_VERSION"), std::process::id()));
    Ok(())
}

pub fn line(msg: &str) {
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    eprintln!("[{ts}] {msg}");
    if let Some(f) = FILE.get() {
        if let Ok(mut f) = f.lock() {
            let _ = writeln!(f, "[{ts}] {msg}");
        }
    }
}

/// `log!("...", args)` = format + [`line`].
#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::line(&format!($($t)*)) };
}
