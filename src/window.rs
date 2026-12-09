//! The window: startup, input, drawing on time, and what the app asks of Windows.
//!
//! Startup is ordered for the first frame: the video opens and the graphics device is made on their own
//! threads while this one makes the window, which shows with the video already in it. The device
//! takes longest, so the first frame and the interface are painted on the CPU while it gets ready
//! (first.rs), and Direct3D draws over them from then on.

use crate::actions::copied_until;
use crate::app::{App, Fresh, Msg, Req};
use crate::engine::Engine;
use crate::gpu::{Frame, Gpu, Renderer};
use crate::logic::{keys, player::fit_box};
use crate::picture::{png, Pixels};
use crate::ui::{key_of, Ui};
use crate::{recover, timing};
use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use windows::core::{implement, w, Ref, Result, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_PRESENT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("RadClipWindow");
const WAKE: u32 = WM_APP + 1;
const TIMER: usize = 1;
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

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Passes a path on to the copy of the app that's already running. False if there's none or it
/// didn't take the path, so this copy should run.
pub fn hand_over(path: Option<&str>) -> bool {
    // SAFETY: plain calls; the mutex is kept for the life of the process, and the copied data outlives
    // the message.
    unsafe {
        let Ok(m) = CreateMutexW(None, true, w!("Local\\RadClip.single")) else { return false };
        if GetLastError() != ERROR_ALREADY_EXISTS {
            let _ = m;
            return false;
        }
        // it may still be making its window
        for _ in 0..60 {
            if let Ok(h) = FindWindowW(CLASS, None) {
                let full = path.map(|p| std::path::absolute(p).map_or_else(|_| p.to_string(), |p| p.to_string_lossy().into_owned()));
                let data = wide(full.as_deref().unwrap_or(""));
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
        if let Some(ms) = std::env::var("RADCLIP_SLOW_GPU_MS").ok().and_then(|v| v.parse().ok()) {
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
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW | top,
            CLASS,
            w!("RadClip"),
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
        first_size(hwnd, scale);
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
        app.engine.set_gpu(gpu.clone());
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

unsafe fn monitor(hwnd: HWND) -> MONITORINFO {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &raw mut m);
    m
}

/// 1280×800 at the screen's scale, kept on the screen.
unsafe fn first_size(hwnd: HWND, scale: f32) {
    let a = monitor(hwnd).rcWork;
    let mut r = RECT::default();
    let _ = GetWindowRect(hwnd, &raw mut r);
    let (w, h) = (((1280.0 * scale) as i32).min(a.right - a.left), ((800.0 * scale) as i32).min(a.bottom - a.top));
    let (x, y) = (r.left.min(a.right - w).max(a.left), r.top.min(a.bottom - h).max(a.top));
    let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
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
            let patience = if self.app.starting.is_some() { 400 } else { 0 };
            if now.frame.is_none() && self.started.elapsed() < Duration::from_millis(patience) {
                return 5;
            }
        }
        // SAFETY: plain window calls.
        let (size, hidden) = unsafe { (client(self.hwnd), self.visible && IsIconic(self.hwnd).as_bool()) };
        if hidden || size.0 == 0 || size.1 == 0 {
            return ms(wait).max(5);
        }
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
        if let (Some(u), Some(k)) = (&mut self.ui, key_of(vk.0)) {
            u.modifiers(down_(VK_SHIFT), down_(VK_CONTROL), down_(VK_MENU));
            u.key(k, false, false);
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

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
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
            let _ = ReleaseCapture();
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
        WM_KILLFOCUS | WM_CAPTURECHANGED if msg == WM_KILLFOCUS => {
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

/// The pointer's shape, from the interface; none while the controls are hidden.
unsafe fn set_cursor(c: Option<egui::CursorIcon>) {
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
        // SAFETY: window, dialog and clipboard calls on the window's own thread.
        unsafe { request(hwnd, r) };
    }
}

unsafe fn request(hwnd: HWND, r: Req) {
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
        Req::Close | Req::Quit => {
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
            let _ = SetWindowTextW(hwnd, &HSTRING::from(format!("{s} - RadClip")));
        }
        Req::PickFile | Req::PickFolder => {
            if let Some(p) = pick(hwnd, matches!(r, Req::PickFolder)) {
                with(|h| h.app.open_path(&p));
            }
        }
        Req::SaveClip { from, to, gif } => {
            let kind = if gif { (w!("GIF"), w!("*.gif"), w!("gif")) } else { (w!("MP4 video"), w!("*.mp4"), w!("mp4")) };
            if let Some(p) = save(hwnd, w!("Save clip"), &to, kind) {
                with(|h| h.app.clip_saved(&from, p));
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

/// Drags a file out of the window as a copy, the way Explorer does: the shell's own description of
/// the file, so folders, the desktop and other apps take it as they take a file from Explorer, with
/// `still` under the pointer. Returns when it's dropped or cancelled, with the video still playing.
unsafe fn drag_out(hwnd: HWND, path: &str, still: Option<&Pixels>) -> Result<()> {
    let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
    let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
    if let Some(p) = still {
        let helper: Result<IDragSourceHelper> = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER);
        if let (Ok(helper), Some(bmp)) = (helper, bitmap(p)) {
            let img = SHDRAGIMAGE {
                sizeDragImage: SIZE { cx: p.w as i32, cy: p.h as i32 },
                ptOffset: POINT { x: p.w as i32 / 2, y: p.h as i32 / 2 },
                hbmpDragImage: bmp,
                crColorKey: COLORREF(0xffff_ffff),
            };
            // the helper owns the bitmap from here; without a picture the drag still works
            if helper.InitializeFromBitmap(&raw const img, &data).is_err() {
                let _ = DeleteObject(bmp.into());
            }
        }
    }
    SetTimer(Some(hwnd), TIMER, 8, None);
    DRAGGING_OUT.store(true, Ordering::Relaxed);
    let mut effect = DROPEFFECT_NONE;
    let r = DoDragDrop(&data, &IDropSource::from(DragSource), DROPEFFECT_COPY, &raw mut effect);
    DRAGGING_OUT.store(false, Ordering::Relaxed);
    let _ = KillTimer(Some(hwnd), TIMER);
    r.ok()
}

/// Set while the finished clip is dragged out, so the window doesn't take it back: dropped there, it
/// would open the clip and close the panel showing it.
static DRAGGING_OUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A top-down 32-bit bitmap of `p`, for the drag picture.
unsafe fn bitmap(p: &Pixels) -> Option<HBITMAP> {
    let bi = crate::first::bitmap_info((p.w, p.h));
    let mut bits = std::ptr::null_mut();
    let bmp = CreateDIBSection(None, &raw const bi, DIB_RGB_COLORS, &raw mut bits, None, 0).ok()?;
    std::ptr::copy_nonoverlapping(p.data.as_ptr(), bits.cast::<u8>(), p.data.len());
    Some(bmp)
}

#[implement(IDropSource)]
struct DragSource;

impl IDropSource_Impl for DragSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> windows::core::HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            windows::core::HRESULT(0)
        }
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> windows::core::HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Shows a file dialog, with the video still playing behind it.
unsafe fn ask(hwnd: HWND, d: &IFileDialog) -> Option<String> {
    SetTimer(Some(hwnd), TIMER, 8, None);
    let r = d.Show(Some(hwnd)).and_then(|()| d.GetResult()).and_then(|i| i.GetDisplayName(SIGDN_FILESYSPATH));
    let _ = KillTimer(Some(hwnd), TIMER);
    let p = r.ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0.cast()));
    s
}

unsafe fn pick(hwnd: HWND, folder: bool) -> Option<String> {
    let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
    let _ = d.SetTitle(if folder { w!("Open a folder of videos") } else { w!("Open a video") });
    let o = d.GetOptions().ok()?;
    if folder {
        d.SetOptions(o | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
    } else {
        let f = [
            COMDLG_FILTERSPEC { pszName: w!("Videos"), pszSpec: w!("*.mp4;*.m4v;*.mkv;*.webm;*.mov;*.ogv") },
            COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
        ];
        d.SetOptions(o | FOS_FORCEFILESYSTEM).ok()?;
        d.SetFileTypes(&f).ok()?;
    }
    ask(hwnd, &d)
}

unsafe fn save(hwnd: HWND, title: PCWSTR, to: &str, kind: (PCWSTR, PCWSTR, PCWSTR)) -> Option<String> {
    use crate::logic::format::{base_of, dir_of};
    let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
    let _ = d.SetTitle(title);
    let _ = d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: kind.0, pszSpec: kind.1 }]);
    let _ = d.SetDefaultExtension(kind.2);
    let _ = d.SetFileName(&HSTRING::from(base_of(to)));
    if let Ok(f) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir_of(to)), None) {
        let _ = d.SetFolder(&f);
    }
    ask(hwnd, &d)
}

/// Replaces what's on the clipboard.
unsafe fn clipboard(hwnd: HWND, items: &[(u32, Vec<u8>)]) -> Result<()> {
    // another program may have it open for a moment
    let mut open = OpenClipboard(Some(hwnd));
    for _ in 0..10 {
        if open.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        open = OpenClipboard(Some(hwnd));
    }
    open?;
    let put = || -> Result<()> {
        EmptyClipboard()?;
        for (format, data) in items {
            let m = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
            let p = GlobalLock(m);
            if p.is_null() {
                return Err(Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), p.cast(), data.len());
            let _ = GlobalUnlock(m);
            SetClipboardData(*format, Some(HANDLE(m.0)))?;
        }
        Ok(())
    };
    let r = put();
    let _ = CloseClipboard();
    r
}

/// A picture as PNG (what browsers and chat apps take) and as a bitmap (everything else).
unsafe fn copy_picture(hwnd: HWND, p: &Pixels) -> Result<()> {
    let h = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: p.w as i32,
        biHeight: p.h as i32,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let mut dib = std::slice::from_raw_parts((&raw const h).cast::<u8>(), size_of::<BITMAPINFOHEADER>()).to_vec();
    for row in p.data.chunks_exact((p.w * 4) as usize).rev() {
        dib.extend_from_slice(row);
    }
    clipboard(hwnd, &[(RegisterClipboardFormatW(w!("PNG")), png(p)?), (CF_DIB.0.into(), dib)])
}

/// The file itself, so it pastes into chat apps and Explorer.
unsafe fn copy_file(hwnd: HWND, path: &str) -> Result<()> {
    let h = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, pt: POINT::default(), fNC: false.into(), fWide: true.into() };
    let mut d = std::slice::from_raw_parts((&raw const h).cast::<u8>(), size_of::<DROPFILES>()).to_vec();
    d.extend(path.encode_utf16().chain([0, 0]).flat_map(u16::to_le_bytes));
    clipboard(hwnd, &[(CF_HDROP.0.into(), d)])
}

