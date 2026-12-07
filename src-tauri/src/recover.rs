//! Recovery when the page dies. The page runs in WebView2, whose processes can crash or hang for
//! reasons outside the app (a driver, or another program injecting itself). The window then stays
//! open but black. Instead:
//! - a crashed or hung page process: the view is reloaded;
//! - a crashed browser process, or a page that never comes up at startup: the app relaunches itself.
//!
//! Either way the page reopens the video it had open, paused where it was. After a few failures in a
//! short time it stops trying and says so, rather than looping.
//!
//! Each failure is written to a small log (the last `LOG_KEEP`), with what WebView2 said about it, so
//! the page can say an error happened and show the details.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long the page gets to start before the app counts it as failed.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
/// Recoveries allowed within `WINDOW` before giving up.
const MAX_RECOVERIES: u32 = 3;
const WINDOW: Duration = Duration::from_secs(60);
/// Failures kept in the log.
const LOG_KEEP: usize = 10;

/// Where the page was: the video and the time in it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Resume {
    pub path: String,
    pub at: f64,
}

/// What failed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum What {
    /// the page's process exited (crashed or was killed)
    PageExited,
    /// the page's process stopped responding
    PageHung,
    /// WebView2's browser process exited: the window goes black
    BrowserExited,
    /// the page hadn't started `STARTUP_TIMEOUT` after launch
    NoStart,
}

/// What the app did about it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Recovery {
    Reloaded,
    Restarted,
    /// too many failures too fast: it gave up
    Stopped,
}

/// One failure, as logged.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Failure {
    /// Unix time, in seconds
    pub when: u64,
    pub what: What,
    pub recovery: Recovery,
    /// the failed process's exit code, when WebView2 gives one (e.g. -1073741819, an access violation)
    pub exit_code: Option<i32>,
    /// the file name of the module the failure happened in, when WebView2 knows it
    pub module: Option<String>,
    /// the video and time the page was at
    pub resume: Option<Resume>,
    /// the app's build label and the WebView2 runtime's version
    pub build: String,
    pub webview: Option<String>,
}

/// What WebView2 reported about a process failure.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub exit_code: Option<i32>,
    pub module: Option<String>,
}

/// The error log's file.
pub fn log_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("RadClip").join("errors.json")
}

/// The logged failures, oldest first. A missing or damaged log reads as empty.
pub fn read_log(path: &Path) -> Vec<Failure> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Adds a failure, keeping the latest `LOG_KEEP`. Written to a temporary file first, so a crash
/// mid-write can't damage the log.
pub fn append(path: &Path, f: Failure) -> std::io::Result<()> {
    let mut log = read_log(path);
    log.push(f);
    let drop = log.len().saturating_sub(LOG_KEEP);
    log.drain(..drop);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&log)?)?;
    std::fs::rename(tmp, path)
}

/// The file name from a module path, as WebView2 gives it (a full path, or empty when unknown).
fn module_name(path: &str) -> Option<String> {
    let name = path.rsplit(['\\', '/']).next().unwrap_or("").trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// The crash dumps WebView2 writes, under the app's WebView2 data folder.
pub fn dump_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    let base = tauri::Manager::path(app).app_local_data_dir().ok()?;
    Some(base.join("EBWebView").join("Crashpad").join("reports"))
}

/// How many crash dumps there are.
pub fn count_dumps(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries.filter_map(Result::ok).filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("dmp"))).count()
    })
}

/// The switches a relaunched app is started with.
#[derive(Debug, PartialEq, Default)]
pub struct Relaunch {
    /// the old app's process, to wait for before starting (it holds the single-instance lock)
    pub wait_pid: Option<u32>,
    /// recoveries in a row so far, for the loop guard
    pub recovered: u32,
    /// where to resume; the path is the usual path argument
    pub at: Option<f64>,
}

