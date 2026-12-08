//! A one-line timing log of each start, to see where the time goes between double-clicking a video
//! and its first frame. Times are milliseconds from when Windows created the process, so loading the
//! exe and its DLLs counts too. Kept in `%LOCALAPPDATA%\RadClip\startup-log.txt`, last 200 starts.
//!
//! Marks come from here (`main`, `setup`) and from the page (`page`, `init`, `opened`, `meta`,
//! `frame`; `empty` when there was nothing to open, `failed` when the video couldn't play). The line
//! is written at the first of `frame`, `empty` or `failed`.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

const KEEP: usize = 200;

struct Log {
    created: SystemTime,
    marks: Vec<(String, u128)>,
    file: Option<String>,
    written: bool,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Log>> {
    LOG.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn log_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("RadClip").join("startup-log.txt")
}

/// When Windows created this process (falls back to now).
#[cfg(windows)]
fn process_created() -> SystemTime {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: GetCurrentProcess returns a pseudo handle that needs no closing; the out pointers are
    // to locals that live for the call.
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &raw mut created, &raw mut exited, &raw mut kernel, &raw mut user) };
    if ok == 0 {
        return SystemTime::now();
    }
    // FILETIME: 100 ns ticks since 1601-01-01
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    let unix = ticks.saturating_sub(116_444_736_000_000_000);
    SystemTime::UNIX_EPOCH + Duration::from_nanos(unix.saturating_mul(100))
}
#[cfg(not(windows))]
fn process_created() -> SystemTime {
    SystemTime::now()
}

/// How long Windows has been running, to tell a start after booting from a warm one.
#[cfg(windows)]
fn uptime() -> Duration {
    // SAFETY: no arguments, no state.
    Duration::from_millis(unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() })
}
#[cfg(not(windows))]
fn uptime() -> Duration {
    Duration::ZERO
}

/// Call first thing in `main`.
pub fn start() {
    let created = process_created();
    *lock() = Some(Log { created, marks: Vec::new(), file: None, written: false });
    mark("main");
}

/// Notes the time of a step. `frame`, `empty` or `failed` ends the log for this start and writes it.
pub fn mark(label: &str) {
    let line = {
        let mut g = lock();
        let Some(log) = g.as_mut() else { return };
        if log.written || log.marks.iter().any(|(l, _)| l == label) {
            return;
        }
        let ms = log.created.elapsed().map_or(0, |d| d.as_millis());
        log.marks.push((label.to_string(), ms));
        if !["frame", "empty", "failed"].contains(&label) {
            return;
        }
        log.written = true;
        line(log)
    };
    std::thread::spawn(move || write(&line));
}

/// The file being opened, for the log: its type and size, never its name.
pub fn file(path: &str) {
    let ext = std::path::Path::new(path).extension().map_or_else(String::new, |e| e.to_string_lossy().to_lowercase());
    let mb = std::fs::metadata(path).map_or(0, |m| m.len() / 1_000_000);
    if let Some(log) = lock().as_mut() {
        if log.file.is_none() {
            log.file = Some(format!("{ext} {mb} MB"));
        }
    }
}

fn line(log: &Log) -> String {
    let marks = log.marks.iter().map(|(l, ms)| format!("{l} {ms}")).collect::<Vec<_>>().join(", ");
    let up = uptime().as_secs();
    let now = crate::recover::now();
    let file = log.file.as_deref().unwrap_or("-");
    format!("{now}  {marks}  | {file} | up {}h{:02}m | {}", up / 3600, (up / 60) % 60, crate::about::BuildInfo::current().label())
}

fn write(line: &str) {
    let path = log_path();
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<&str> = old.lines().collect();
    let skip = (lines.len() + 1).saturating_sub(KEEP);
    lines.drain(..skip);
    if let Ok(mut f) = std::fs::File::create(&path) {
        for l in lines {
            let _ = writeln!(f, "{l}");
        }
        let _ = writeln!(f, "{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_created_is_in_the_recent_past() {
        let age = process_created().elapsed().unwrap_or_default();
        assert!(age < Duration::from_secs(3600), "{age:?}");
    }

    #[test]
    fn line_lists_marks_in_order() {
        let log = Log {
            created: SystemTime::now(),
            marks: vec![("main".into(), 12), ("frame".into(), 480)],
            file: Some("mp4 678 MB".into()),
            written: true,
        };
        let l = line(&log);
        assert!(l.contains("main 12, frame 480  | mp4 678 MB | up "), "{l}");
    }
}
