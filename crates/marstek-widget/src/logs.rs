//! The error log and the event log: text files that can be opened from the menu.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    panic,
    path::{Path, PathBuf},
};

use log::{LevelFilter, Log, Metadata, Record};
use marstek_core::{clock::Now, display::Notification};

const MAX_LOG_SIZE: u64 = 512 * 1024;

struct ErrorLog {
    path: PathBuf,
}

impl Log for ErrorLog {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &Record<'_>) {
        let time = Now::current().local.strftime("%Y-%m-%d %H:%M:%S");
        // There is nowhere else to report a failed log.
        let _ = append(&self.path, &format!("{time}  {:<5}  {}", record.level(), record.args()));
    }

    fn flush(&self) {}
}

/// Writes messages of the whole program, crashes included, to a file.
pub fn start(path: &Path) {
    if fs::metadata(path).is_ok_and(|file| file.len() > MAX_LOG_SIZE) {
        let _ = fs::rename(path, path.with_extension("old.log"));
    }
    if log::set_boxed_logger(Box::new(ErrorLog { path: path.to_owned() })).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
    panic::set_hook(Box::new(|details| log::error!("The program has crashed: {details}")));
}

/// Adds a line to the event log.
pub fn write_event(path: &Path, event: &Notification) {
    let time = Now::current().local.strftime("%Y-%m-%d %H:%M:%S");
    let line = format!("{time}  {}. {}", event.title, event.text);
    if let Err(error) = append(path, line.trim_end()) {
        log::warn!("An event was not written to the log: {error}");
    }
}

/// Last lines of a file, empty if there is none.
pub fn last_lines(path: &Path, count: usize) -> String {
    let content = fs::read(path).unwrap_or_default();
    let content = String::from_utf8_lossy(&content);
    let lines: Vec<&str> = content.trim_start_matches('\u{feff}').lines().collect();
    lines[lines.len().saturating_sub(count)..].join("\n")
}

fn append(path: &Path, line: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(format!("{line}\r\n").as_bytes())
}
