//! Recovery from crashes and hangs. Graphics drivers and other programs' overlays run inside the app,
//! so it can crash or freeze for reasons outside it. A thread that does nothing else waits for that:
//! it writes a crash dump and a log entry, starts a fresh copy of the app on the same video and time,
//! and ends this one. If that fresh copy fails too before it has shown anything, it stops and says so
//! instead of looping.

use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, SystemTime};
use windows::Win32::Foundation::{HANDLE, HMODULE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::Debug::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId, TerminateProcess};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// Where the app was: the video, the time in it, and whether it was playing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Resume {
    pub path: String,
    pub at: f64,
    pub playing: bool,
}

/// Why the app restarted, for the notice.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Cause {
    Crash,
    Hang,
}

impl Cause {
    fn name(self) -> &'static str {
        match self {
            Cause::Crash => "crash",
            Cause::Hang => "hang",
        }
    }
}

/// The switches a restarted app is started with.
#[derive(Debug, PartialEq, Default)]
pub struct Relaunch {
    /// the old app's process, to wait for before starting (it holds the single-instance lock)
    pub wait_pid: Option<u32>,
    /// set when this copy was started by a recovery
    pub cause: Option<Cause>,
    /// where to resume; the path is the usual path argument
    pub at: Option<f64>,
    pub playing: bool,
}

impl Relaunch {
    pub fn parse(args: &[String]) -> Self {
        let val = |name: &str| args.iter().find_map(|a| a.strip_prefix(name));
        Relaunch {
            wait_pid: val("--wait-pid=").and_then(|v| v.parse().ok()),
            cause: match val("--recovered=") {
                Some("crash") => Some(Cause::Crash),
                Some("hang") => Some(Cause::Hang),
                _ => None,
            },
            at: val("--at=").and_then(|v| v.parse().ok()).filter(|t: &f64| t.is_finite() && *t >= 0.0),
            playing: val("--playing=") == Some("1"),
        }
    }

    /// The arguments for restarting: the video (if any) and these switches. Every switch is one
    /// `--name=value` argument, so none can be taken for the path.
    pub fn args(&self, path: Option<&str>) -> Vec<String> {
        let mut a: Vec<String> = path.map(str::to_string).into_iter().collect();
        if let Some(t) = self.at {
            a.push(format!("--at={t:.3}"));
            a.push(format!("--playing={}", u8::from(self.playing)));
        }
        if let Some(pid) = self.wait_pid {
            a.push(format!("--wait-pid={pid}"));
        }
        if let Some(c) = self.cause {
            a.push(format!("--recovered={}", c.name()));
        }
        a
    }
}

/// What a start picks up: where to pick up and why, after a recovery.
#[derive(Serialize, Debug, PartialEq, Default)]
pub struct Recovery {
    pub resume: Option<Resume>,
    pub cause: Option<Cause>,
}

pub struct State {
    /// set when this copy was started by a recovery
    cause: Option<Cause>,
    /// set once the window has shown something
    ready: Mutex<bool>,
    /// where playback is
    last: Mutex<Option<Resume>>,
    /// handed over once
    start: Mutex<Option<Recovery>>,
}

impl State {
    pub fn new(relaunch: &Relaunch, path: Option<String>) -> Self {
        let resume = path.zip(relaunch.at).map(|(path, at)| Resume { path, at, playing: relaunch.playing });
        State {
            cause: relaunch.cause,
            ready: Mutex::new(false),
            last: Mutex::new(None),
            start: Mutex::new(Some(Recovery { resume, cause: relaunch.cause })),
        }
    }

    pub fn app_ready(&self) {
        *lock(&self.ready) = true;
    }

    pub fn note(&self, path: String, at: f64, playing: bool) {
        if at.is_finite() && at >= 0.0 {
            *lock(&self.last) = Some(Resume { path, at, playing });
        }
    }

    /// Whether this copy was started by a recovery.
    pub fn restarted(&self) -> bool {
        self.cause.is_some()
    }

