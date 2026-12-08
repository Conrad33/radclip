//! Recovery when WebView2 fails. Its processes can crash or hang for reasons outside the app (a
//! driver, or another program loading itself into the app), leaving the window black or frozen.
//! When the page's process or WebView2's browser process crashes or hangs, the app starts a fresh
//! copy of itself on the same video and time, and closes. If that fresh copy fails too before its
//! page has loaded, it stops and says so instead of looping.
//!
//! Each failure is added to a plain text log, with WebView2's own values for it, in a folder that
//! also holds a copy of WebView2's crash dump for each crash, named after the log entry's time.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// Where the page was: the video, the time in it, and whether it was playing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Resume {
    pub path: String,
    pub at: f64,
    pub playing: bool,
}

/// Why the app restarted, for the page's notice.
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

/// What the page gets when it starts: where to pick up and why, after a recovery.
#[derive(Serialize, Debug, PartialEq, Default)]
pub struct Recovery {
    pub resume: Option<Resume>,
    pub cause: Option<Cause>,
}

pub struct State {
    /// set when this copy was started by a recovery
    cause: Option<Cause>,
    /// set once the page has loaded
    ready: Mutex<bool>,
    /// the page's latest position report
    last: Mutex<Option<Resume>>,
    /// for the page, once
    start: Mutex<Option<Recovery>>,
    /// when this copy started: older dumps belong to an earlier copy's crash
    started: SystemTime,
}

impl State {
    pub fn new(relaunch: &Relaunch, path: Option<String>) -> Self {
        let resume = path.zip(relaunch.at).map(|(path, at)| Resume { path, at, playing: relaunch.playing });
        State {
            cause: relaunch.cause,
            ready: Mutex::new(false),
            last: Mutex::new(None),
            start: Mutex::new(Some(Recovery { resume, cause: relaunch.cause })),
            started: SystemTime::now(),
        }
    }

    pub fn page_ready(&self) {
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

    /// Where to pick up and why, handed to the page once.
    pub fn take_recovery(&self) -> Recovery {
        lock(&self.start).take().unwrap_or_default()
    }

    /// Restart, unless this copy was itself a restart whose page never loaded: then it would
    /// likely fail the same way again.
    pub fn should_restart(&self) -> bool {
        self.cause.is_none() || *lock(&self.ready)
    }
}

/* ---------- picking up after an update ----------
The installer starts the new version with no arguments, so where the page was is left in a file
that the new version reads and removes as it starts. One older than ten minutes is from an update
that never got as far as starting the new version, and is ignored. */
const AFTER_UPDATE_MAX_AGE: Duration = Duration::from_secs(600);

fn after_update_path() -> PathBuf {
    crash_dir().with_file_name("resume-after-update.json")
}

/// Keeps where the page is, for the version an update is about to install.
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

/// What WebView2 reported about a failure, with its own names.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub kind: &'static str,
    pub reason: Option<&'static str>,
    pub exit_code: Option<i32>,
    pub module: Option<String>,
}

/// One log entry. Lines whose value is unknown are left out.
pub fn entry(when: &str, r: &Report, action: &str, video: Option<&Resume>, webview: Option<&str>, dump: Option<&str>) -> String {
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
    add("webview2", webview.map(str::to_string));
    add("dump", dump.map(str::to_string));
    lines.join("\n") + "\n"
}

/// 83.4 → "1:23", 3725 → "1:02:05".
fn clock(t: f64) -> String {
    let s = t as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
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

/// Where WebView2 writes its crash dumps for this app (the folder appears with the first one).
fn dump_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    Some(tauri::Manager::path(app).app_local_data_dir().ok()?.join("EBWebView").join("Crashpad").join("reports"))
}

/// The newest dump in a folder written since a time.
fn new_dump(dir: &Path, since: SystemTime) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("dmp")))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(t, _)| *t >= since)
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

/// The dump's file name for a log entry's time: "2026-12-07 13:57:50" → "2026-12-07 13-57-50.dmp".
fn dump_name(when: &str) -> String {
    format!("{}.dmp", when.replace(':', "-"))
}

/// Copies a dump into the crash folder under the entry's name, then deletes all but the newest
/// few there. Returns the copy's name.
fn keep_dump(dump: &Path, dir: &Path, when: &str) -> Option<String> {
    let name = dump_name(when);
    std::fs::create_dir_all(dir).ok()?;
    std::fs::copy(dump, dir.join(&name)).ok()?;
    let mut dumps: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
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
    Some(name)
}

