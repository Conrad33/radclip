//! The window: startup, input, drawing on time, and what the app asks of Windows.
//!
//! Startup is ordered for the first frame: the video opens and the graphics device is made on their own
//! threads while this one makes the window, which shows with the video already in it. The device
//! takes longest, so the first frame and the interface are painted on the CPU while it gets ready
//! (first.rs), and Direct3D draws over them from then on.

use crate::actions::copied_until;
use crate::app::{App, Fresh, Msg, Req};
use crate::engine::Engine;
use crate::exchange::{Drop, clipboard, clipboard_text, copy_file, copy_picture, drag_out, pick, save};
use crate::gpu::{Frame, Gpu, Renderer};
use crate::logic::{keys, player::fit_box};
use crate::picture::{Pixels, png};
use crate::ui::{CAMERA_KEYS, Ui, key_of};
use crate::{recover, timing};
use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_PRESENT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

const CLASS: PCWSTR = w!("RadPlayerWindow");
const WAKE: u32 = WM_APP + 1;
pub const TIMER: usize = 1;
/// The window, for threads that need to wake it.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Set when the graphics device or the early picture is ready, which startup waits on: a timed wait
/// would sleep to the system timer's next tick, up to 15.6 ms.
static STARTUP: AtomicIsize = AtomicIsize::new(0);

pub fn startup_news() {
    let e = STARTUP.load(Ordering::Relaxed);
    if e != 0 {
        // SAFETY: the event lives as long as the process.
        unsafe {
            let _ = SetEvent(HANDLE(e as _));
        }
    }
}

struct Host {
    hwnd: HWND,
    app: App,
    rend: Option<Renderer>,
    /// the interface; made with the first frame from what first.rs prepared, or with the second if there was none
    ui: Option<Ui>,
    prepared: Option<crate::ui::Prepared>,
    /// the interface has been on screen
    ui_shown: bool,
    /// where the pointer last was, to tell real moves from Windows repeating one
    mouse: Option<(f32, f32)>,
    /// the frame last drawn
    shown: Option<Arc<Frame>>,
    scale: f32,
    /// before full screen
    placed: WINDOWPLACEMENT,
    visible: bool,
    tracking: bool,
    awake: bool,
    /// the screen whose refresh rate is known
    screen: HMONITOR,
    /// the frame step key held down
    step_key: u16,
    /// high half of a character typed in two parts
    high: u16,
    started: Instant,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

/// Runs f on the window's state. None while it's already in use further up the call stack.
fn with<R>(f: impl FnOnce(&mut Host) -> R) -> Option<R> {
    HOST.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.as_mut().map(f)))
}

/// The app, if the window is up and not already in use further up this thread's calls.
pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    with(|h| f(&mut h.app))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// A window property holding when the window was last active, so a file opened from Explorer goes to
/// the window used last.
const USED: PCWSTR = w!("RadPlayer.used");

fn mark_used(hwnd: HWND) {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as usize);
    // SAFETY: a plain call; the property holds a number, not a handle, and goes with the window.
    unsafe {
        let _ = SetPropW(hwnd, USED, Some(HANDLE(ms as _)));
    }
}

/// The RadPlayer window used last, in any copy of the app. One that has never been active counts as
/// used before every other.
fn last_used() -> Option<HWND> {
    let mut best: Option<(usize, HWND)> = None;
    let mut after = None;
    // SAFETY: plain calls; a window that closes meanwhile only ends the search or reads as unused.
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, CLASS, None) {
            let t = GetPropW(h, USED).0 as usize;
            if best.is_none_or(|(b, _)| t > b) {
                best = Some((t, h));
            }
            after = Some(h);
        }
    }
    best.map(|(_, h)| h)
}

/// Starts another copy of the app in a window of its own, with the video if there is one.
pub fn new_window(path: Option<&str>) -> std::result::Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Couldn't open a new window: {e}"))?;
    // SAFETY: a plain call; lets the new copy's window come to the front.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    std::process::Command::new(exe).args(path).arg("--new").spawn().map(drop).map_err(|e| format!("Couldn't open a new window: {e}"))
}

/// Passes a file on to the window used last, in a copy of the app that's already running. False if
/// there's none or it didn't take the file, so this copy should run. With no file, this copy is a
/// new window.
pub fn hand_over(path: Option<&str>) -> bool {
    let Some(path) = path else { return false };
    // SAFETY: plain calls; the mutex is kept for the life of the process, and the copied data outlives
    // the message.
    unsafe {
        let Ok(m) = CreateMutexW(None, true, w!("Local\\RadPlayer.single")) else { return false };
        if GetLastError() != ERROR_ALREADY_EXISTS {
            let _ = m;
            return false;
        }
        // it may still be making its window
        for _ in 0..60 {
            if let Some(h) = last_used() {
                let full = std::path::absolute(path).map_or_else(|_| path.to_string(), |p| p.to_string_lossy().into_owned());
                let data = wide(&full);
                let c = COPYDATASTRUCT { dwData: 1, cbData: (data.len() * 2) as u32, lpData: data.as_ptr() as _ };
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&raw mut pid));
                let _ = AllowSetForegroundWindow(pid);
                // a hung copy doesn't take it; then this one opens the file itself
                let sent = SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&raw const c as isize), SMTO_ABORTIFHUNG, 5000, None);
                return sent.0 != 0;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // the other copy never made a window: run alongside it rather than not at all
        false
    }
}

pub fn run(start: impl FnOnce(&mut App)) -> Result<()> {
    // SAFETY: a plain call; the event is never closed.
    if let Ok(e) = unsafe { CreateEventW(None, false, false, None) } {
        STARTUP.store(e.0 as isize, Ordering::Relaxed);
    }
    // the interface's fonts are read from now, so it can come with the first frame
    let mut first = crate::first::First::start();
    let (tx, gpu) = mpsc::channel();
    std::thread::spawn(move || {
        // for CI's startup check: a graphics device as slow to start as a real driver's, in ms
        if let Some(ms) = std::env::var("RADPLAYER_SLOW_GPU_MS").ok().and_then(|v| v.parse().ok()) {
            std::thread::sleep(Duration::from_millis(ms));
        }
        let g = Gpu::new();
        timing::mark("graphics device");
        let _ = tx.send(g);
        startup_news();
    });
    let wake = || {
        startup_news();
        let h = WINDOW.load(Ordering::Relaxed);
        if h != 0 {
            // SAFETY: posting to a window that's gone only gives an error.
            unsafe {
                let _ = PostMessageW(Some(HWND(h as _)), WAKE, WPARAM(0), LPARAM(0));
            }
        }
    };
    let mut app = App::new(Engine::new(wake), Arc::new(wake));
    start(&mut app);
    // SAFETY: window calls on the thread that owns the window; pointers passed are live locals.
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: inst.into(),
            hIcon: LoadIconW(Some(inst.into()), PCWSTR(1 as _)).unwrap_or_default(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&raw const wc);
        let top = if app.prefs.on_top { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
        // another copy's window, for this one to step down from
        let from = last_used();
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW | top,
            CLASS,
            w!("RadPlayer"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1280,
            800,
            None,
            None,
            Some(inst.into()),
            None,
        )?;
        WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        first_size(hwnd, scale, from);
        let dark = BOOL::from(true);
        for a in [DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_TRANSITIONS_FORCEDISABLED] {
            let _ = DwmSetWindowAttribute(hwnd, a, (&raw const dark).cast(), 4);
        }
        // keeps the window's shadow with no title bar
        let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cyTopHeight: 1, ..Default::default() });
        timing::mark("window");
        // the first frame may be decoded before the graphics device is ready: paint it meanwhile
        let gpu = loop {
            match gpu.try_recv() {
                Ok(g) => break g?,
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => return Err(Error::empty()),
            }
            first.step(hwnd, &mut app, scale);
            // woken the moment there's news (the device, the early picture, the fonts); the timeout is
            // only a safety net
            let e = STARTUP.load(Ordering::Relaxed);
            if e == 0 {
                std::thread::sleep(Duration::from_millis(1));
            } else {
                WaitForSingleObject(HANDLE(e as _), 50);
            }
        };
        let prepared = first.finish();
        begin(&app, &gpu, client(hwnd));
        let rend = Renderer::new(gpu, hwnd, client(hwnd))?;
        timing::mark("swap chain");
        let host = Host {
            hwnd,
            app,
            rend: Some(rend),
            ui: None,
            prepared,
            ui_shown: false,
            mouse: None,
            shown: None,
            scale,
            placed: WINDOWPLACEMENT::default(),
            visible: false,
            tracking: false,
            awake: false,
            screen: HMONITOR::default(),
            step_key: 0,
            high: 0,
            started: Instant::now(),
        };
        HOST.with(|h| *h.borrow_mut() = Some(host));
        // messages sent while the state was still being made
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let mut msg = MSG::default();
        loop {
            let wait = step();
            MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            while PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    let h = HOST.with(|h| h.borrow_mut().take());
                    if let Some(mut h) = h {
                        h.app.exporter.cancel();
                        h.app.set.save();
                    }
                    return Ok(());
                }
                let _ = TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
    }
}

type Error = windows::core::Error;

pub fn client(hwnd: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    // SAFETY: r is a live local.
    let _ = unsafe { GetClientRect(hwnd, &raw mut r) };
    (r.right.max(0) as u32, r.bottom.max(0) as u32)
}

fn monitor(hwnd: HWND) -> MONITORINFO {
    // SAFETY: mi lives through the call, with its size set.
    unsafe {
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &raw mut m);
        m
    }
}

/// How many pictures a second a screen shows, exactly (59.94, not 60), as a wrong one would repeat or leave out a
/// picture now and then. None if Windows doesn't say.
fn refresh_rate(screen: HMONITOR) -> Option<f64> {
    let mut m = MONITORINFOEXW::default();
    m.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let (mut n_paths, mut n_modes) = (0, 0);
    // SAFETY: the structures live through the calls with their sizes set, and the lists are as long as the counts say.
    unsafe {
        GetMonitorInfoW(screen, (&raw mut m).cast()).ok().ok()?;
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &raw mut n_paths, &raw mut n_modes).ok().ok()?;
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); n_paths as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); n_modes as usize];
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &raw mut n_paths, paths.as_mut_ptr(), &raw mut n_modes, modes.as_mut_ptr(), None)
            .ok()
            .ok()?;
        paths.truncate(n_paths as usize);
        let rates = paths.iter().filter(|p| {
            let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            name.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of_val(&name) as u32,
                adapterId: p.sourceInfo.adapterId,
                id: p.sourceInfo.id,
            };
            DisplayConfigGetDeviceInfo(&raw mut name.header) == 0 && name.viewGdiDeviceName == m.szDevice
        });
        // one that's shown on two screens is drawn for the faster
        rates.filter_map(|p| rate_of(p.targetInfo.refreshRate)).max_by(f64::total_cmp)
    }
}