impl Relaunch {
    pub fn parse(args: &[String]) -> Self {
        let val = |name: &str| args.iter().find_map(|a| a.strip_prefix(name)).map(str::to_string);
        Relaunch {
            wait_pid: val("--wait-pid=").and_then(|v| v.parse().ok()),
            recovered: val("--recovered=").and_then(|v| v.parse().ok()).unwrap_or(0),
            at: val("--at=").and_then(|v| v.parse().ok()).filter(|t: &f64| t.is_finite() && *t >= 0.0),
        }
    }

    /// The arguments for relaunching: the video (if any) and these switches. Every switch is one
    /// `--name=value` argument, so none can be taken for the path.
    pub fn args(&self, path: Option<&str>) -> Vec<String> {
        let mut a: Vec<String> = path.map(str::to_string).into_iter().collect();
        if let Some(t) = self.at {
            a.push(format!("--at={t:.3}"));
        }
        if let Some(pid) = self.wait_pid {
            a.push(format!("--wait-pid={pid}"));
        }
        a.push(format!("--recovered={}", self.recovered));
        a
    }
}

/// What the app knows between failures.
pub struct State {
    started: Instant,
    /// recoveries so far: carried over from the app that relaunched this one, counted here after that
    recoveries: Mutex<Vec<Instant>>,
    carried: u32,
    /// set once the page has started
    ready: Mutex<bool>,
    /// the page's latest position report
    last: Mutex<Option<Resume>>,
    /// where the page should pick up after starting, handed over once
    pending: Mutex<Option<Resume>>,
    /// set after a recovery, until the page has been told
    notice: Mutex<bool>,
    log: PathBuf,
}

impl State {
    pub fn new(relaunch: &Relaunch, path: Option<String>, log: PathBuf) -> Self {
        let pending = path.zip(relaunch.at).map(|(path, at)| Resume { path, at });
        State {
            started: Instant::now(),
            recoveries: Mutex::new(Vec::new()),
            carried: relaunch.recovered,
            ready: Mutex::new(false),
            last: Mutex::new(None),
            pending: Mutex::new(pending),
            notice: Mutex::new(relaunch.recovered > 0),
            log,
        }
    }

    /// Logs a failure, with where the page was.
    pub fn record(&self, what: What, recovery: Recovery, report: Report) {
        let f = Failure {
            when: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            what,
            recovery,
            exit_code: report.exit_code,
            module: report.module,
            resume: self.last(),
            build: crate::about::BuildInfo::current().label(),
            webview: tauri::webview_version().ok(),
        };
        let _ = append(&self.log, f);
    }

    /// The logged failures, newest first.
    pub fn errors(&self) -> Vec<Failure> {
        let mut log = read_log(&self.log);
        log.reverse();
        log
    }

    /// After a recovery, once: the failure the page should mention.
    pub fn take_notice(&self) -> Option<Failure> {
        if std::mem::take(&mut *lock(&self.notice)) {
            read_log(&self.log).pop()
        } else {
            None
        }
    }

    pub fn page_ready(&self) {
        *lock(&self.ready) = true;
    }

    pub fn is_ready(&self) -> bool {
        *lock(&self.ready)
    }

    pub fn note(&self, path: String, at: f64) {
        if at.is_finite() && at >= 0.0 {
            *lock(&self.last) = Some(Resume { path, at });
        }
    }

    pub fn last(&self) -> Option<Resume> {
        lock(&self.last).clone()
    }

    /// Where to pick up, once: after a relaunch, or after the view was reloaded.
    pub fn take_resume(&self) -> Option<Resume> {
        lock(&self.pending).take()
    }

    /// Records a recovery and says whether to go ahead (false: too many, too fast).
    pub fn allow(&self, now: Instant) -> bool {
        let mut r = lock(&self.recoveries);
        r.retain(|t| now.duration_since(*t) < WINDOW);
        // the ones before a relaunch count only while this app is young
        let carried = if now.duration_since(self.started) < WINDOW { self.carried } else { 0 };
        if carried + u32::try_from(r.len()).unwrap_or(u32::MAX) >= MAX_RECOVERIES {
            return false;
        }
        r.push(now);
        true
    }

