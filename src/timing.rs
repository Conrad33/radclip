//! How long starting takes, from Windows creating the process to the first frame on screen, and what
//! happened when up to the interface showing too. Kept in startup.txt in the RadPlayer folder (the last
//! 50 starts), for measuring; Build checks it too.

use std::io::Write;
use std::sync::Mutex;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// The marks so far, and which of the first frame and the interface are on screen; one lock, as they
/// come from several threads.
struct Log {
    marks: Vec<(&'static str, f64)>,
    shown: bool,
    interface: bool,
    done: bool,
}

static LOG: Mutex<Log> = Mutex::new(Log { marks: Vec::new(), shown: false, interface: false, done: false });

fn log() -> std::sync::MutexGuard<'static, Log> {
    LOG.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Milliseconds since Windows created this process.
pub fn since_start() -> f64 {
    let n = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 1e4;
    let (mut c, mut x) = (FILETIME::default(), [FILETIME::default(); 3]);
    // SAFETY: every out pointer is a live local.
    unsafe {
        let [a, b, d] = &mut x;
        let _ = GetProcessTimes(GetCurrentProcess(), &raw mut c, a, b, d);
        n(GetSystemTimePreciseAsFileTime()) - n(c)
    }
}

/// Notes when something at startup happened. Does nothing once the line is written.
pub fn mark(what: &'static str) {
    let t = since_start();
    let mut l = log();
    if !l.done {
        l.marks.push((what, t));
    }
}

fn path() -> std::path::PathBuf {
    crate::settings::dir().join("startup.txt")
}

/// The first frame is on screen.
pub fn first_frame_shown() {
    shown(true);
}

/// The interface is on screen, which may be with the first frame of video or after it.
pub fn interface_shown() {
    shown(false);
}

/// Once both are on screen, writes the log line, off the main thread. It starts with the time to the
/// first frame, which is what Build checks.
fn shown(frame: bool) {
    let t = since_start();
    let mut l = log();
    let l = &mut *l;
    let seen = if frame { &mut l.shown } else { &mut l.interface };
    if *seen || l.done {
        return;
    }
    *seen = true;
    l.marks.push((if frame { "shown" } else { "interface" }, t));
    if !(l.shown && l.interface) {
        return;
    }
    l.done = true;
    let mut marks = std::mem::take(&mut l.marks);
    marks.sort_by(|a, b| a.1.total_cmp(&b.1));
    std::thread::spawn(move || {
        let total = marks.iter().find(|m| m.0 == "shown").map_or(0.0, |m| m.1);
        let parts: Vec<String> = marks.iter().map(|(k, t)| format!("{k} {t:.0}")).collect();
        let line = format!("{total:.0} ms  ({})", parts.join(", "));
        let old = std::fs::read_to_string(path()).unwrap_or_default();
        let _ = std::fs::create_dir_all(crate::settings::dir());
        if let Ok(mut f) = std::fs::File::create(path()) {
            let _ = writeln!(f, "{line}");
            for l in old.lines().take(49) {
                let _ = writeln!(f, "{l}");
            }
        }
    });
}
