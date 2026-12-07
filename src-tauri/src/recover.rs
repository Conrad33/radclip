//! Recovery when the page dies. The page runs in WebView2, whose processes can crash or hang for
//! reasons outside the app (a driver, or another program injecting itself). The window then stays
//! open but black. Instead:
//! - a crashed or hung page process: the view is reloaded;
//! - a crashed browser process, or a page that never comes up at startup: the app relaunches itself.
//!
//! Either way the page reopens the video it had open, paused where it was. After a few failures in a
//! short time it stops trying and says so, rather than looping.

use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long the page gets to start before the app counts it as failed.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
/// Recoveries allowed within `WINDOW` before giving up.
const MAX_RECOVERIES: u32 = 3;
const WINDOW: Duration = Duration::from_secs(60);

/// Where the page was: the video and the time in it.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Resume {
    pub path: String,
    pub at: f64,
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
}

impl State {
    pub fn new(relaunch: &Relaunch, path: Option<String>) -> Self {
        let pending = path.zip(relaunch.at).map(|(path, at)| Resume { path, at });
        State {
            started: Instant::now(),
            recoveries: Mutex::new(Vec::new()),
            carried: relaunch.recovered,
            ready: Mutex::new(false),
            last: Mutex::new(None),
            pending: Mutex::new(pending),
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
                relaunch(&app, &state);
            } else {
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
        ICoreWebView2, ICoreWebView2ProcessFailedEventArgs, COREWEBVIEW2_PROCESS_FAILED_KIND,
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED, COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
    };
    let app = app.clone();
    let _ = window.with_webview(move |wv| {
        let handler = webview2_com::ProcessFailedEventHandler::create(Box::new(
            move |sender: Option<ICoreWebView2>, args: Option<ICoreWebView2ProcessFailedEventArgs>| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(args) = args {
                    // SAFETY: a COM call on the event's own arguments, on the thread that raised it.
                    unsafe { args.ProcessFailedKind(&raw mut kind)? };
                }
                let state = tauri::Manager::state::<State>(&app);
                let reload = kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                    || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE;
                let restart = kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
                // other processes (graphics, utilities, frames) are restarted by WebView2 itself
                if !reload && !restart {
                    return Ok(());
                }
                if !state.allow(Instant::now()) {
                    give_up(&app);
                } else if restart {
                    relaunch(&app, &state);
                } else if let Some(core) = sender {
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
        let s = State::new(&Relaunch { at: Some(12.0), ..Default::default() }, Some("a.mp4".into()));
        assert_eq!(s.take_resume(), Some(Resume { path: "a.mp4".into(), at: 12.0 }));
        assert_eq!(s.take_resume(), None);
        // no video, nothing to resume
        assert_eq!(State::new(&Relaunch { at: Some(1.0), ..Default::default() }, None).take_resume(), None);
    }

    #[test]
    fn a_reload_resumes_at_the_last_report() {
        let s = State::new(&Relaunch::default(), None);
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
        let s = State::new(&Relaunch::default(), None);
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
        let s = State::new(&Relaunch { recovered: 2, ..Default::default() }, None);
        let t = Instant::now();
        assert!(s.allow(t));
        assert!(!s.allow(t + Duration::from_secs(1)));
        assert_eq!(s.count(t), 3);
        // the earlier app's count stops mattering once this one has run a while
        assert_eq!(s.count(t + Duration::from_secs(120)), 0);
    }
}