    /// Recoveries to pass on to a relaunched app.
    pub fn count(&self, now: Instant) -> u32 {
        let carried = if now.duration_since(self.started) < WINDOW { self.carried } else { 0 };
        let recent = lock(&self.recoveries).iter().filter(|t| now.duration_since(**t) < WINDOW).count();
        carried + u32::try_from(recent).unwrap_or(u32::MAX)
    }

    /// Before reloading the view: the page picks up where it was.
    pub fn resume_after_reload(&self) {
        *lock(&self.pending) = self.last();
        *lock(&self.ready) = false;
        *lock(&self.notice) = true;
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Waits (up to 10 s) for the app that relaunched this one to exit, so this one can take over.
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

/// Starts a new copy of the app at the page's last position, then closes this one.
pub fn relaunch(app: &tauri::AppHandle, state: &State) {
    let last = state.last();
    let r = Relaunch { wait_pid: Some(std::process::id()), recovered: state.count(Instant::now()), at: last.as_ref().map(|l| l.at) };
    let started = std::env::current_exe()
        .and_then(|exe| std::process::Command::new(exe).args(r.args(last.as_ref().map(|l| l.path.as_str()))).spawn());
    if started.is_ok() {
        app.exit(0);
    }
}

/// Tells the user recovery stopped, once.
pub fn give_up(app: &tauri::AppHandle) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    app.dialog()
        .message("RadClip's window stopped working several times in a row and wasn't restarted again. Close RadClip and open it again.")
        .title("RadClip")
        .kind(MessageDialogKind::Error)
        .show(|_| {});
}

/// Relaunches if the page hasn't started within `STARTUP_TIMEOUT`.
pub fn watch_startup(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(STARTUP_TIMEOUT);
        let state = tauri::Manager::state::<State>(&app);
        if !state.is_ready() {
            if state.allow(Instant::now()) {
                state.record(What::NoStart, Recovery::Restarted, Report::default());
                relaunch(&app, &state);
            } else {
                state.record(What::NoStart, Recovery::Stopped, Report::default());
                give_up(&app);
            }
        }
    });
}

