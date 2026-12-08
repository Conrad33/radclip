//! How long starting takes, from Windows creating the process to the first frame on screen. Kept in
//! startup.txt in the RadClip folder (the last 50 starts), and shown in Diagnostics.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

static MARKS: Mutex<Vec<(&'static str, f64)>> = Mutex::new(Vec::new());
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

/// Notes when something at startup happened. Does nothing once the first frame is up.
pub fn mark(what: &'static str) {
    if !DONE.load(Ordering::Relaxed) {
        let t = since_start();
        MARKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((what, t));
    }
}

fn path() -> std::path::PathBuf {
    crate::settings::dir().join("startup.txt")
}

/// The first frame is on screen: writes the log line, off the main thread.
pub fn first_frame_shown() {
    mark("shown");
    if DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let marks = std::mem::take(&mut *MARKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    std::thread::spawn(move || {
        let total = marks.last().map_or(0.0, |m| m.1);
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

/// The last start's time and the middle one of those kept, in ms.
pub fn recent() -> Option<(u32, u32, usize)> {
    let s = std::fs::read_to_string(path()).ok()?;
    let v: Vec<u32> = s.lines().filter_map(|l| l.split(' ').next()?.parse().ok()).collect();
    let mut sorted = v.clone();
    sorted.sort_unstable();
    Some((*v.first()?, sorted[sorted.len() / 2], v.len()))
}