fn rate_of(r: DISPLAYCONFIG_RATIONAL) -> Option<f64> {
    Some(f64::from(r.Numerator) / f64::from(r.Denominator)).filter(|r| (20.0..=1000.0).contains(r))
}

/// 1280×800 at the screen's scale, kept on the screen; or, beside another window, stepped down from it.
fn first_size(hwnd: HWND, scale: f32, from: Option<HWND>) {
    // SAFETY: window calls on the window's thread, and reads of another window, which only fail if
    // it's gone.
    unsafe {
        // a new window steps down and right from the one used last, at its size, unless that one fills
        // its screen
        if let Some(f) = from.filter(|f| !IsZoomed(*f).as_bool() && !IsIconic(*f).as_bool()) {
            let a = monitor(f).rcWork;
            let mut r = RECT::default();
            if GetWindowRect(f, &raw mut r).is_ok() {
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                if w <= a.right - a.left && h <= a.bottom - a.top {
                    let step = (32.0 * scale) as i32;
                    let (mut x, mut y) = (r.left + step, r.top + step);
                    if x + w > a.right || y + h > a.bottom {
                        (x, y) = (a.left, a.top);
                    }
                    let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
                    return;
                }
            }
        }
        let a = monitor(hwnd).rcWork;
        let mut r = RECT::default();
        let _ = GetWindowRect(hwnd, &raw mut r);
        let (w, h) = (((1280.0 * scale) as i32).min(a.right - a.left), ((800.0 * scale) as i32).min(a.bottom - a.top));
        let (x, y) = (r.left.min(a.right - w).max(a.left), r.top.min(a.bottom - h).max(a.top));
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
}

/// Gives the engine the graphics device, and the window's size first: a recording can be drawn the moment the
/// device is there, before the window's first frame.
fn begin(app: &App, gpu: &Gpu, size: (u32, u32)) {
    app.engine.look(|v| v.size = size);
    app.engine.set_gpu(gpu.clone());
}

/// How long the window waits for something to show before it shows without. A recording is loaded a while before
/// its first frame is drawn.
fn patience(app: &App) -> Duration {
    Duration::from_millis(if app.starting.is_some() || app.recording() && !app.error { 400 } else { 0 })
}

/// Does what's due and draws if something changed. Returns how long to sleep, in ms.
fn step() -> u32 {
    let wait = with(Host::frame).unwrap_or(10);
    requests();
    wait
}

impl Host {
    fn frame(&mut self) -> u32 {
        let (now, wait) = self.app.tick();
        self.keep_awake();
        let ms = |d: Duration| (d.as_secs_f64() * 1000.0).ceil().min(3_600_000.0) as u32;
        if !self.visible {
            // the window shows with the video in it; without one by then, it shows anyway
            if now.frame.is_none() && self.started.elapsed() < patience(&self.app) {
                return 5;
            }
        }
        // SAFETY: plain window calls.
        let (size, hidden) = unsafe { (client(self.hwnd), self.visible && IsIconic(self.hwnd).as_bool()) };
        if hidden || size.0 == 0 || size.1 == 0 {
            return ms(wait).max(5);
        }
        self.find_refresh();
        // for a video too: a recording opened next is drawn in this size from its first frame on
        self.app.engine.look(|v| v.size = size);
        let new = match (&self.shown, &now.frame) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (a, b) => a.is_some() != b.is_some(),
        };
        let resized = self.rend.as_ref().is_none_or(|r| r.size != size);
        // egui asked to draw again by now
        let due = self.ui.as_ref().and_then(|u| u.wake).is_some_and(|t| t <= Instant::now());
        if !(new || resized || due || self.app.dirty || !self.visible) {
            return ms(self.until_wake(wait));
        }
        self.app.dirty = false;
        if let Err(e) = self.draw(now.frame.clone(), size) {
            self.recover(&e);
            return 10;
        }
        self.shown = now.frame;
        if !self.visible {
            self.reveal();
        }
        if self.app.dirty {
            // something is moving: the next frame waits for the screen in `draw`
            return 0;
        }
        ms(self.until_wake(wait))
    }

    /// Tells the engine how many pictures a second the screen the window is on shows, once the interface is there and
    /// when that's another screen.
    fn find_refresh(&mut self) {
        // SAFETY: a plain window call.
        let on = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) };
        if self.ui_shown && self.screen != on {
            self.screen = on;
            let rate = refresh_rate(on).unwrap_or(60.0);
            self.app.engine.look(|v| v.refresh = rate);
        }
    }

    /// `wait`, or less if the interface wants drawing again sooner.
    fn until_wake(&self, wait: Duration) -> Duration {
        self.ui.as_ref().and_then(|u| u.wake).map_or(wait, |t| wait.min(t.saturating_duration_since(Instant::now())))
    }

    fn draw(&mut self, frame: Option<Arc<Frame>>, size: (u32, u32)) -> Result<()> {
        let Some(r) = &mut self.rend else { return Err(DXGI_ERROR_DEVICE_REMOVED.into()) };
        if r.size != size {
            r.resize(size)?;
        }
        self.app.win.size = (size.0 as f32 / self.scale, size.1 as f32 / self.scale);
        let f = frame.as_deref().filter(|_| self.app.list.idx.is_some() && !self.app.error);
        let at = f.map_or((0, 0, size.0, size.1), |f| fit_box(f64::from(f.shown.0.max(1)), f64::from(f.shown.1.max(1)), size.0, size.1));
        // SAFETY: the wait object belongs to the swap chain; the rest are COM calls on live objects.
        unsafe {
            if let Some(w) = r.wait.filter(|_| self.visible) {
                WaitForSingleObject(w, 100);
            }
            // the interface comes with the first frame if first.rs prepared it, or else with the second,
            // so the first doesn't wait for its fonts
            let ui = self.visible || f.is_none() || self.prepared.is_some();
            if ui && self.ui.is_none() {
                self.ui = Some(Ui::new(&r.gpu.dev, self.prepared.take())?);
            }
            // the glass panels' blurred copy of the picture, only when something could show it
            let panels = ui && (!self.app.win.idle || self.app.open != crate::app::Open::None || self.app.win.menu || self.app.about.open);
            if panels {
                r.blurred(f, at)?;
            }
            r.draw(f, at)?;
            if let (Some(u), Some(rtv)) = (self.ui.as_mut().filter(|_| ui), r.target()) {
                let blur = if panels { r.blur_view() } else { None };
                u.frame(&mut self.app, &r.gpu.ctx, rtv, size, self.scale, blur)?;
            }
            r.swap.Present(1, DXGI_PRESENT(0)).ok()?;
            if ui && !self.ui_shown {
                self.ui_shown = true;
                // once it's on screen, for startup.txt
                std::thread::spawn(|| {
                    let _ = DwmFlush();
                    timing::interface_shown();
                });
            }
            Ok(())
        }
    }

    /// Shows the window for the first time, then does what could wait until then.
    fn reveal(&mut self) {
        self.visible = true;
        self.app.dirty = true;
        let with_video = self.shown.is_some();
        // SAFETY: plain window calls on this thread's window.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = DwmFlush();
            if with_video {
                timing::first_frame_shown();
            }
            let off = BOOL::from(false);
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const off).cast(), 4);
            let _ = OleInitialize(None);
            let _ = RegisterDragDrop(self.hwnd, &IDropTarget::from(Drop));
        }
        recover::watch(self.hwnd.0 as isize);
        recover::state().app_ready();
        let restarted = recover::state().restarted();
        std::thread::spawn(move || crate::report::start(restarted));
    }

    /// The graphics device was lost (a driver update or reset): make a new one and pick up from here.
    fn recover(&mut self, e: &Error) {
        let lost =
            [DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET].contains(&e.code()) || self.rend.as_ref().is_none_or(|r| r.gpu.lost());
        if !lost {
            // a one-off failure (the window is being resized): just draw again
            self.app.dirty = true;
            return;
        }
        (self.ui, self.shown) = (None, None);
        self.app.engine.drop_frames();
        self.app.lost_pictures();
        self.rend = None;
        let size = client(self.hwnd);
        if let Ok(g) = Gpu::new() {
            self.app.engine.set_gpu(g.clone());
            self.rend = Renderer::new(g, self.hwnd, size).ok();
            self.app.reopen();
        }
        if self.rend.is_none() {
            std::thread::sleep(Duration::from_millis(250));
        }
        self.app.dirty = true;
    }

    /// The screen and PC stay on while a video plays.
    fn keep_awake(&mut self) {
        if self.app.playing != self.awake {
            self.awake = self.app.playing;
            // SAFETY: plain calls, on and off in pairs.
            unsafe {
                if self.awake {
                    SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
                    timeBeginPeriod(1);
                } else {
                    SetThreadExecutionState(ES_CONTINUOUS);
                    timeEndPeriod(1);
                }
            }
        }
    }

    /// The pointer moved to `(x, y)`.
    fn moved(&mut self, (x, y): (f32, f32)) {
        // Windows sends moves when only what's under the pointer changed
        if self.mouse == Some((x, y)) {
            return;
        }
        self.mouse = Some((x, y));
        self.app.idle_kick();
        if let Some(u) = &mut self.ui {
            u.pointer_moved(x, y);
        }
        self.app.dirty = true;
    }
    fn left(&mut self) {
        self.mouse = None;
        if let Some(u) = &mut self.ui {
            u.pointer_gone();
        }
        if self.app.playing && self.app.win.drag.is_none() {
            self.app.win.idle = true;
        }
        self.app.dirty = true;
    }
    fn press(&mut self, l: LPARAM, b: egui::PointerButton, down: bool) {
        let (x, y) = self.at(l);
        self.moved((x, y));
        self.app.idle_kick();
        if let Some(u) = &mut self.ui {
            u.modifiers(down_(VK_SHIFT), down_(VK_CONTROL), down_(VK_MENU));
            u.button(x, y, b, down);
        }
        if !down && b == egui::PointerButton::Primary {
            self.app.hold_end();
        }
        self.app.dirty = true;
    }

    fn at(&self, l: LPARAM) -> (f32, f32) {
        (f32::from(l.0 as i16) / self.scale, f32::from((l.0 >> 16) as i16) / self.scale)
    }
    /// A point in screen pixels, in the window.
    fn at_screen(&self, l: LPARAM) -> (f32, f32) {
        let mut p = POINT { x: i32::from(l.0 as i16), y: i32::from((l.0 >> 16) as i16) };
        // SAFETY: p is a live local.
        unsafe {
            let _ = ScreenToClient(self.hwnd, &raw mut p);
        }
        (p.x as f32 / self.scale, p.y as f32 / self.scale)
    }

    fn fullscreen(&mut self, on: bool) -> (WINDOW_STYLE, Option<RECT>) {
        // SAFETY: plain window calls.
        unsafe {
            if on {
                self.placed.length = size_of::<WINDOWPLACEMENT>() as u32;
                let _ = GetWindowPlacement(self.hwnd, &raw mut self.placed);
                (WS_POPUP, Some(monitor(self.hwnd).rcMonitor))
            } else {
                (WS_OVERLAPPEDWINDOW, None)
            }
        }
    }

    /// What's under a point, as Windows names window parts.
    fn part(&self, l: LPARAM) -> u32 {
        let (x, y) = self.at_screen(l);
        let (w, h) = self.app.win.size;
        if !self.app.win.full && !self.app.win.maxed {
            let (e, c) = (6.0, 14.0);
            let (left, right, top, bottom) = (x < e, x >= w - e, y < e, y >= h - e);
            let (nl, nr, nt, nb) = (x < c, x >= w - c, y < c, y >= h - c);
            let corner = |a, b, c2, d| (a && b) || (c2 && d);
            if corner(top, nl, left, nt) {
                return HTTOPLEFT;
            } else if corner(top, nr, right, nt) {
                return HTTOPRIGHT;
            } else if corner(bottom, nl, left, nb) {
                return HTBOTTOMLEFT;
            } else if corner(bottom, nr, right, nb) {
                return HTBOTTOMRIGHT;
            } else if top {
                return HTTOP;
            } else if bottom {
                return HTBOTTOM;
            } else if left {
                return HTLEFT;
            } else if right {
                return HTRIGHT;
            }
        }
        let Some(u) = self.ui.as_ref().filter(|u| self.app.win.drag.is_none() && !u.menu_open()) else { return HTCLIENT };
        let p = egui::pos2(x, y);
        let c = &u.chrome;
        if c.max.is_some_and(|r| r.contains(p)) {
            // lets Windows 11 show its snap layouts
            HTMAXBUTTON
        } else if c.busy.iter().any(|r| r.contains(p)) {
            HTCLIENT
        } else if c.title.is_some_and(|r| r.contains(p)) {
            HTCAPTION
        } else {
            HTCLIENT
        }
    }

    /// A key went down. True when it was used.
    fn key(&mut self, vk: VIRTUAL_KEY, repeat: bool) -> bool {
        let (shift, ctrl, alt) = (down_(VK_SHIFT), down_(VK_CONTROL), down_(VK_MENU));
        let Self { app: a, ui, .. } = self;
        a.dirty = true;
        if alt {
            return false;
        }
        if ctrl && vk == VK_N {
            if !repeat {
                a.reqs.push(Req::NewWindow(None));
            }
            return true;
        }
        let Some(u) = ui.as_mut() else { return false };
        u.modifiers(shift, ctrl, alt);
        let ek = key_of(vk.0);
        // a text box has the keyboard: keys are for it
        if u.typing() {
            match vk {
                VK_C if ctrl => u.copy(),
                VK_X if ctrl => u.cut(),
                VK_V if ctrl => a.reqs.push(Req::PasteInto),
                _ => match ek {
                    Some(k) => u.key(k, true, repeat),
                    None => return false,
                },
            }
            return true;
        }
        // keys that move around the interface: Tab, and arrows and Enter in an open menu; Space and
        // Enter press what Tab reached
        let menu = u.menu_open() && matches!(vk, VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_RETURN | VK_SPACE | VK_HOME | VK_END);
        let press = u.focused() && matches!(vk, VK_RETURN | VK_SPACE);
        if vk == VK_TAB || menu || press {
            if let Some(k) = ek {
                u.key(k, true, repeat);
            }
            return true;
        }
        if vk == VK_ESCAPE {
            // closes an open menu first, else lets go of what Tab reached, then the app's own
            if u.close_menu() {
                return true;
            }
            u.key(egui::Key::Escape, true, repeat);
        }
        if ctrl {
            return false;
        }
        // these move a recording's camera for as long as they're held
        if let Some(k) = ek.filter(|k| CAMERA_KEYS.contains(k) && a.recording() && !a.about.open && !u.menu_open()) {
            u.key(k, true, repeat);
            return true;
        }
        let k = match vk {
            VK_MEDIA_PLAY_PAUSE => {
                a.toggle();
                return true;
            }
            VK_LEFT => keys::Key::Left,
            VK_RIGHT => keys::Key::Right,
            VK_UP => keys::Key::Up,
            VK_DOWN => keys::Key::Down,
            VK_HOME => keys::Key::Home,
            VK_END => keys::Key::End,
            VK_ESCAPE => keys::Key::Escape,
            _ => return false,
        };
        if a.about.open && k != keys::Key::Escape {
            return true;
        }
        a.act(keys::named(k), repeat);
        true
    }

    /// A key came up.
    fn key_up(&mut self, vk: VIRTUAL_KEY) {
        if self.step_key == vk.0 {
            self.app.hold_end();
        }
        if let Some(u) = &mut self.ui {
            u.modifiers(down_(VK_SHIFT), down_(VK_CONTROL), down_(VK_MENU));
            if let Some(k) = key_of(vk.0) {
                u.key(k, false, false);
            }
        }
    }

    /// A character typed: for a text box, else a shortcut.
    fn typed(&mut self, c: char, repeat: bool) {
        self.app.dirty = true;
        let Some(u) = &mut self.ui else { return };
        if u.typing() {
            u.text(c.to_string());
            return;
        }
        // Space presses what Tab reached, in `key`
        if c == ' ' && u.focused() || self.app.about.open {
            return;
        }
        // F moves the camera down once it has left the player
        if c.eq_ignore_ascii_case(&'f') && self.app.away() {
            return;
        }
        if let Some(a) = keys::typed(c, down_(VK_SHIFT)) {
            self.app.act(a, repeat);
        }
    }

    fn pixels(&self, w: u32, h: u32) -> Result<Pixels> {
        let (Some(r), Some(f)) = (&self.rend, &self.shown) else { return Err(Error::empty()) };
        let (w, h) = if w == 0 { f.shown } else { (w, h) };
        Ok(Pixels { w, h, data: r.capture(f, w, h)? })
    }
}