/// Watches WebView2's processes: reloads the view when its page process dies or hangs, relaunches
/// the app when the browser process dies.
#[cfg(windows)]
pub fn watch_processes(app: &tauri::AppHandle, window: &tauri::WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2ProcessFailedEventArgs, ICoreWebView2ProcessFailedEventArgs2, ICoreWebView2ProcessFailedEventArgs3,
        COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED, COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
    };
    use windows_core::Interface;

    /// The exit code and failing module, where this WebView2 version reports them.
    fn report(args: &ICoreWebView2ProcessFailedEventArgs) -> Report {
        let mut r = Report::default();
        // SAFETY: COM calls on the event's own arguments, on the thread that raised it; the module
        // path's memory is freed by CoTaskMemPWSTR.
        unsafe {
            if let Ok(a) = args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
                let mut code = 0i32;
                if a.ExitCode(&raw mut code).is_ok() {
                    r.exit_code = Some(code);
                }
            }
            if let Ok(a) = args.cast::<ICoreWebView2ProcessFailedEventArgs3>() {
                let mut p = windows_core::PWSTR::null();
                if a.FailureSourceModulePath(&raw mut p).is_ok() {
                    r.module = module_name(&webview2_com::CoTaskMemPWSTR::from(p).to_string());
                }
            }
        }
        r
    }

    let app = app.clone();
    let _ = window.with_webview(move |wv| {
        let handler = webview2_com::ProcessFailedEventHandler::create(Box::new(
            move |sender: Option<ICoreWebView2>, args: Option<ICoreWebView2ProcessFailedEventArgs>| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(args) = &args {
                    // SAFETY: a COM call on the event's own arguments, on the thread that raised it.
                    unsafe { args.ProcessFailedKind(&raw mut kind)? };
                }
                let what = match kind {
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => What::PageExited,
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => What::PageHung,
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => What::BrowserExited,
                    // other processes (graphics, utilities, frames) are restarted by WebView2 itself
                    _ => return Ok(()),
                };
                let state = tauri::Manager::state::<State>(&app);
                let details = args.as_ref().map_or_else(Report::default, report);
                if !state.allow(Instant::now()) {
                    state.record(what, Recovery::Stopped, details);
                    give_up(&app);
                } else if what == What::BrowserExited {
                    state.record(what, Recovery::Restarted, details);
                    relaunch(&app, &state);
                } else if let Some(core) = sender {
                    state.record(what, Recovery::Reloaded, details);
                    state.resume_after_reload();
                    // SAFETY: as above; the view is alive (only its page process failed).
                    unsafe { core.Reload()? };
                }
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
pub fn watch_processes(_: &tauri::AppHandle, _: &tauri::WebviewWindow) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_string()).collect()
    }

    /// a log path for tests that never write one
    fn unused() -> PathBuf {
        PathBuf::from("unused-errors.json")
    }

    /// a fresh log file of this test's own
    fn temp_log(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("radclip-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("errors.json")
    }

    fn failure(when: u64) -> Failure {
        Failure {
            when,
            what: What::BrowserExited,
            recovery: Recovery::Restarted,
            exit_code: Some(-1_073_741_819),
            module: Some("hooks.dll".into()),
            resume: Some(Resume { path: "a.mp4".into(), at: 83.0 }),
            build: "1.0.0 · dev".into(),
            webview: Some("158.0.4370.61".into()),
        }
    }

    #[test]
    fn the_log_keeps_the_latest_ten() {
        let log = temp_log("keep");
        assert_eq!(read_log(&log), []);
        for i in 0..12 {
            append(&log, failure(i)).unwrap();
        }
        let kept = read_log(&log);
        assert_eq!(kept.len(), 10);
        assert_eq!((kept[0].when, kept[9].when), (2, 11));
        assert_eq!(kept[9], failure(11));
        let _ = std::fs::remove_dir_all(log.parent().unwrap());
    }

    #[test]
    fn a_damaged_log_starts_over() {
        let log = temp_log("damaged");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(&log, b"{not json").unwrap();
        assert_eq!(read_log(&log), []);
        append(&log, failure(1)).unwrap();
        assert_eq!(read_log(&log), vec![failure(1)]);
        let _ = std::fs::remove_dir_all(log.parent().unwrap());
    }

    #[test]
    fn the_log_uses_plain_names() {
        let v = serde_json::to_value(failure(1)).unwrap();
        assert_eq!((v["what"].as_str(), v["recovery"].as_str()), (Some("browser-exited"), Some("restarted")));
        assert_eq!(serde_json::to_value(What::NoStart).unwrap(), "no-start");
    }

    #[test]
    fn the_notice_comes_once_after_a_recovery() {
        let log = temp_log("notice");
        append(&log, failure(1)).unwrap();
        append(&log, failure(2)).unwrap();
        // a normal start has nothing to say
        assert_eq!(State::new(&Relaunch::default(), None, log.clone()).take_notice(), None);
        // after a relaunch: the latest failure, once
        let s = State::new(&Relaunch { recovered: 1, ..Default::default() }, None, log.clone());
        assert_eq!(s.take_notice().map(|f| f.when), Some(2));
        assert_eq!(s.take_notice(), None);
        // after a reload, again
        s.resume_after_reload();
        assert_eq!(s.take_notice().map(|f| f.when), Some(2));
        assert_eq!(s.errors().iter().map(|f| f.when).collect::<Vec<_>>(), [2, 1]);
        let _ = std::fs::remove_dir_all(log.parent().unwrap());
    }

    #[test]
    fn module_names_drop_the_folder() {
        assert_eq!(module_name(r"C:\Program Files\Tool\hooks64.dll").as_deref(), Some("hooks64.dll"));
        assert_eq!(module_name("plain.dll").as_deref(), Some("plain.dll"));
        assert_eq!(module_name(""), None);
        assert_eq!(module_name(r"C:\dir\"), None);
    }

    #[test]
    fn crash_dumps_are_counted_by_extension() {
        let log = temp_log("dumps");
        let dir = log.parent().unwrap();
        std::fs::create_dir_all(dir).unwrap();
        for f in ["a.dmp", "b.DMP", "settings.dat"] {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        assert_eq!(count_dumps(dir), 2);
        assert_eq!(count_dumps(&dir.join("missing")), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn relaunch_arguments_round_trip() {
        let r = Relaunch { wait_pid: Some(4242), recovered: 2, at: Some(83.25) };
        let a = r.args(Some(r"D:\Clips\a b.mkv"));
        assert_eq!(a, args(&[r"D:\Clips\a b.mkv", "--at=83.250", "--wait-pid=4242", "--recovered=2"]));
        let mut full = args(&["RadClip.exe"]);
        full.extend(a);
        assert_eq!(Relaunch::parse(&full), r);
        // the path argument still finds the video, not a switch
        assert_eq!(crate::path_arg(&full).as_deref(), Some(r"D:\Clips\a b.mkv"));
    }

    #[test]
    fn a_normal_start_has_no_relaunch_switches() {
        assert_eq!(Relaunch::parse(&args(&["RadClip.exe", r"D:\a.mp4"])), Relaunch::default());
        assert_eq!(Relaunch::default().args(None), args(&["--recovered=0"]));
    }

    #[test]
    fn bad_switch_values_are_ignored() {
        let r = Relaunch::parse(&args(&["RadClip.exe", "--at=NaN", "--wait-pid=x", "--recovered=-1"]));
        assert_eq!(r, Relaunch::default());
        assert_eq!(Relaunch::parse(&args(&["RadClip.exe", "--at=-5"])).at, None);
    }

    #[test]
    fn a_relaunch_resumes_once() {
        let s = State::new(&Relaunch { at: Some(12.0), ..Default::default() }, Some("a.mp4".into()), unused());
        assert_eq!(s.take_resume(), Some(Resume { path: "a.mp4".into(), at: 12.0 }));
        assert_eq!(s.take_resume(), None);
        // no video, nothing to resume
        assert_eq!(State::new(&Relaunch { at: Some(1.0), ..Default::default() }, None, unused()).take_resume(), None);
    }

    #[test]
    fn a_reload_resumes_at_the_last_report() {
        let s = State::new(&Relaunch::default(), None, unused());
        s.page_ready();
        s.note("a.mp4".into(), 5.0);
        s.note("b.mp4".into(), 7.5);
        s.note("b.mp4".into(), f64::NAN);
        s.resume_after_reload();
        assert!(!s.is_ready());
        assert_eq!(s.take_resume(), Some(Resume { path: "b.mp4".into(), at: 7.5 }));
    }

    #[test]
    fn recovery_stops_after_three_in_a_minute() {
        let s = State::new(&Relaunch::default(), None, unused());
        let t = Instant::now();
        assert!(s.allow(t));
        assert!(s.allow(t + Duration::from_secs(1)));
        assert!(s.allow(t + Duration::from_secs(2)));
        assert!(!s.allow(t + Duration::from_secs(3)));
        // a minute later the old ones no longer count
        assert!(s.allow(t + Duration::from_secs(63)));
    }

    #[test]
    fn recoveries_carry_over_a_relaunch_while_the_app_is_young() {
        let s = State::new(&Relaunch { recovered: 2, ..Default::default() }, None, unused());
        let t = Instant::now();
        assert!(s.allow(t));
        assert!(!s.allow(t + Duration::from_secs(1)));
        assert_eq!(s.count(t), 3);
        // the earlier app's count stops mattering once this one has run a while
        assert_eq!(s.count(t + Duration::from_secs(120)), 0);
    }
}