/// The dump WebView2 writes for a crash that just happened. It is usually there by the time the
/// failure is reported, but give it a moment. A hang has none. Only dumps from the last few
/// seconds count, and none from before this copy started (a restart's would be the last crash's).
fn wait_for_dump(dir: Option<&Path>, cause: Cause, started: SystemTime) -> Option<PathBuf> {
    let dir = dir?;
    let since = started.max(SystemTime::now() - Duration::from_secs(10));
    let tries = if cause == Cause::Crash { 20 } else { 1 };
    for i in 0..tries {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
        if let Some(d) = new_dump(dir, since) {
            return Some(d);
        }
    }
    None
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
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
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

/// Logs a failure, then restarts the app at the page's last position, or gives up.
fn handle(app: &tauri::AppHandle, report: &Report, cause: Cause) {
    let state = tauri::Manager::state::<State>(app);
    let restart = state.should_restart();
    let last = state.last();
    let when = now();
    let dump = wait_for_dump(dump_dir(app).as_deref(), cause, state.started).and_then(|d| keep_dump(&d, &crash_dir(), &when));
    let text = entry(
        &when,
        report,
        if restart { "restart" } else { "stop" },
        last.as_ref(),
        tauri::webview_version().ok().as_deref(),
        dump.as_deref(),
    );
    let _ = prepend(&log_path(), &text);
    if !restart {
        give_up(app);
        return;
    }
    let r = Relaunch {
        wait_pid: Some(std::process::id()),
        cause: Some(cause),
        at: last.as_ref().map(|l| l.at),
        playing: last.as_ref().is_some_and(|l| l.playing),
    };
    let started = std::env::current_exe()
        .and_then(|exe| std::process::Command::new(exe).args(r.args(last.as_ref().map(|l| l.path.as_str()))).spawn());
    if started.is_ok() {
        app.exit(0);
    }
}

/// Says the app stopped working, then closes it.
fn give_up(app: &tauri::AppHandle) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    let app2 = app.clone();
    app.dialog()
        .message("RadClip stopped working.")
        .title("RadClip")
        .kind(MessageDialogKind::Error)
        .buttons(MessageDialogButtons::OkCancelCustom("Open crash logs".into(), "OK".into()))
        .show(move |open| {
            if open {
                let _ = open_folder();
            }
            app2.exit(1);
        });
}