    pub fn last(&self) -> Option<Resume> {
        lock(&self.last).clone()
    }

    /// Where to pick up and why, handed over once.
    pub fn take_recovery(&self) -> Recovery {
        lock(&self.start).take().unwrap_or_default()
    }

    /// Restart, unless this copy was itself a restart that never showed anything: then it would
    /// likely fail the same way again.
    pub fn should_restart(&self) -> bool {
        self.cause.is_none() || *lock(&self.ready)
    }
}

/* ---------- picking up after an update ----------
The installer starts the new version with no arguments, so where playback was is left in a file
that the new version reads and removes as it starts. One older than ten minutes is from an update
that never got as far as starting the new version, and is ignored. */
const AFTER_UPDATE_MAX_AGE: Duration = Duration::from_mins(10);

fn after_update_path() -> PathBuf {
    crash_dir().with_file_name("resume-after-update.json")
}

/// Keeps where playback is, for the version an update is about to install.
pub fn save_for_update(r: &Resume) {
    let _ = std::fs::write(after_update_path(), serde_json::to_vec(r).unwrap_or_default());
}

/// The update didn't start: the saved place shouldn't be picked up later.
pub fn forget_update() {
    let _ = std::fs::remove_file(after_update_path());
}

/// Where to pick up after an update, if this start follows one. The file is removed either way.
pub fn take_after_update() -> Option<Resume> {
    read_after_update(&after_update_path(), SystemTime::now())
}

fn read_after_update(path: &Path, now: SystemTime) -> Option<Resume> {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let data = std::fs::read(path).ok();
    let _ = std::fs::remove_file(path);
    let age = now.duration_since(modified?).unwrap_or_default();
    let r: Resume = serde_json::from_slice(&data?).ok()?;
    (age <= AFTER_UPDATE_MAX_AGE && r.at.is_finite() && r.at >= 0.0 && !r.path.is_empty()).then_some(r)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What's known about a failure.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub kind: &'static str,
    pub reason: Option<&'static str>,
    pub exit_code: Option<i32>,
    pub module: Option<String>,
}

/// One log entry. Lines whose value is unknown are left out.
pub fn entry(when: &str, r: &Report, action: &str, video: Option<&Resume>, dump: Option<&str>) -> String {
    let mut lines = vec![when.to_string(), format!("  kind        {}", r.kind)];
    let mut add = |k: &str, v: Option<String>| {
        if let Some(v) = v.filter(|v| !v.is_empty()) {
            lines.push(format!("  {k:<12}{v}"));
        }
    };
    add("reason", r.reason.map(str::to_string));
    add("exit code", r.exit_code.map(|c| format!("0x{:08X}", c.cast_unsigned())));
    add("module", r.module.clone());
    add("action", Some(action.to_string()));
    add("video", video.map(|v| format!("{} @ {}", v.path, clock(v.at))));
    add("radclip", Some(crate::about::BuildInfo::current().label()));
    add("dump", dump.map(str::to_string));
    lines.join("\n") + "\n"
}

/// 83.4 → "1:23", 3725 → "1:02:05".
fn clock(t: f64) -> String {
    let s = t as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The folder with the crash log and the crash dumps.
pub fn crash_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("RadClip").join("crashes")
}

/// The crash log.
pub fn log_path() -> PathBuf {
    crash_dir().join("crash-log.txt")
}

/// How many crash dumps to keep (each is around 10 MB).
const KEEP_DUMPS: usize = 5;

/// Puts an entry at the top of the log, newest first.
pub fn prepend(path: &Path, entry: &str) -> std::io::Result<()> {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = if old.is_empty() { entry.to_string() } else { format!("{entry}\n{old}") };
    std::fs::write(path, text)
}

/// The newest entry's values, as (name, value) pairs, e.g. ("exit code", "0xC0000005").
pub fn latest_entry(path: &Path) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let (k, v) = l.trim_start().split_once("  ")?;
            Some((k.to_string(), v.trim().to_string()))
        })
        .collect()
}