fn down_(k: VIRTUAL_KEY) -> bool {
    // SAFETY: a plain call.
    unsafe { GetKeyState(i32::from(k.0)) < 0 }
}

/// Gives up the mouse once no button that drags is down: giving it up ends the drag of one that still is.
fn let_go() {
    if !down_(VK_LBUTTON) && !down_(VK_MBUTTON) {
        // SAFETY: a plain call.
        let _ = unsafe { ReleaseCapture() };
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Windows calls this on the window's thread with the window's messages; the pointers in `l` are
    // valid for the messages that carry them (WM_GETMINMAXINFO, WM_NCCALCSIZE, WM_COPYDATA).
    unsafe {
        let done = LRESULT(0);
        match msg {
            WM_NCCALCSIZE if w.0 != 0 => {
                // no title bar or borders: the app draws the whole window. Maximized windows hang over the
                // screen's edges by the border's width.
                if IsZoomed(hwnd).as_bool() && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0 {
                    let dpi = GetDpiForWindow(hwnd);
                    let b = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    let (x, y) = (GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + b, GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + b);
                    let r = &mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                    (r.left, r.top, r.right, r.bottom) = (r.left + x, r.top + y, r.right - x, r.bottom - y);
                }
                return done;
            }
            WM_NCACTIVATE => return DefWindowProcW(hwnd, msg, w, LPARAM(-1)),
            WM_NCPAINT if DwmIsCompositionEnabled().is_ok_and(|b| !b.as_bool()) => return done,
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                with(|h| h.app.dirty = true);
                return done;
            }
            WM_GETMINMAXINFO => {
                let k = GetDpiForWindow(hwnd).max(96) as i32;
                (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 480 * k / 96, y: 320 * k / 96 };
                return done;
            }
            WM_DISPLAYCHANGE => {
                // the same screen can have another refresh rate now
                with(|h| (h.screen, h.app.dirty) = (HMONITOR::default(), true));
            }
            WM_DPICHANGED => {
                let r = *(l.0 as *const RECT);
                with(|h| h.scale = (w.0 & 0xffff) as f32 / 96.0);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                return done;
            }
            WM_SIZE => {
                with(|h| {
                    h.app.win.maxed = w.0 as u32 == SIZE_MAXIMIZED;
                    if let Some(u) = &mut h.ui {
                        u.close_menu();
                    }
                    h.app.dirty = true;
                });
                return done;
            }
            // Windows runs its own loop while the window is moved or a dialog is open: keep drawing from a timer
            WM_ENTERSIZEMOVE => {
                SetTimer(Some(hwnd), TIMER, 8, None);
            }
            WM_EXITSIZEMOVE => {
                let _ = KillTimer(Some(hwnd), TIMER);
            }
            WM_TIMER if w.0 == TIMER => {
                with(Host::frame);
                return done;
            }
            WM_NCHITTEST => return LRESULT(with(|h| h.part(l)).unwrap_or(HTCLIENT) as isize),
            WM_NCMOUSEMOVE => {
                with(|h| {
                    let p = h.at_screen(l);
                    h.moved(p);
                });
            }
            WM_NCMOUSELEAVE => {
                with(|h| {
                    if !h.tracking {
                        h.left();
                    }
                });
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if w.0 as u32 == HTMAXBUTTON => return done,
            WM_NCLBUTTONUP if w.0 as u32 == HTMAXBUTTON => {
                with(|h| h.app.reqs.push(Req::ToggleMax));
                requests();
                return done;
            }
            WM_NCLBUTTONDOWN => {
                with(|h| {
                    if let Some(u) = &mut h.ui {
                        u.close_menu();
                    }
                    h.app.dirty = true;
                });
            }
            WM_MOUSEMOVE => {
                with(|h| {
                    if !h.tracking {
                        let mut t = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        h.tracking = TrackMouseEvent(&raw mut t).is_ok();
                    }
                    let p = h.at(l);
                    h.moved(p);
                });
                return done;
            }
            WM_MOUSELEAVE => {
                with(|h| {
                    h.tracking = false;
                    h.left();
                });
                return done;
            }
            WM_SETCURSOR if l.0 as u32 & 0xffff == HTCLIENT => {
                with(|h| set_cursor(h.cursor()));
                return LRESULT(1);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                SetCapture(hwnd);
                with(|h| h.press(l, egui::PointerButton::Primary, true));
                return done;
            }
            WM_LBUTTONUP => {
                with(|h| h.press(l, egui::PointerButton::Primary, false));
                let_go();
                return done;
            }
            WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => {
                SetCapture(hwnd);
                with(|h| h.press(l, egui::PointerButton::Middle, true));
                return done;
            }
            WM_MBUTTONUP => {
                with(|h| h.press(l, egui::PointerButton::Middle, false));
                let_go();
                return done;
            }
            WM_RBUTTONDOWN | WM_RBUTTONDBLCLK | WM_RBUTTONUP => {
                with(|h| h.press(l, egui::PointerButton::Secondary, msg != WM_RBUTTONUP));
                return done;
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                with(|h| {
                    if let Some(u) = &mut h.ui {
                        let lines = f32::from((w.0 >> 16) as i16) / 120.0 * 3.0;
                        u.wheel(if msg == WM_MOUSEHWHEEL { -lines } else { lines }, msg == WM_MOUSEHWHEEL);
                    }
                    h.app.dirty = true;
                });
                return done;
            }
            WM_KEYDOWN => {
                let repeat = l.0 >> 30 & 1 == 1;
                let used = with(|h| {
                    // the character message that follows this key belongs to it
                    if !repeat && h.ui.as_ref().is_none_or(|u| !u.typing()) {
                        h.step_key = w.0 as u16;
                    }
                    h.key(VIRTUAL_KEY(w.0 as u16), repeat)
                });
                if used == Some(true) {
                    return done;
                }
            }
            WM_KEYUP => {
                with(|h| h.key_up(VIRTUAL_KEY(w.0 as u16)));
            }
            WM_CHAR => {
                with(|h| {
                    let u = w.0 as u16;
                    let c = match u {
                        0xd800..=0xdbff => {
                            h.high = u;
                            return;
                        }
                        0xdc00..=0xdfff => char::decode_utf16([h.high, u]).next().and_then(std::result::Result::ok),
                        _ => char::from_u32(u32::from(u)),
                    };
                    if let Some(c) = c.filter(|c| !c.is_control()) {
                        h.typed(c, l.0 >> 30 & 1 == 1);
                    }
                });
                return done;
            }
            WM_ACTIVATE if (w.0 & 0xffff) as u32 != WA_INACTIVE => mark_used(hwnd),
            // another window took the mouse with the button still down (mid-drag): the drag ends
            // there, as if the button came up
            WM_CAPTURECHANGED if l.0 != hwnd.0 as isize && (down_(VK_LBUTTON) || down_(VK_MBUTTON)) => {
                with(|h| {
                    if let (Some(u), Some(m)) = (&mut h.ui, h.mouse) {
                        for (key, b) in [(VK_LBUTTON, egui::PointerButton::Primary), (VK_MBUTTON, egui::PointerButton::Middle)] {
                            if down_(key) {
                                u.button(m.0, m.1, b, false);
                            }
                        }
                    }
                    h.app.hold_end();
                    h.app.dirty = true;
                });
            }
            WM_KILLFOCUS => {
                with(|h| {
                    h.app.win.drag = None;
                    h.app.hold_end();
                    if let Some(u) = &mut h.ui {
                        u.focus(false);
                    }
                    h.app.dirty = true;
                });
            }
            WM_SETFOCUS => {
                with(|h| {
                    if let Some(u) = &mut h.ui {
                        u.focus(true);
                    }
                });
            }
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                if c.dwData == 1 && !c.lpData.is_null() {
                    let n = (c.cbData / 2) as usize;
                    let s = std::slice::from_raw_parts(c.lpData.cast::<u16>(), n);
                    let p = String::from_utf16_lossy(&s[..n.saturating_sub(1)]);
                    with(|h| h.app.post(Msg::Path(p)));
                    if IsIconic(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(hwnd);
                    let _ = PostMessageW(Some(hwnd), WAKE, WPARAM(0), LPARAM(0));
                }
                return LRESULT(1);
            }
            WM_DESTROY => {
                WINDOW.store(0, Ordering::Relaxed);
                let _ = RevokeDragDrop(hwnd);
                PostQuitMessage(0);
                return done;
            }
            WAKE => return done,
            _ => {}
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

/// The pointer's shape, from the interface; none while the controls are hidden.
fn set_cursor(c: Option<egui::CursorIcon>) {
    // SAFETY: loads one of Windows' own cursors.
    unsafe {
        use egui::CursorIcon as C;
        let id = match c {
            None | Some(C::None) => {
                SetCursor(None);
                return;
            }
            Some(C::PointingHand) => IDC_HAND,
            Some(C::Text) => IDC_IBEAM,
            Some(C::ResizeHorizontal | C::ResizeEast | C::ResizeWest | C::ResizeColumn) => IDC_SIZEWE,
            Some(C::Grab | C::Grabbing | C::Move | C::AllScroll) => IDC_SIZEALL,
            Some(C::NotAllowed | C::NoDrop) => IDC_NO,
            Some(C::Wait) => IDC_WAIT,
            Some(C::Progress) => IDC_APPSTARTING,
            _ => IDC_ARROW,
        };
        SetCursor(LoadCursorW(None, id).ok());
    }
}

impl Host {
    fn cursor(&self) -> Option<egui::CursorIcon> {
        if self.app.win.idle && self.app.win.drag.is_none() {
            return None;
        }
        Some(self.ui.as_ref().map_or(egui::CursorIcon::Default, |u| u.cursor))
    }
}

// ---------- what the app asks for ----------

/// Carries out the app's requests. Outside `with`, since Windows calls back into the window from these.
fn requests() {
    let Some((hwnd, reqs)) = with(|h| (h.hwnd, std::mem::take(&mut h.app.reqs))) else { return };
    for r in reqs {
        request(hwnd, r);
    }
}

fn request(hwnd: HWND, r: Req) {
    // SAFETY: window, dialog and clipboard calls on the window's own thread.
    unsafe {
        let say = |s: String| {
            with(|h| h.app.say(s));
        };
        match r {
            Req::Minimize => {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            Req::ToggleMax => {
                let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
            }
            Req::Close => {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            Req::Fullscreen(on) => {
                let Some((style, to)) = with(|h| h.fullscreen(on)) else { return };
                SetWindowLongW(hwnd, GWL_STYLE, (style | WS_VISIBLE).0 as i32);
                if let Some(r) = to {
                    let _ = SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
                } else if let Some(p) = with(|h| h.placed) {
                    let _ = SetWindowPlacement(hwnd, &raw const p);
                    let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
                }
            }
            Req::OnTop(on) => {
                let z = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
                let _ = SetWindowPos(hwnd, Some(z), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            Req::Title(s) => {
                let _ = SetWindowTextW(hwnd, &HSTRING::from(format!("{s} - RadPlayer")));
            }
            Req::NewWindow(path) => {
                with(|h| h.app.spawn(move || Msg::NewWindow(new_window(path.as_deref()))));
            }
            Req::PickFile | Req::PickFolder => {
                if let Some(p) = pick(hwnd, matches!(r, Req::PickFolder)) {
                    with(|h| h.app.open_path(&p));
                }
            }
            Req::SaveClip { from, to, gif } => {
                let kind = if gif { (w!("GIF"), w!("*.gif"), w!("gif")) } else { (w!("MP4 video"), w!("*.mp4"), w!("mp4")) };
                if let Some(p) = save(hwnd, w!("Save clip"), &to, kind) {
                    with(|h| h.app.clip_saved(from, p));
                }
            }
            Req::SaveFrame { to } => {
                // the frame on screen now, whatever plays while the dialog is open
                let px = with(|h| h.pixels(0, 0));
                let Some(p) = save(hwnd, w!("Save frame"), &to, (w!("PNG image"), w!("*.png"), w!("png"))) else { return };
                match px.map(|x| x.and_then(|x| png(&x))) {
                    Some(Ok(d)) => say(std::fs::write(p, d).map_or_else(|e| format!("Couldn't save: {e}"), |()| "Frame saved".into())),
                    _ => say("Couldn't capture the frame".into()),
                }
            }
            Req::CopyFrame => {
                let ok = with(|h| h.pixels(0, 0)).is_some_and(|x| x.is_ok_and(|x| copy_picture(hwnd, &x).is_ok()));
                say(if ok { "Frame copied" } else { "Couldn't copy the frame" }.into());
            }
            Req::CopyText(s, tell) => {
                let t: Vec<u8> = wide(&s).iter().flat_map(|c| c.to_le_bytes()).collect();
                let ok = clipboard(hwnd, &[(CF_UNICODETEXT.0.into(), t)]).is_ok();
                with(|h| {
                    if ok && h.app.about.diag {
                        h.app.about.copied = Some(copied_until());
                    }
                });
                if tell || !ok {
                    say(if ok { "Copied" } else { "Couldn't copy" }.into());
                }
            }
            Req::CopyFile(p) => {
                let ok = copy_file(hwnd, &p).is_ok();
                let clip = with(|h| h.app.clip.done && h.app.clip.last.as_ref().is_some_and(|c| c.path == p)).unwrap_or(false);
                if ok && clip {
                    with(|h| h.app.clip.copied = Some(copied_until()));
                } else {
                    say(if ok { "Copied" } else { "Couldn't copy the file" }.into());
                }
            }
            Req::PasteInto => {
                if let Some(s) = clipboard_text(hwnd) {
                    with(|h| {
                        if let Some(u) = &mut h.ui {
                            u.paste(s);
                        }
                    });
                }
            }
            Req::DragClip(path) => {
                let still = with(|h| h.app.clip.still_px.as_ref().map(|p| Pixels { w: p.w, h: p.h, data: p.data.clone() })).flatten();
                if drag_out(hwnd, &path, still.as_ref()).is_err() {
                    say("Couldn't drag the clip".into());
                }
                // Windows kept the button's release for the drop: the interface hasn't seen it
                with(|h| {
                    if let (Some(u), Some(m)) = (&mut h.ui, h.mouse) {
                        u.button(m.0, m.1, egui::PointerButton::Primary, false);
                    }
                });
            }
            Req::Still => {
                with(|h| {
                    if let Ok(p) = h.pixels(192, 108) {
                        h.app.fresh.push((Fresh::Still, p));
                    }
                });
            }
        }
        with(|h| h.app.dirty = true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Early;
    use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    /// A renderer on a hidden window, and a test video's first frame and its engine.
    fn stage(video: &str) -> (Renderer, Arc<Frame>, Engine) {
        let (r, f, e, _) = staged(video, false);
        (r, f, e)
    }

    /// As `stage`, in the order the app starts: the video opens before the graphics device is ready,
    /// so the engine makes the early picture, which comes too.
    fn stage_early(video: &str) -> (Renderer, Arc<Frame>, Early) {
        let (r, f, _, p) = staged(video, true);
        (r, f, p.expect("no early picture"))
    }

    fn staged(video: &str, early: bool) -> (Renderer, Arc<Frame>, Engine, Option<Early>) {
        let wait = |what: &str, mut done: Box<dyn FnMut() -> bool + '_>| {
            let t = Instant::now();
            while !done() {
                assert!(t.elapsed().as_secs() < 20, "no {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // SAFETY: plain window and COM calls.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, 640, 360, None, None, None, None).unwrap();
            let gpu = Gpu::new().unwrap();
            let e = Engine::new(|| {});
            let path = format!("{}/test/media/{video}", env!("CARGO_MANIFEST_DIR"));
            let mut picture = None;
            if early {
                e.open(&path, 0.0);
                wait(
                    "early picture",
                    Box::new(|| {
                        picture = e.take_early();
                        picture.is_some()
                    }),
                );
                e.set_gpu(gpu.clone());
            } else {
                e.set_gpu(gpu.clone());
                e.open(&path, 0.0);
            }
            let mut frame = None;
            wait(
                "frame",
                Box::new(|| {
                    frame = e.now().frame;
                    frame.is_some()
                }),
            );
            (Renderer::new(gpu, h, (640, 360)).unwrap(), frame.unwrap(), e, picture)
        }
    }

    /// Compares a BGRA picture's pixels with ffmpeg's own decoding.
    fn check(px: &[u8], width: usize, want: &[(usize, usize, [i32; 3])]) {
        for (x, y, rgb) in want {
            let i = (y * width + x) * 4;
            let got = [px[i + 2], px[i + 1], px[i]].map(i32::from);
            assert!(got.iter().zip(rgb).all(|(a, b)| (a - b).abs() <= 4), "at {x},{y}: {got:?}, not {rgb:?}");
        }
    }

    const BARS: [(usize, usize, [i32; 3]); 6] = [
        (10, 90, [253, 0, 0]),
        (80, 90, [0, 254, 0]),
        (140, 90, [253, 253, 0]),
        (180, 90, [0, 0, 254]),
        (240, 170, [254, 0, 253]),
        (310, 30, [0, 255, 255]),
    ];

    /// The first three would differ if it were mirrored.
    const TURNED: [(usize, usize, [i32; 3]); 6] = [
        (28, 12, [253, 0, 0]),
        (32, 20, [253, 0, 0]),
        (32, 24, [253, 0, 0]),
        (90, 10, [253, 0, 0]),
        (90, 90, [0, 254, 0]),
        (10, 300, [0, 255, 255]),
    ];

    #[test]
    fn frames_have_the_right_colours() {
        let (r, f, _) = stage("steps.mp4");
        assert_eq!(f.shown, (320, 180));
        check(&r.capture(&f, 320, 180).unwrap(), 320, &BARS);
    }

    /// The first frame is decoded on the CPU and the rest on the graphics card when it can: they
    /// must look the same.
    #[test]
    fn frames_from_the_card_match_the_first() {
        let (r, _, e) = stage("steps.mp4");
        e.seek(2.0);
        let t = Instant::now();
        let f = loop {
            if let Some(f) = e.now().frame.filter(|f| !e.seeking() && f.pts > 1.9) {
                break f;
            }
            assert!(t.elapsed().as_secs() < 20, "no frame");
            std::thread::sleep(Duration::from_millis(5));
        };
        if !e.media().unwrap().on_card {
            eprintln!("no video decoding on this graphics card; only the CPU was checked");
        }
        assert_eq!(f.shown, (320, 180));
        check(&r.capture(&f, 320, 180).unwrap(), 320, &BARS);
    }

    /// The picture painted before the graphics device is ready looks as Direct3D draws it, so
    /// nothing changes when it takes over: every pixel within rounding, in each format and turned.
    fn early_matches_direct3d(video: &str, size: (u32, u32)) -> Pixels {
        let (r, f, (p, shown)) = stage_early(video);
        assert_eq!((p.w, p.h, shown), (size.0, size.1, size), "{video}");
        let d3d = r.capture(&f, size.0, size.1).unwrap();
        let worst = p.data.iter().zip(&d3d).enumerate().filter(|(i, _)| i % 4 != 3).map(|(_, (a, b))| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 3, "{video}: differs by up to {worst}");
        p
    }

    #[test]
    fn the_early_picture_matches_direct3d() {
        check(&early_matches_direct3d("steps.mp4", (320, 180)).data, 320, &BARS);
    }

    #[test]
    fn the_early_picture_matches_direct3d_in_10_bits_and_4_2_2_and_4_4_4() {
        for v in ["steps-10bit.mp4", "steps-422.mp4", "steps-444.mp4"] {
            early_matches_direct3d(v, (320, 180));
        }
    }

    #[test]
    fn the_early_picture_is_turned() {
        check(&early_matches_direct3d("turned.mp4", (180, 320)).data, 180, &TURNED);
    }

    /// Once the graphics device is ready, Direct3D shows the first frame, so no picture is made.
    #[test]
    fn no_early_picture_once_the_graphics_device_is_ready() {
        let (_, _, e) = stage("steps.mp4");
        assert!(e.take_early().is_none());
    }

    #[test]
    fn rotated_videos_are_upright() {
        let (r, f, _) = stage("turned.mp4");
        assert_eq!(f.shown, (180, 320));
        check(&r.capture(&f, 180, 320).unwrap(), 180, &TURNED);
    }

    /// The interface drawn by Direct3D and on the CPU (first.rs) over the same picture, `size` pixels at
    /// `scale`, with `set` done to the app first: how far apart they are, as the mean difference per
    /// colour value and the share of values more than 24 apart.
    fn cpu_and_direct3d(size: (u32, u32), scale: f32, set: impl Fn(&mut App)) -> (f64, f64) {
        let (mut r, f, _) = stage("steps.mp4");
        r.resize(size).unwrap();
        let at = (0, 0, size.0, size.1);
        let mut app = App::new(Engine::new(|| {}), Arc::new(|| {}));
        app.engine.set_gpu(r.gpu.clone());
        app.set_volume(0.0, true);
        app.open_path(&format!("{}/test/media/alpha.mp4", env!("CARGO_MANIFEST_DIR")));
        until(&mut app, "the video", |a| a.engine.now().frame.is_some() && a.ready());
        app.win.idle = false;
        set(&mut app);
        let mut u = Ui::new(&r.gpu.dev, None).unwrap();
        r.blurred(Some(&f), at).unwrap();
        r.draw(Some(&f), at).unwrap();
        u.frame(&mut app, &r.gpu.ctx, r.target().unwrap(), size, scale, r.blur_view()).unwrap();
        // SAFETY: a plain COM call.
        let back: ID3D11Texture2D = unsafe { r.swap.GetBuffer(0).unwrap() };
        let gpu = r.gpu.read(&back, size.0, size.1).unwrap();
        let mut cpu = r.capture(&f, size.0, size.1).unwrap();
        Ui::prepare().soft_frame(&mut app, &mut cpu, size, scale);
        let diff: Vec<u8> = gpu.iter().zip(&cpu).map(|(a, b)| a.abs_diff(*b)).collect();
        let mean = diff.iter().map(|d| f64::from(*d)).sum::<f64>() / diff.len() as f64;
        let far = diff.iter().filter(|d| **d > 24).count() as f64 / diff.len() as f64;
        (mean, far)
    }

    /// The two may differ by a rounding here and there, and along edges; a feature the CPU doesn't draw
    /// the way Direct3D does (a new kind of texture or blending, say) shows as much more.
    fn close((mean, far): (f64, f64)) {
        assert!(mean < 0.5 && far < 0.005, "mean difference {mean:.3}, {:.3}% of values far apart", far * 100.0);
    }

    #[test]
    fn the_interface_on_the_cpu_matches_direct3d() {
        close(cpu_and_direct3d((1280, 800), 1.0, |_| {}));
    }

    #[test]
    fn the_interface_on_the_cpu_matches_direct3d_with_a_menu_open() {
        close(cpu_and_direct3d((1280, 800), 1.0, |a| a.open = crate::app::Open::Settings));
    }

    #[test]
    fn the_interface_on_the_cpu_matches_direct3d_at_150_percent() {
        close(cpu_and_direct3d((1920, 1200), 1.5, |_| {}));
    }

    #[test]
    fn the_controls_show_over_the_early_picture() {
        // no graphics device, as at startup: the video opens on the CPU and makes an early picture
        let mut app = App::new(Engine::new(|| {}), Arc::new(|| {}));
        app.set_volume(0.0, true);
        app.start(None, None, Some(format!("{}/test/media/alpha.mp4", env!("CARGO_MANIFEST_DIR"))));
        until(&mut app, "the early picture", |a| a.engine.early_media().is_some());
        app.tick();
        assert!(app.starting.is_some() && !app.ready(), "it only loads once its frame is on the graphics card");
        // drawn as loaded, with its length, so the controls show
        assert!(app.as_loaded(|a| a.starting.is_none() && a.dur() > 1.0));
        // and still opening after
        assert!(app.starting.is_some() && app.media.is_none());
    }

    #[test]
    fn a_recording_starts_in_the_windows_size_and_shows_with_its_picture() {
        let folder = std::env::temp_dir().join(format!("radplayer-window-e4d-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("recording.e4d");
        std::fs::write(&file, crate::e4d::read::tests::file(4, &[crate::e4d::read::tests::object()])).unwrap();
        let mut app = App::new(Engine::new(|| {}), Arc::new(|| {}));
        app.set_volume(0.0, true);
        app.start(None, None, Some(file.to_string_lossy().into_owned()));
        until(&mut app, "the recording", App::ready);
        // it's loaded, with nothing to show yet
        assert!(app.tick().0.frame.is_none());
        assert!(patience(&app) > Duration::ZERO, "the window waits for its picture");
        // nothing is drawn before there's a graphics device, and by then the size is known
        begin(&app, &Gpu::new().unwrap(), (1000, 700));
        assert_eq!(app.engine.view().size, (1000, 700));
        drop(app);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_screens_refresh_rate_is_exact() {
        let rate = |n, d| rate_of(DISPLAYCONFIG_RATIONAL { Numerator: n, Denominator: d });
        assert_eq!((rate(240, 1), rate(60000, 1001)), (Some(240.0), Some(60000.0 / 1001.0)));
        assert_eq!([rate(0, 0), rate(60, 0), rate(1, 1)], [None; 3], "not known");
    }

    #[test]
    fn the_interface_draws_over_the_video() {
        let (mut r, f, _) = stage("steps.mp4");
        let at = (0, 0, 640, 360);
        r.blurred(Some(&f), at).unwrap();
        r.draw(Some(&f), at).unwrap();
        // with nothing open, the interface is the "Drop a video or folder here" screen
        let mut app = App::new(Engine::new(|| {}), Arc::new(|| {}));
        // the fonts are ready from the first frame
        let mut u = Ui::new(&r.gpu.dev, None).unwrap();
        u.frame(&mut app, &r.gpu.ctx, r.target().unwrap(), (640, 360), 1.0, r.blur_view()).unwrap();
        // SAFETY: a plain COM call.
        let back: ID3D11Texture2D = unsafe { r.swap.GetBuffer(0).unwrap() };
        let px = r.gpu.read(&back, 640, 360).unwrap();
        // the video still shows where there's nothing over it
        check(&px, 640, &[(20, 340, [253, 0, 0])]);
        // and the heading leaves white pixels across the middle
        let white =
            (172..212).flat_map(|y| (100..540).map(move |x| (y * 640 + x) * 4)).filter(|i| px[*i..*i + 3].iter().all(|c| *c > 230)).count();
        assert!(white > 300, "text: {white}");
        // and again after the window is resized, with nothing holding its old buffer
        drop(back);
        r.resize((320, 180)).unwrap();
        r.draw(Some(&f), (0, 0, 320, 180)).unwrap();
        u.frame(&mut app, &r.gpu.ctx, r.target().unwrap(), (320, 180), 1.5, None).unwrap();
    }

    /// Runs the app without its window until `done`.
    fn until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
        let t = Instant::now();
        while !done(app) {
            assert!(t.elapsed().as_secs() < 60, "timed out: {what}");
            app.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Seeks to `t`, then draws the app and saves it as `docs/<name>`.
    fn shot(app: &mut App, r: &mut Renderer, u: &mut Ui, t: f64, name: &str) {
        app.seek_to(t);
        until(app, "the seek", |a| !a.engine.seeking() && a.engine.now().frame.is_some_and(|f| (f.pts - t).abs() < 0.5));
        let (w, h) = r.size;
        app.win.size = (w as f32, h as f32);
        // the controls show, as when the pointer is over the window, without the messages and the
        // play/pause flash the steps here left
        (app.win.idle, app.win.osd, app.win.flash) = (false, None, None);
        // pictures are ready from the second frame
        for _ in 0..3 {
            let (now, _) = app.tick();
            let f = now.frame.as_deref();
            let at = f.map_or((0, 0, w, h), |f| fit_box(f64::from(f.shown.0), f64::from(f.shown.1), w, h));
            r.blurred(f, at).unwrap();
            r.draw(f, at).unwrap();
            let blur = r.blur_view();
            u.frame(app, &r.gpu.ctx, r.target().unwrap(), (w, h), 1.0, blur).unwrap();
        }
        // SAFETY: a plain COM call.
        let back: windows::Win32::Graphics::Direct3D11::ID3D11Texture2D = unsafe { r.swap.GetBuffer(0).unwrap() };
        let data = r.gpu.read(&back, w, h).unwrap();
        let path = format!("{}/docs/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::write(&path, png(&Pixels { w, h, data }).unwrap()).unwrap();
        println!("wrote {path}");
    }

    /// Makes the README screenshots, docs/player.png and docs/clip.png, from a video. They use the
    /// real renderer and interface on a hidden window, so nothing shows on screen and nothing plays
    /// out loud. Not a check, so it only runs when asked:
    ///
    ///   $env:RADPLAYER_SHOTS_VIDEO = "C:\videos\clip.mp4"
    ///   cargo test --release readme_screenshots -- --ignored --nocapture
    ///
    /// RADPLAYER_SHOTS_AT is the player shot's time in seconds (default: a third of the way in). The clip
    /// shot selects ten seconds from RADPLAYER_SHOTS_CLIP_AT (default: RADPLAYER_SHOTS_AT). The clip
    /// panel's sizes need ffmpeg.exe on PATH.
    #[test]
    #[ignore = "makes the README screenshots; needs RADPLAYER_SHOTS_VIDEO"]
    fn readme_screenshots() {
        let video = std::env::var("RADPLAYER_SHOTS_VIDEO").expect("set RADPLAYER_SHOTS_VIDEO to a video");
        let num = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f64>().ok());
        let (w, h) = (1280, 720);
        // SAFETY: plain window and COM calls; the window is never shown.
        let hwnd = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, w as i32, h as i32, None, None, None, None).unwrap()
        };
        let gpu = Gpu::new().unwrap();
        let e = Engine::new(|| {});
        e.set_gpu(gpu.clone());
        let mut app = App::new(e, Arc::new(|| {}));
        // silent while it opens and plays; the shots are taken paused, with the volume up
        app.set_volume(0.0, true);
        // a release build has no badge in the title bar
        app.build.kind = crate::about::Kind::Release;
        app.open_path(&video);
        until(&mut app, "the video", |a| a.ready() && a.starting.is_none());
        app.set_playing(false);
        app.set_volume(1.0, false);
        let mut r = Renderer::new(gpu, hwnd, (w, h)).unwrap();
        let mut u = Ui::new(&r.gpu.dev, None).unwrap();
        let at = num("RADPLAYER_SHOTS_AT").unwrap_or(app.dur() / 3.0);
        shot(&mut app, &mut r, &mut u, at, "player.png");

        let c0 = num("RADPLAYER_SHOTS_CLIP_AT").unwrap_or(at);
        let c1 = (c0 + 10.0).min(app.dur());
        app.act(keys::Action::Clip, false);
        app.seek_to(c0);
        until(&mut app, "the clip's start", |a| !a.engine.seeking());
        app.act(keys::Action::ClipSet(crate::logic::range::Edge::Start), false);
        app.seek_to(c1);
        until(&mut app, "the clip's end", |a| !a.engine.seeking());
        app.act(keys::Action::ClipSet(crate::logic::range::Edge::End), false);
        until(&mut app, "the encoders", |a| a.enc.is_some());
        shot(&mut app, &mut r, &mut u, f64::midpoint(c0, c1), "clip.png");
    }

    /// Draws the app as the window does until `done` and nothing moves any more (egui asks for no
    /// frame soon), then saves it as `<dir>/<name>.png`. The controls show, without the messages and
    /// the play/pause flash the steps before left, so each screen looks the same every time.
    fn screen(app: &mut App, r: &mut Renderer, u: &mut Ui, dir: &std::path::Path, name: &str, done: impl Fn(&App) -> bool) {
        let (w, h) = r.size;
        let t = Instant::now();
        for n in 0.. {
            // asked first: what's drawn after it is at least as new
            let done = done(app);
            let (now, _) = app.tick();
            (app.win.idle, app.win.osd, app.win.flash, app.win.snack) = (false, None, None, None);
            let f = now.frame.as_deref();
            let at = f.map_or((0, 0, w, h), |f| fit_box(f64::from(f.shown.0), f64::from(f.shown.1), w, h));
            r.blurred(f, at).unwrap();
            r.draw(f, at).unwrap();
            let blur = r.blur_view();
            u.frame(app, &r.gpu.ctx, r.target().unwrap(), (w, h), 1.0, blur).unwrap();
            let calm = u.wake.is_none_or(|at| at > Instant::now() + Duration::from_millis(200));
            if n >= 3 && calm && app.fresh.is_empty() && done {
                break;
            }
            assert!(t.elapsed().as_secs() < 60, "timed out: {name}");
            std::thread::sleep(Duration::from_millis(10));
        }
        // SAFETY: a plain COM call.
        let back: windows::Win32::Graphics::Direct3D11::ID3D11Texture2D = unsafe { r.swap.GetBuffer(0).unwrap() };
        let data = r.gpu.read(&back, w, h).unwrap();
        let path = dir.join(format!("{name}.png"));
        std::fs::write(&path, png(&Pixels { w, h, data }).unwrap()).unwrap();
        println!("wrote {}", path.display());
    }

    /// Draws the interface's screens, kept in test/screens like golden files so a pull request's diff
    /// shows what it changes. Build draws them on every pull request and commits the ones that
    /// differ (`cargo xtask screens`); drawn on a PC with a graphics card they come out a little
    /// different, so the kept ones only come from Build. The real renderer and interface on a hidden
    /// window, with the test videos (or a copy of them in RADPLAYER_SCREENS_MEDIA, as Build makes with
    /// fixed dates), thumbnailed with ffmpeg.exe from PATH. Not a check, so it only runs when asked:
    ///
    ///   $env:RADPLAYER_SCREENS = "$env:TEMP\screens"
    ///   cargo test window::tests::ui_screens -- --ignored --exact
    ///
    /// A new screen goes at the end, with a name of its own, and is drawn the same every time: no
    /// clock, no tooltip, no text caret.
    #[test]
    #[ignore = "draws the interface's screens; needs RADPLAYER_SCREENS"]
    fn ui_screens() {
        use crate::app::Open;
        use crate::logic::range::Edge;
        use crate::logic::subs as ls;
        let dir = std::path::PathBuf::from(std::env::var_os("RADPLAYER_SCREENS").expect("set RADPLAYER_SCREENS to a folder"));
        std::fs::create_dir_all(&dir).unwrap();
        let media = std::env::var("RADPLAYER_SCREENS_MEDIA").unwrap_or_else(|_| format!("{}/test/media", env!("CARGO_MANIFEST_DIR")));
        let (w, h) = (1280, 720);
        // SAFETY: plain window and COM calls; the window is never shown.
        let hwnd = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, w as i32, h as i32, None, None, None, None).unwrap()
        };
        let gpu = Gpu::new().unwrap();
        let e = Engine::new(|| {});
        e.set_gpu(gpu.clone());
        let mut app = App::new(e, Arc::new(|| {}));
        app.set_volume(0.0, true);
        // the same in every build: a pull request's number and commit would show as a change
        app.build =
            crate::about::BuildInfo { kind: crate::about::Kind::Release, pr: None, commit: None, run: None, run_id: None, ..app.build };
        let mut r = Renderer::new(gpu, hwnd, (w, h)).unwrap();
        let mut u = Ui::new(&r.gpu.dev, None).unwrap();
        let mut shoot = |app: &mut App, u: &mut Ui, name: &str, done: &dyn Fn(&App) -> bool| screen(app, &mut r, u, &dir, name, done);

        shoot(&mut app, &mut u, "empty", &|_| true);

        // with Windows' separators, as the folder lists it, or Up next shows it twice
        app.open_path(&std::path::Path::new(&media).join("alpha.mp4").to_string_lossy());
        until(&mut app, "the video", |a| a.ready() && a.starting.is_none());
        app.set_playing(false);
        let at = (app.dur() / 2.0).min(1.0);
        app.seek_to(at);
        let still = move |a: &App| !a.engine.seeking() && a.engine.now().frame.is_some_and(|f| (f.pts - at).abs() < 0.1);
        shoot(&mut app, &mut u, "player", &still);

        app.show(Open::Side);
        let thumbs = |a: &App| {
            a.list.thumb_jobs == 0
                && !a.list.visible.is_empty()
                // each row on screen has its picture, or there's none to have (as run_thumbs sees it)
                && a.list.visible.iter().all(|p| {
                    a.list.thumbs.get(p).is_some_and(|t| !t.loading && (t.img.is_some() || t.bad || (t.known && t.path.is_none())))
                })
        };
        shoot(&mut app, &mut u, "up-next", &|a| still(a) && thumbs(a));

        app.show(Open::Settings);
        shoot(&mut app, &mut u, "settings", &still);

        app.show(Open::Info);
        let info = |a: &App| (a.info.probe.is_some() || a.info.probe_err) && !a.info.counting;
        shoot(&mut app, &mut u, "info", &|a| still(a) && info(a));

        // a clip from a quarter to three quarters of the video
        let (c0, c1) = (app.dur() / 4.0, app.dur() * 3.0 / 4.0);
        for (t, edge) in [(c0, Edge::Start), (c1, Edge::End)] {
            app.seek_to(t);
            until(&mut app, "the clip's edge", |a| !a.engine.seeking());
            app.act(keys::Action::ClipSet(edge), false);
        }
        app.seek_to(at);
        shoot(&mut app, &mut u, "clip", &|a| still(a) && info(a) && a.enc.is_some());
        app.set_custom(true);
        shoot(&mut app, &mut u, "clip-custom", &still);
        app.set_custom(false);
        let was = app.fmt();
        app.set_format(crate::clip::Format::Gif);
        app.set_custom(true);
        shoot(&mut app, &mut u, "clip-gif-custom", &|a| still(a) && !a.gif_measuring());
        app.set_custom(false);
        app.set_format(was);

        app.show(Open::None);
        let mid = (w as f32 / 2.0, h as f32 * 0.4);
        u.pointer_moved(mid.0, mid.1);
        u.button(mid.0, mid.1, egui::PointerButton::Secondary, true);
        u.button(mid.0, mid.1, egui::PointerButton::Secondary, false);
        shoot(&mut app, &mut u, "menu", &still);
        u.close_menu();
        u.pointer_gone();

        app.show_about(true);
        shoot(&mut app, &mut u, "about", &still);

        app.show_diag(true);
        shoot(&mut app, &mut u, "diagnostics", &|a| still(a) && a.list.thumb_jobs == 0 && a.enc.is_some() && a.about.cache.is_some());

        app.show_about(false);
        app.open_path(&std::path::Path::new(&media).join("subs").join("inside.mkv").to_string_lossy());
        until(&mut app, "the video with subtitles", |a| a.ready() && a.starting.is_none());
        app.set_playing(false);
        // in the first subtitle, after the keyframe it follows: subtitles are read from there on
        app.seek_to(0.9);
        app.set_subs(Some(0));
        let still = |a: &App| !a.engine.seeking() && (a.t - 0.9).abs() < 0.05 && !a.subs.shown.is_empty();
        shoot(&mut app, &mut u, "subtitles", &still);
        app.show(Open::Settings);
        app.page = crate::app::Page::Subs;
        shoot(&mut app, &mut u, "subtitles-menu", &still);
        app.page = crate::app::Page::SubLook;
        shoot(&mut app, &mut u, "subtitles-options", &still);
        let mut look = app.prefs.sub_look;
        // Proportional Serif, a blue window at 50% and an outline
        for (i, choice) in
            [(ls::FAMILY, 1), (ls::COLOUR, 1), (ls::BACK_OPACITY, 0), (ls::WINDOW_COLOUR, 4), (ls::WINDOW_OPACITY, 2), (ls::EDGE, 4)]
        {
            look[i] = choice;
        }
        app.set_sub_look(look);
        let font = |a: &App| still(a) && a.subs.fonts.iter().any(|f| f.1.is_some());
        shoot(&mut app, &mut u, "subtitles-styled", &font);
        app.set_subs(None);
        app.show(Open::None);
        shoot(&mut app, &mut u, "subtitles-off", &|a| !a.engine.seeking() && a.subs.shown.is_empty());
        app.show(Open::Settings);
        shoot(&mut app, &mut u, "settings-subtitles", &|a| !a.engine.seeking() && a.subs.shown.is_empty());

        // a recording of a game whose files aren't here: tests never have them
        app.show(Open::None);
        let recordings = std::env::temp_dir().join("radplayer-screens-e4d");
        std::fs::create_dir_all(&recordings).unwrap();
        let file = recordings.join("recording.e4d");
        std::fs::write(&file, crate::e4d::read::tests::file(4, &[crate::e4d::read::tests::object()])).unwrap();
        app.open_path(&file.to_string_lossy());
        until(&mut app, "the recording", |a| a.ready() && a.starting.is_none());
        app.set_playing(false);
        app.seek_to(1.0);
        shoot(&mut app, &mut u, "game-files-failed", &|a| !a.engine.seeking() && a.engine.supply().failed);

        // the download, partway
        app.engine.set_supply(|s| (s.bar, s.part) = (true, Some(0.4)));
        shoot(&mut app, &mut u, "game-files-downloading", &|a| !a.engine.seeking());
        app.engine.set_supply(|s| (s.bar, s.part) = (false, None));

        // one with everything that can be switched off
        let row = |kind: &str, p| serde_json::json!({"type": kind, "elapsed_s": 0.1, "payload": p});
        let upstairs = serde_json::json!({"x": 3202, "y": 3202, "plane": 1, "id": 10, "type": 10, "orientation": 0});
        let rows = [
            row("osrs.object", serde_json::json!({"scope": "baseline", "objects": [upstairs]})),
            row("osrs.camera", serde_json::json!({"camera": [3200.5, 3192.5, 600, 0, 200, 1026, 765, 513]})),
            row("osrs.click", serde_json::json!({"action": "walk", "at": [100, 100], "canvas": [765, 503]})),
            row("osrs.chatbox", serde_json::json!({"kind": "game", "text": "Hello"})),
        ];
        let file = recordings.join("switches.e4d");
        std::fs::write(&file, crate::e4d::read::tests::file(4, &rows)).unwrap();
        app.open_path(&file.to_string_lossy());
        until(&mut app, "the other recording", |a| a.ready() && a.starting.is_none() && a.free_camera().is_some());
        app.set_playing(false);
        app.seek_to(1.0);
        app.show(Open::Settings);
        shoot(&mut app, &mut u, "settings-recording", &|a| !a.engine.seeking());

        app.show(Open::None);
        app.see_as_recorded(false);
        shoot(&mut app, &mut u, "free-camera", &|a| !a.engine.seeking());

        // the true tile, and the step buttons around the time
        let ground = serde_json::json!({"base_x": 3168, "base_y": 3168, "plane": 0, "x": 0,
            "tiles": vec![vec![serde_json::json!([23_484, 0, 0, 0]); 104]; 104], "heights": vec![vec![0; 105]; 105]});
        let rows = [
            row("osrs.region", serde_json::json!({"base_x": 3168, "base_y": 3168})),
            row("osrs.ground", ground),
            row("osrs.camera", serde_json::json!({"camera": [3200.5, 3192.5, 600, 0, 200, 1026, 765, 513]})),
        ];
        let file = recordings.join("tile.e4d");
        std::fs::write(&file, crate::e4d::read::tests::file(4, &rows)).unwrap();
        app.open_path(&file.to_string_lossy());
        until(&mut app, "the last recording", |a| a.ready() && a.starting.is_none() && a.free_camera().is_some());
        app.set_playing(false);
        app.seek_to(1.0);
        let (show, _) = app.game_shown().unwrap();
        app.show_game(crate::e4d::Show { tile: true, ..show });
        u.pointer_moved(315.0, h as f32 - 36.0);
        shoot(&mut app, &mut u, "recording-true-tile", &|a| !a.engine.seeking());
    }

    /// The window's state with a file open, on a hidden window. The test's thread has it from then on. Only
    /// one test at a time does: the app has one window, and some programs that draw over others' crash when
    /// two threads show pictures at once.
    fn hidden(path: &str) -> std::sync::MutexGuard<'static, ()> {
        static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let alone = ALONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (w, h) = (1024, 576);
        // SAFETY: plain window and COM calls; the window is never shown.
        let hwnd = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, w, h, None, None, None, None).unwrap()
        };
        let gpu = Gpu::new().unwrap();
        let e = Engine::new(|| {});
        e.set_gpu(gpu.clone());
        let mut app = App::new(e, Arc::new(|| {}));
        app.set_volume(0.0, true);
        app.open_path(path);
        let host = Host {
            hwnd,
            app,
            rend: Some(Renderer::new(gpu, hwnd, (w as u32, h as u32)).unwrap()),
            ui: None,
            prepared: None,
            ui_shown: false,
            mouse: None,
            shown: None,
            scale: 1.0,
            placed: WINDOWPLACEMENT::default(),
            // as if already shown, so it isn't
            visible: true,
            tracking: false,
            awake: false,
            screen: HMONITOR::default(),
            step_key: 0,
            high: 0,
            started: Instant::now(),
        };
        HOST.with(|h| *h.borrow_mut() = Some(host));
        alone
    }

    /// Runs the loop as `run` does, for `ms`, or until `done`.
    fn spin(ms: u64, done: &dyn Fn(&Host) -> bool) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            let wait = step();
            if with(|h| done(h)).unwrap_or(false) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(u64::from(wait.min(10))));
        }
        false
    }

    fn pressed(vk: VIRTUAL_KEY) {
        with(|h| {
            h.key(vk, false);
            h.typed(char::from(vk.0 as u8).to_ascii_lowercase(), false);
        });
    }

    fn held(vk: VIRTUAL_KEY, ms: u64) {
        pressed(vk);
        spin(ms, &|_| false);
        with(|h| h.key_up(vk));
        spin(2000, &|h| !h.app.roam.active());
    }

    /// Whether F asks for full screen, which isn't done.
    fn f_fills_the_screen() -> bool {
        pressed(VK_F);
        let asked = with(|h| std::mem::take(&mut h.app.reqs)).unwrap();
        with(|h| {
            h.app.win.full = false;
            h.key_up(VK_F);
        });
        asked.iter().any(|r| matches!(r, Req::Fullscreen(_)))
    }

    /// The camera's keys, as the window gets them.
    fn camera_keys(path: &str) {
        let _alone = hidden(path);
        let opened = spin(60_000, &|h| h.app.ready() && h.app.starting.is_none() && h.shown.is_some() && h.app.free_camera().is_some());
        assert!(opened, "the recording didn't open");
        with(|h| h.app.set_playing(false));
        let at = || with(|h| h.app.engine.view().loose).unwrap();
        assert!(f_fills_the_screen());
        // the arrow keys turn it, and don't seek or change the volume
        with(|h| h.app.seek_to(1.));
        assert!(spin(20_000, &|h| !h.app.engine.seeking() && (h.app.shown_t() - 1.).abs() < 0.05), "it didn't seek");
        spin(200, &|_| false);
        let now = || with(|h| (h.app.shown_t(), h.app.prefs.volume, h.app.engine.view().recorded)).unwrap();
        let start = now();
        assert!(start.2);
        for (key, i, way) in [(VK_RIGHT, 0, 1.), (VK_LEFT, 0, -1.), (VK_UP, 1, 1.), (VK_DOWN, 1, -1.)] {
            let camera = || with(|h| h.app.engine.pose()).flatten().map(|p| [p.camera.yaw, p.camera.pitch]).unwrap();
            let was = camera();
            held(key, 200);
            // seeking and the volume say so
            let said = with(|h| h.app.win.osd.as_ref().map(|o| o.0.clone())).flatten();
            assert!(said.as_deref().is_none_or(|s| s == "Free camera enabled"), "{key:?}: {said:?}");
            spin(2000, &|h| !h.app.turn.active());
            spin(200, &|_| false);
            let by = camera()[i] - was[i];
            assert!(((by + 1024.).rem_euclid(2048.) - 1024.) * way > 1., "{key:?}: {by}");
        }
        let end = now();
        assert!((end.0 - start.0).abs() < 0.05 && end.1 == start.1 && !end.2, "{start:?} {end:?}");
        with(|h| h.app.see_as_recorded(true));
        // turned or zoomed, but still around the player
        with(|h| h.app.see_as_recorded(false));
        assert!(f_fills_the_screen());
        spin(200, &|_| false);
        assert_eq!((at(), with(|h| h.app.away())), (None, Some(false)));
        let mut last = [0.; 3];
        for key in [VK_W, VK_A, VK_S, VK_D, VK_R] {
            held(key, 200);
            let now = at().unwrap();
            assert!((0..3).any(|i| (now[i] - last[i]).abs() > 50.), "{key:?}: {last:?} {now:?}");
            last = now;
        }
        // now F goes down
        assert!(!f_fills_the_screen());
        held(VK_F, 200);
        assert!(at().unwrap()[2] < last[2] - 50.);
        with(|h| h.app.see_as_recorded(true));
        assert!(f_fills_the_screen() && at().is_none());
        // R is enough to leave the player
        with(|h| h.app.see_as_recorded(false));
        held(VK_R, 200);
        assert!(at().is_some() && !f_fills_the_screen());
        HOST.with(|h| h.borrow_mut().take());
    }

    #[test]
    fn f_is_full_screen_until_the_camera_leaves_the_player() {
        use crate::e4d::read::tests::file;
        let camera = serde_json::json!({"camera": [3200.5, 3193.5, 900, 0, 200, 1026, 765, 513]});
        let path = std::env::temp_dir().join(format!("radplayer-camera-keys-{}.e4d", std::process::id()));
        std::fs::write(&path, file(4, &[serde_json::json!({"type": "osrs.camera", "elapsed_s": 0.1, "payload": camera})])).unwrap();
        camera_keys(&path.to_string_lossy());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_arrow_keys_still_seek_in_a_video() {
        let _alone = hidden(&format!("{}/test/media/alpha.mp4", env!("CARGO_MANIFEST_DIR")));
        assert!(spin(20_000, &|h| h.app.ready() && h.app.starting.is_none()), "the video didn't open");
        with(|h| {
            h.app.set_playing(false);
            h.app.seek_to(0.);
        });
        assert!(spin(20_000, &|h| !h.app.engine.seeking() && h.app.shown_t() < 0.1));
        pressed(VK_RIGHT);
        assert!(spin(20_000, &|h| h.app.shown_t() > 0.5), "it didn't seek");
        pressed(VK_LEFT);
        assert!(spin(20_000, &|h| h.app.shown_t() < 0.1), "it didn't seek back");
        HOST.with(|h| h.borrow_mut().take());
    }

    #[test]
    fn one_buttons_drag_goes_on_when_the_other_comes_up() {
        let _alone = hidden(&format!("{}/test/media/alpha.mp4", env!("CARGO_MANIFEST_DIR")));
        let hwnd = with(|h| h.hwnd).unwrap();
        // a message, with the buttons that are down after it
        let send = |msg, left: bool, middle: bool| {
            let mut keys = [0u8; 256];
            keys[usize::from(VK_LBUTTON.0)] = u8::from(left) << 7;
            keys[usize::from(VK_MBUTTON.0)] = u8::from(middle) << 7;
            // SAFETY: a live array of the size it takes, and this thread's window, whose host is set.
            unsafe {
                SetKeyboardState(&keys).unwrap();
                proc(hwnd, msg, WPARAM(0), LPARAM(0));
                GetCapture() == hwnd
            }
        };
        assert!(send(WM_MBUTTONDOWN, false, true) && send(WM_LBUTTONDOWN, true, true));
        assert!(send(WM_LBUTTONUP, false, true), "the middle button still drags");
        assert!(!send(WM_MBUTTONUP, false, false));
        assert!(send(WM_LBUTTONDOWN, true, false) && send(WM_MBUTTONDOWN, true, true));
        assert!(send(WM_MBUTTONUP, true, false), "the left button still drags");
        assert!(!send(WM_LBUTTONUP, false, false));
    }

    #[test]
    #[ignore = "needs a recording, and downloads from the archive"]
    fn a_real_recordings_camera_has_its_keys() {
        camera_keys(&std::env::var("RADCLIP_E4D").unwrap());
    }

    /// How many tiles a second the camera really goes with a key held, as Windows repeats it: with several
    /// frame rates, playing and paused.
    #[test]
    #[ignore = "needs a recording, and downloads from the archive"]
    fn the_camera_is_as_fast_with_any_frame_rate() {
        let _alone = hidden(&std::env::var("RADCLIP_E4D").unwrap());
        let whole = |h: &Host| h.shown.is_some() && h.app.free_camera().is_some() && !h.app.engine.supply().loading;
        assert!(spin(90_000, &whole));
        let at = || with(|h| h.app.engine.view().loose).unwrap().unwrap();
        let mut bad = vec![];
        for playing in [false, true] {
            for (key, fps) in [(VK_W, 30), (VK_A, 60), (VK_S, 144), (VK_D, 240), (VK_W, 1000)] {
                with(|h| {
                    h.app.engine.look(|v| v.loose = None);
                    h.app.see_as_recorded(true);
                    h.app.seek_to(1.0);
                    h.app.set_playing(playing);
                });
                spin(300, &|_| false);
                let (start, mut repeat, mut frames, mut from) = (Instant::now(), Instant::now(), 0, None);
                let (mut last, mut gaps) = ((std::ptr::null(), Instant::now()), vec![]);
                pressed(key);
                // full speed after 8 cycles
                while start.elapsed() < Duration::from_millis(1700) {
                    let frame = Instant::now();
                    if repeat.elapsed() > Duration::from_millis(33) {
                        with(|h| h.key(key, true));
                        repeat = Instant::now();
                    }
                    step();
                    frames += 1;
                    let now = with(|h| h.shown.as_ref().map_or(std::ptr::null(), Arc::as_ptr)).unwrap();
                    if now != last.0 {
                        gaps.push(last.1.elapsed().as_secs_f64() * 1000.);
                        last = (now, Instant::now());
                    }
                    if from.is_none() && start.elapsed() > Duration::from_millis(500) {
                        (from, frames) = (Some((Instant::now(), at())), 0);
                        gaps.clear();
                    }
                    std::thread::sleep(Duration::from_secs_f64(1. / f64::from(fps)).saturating_sub(frame.elapsed()));
                }
                step();
                let (t, a) = from.unwrap();
                let (took, b) = (t.elapsed().as_secs_f64(), at());
                with(|h| h.key_up(key));
                spin(1500, &|h| !h.app.roam.active());
                let speed = (a[0] - b[0]).hypot(a[1] - b[1]) / 128. / took;
                gaps.sort_by(f64::total_cmp);
                let (average, worst) = (gaps.iter().sum::<f64>() / gaps.len() as f64, gaps[gaps.len() - 1]);
                println!("playing {playing}, {:.0} frames a second: {speed:.2} tiles a second", f64::from(frames) / took);
                println!("  a new picture every {average:.1} ms, at most {worst:.1}");
                if (speed - 36. * 50. / 128.).abs() > 0.6 {
                    bad.push(speed);
                }
            }
        }
        HOST.with(|h| h.borrow_mut().take());
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// Takes the camera away from the player the moment a recording is shown for the first time:
    /// `RADCLIP_GAME` is a new folder for the game's files. Pictures on the way, and after it, go into
    /// `RADCLIP_SHOTS`.
    #[test]
    #[ignore = "needs a recording and an empty folder, and downloads from the archive"]
    fn the_camera_goes_where_nothing_is_downloaded() {
        let shots = std::path::PathBuf::from(std::env::var_os("RADCLIP_SHOTS").unwrap());
        let _alone = hidden(&std::env::var("RADCLIP_E4D").unwrap());
        with(|h| h.app.set_playing(false));
        let start = Instant::now();
        let whole = |h: &Host| h.shown.is_some() && h.app.free_camera().is_some() && !h.app.engine.supply().loading;
        assert!(spin(90_000, &whole), "{:?}", with(|h| h.app.engine.supply()));
        println!("shown after {:?}", start.elapsed());
        let look = || with(|h| h.pixels(0, 0).unwrap()).unwrap();
        let save = |name: String, p: &Pixels| std::fs::write(shots.join(name), crate::picture::png(p).unwrap()).unwrap();
        save("start.png".into(), &look());
        let start = Instant::now();
        pressed(VK_W);
        let (mut last, mut changed, mut bar, mut slowest) = (look(), start.elapsed(), false, Duration::ZERO);
        let mut next = 500;
        let mut up = false;
        while start.elapsed() < Duration::from_secs(45) && start.elapsed() < changed + Duration::from_secs(12) {
            let step = Instant::now();
            spin(15, &|_| false);
            slowest = slowest.max(step.elapsed());
            if !up && start.elapsed() > Duration::from_secs(4) {
                with(|h| h.key_up(VK_W));
                up = true;
            }
            bar |= with(|h| h.app.engine.supply().bar).unwrap();
            let now = look();
            let dark = now.data.chunks(4).filter(|p| p[..3] == [0; 3]).count() * 100 / (now.data.len() / 4);
            if now.data != last.data {
                (last, changed) = (now, start.elapsed());
            }
            if start.elapsed().as_millis() > next {
                println!("{:?}: last changed at {changed:?}, {dark}% black, {:?}", start.elapsed(), with(|h| h.app.engine.supply()));
                save(format!("{next:05}.png"), &last);
                next += if next < 6000 { 500 } else { 3000 };
            }
        }
        println!("whole after {changed:?}, the bar showed: {bar}, the window waited {slowest:?} at most");
        save("end.png".into(), &last);
        HOST.with(|h| h.borrow_mut().take());
    }

    /// The window's own loop, on a hidden window: when egui asks to draw again later, it has to,
    /// even with the video paused and nothing else changing. A tooltip that waits is such a frame.
    /// The pointer moves are handed to the window's code, so the real pointer doesn't move.
    #[test]
    fn a_tooltip_that_waits_shows_with_the_video_paused() {
        let _alone = hidden(&format!("{}/test/media/alpha.mp4", env!("CARGO_MANIFEST_DIR")));
        assert!(spin(20_000, &|h| h.app.ready() && h.app.starting.is_none() && h.ui.is_some()), "the video didn't open");
        with(|h| h.app.set_playing(false));
        // until it settles: nothing left to draw
        spin(500, &|_| false);
        assert!(!with(|h| h.ui.as_ref().unwrap().tooltip()).unwrap());
        with(|h| h.ui.as_ref().unwrap().tooltip_delay(0.2));
        let clip = with(|h| h.ui.as_ref().unwrap().named("Clip")).unwrap();
        assert_eq!(clip.len(), 1, "{clip:?}");
        with(|h| h.moved((clip[0].center().x, clip[0].center().y)));
        let shown = spin(1000, &|h| h.ui.as_ref().unwrap().tooltip());
        HOST.with(|h| h.borrow_mut().take());
        assert!(shown, "no tooltip");
    }
}