/// Watches WebView2's processes for the page or browser process crashing or hanging.
#[cfg(windows)]
pub fn watch(app: &tauri::AppHandle, window: &tauri::WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2ProcessFailedEventArgs, ICoreWebView2ProcessFailedEventArgs2, ICoreWebView2ProcessFailedEventArgs3,
        COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED, COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
        COREWEBVIEW2_PROCESS_FAILED_REASON, COREWEBVIEW2_PROCESS_FAILED_REASON_CRASHED, COREWEBVIEW2_PROCESS_FAILED_REASON_LAUNCH_FAILED,
        COREWEBVIEW2_PROCESS_FAILED_REASON_OUT_OF_MEMORY, COREWEBVIEW2_PROCESS_FAILED_REASON_PROFILE_DELETED,
        COREWEBVIEW2_PROCESS_FAILED_REASON_TERMINATED, COREWEBVIEW2_PROCESS_FAILED_REASON_UNEXPECTED,
        COREWEBVIEW2_PROCESS_FAILED_REASON_UNRESPONSIVE,
    };
    use windows_core::Interface;

    fn report(kind: &'static str, args: &ICoreWebView2ProcessFailedEventArgs) -> Report {
        let mut r = Report { kind, ..Report::default() };
        // SAFETY: COM calls on the event's own arguments, on the thread that raised it; the module
        // path's memory is freed by CoTaskMemPWSTR.
        unsafe {
            if let Ok(a) = args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
                let mut reason = COREWEBVIEW2_PROCESS_FAILED_REASON::default();
                if a.Reason(&raw mut reason).is_ok() {
                    r.reason = match reason {
                        COREWEBVIEW2_PROCESS_FAILED_REASON_UNEXPECTED => Some("UNEXPECTED"),
                        COREWEBVIEW2_PROCESS_FAILED_REASON_UNRESPONSIVE => Some("UNRESPONSIVE"),
                        COREWEBVIEW2_PROCESS_FAILED_REASON_TERMINATED => Some("TERMINATED"),
                        COREWEBVIEW2_PROCESS_FAILED_REASON_CRASHED => Some("CRASHED"),
                        COREWEBVIEW2_PROCESS_FAILED_REASON_LAUNCH_FAILED => Some("LAUNCH_FAILED"),
                        COREWEBVIEW2_PROCESS_FAILED_REASON_OUT_OF_MEMORY => Some("OUT_OF_MEMORY"),
                        COREWEBVIEW2_PROCESS_FAILED_REASON_PROFILE_DELETED => Some("PROFILE_DELETED"),
                        _ => None,
                    };
                }
                let mut code = 0i32;
                if a.ExitCode(&raw mut code).is_ok() {
                    r.exit_code = Some(code);
                }
            }
            if let Ok(a) = args.cast::<ICoreWebView2ProcessFailedEventArgs3>() {
                let mut p = windows_core::PWSTR::null();
                if a.FailureSourceModulePath(&raw mut p).is_ok() {
                    r.module = Some(webview2_com::CoTaskMemPWSTR::from(p).to_string());
                }
            }
        }
        r
    }

    let app = app.clone();
    let _ = window.with_webview(move |wv| {
        let handler = webview2_com::ProcessFailedEventHandler::create(Box::new(
            move |_: Option<ICoreWebView2>, args: Option<ICoreWebView2ProcessFailedEventArgs>| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                // SAFETY: a COM call on the event's own arguments, on the thread that raised it.
                unsafe { args.ProcessFailedKind(&raw mut kind)? };
                let (name, cause) = match kind {
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => ("RENDER_PROCESS_EXITED", Cause::Crash),
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => ("RENDER_PROCESS_UNRESPONSIVE", Cause::Hang),
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => ("BROWSER_PROCESS_EXITED", Cause::Crash),
                    // other processes (graphics, utilities, frames) are restarted by WebView2 itself
                    _ => return Ok(()),
                };
                handle(&app, &report(name, &args), cause);
                Ok(())
            },
        ));
        let mut token = 0i64;
        // SAFETY: COM calls on the window's own WebView2 controller, on its UI thread.
        unsafe {
            if let Ok(core) = wv.controller().CoreWebView2() {
                let _ = core.add_ProcessFailed(&handler, &raw mut token);
            }
        }
    });
}
#[cfg(not(windows))]
pub fn watch(_: &tauri::AppHandle, _: &tauri::WebviewWindow) {}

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
    fn an_update_leaves_where_the_page_was_for_the_new_version_once() {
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
    fn the_page_gets_the_resume_point_once() {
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
        // a restarted copy only once its page has loaded
        let s = State::new(&Relaunch { cause: Some(Cause::Crash), ..Default::default() }, None);
        assert!(!s.should_restart());
        s.page_ready();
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
    fn log_entries_hold_webview2s_values() {
        let r = Report {
            kind: "BROWSER_PROCESS_EXITED",
            reason: Some("CRASHED"),
            exit_code: Some(-1_073_741_819),
            module: Some(r"C:\Tools\hooks64.dll".into()),
        };
        let v = Resume { path: r"D:\Clips\match.mp4".into(), at: 83.4, playing: true };
        let e = entry("2026-12-07 13:57:50", &r, "restart", Some(&v), Some("158.0.4370.61"), Some("2026-12-07 13-57-50.dmp"));
        let label = crate::about::BuildInfo::current().label();
        let want = [
            "2026-12-07 13:57:50",
            "  kind        BROWSER_PROCESS_EXITED",
            "  reason      CRASHED",
            "  exit code   0xC0000005",
            r"  module      C:\Tools\hooks64.dll",
            "  action      restart",
            r"  video       D:\Clips\match.mp4 @ 1:23",
            &format!("  radclip     {label}"),
            "  webview2    158.0.4370.61",
            "  dump        2026-12-07 13-57-50.dmp",
        ];
        assert_eq!(e, want.join("\n") + "\n");
        // unknown values are left out
        let bare = entry("t", &Report { kind: "RENDER_PROCESS_UNRESPONSIVE", ..Report::default() }, "stop", None, None, None);
        assert_eq!(bare, format!("t\n  kind        RENDER_PROCESS_UNRESPONSIVE\n  action      stop\n  radclip     {label}\n"));
    }

    #[test]
    fn the_latest_entry_reads_back() {
        let dir = std::env::temp_dir().join(format!("radclip-test-{}-entry", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = dir.join("crash-log.txt");
        assert_eq!(latest_entry(&log), vec![]);
        let r = Report { kind: "RENDER_PROCESS_EXITED", exit_code: Some(1), ..Report::default() };
        prepend(&log, &entry("old", &r, "restart", None, None, None)).unwrap();
        let r = Report { kind: "BROWSER_PROCESS_EXITED", exit_code: Some(-1_073_741_819), ..Report::default() };
        prepend(&log, &entry("new", &r, "restart", None, Some("158.0"), None)).unwrap();
        let e = latest_entry(&log);
        let get = |k: &str| e.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("kind"), Some("BROWSER_PROCESS_EXITED"));
        assert_eq!(get("exit code"), Some("0xC0000005"));
        assert_eq!(get("webview2"), Some("158.0"));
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
    fn dumps_are_named_after_the_entry_and_only_the_newest_kept() {
        let base = std::env::temp_dir().join(format!("radclip-test-{}-dumps", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (src, dir) = (base.join("reports"), base.join("crashes"));
        std::fs::create_dir_all(&src).unwrap();
        let before = SystemTime::now() - Duration::from_secs(5);
        assert_eq!(new_dump(&src, before), None);
        std::fs::write(src.join("a1b2.dmp"), "dump").unwrap();
        std::fs::write(src.join("notes.txt"), "x").unwrap();
        let d = new_dump(&src, before).unwrap();
        assert_eq!(d.file_name().unwrap(), "a1b2.dmp");
        // nothing newer than a time in the future
        assert_eq!(new_dump(&src, SystemTime::now() + Duration::from_secs(60)), None);
        for day in 1..=KEEP_DUMPS + 2 {
            let when = format!("2026-12-{day:02} 10:00:00");
            assert_eq!(keep_dump(&d, &dir, &when), Some(format!("2026-12-{day:02} 10-00-00.dmp")));
        }
        let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left.len(), KEEP_DUMPS);
        assert_eq!(left[0], "2026-12-03 10-00-00.dmp");
        assert_eq!(std::fs::read_to_string(dir.join(&left[KEEP_DUMPS - 1])).unwrap(), "dump");
        let _ = std::fs::remove_dir_all(&base);
    }
}