/// The dump's file name for a log entry's time: "2026-12-07 13:57:50" → "2026-12-07 13-57-50.dmp".
fn dump_name(when: &str) -> String {
    format!("{}.dmp", when.replace(':', "-"))
}

/// Deletes all but the newest few dumps.
fn prune_dumps(dir: &Path) {
    let mut dumps: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dmp")))
        .collect();
    // names are times, so they sort oldest first
    dumps.sort();
    let extra = dumps.len().saturating_sub(KEEP_DUMPS);
    for old in &dumps[..extra] {
        let _ = std::fs::remove_file(old);
    }
}

/// The local time, as the log shows it.
fn now() -> String {
    #[cfg(windows)]
    {
        // SAFETY: GetLocalTime only fills the struct it's given.
        let t = unsafe {
            let mut t = std::mem::zeroed();
            windows_sys::Win32::System::SystemInformation::GetLocalTime(&raw mut t);
            t
        };
        format!("{}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
    }
    #[cfg(not(windows))]
    String::new()
}

/// Opens the crash folder in File Explorer.
pub fn open_folder() -> Result<(), String> {
    let dir = crash_dir();
    if !dir.is_dir() {
        return Err("No crashes logged".into());
    }
    crate::shell::open(dir.as_os_str())
}

/// Waits (up to 10 s) for the app that restarted this one to exit, so this one can take over.
pub fn wait_for(pid: u32) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
        // SAFETY: plain Win32 calls; the handle is closed before returning.
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !h.is_null() {
                WaitForSingleObject(h, 10_000);
                CloseHandle(h);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = pid;
}

/* ---------- noticing a failure ---------- */

static STATE: OnceLock<State> = OnceLock::new();

/// The running app's state.
pub fn state() -> &'static State {
    STATE.get_or_init(|| State::new(&Relaunch::default(), None))
}

/// What went wrong, for the thread that deals with it.
struct Failure {
    report: Report,
    cause: Cause,
    thread: u32,
    info: usize,
}
static FAILED: Mutex<Option<Failure>> = Mutex::new(None);
static SIGNAL: Condvar = Condvar::new();

/// Hands a failure over and stops this thread for good: the app is ended from there.
fn fail(report: Report, cause: Cause, info: usize) -> ! {
    // SAFETY: a plain call.
    let thread = unsafe { GetCurrentThreadId() };
    if let Ok(mut f) = FAILED.try_lock()
        && f.is_none()
    {
        *f = Some(Failure { report, cause, thread, info });
        SIGNAL.notify_all();
    }
    loop {
        std::thread::sleep(Duration::from_mins(1));
    }
}

/// The module a crash happened in, e.g. a driver's DLL.
fn module_at(addr: *const c_void) -> Option<String> {
    // SAFETY: the address is only looked up, never read; b is a live buffer.
    unsafe {
        let mut m = HMODULE::default();
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        GetModuleHandleExW(flags, PCWSTR(addr.cast()), &raw mut m).ok()?;
        let mut b = [0u16; 512];
        let n = GetModuleFileNameW(Some(m), &mut b) as usize;
        Some(String::from_utf16_lossy(&b[..n]))
    }
}

/// Runs on the crashed thread, which may have crashed inside the heap: it allocates nothing, and the
/// module is looked up by the thread that handles it.
unsafe extern "system" fn on_exception(p: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: Windows passes the crash's exception pointers, live while this runs.
    unsafe {
        let code = (*(*p).ExceptionRecord).ExceptionCode.0;
        fail(Report { kind: "CRASH", reason: None, exit_code: Some(code), module: None }, Cause::Crash, p as usize)
    }
}