unsafe fn clipboard_text(hwnd: HWND) -> Option<String> {
    OpenClipboard(Some(hwnd)).ok()?;
    let s = GetClipboardData(CF_UNICODETEXT.0.into()).ok().and_then(|h| {
        let m = HGLOBAL(h.0);
        let p = GlobalLock(m).cast::<u16>();
        let s = (!p.is_null()).then(|| PWSTR(p).to_string().ok()).flatten();
        let _ = GlobalUnlock(m);
        s
    });
    let _ = CloseClipboard();
    s
}

/// Files dragged onto the window.
#[implement(IDropTarget)]
struct Drop;

unsafe fn dropped(d: Ref<IDataObject>) -> Option<String> {
    let f = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let mut m = d.as_ref()?.GetData(&raw const f).ok()?;
    let h = HDROP(m.u.hGlobal.0);
    let mut b = vec![0u16; DragQueryFileW(h, 0, None) as usize + 1];
    let n = DragQueryFileW(h, 0, Some(&mut b)) as usize;
    ReleaseStgMedium(&raw mut m);
    (n > 0).then(|| String::from_utf16_lossy(&b[..n]))
}

fn hover(on: bool) {
    with(|h| (h.app.win.drop, h.app.dirty) = (on, true));
}

impl IDropTarget_Impl for Drop_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: Windows passes a live data object and effect.
        unsafe {
            let ok = !DRAGGING_OUT.load(Ordering::Relaxed) && dropped(d).is_some();
            hover(ok);
            *e = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        let on = with(|h| h.app.win.drop).unwrap_or(false);
        // SAFETY: as above.
        unsafe { *e = if on { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        hover(false);
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        hover(false);
        // SAFETY: as above.
        unsafe {
            if DRAGGING_OUT.load(Ordering::Relaxed) {
                *e = DROPEFFECT_NONE;
                return Ok(());
            }
            *e = DROPEFFECT_COPY;
            if let Some(p) = dropped(d) {
                with(|h| h.app.open_path(&p));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Early;
    use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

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
        let gpu = r.read(&back, size.0, size.1).unwrap();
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
        let px = r.read(&back, 640, 360).unwrap();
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
        let data = r.read(&back, w, h).unwrap();
        let path = format!("{}/docs/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::write(&path, png(&Pixels { w, h, data }).unwrap()).unwrap();
        println!("wrote {path}");
    }

    /// Makes the README screenshots, docs/player.png and docs/clip.png, from a video. They use the
    /// real renderer and interface on a hidden window, so nothing shows on screen and nothing plays
    /// out loud. Not a check, so it only runs when asked:
    ///
    ///   $env:RADCLIP_SHOTS_VIDEO = "C:\videos\clip.mp4"
    ///   cargo test --release readme_screenshots -- --ignored --nocapture
    ///
    /// RADCLIP_SHOTS_AT is the player shot's time in seconds (default: a third of the way in). The clip
    /// shot selects ten seconds from RADCLIP_SHOTS_CLIP_AT (default: RADCLIP_SHOTS_AT). The clip
    /// panel's sizes need ffmpeg.exe on PATH.
    #[test]
    #[ignore = "makes the README screenshots; needs RADCLIP_SHOTS_VIDEO"]
    fn readme_screenshots() {
        let video = std::env::var("RADCLIP_SHOTS_VIDEO").expect("set RADCLIP_SHOTS_VIDEO to a video");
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
        let at = num("RADCLIP_SHOTS_AT").unwrap_or(app.dur() / 3.0);
        shot(&mut app, &mut r, &mut u, at, "player.png");

        let c0 = num("RADCLIP_SHOTS_CLIP_AT").unwrap_or(at);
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

    /// The window's own loop, on a hidden window: when egui asks to draw again later, it has to,
    /// even with the video paused and nothing else changing. A tooltip that waits is such a frame.
    /// The pointer moves are handed to the window's code, so the real pointer doesn't move.
    #[test]
    fn a_tooltip_that_waits_shows_with_the_video_paused() {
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
        app.open_path(&format!("{}/test/media/alpha.mp4", env!("CARGO_MANIFEST_DIR")));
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
            step_key: 0,
            high: 0,
            started: Instant::now(),
        };
        HOST.with(|h| *h.borrow_mut() = Some(host));
        // runs the loop as `run` does, for `ms`, or until `done`
        let spin = |ms: u64, done: &dyn Fn(&Host) -> bool| {
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(ms) {
                let wait = step();
                if with(|h| done(h)).unwrap_or(false) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(u64::from(wait.min(10))));
            }
            false
        };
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
