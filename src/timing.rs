//! How long starting takes, from Windows creating the process to the first frame on screen, and what
//! happened when up to the interface showing too. Kept in startup.txt in the RadClip folder (the last
//! 50 starts), for measuring; Build checks it too.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

static MARKS: Mutex<Vec<(&'static str, f64)>> = Mutex::new(Vec::new());
/// the first frame and the interface have been on screen
static SHOWN: AtomicBool = AtomicBool::new(false);
static INTERFACE: AtomicBool = AtomicBool::new(false);
static DONE: AtomicBool = AtomicBool::new(false);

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
    if !DONE.load(Ordering::Relaxed) {
        let t = since_start();
        MARKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((what, t));
    }
}

fn path() -> std::path::PathBuf {
    crate::settings::dir().join("startup.txt")
}

/// The first frame is on screen.
pub fn first_frame_shown() {
    if !SHOWN.swap(true, Ordering::Relaxed) {
        mark("shown");
        write();
    }
}

/// The interface is on screen, which may be before or after the first frame of video.
pub fn interface_shown() {
    if !INTERFACE.swap(true, Ordering::Relaxed) {
        mark("interface");
        write();
    }
}

/// Once both are on screen, writes the log line, off the main thread. It starts with the time to the
/// first frame, which is what Build checks.
fn write() {
    if !SHOWN.load(Ordering::Relaxed) || !INTERFACE.load(Ordering::Relaxed) || DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let mut marks = std::mem::take(&mut *MARKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    // marks come from more than one thread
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