/// Starts watching for crashes and panics. Call first thing.
pub fn install(relaunch: &Relaunch, path: Option<String>) {
    let _ = STATE.set(State::new(relaunch, path));
    let _ = std::thread::Builder::new().name("recovery".into()).spawn(|| {
        let mut f = FAILED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if let Some(x) = f.take() {
                handle(&x);
            }
            f = SIGNAL.wait(f).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    });
    // SAFETY: the filter is a function that never returns to the crashed code.
    unsafe { SetUnhandledExceptionFilter(Some(on_exception)) };
}

/// Fails on purpose after 4 seconds: `--try=crash` or `--try=panic`.
#[cfg(debug_assertions)]
pub fn rehearse(args: &[String]) {
    let Some(how) = args.iter().find_map(|a| a.strip_prefix("--try=")).map(str::to_string) else { return };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        assert!(how != "panic", "rehearsal");
        // SAFETY: none; crashing is the point.
        unsafe { std::ptr::null_mut::<u8>().wrapping_add(8).write_volatile(1) };
    });
}

/// Restarts after a panic. Set after crash reporting's own hook, which still runs first.
pub fn install_panic_hook() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        before(p);
        let at = p.location().map(|l| format!("{}:{}", l.file(), l.line()));
        fail(Report { kind: "PANIC", reason: None, exit_code: None, module: at }, Cause::Crash, 0);
    }));
}

/// Watches the window: no answer for 15 seconds, twice in a row, is a hang.
pub fn watch(hwnd: isize) {
    let _ = std::thread::Builder::new().name("watchdog".into()).spawn(move || {
        let mut missed = 0;
        loop {
            std::thread::sleep(Duration::from_secs(5));
            // SAFETY: plain calls; a window that's gone just gives an error.
            unsafe {
                let h = HWND(hwnd as _);
                if !IsWindow(Some(h)).as_bool() {
                    return;
                }
                let ok = SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_NORMAL, 15_000, None).0 != 0;
                missed = if ok || IsDebuggerPresent().as_bool() { 0 } else { missed + 1 };
            }
            if missed >= 2 {
                fail(Report { kind: "HANG", ..Report::default() }, Cause::Hang, 0);
            }
        }
    });
}

/// Writes a crash dump of this process.
/// # Safety
/// `info` is 0, or points to the `EXCEPTION_POINTERS` of a crash on this process's `thread`.
unsafe fn write_dump(path: &Path, thread: u32, info: usize) -> bool {
    // SAFETY: info is 0 or the crash's exception pointers, as the caller guarantees; the file lives through the call.
    unsafe {
        let Ok(file) = std::fs::File::create(path) else { return false };
        let x = MINIDUMP_EXCEPTION_INFORMATION { ThreadId: thread, ExceptionPointers: info as _, ClientPointers: false.into() };
        let x = (info != 0).then_some(&raw const x);
        let kind = MiniDumpWithUnloadedModules | MiniDumpWithThreadInfo;
        MiniDumpWriteDump(GetCurrentProcess(), std::process::id(), HANDLE(file.as_raw_handle()), kind, x, None, None).is_ok()
    }
}

/// Logs a failure, then starts the app again at the last position, or gives up, and ends this copy.
fn handle(f: &Failure) {
    let state = state();
    let restart = state.should_restart();
    let last = state.last();
    let when = now();
    let dir = crash_dir();
    let _ = std::fs::create_dir_all(&dir);
    let name = dump_name(&when);
    // writing a dump from inside a crashed process can hang, so it only gets a few seconds
    let (tx, rx) = std::sync::mpsc::channel();
    let (path, thread, info) = (dir.join(&name), f.thread, f.info);
    std::thread::spawn(move || {
        // SAFETY: the failed thread is stopped in `fail`, so its exception record stays put.
        let _ = tx.send(unsafe { write_dump(&path, thread, info) });
    });
    let dump = rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false).then_some(name);
    prune_dumps(&dir);
    let action = if restart { "restart" } else { "stop" };
    let mut report = Report { module: f.report.module.clone(), ..f.report };
    if f.info != 0 {
        // SAFETY: as for the dump, the record stays put while the failed thread waits.
        report.module = unsafe { module_at((*(*(f.info as *const EXCEPTION_POINTERS)).ExceptionRecord).ExceptionAddress) };
    }
    let _ = prepend(&log_path(), &entry(&when, &report, action, last.as_ref(), dump.as_deref()));
    if restart {
        let r = Relaunch {
            wait_pid: Some(std::process::id()),
            cause: Some(f.cause),
            at: last.as_ref().map(|l| l.at),
            playing: last.as_ref().is_some_and(|l| l.playing),
        };
        let _ = std::env::current_exe()
            .and_then(|exe| std::process::Command::new(exe).args(r.args(last.as_ref().map(|l| l.path.as_str()))).spawn());
    } else {
        // SAFETY: plain calls with constant strings.
        let open = unsafe {
            MessageBoxW(
                None,
                w!("RadClip stopped working. Open the crash logs?"),
                w!("RadClip"),
                MB_YESNO | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
            )
        };
        if open == IDYES {
            let _ = open_folder();
        }
    }
    // SAFETY: ends this process; nothing in it can be trusted to shut down cleanly.
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn restart_arguments_round_trip() {
        let r = Relaunch { wait_pid: Some(4242), cause: Some(Cause::Hang), at: Some(83.25), playing: true };
        let a = r.args(Some(r"D:\Clips\a b.mkv"));
        assert_eq!(a, args(&[r"D:\Clips\a b.mkv", "--at=83.250", "--playing=1", "--wait-pid=4242", "--recovered=hang"]));
        let mut full = args(&["RadClip.exe"]);
        full.extend(a);
        assert_eq!(Relaunch::parse(&full), r);
        // the path argument still finds the video, not a switch
        assert_eq!(crate::path_arg(&full).as_deref(), Some(r"D:\Clips\a b.mkv"));
    }

    #[test]
    fn a_normal_start_has_no_switches() {
        assert_eq!(Relaunch::parse(&args(&["RadClip.exe", r"D:\a.mp4"])), Relaunch::default());
        assert_eq!(Relaunch::default().args(None), Vec::<String>::new());
    }

    #[test]
    fn bad_switch_values_are_ignored() {
        let r = Relaunch::parse(&args(&["RadClip.exe", "--at=NaN", "--wait-pid=x", "--recovered=maybe", "--playing=yes"]));
        assert_eq!(r, Relaunch::default());
        assert_eq!(Relaunch::parse(&args(&["RadClip.exe", "--at=-5"])).at, None);
    }

    #[test]
    fn an_update_leaves_where_it_was_for_the_new_version_once() {
        let dir = std::env::temp_dir().join(format!("radclip-after-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("resume-after-update.json");
        let r = Resume { path: r"D:\Clips\match.mp4".into(), at: 83.4, playing: true };
        std::fs::write(&p, serde_json::to_vec(&r).unwrap()).unwrap();
        let now = SystemTime::now();
        assert_eq!(read_after_update(&p, now), Some(r.clone()));
        assert!(!p.exists(), "read once, then removed");
        assert_eq!(read_after_update(&p, now), None);
        // from an update that never started the new version
        std::fs::write(&p, serde_json::to_vec(&r).unwrap()).unwrap();
        assert_eq!(read_after_update(&p, now + Duration::from_secs(3600)), None);
        assert!(!p.exists());
        // damaged
        std::fs::write(&p, b"not json").unwrap();
        assert_eq!(read_after_update(&p, now), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_start_gets_the_resume_point_once() {
        let r = Relaunch { cause: Some(Cause::Crash), at: Some(12.0), playing: true, ..Default::default() };
        let s = State::new(&r, Some("a.mp4".into()));
        let first = s.take_recovery();
        assert_eq!(first.resume, Some(Resume { path: "a.mp4".into(), at: 12.0, playing: true }));
        assert_eq!(first.cause, Some(Cause::Crash));
        assert_eq!(s.take_recovery(), Recovery::default());
        // no video, nothing to resume
        let s = State::new(&Relaunch { at: Some(1.0), ..Default::default() }, None);
        assert_eq!(s.take_recovery().resume, None);
    }

    #[test]
    fn a_restart_that_fails_before_loading_stops() {
        // a normal start always restarts, loaded or not
        assert!(State::new(&Relaunch::default(), None).should_restart());
        // a restarted copy only once its window has shown something
        let s = State::new(&Relaunch { cause: Some(Cause::Crash), ..Default::default() }, None);
        assert!(!s.should_restart());
        s.app_ready();
        assert!(s.should_restart());
    }

    #[test]
    fn positions_keep_the_latest_valid_report() {
        let s = State::new(&Relaunch::default(), None);
        s.note("a.mp4".into(), 5.0, true);
        s.note("b.mp4".into(), 7.5, false);
        s.note("b.mp4".into(), f64::NAN, true);
        assert_eq!(s.last(), Some(Resume { path: "b.mp4".into(), at: 7.5, playing: false }));
    }

    #[test]
    fn log_entries_hold_whats_known() {
        let r = Report {
            kind: "CRASH",
            reason: Some("CRASHED"),
            exit_code: Some(-1_073_741_819),
            module: Some(r"C:\Tools\hooks64.dll".into()),
        };
        let v = Resume { path: r"D:\Clips\match.mp4".into(), at: 83.4, playing: true };
        let e = entry("2026-12-07 13:57:50", &r, "restart", Some(&v), Some("2026-12-07 13-57-50.dmp"));
        let label = crate::about::BuildInfo::current().label();
        let want = [
            "2026-12-07 13:57:50",
            "  kind        CRASH",
            "  reason      CRASHED",
            "  exit code   0xC0000005",
            r"  module      C:\Tools\hooks64.dll",
            "  action      restart",
            r"  video       D:\Clips\match.mp4 @ 1:23",
            &format!("  radclip     {label}"),
            "  dump        2026-12-07 13-57-50.dmp",
        ];
        assert_eq!(e, want.join("\n") + "\n");
        // unknown values are left out
        let bare = entry("t", &Report { kind: "HANG", ..Report::default() }, "stop", None, None);
        assert_eq!(bare, format!("t\n  kind        HANG\n  action      stop\n  radclip     {label}\n"));
    }

    #[test]
    fn the_latest_entry_reads_back() {
        let dir = std::env::temp_dir().join(format!("radclip-test-{}-entry", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = dir.join("crash-log.txt");
        assert_eq!(latest_entry(&log), vec![]);
        let r = Report { kind: "PANIC", exit_code: Some(1), ..Report::default() };
        prepend(&log, &entry("old", &r, "restart", None, None)).unwrap();
        let r = Report { kind: "CRASH", exit_code: Some(-1_073_741_819), ..Report::default() };
        prepend(&log, &entry("new", &r, "restart", None, None)).unwrap();
        let e = latest_entry(&log);
        let get = |k: &str| e.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("kind"), Some("CRASH"));
        assert_eq!(get("exit code"), Some("0xC0000005"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clock_times() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(83.9), "1:23");
        assert_eq!(clock(3725.0), "1:02:05");
    }

    #[test]
    fn the_log_puts_the_newest_first() {
        let dir = std::env::temp_dir().join(format!("radclip-test-{}-log", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = dir.join("crash-log.txt");
        prepend(&log, "one\n").unwrap();
        prepend(&log, "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "two\n\none\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_newest_dumps_are_kept() {
        let dir = std::env::temp_dir().join(format!("radclip-test-{}-dumps", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("crash-log.txt"), "x").unwrap();
        for day in 1..=KEEP_DUMPS + 2 {
            std::fs::write(dir.join(dump_name(&format!("2026-12-{day:02} 10:00:00"))), "dump").unwrap();
        }
        prune_dumps(&dir);
        let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left.len(), KEEP_DUMPS + 1);
        assert_eq!(left[0], "2026-12-03 10-00-00.dmp");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
