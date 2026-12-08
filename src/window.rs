//! The window: startup, input, drawing on time, and what the app asks of Windows.
//!
//! Startup is ordered for the first frame: the video opens and the graphics device is made on their own
//! threads while this one makes the window, which shows with the video already in it. The interface
//! comes with the second frame.

use crate::app::{App, Fresh, Id, Msg, Req};
use crate::engine::Engine;
use crate::gfx::{png, Gfx, Pixels};
use crate::gpu::{Frame, Gpu, Renderer};
use crate::input::{copied_until, Cursor, EditKey};
use crate::logic::{keys, player::fit_box};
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
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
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

struct Host {
    hwnd: HWND,
    app: App,
    rend: Option<Renderer>,
    gfx: Option<Gfx>,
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

/// Passes a path on to the copy of the app that's already running. False if there's none.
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
                SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&raw const c as isize), SMTO_ABORTIFHUNG, 5000, None);
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }
}

pub fn run(start: impl FnOnce(&mut App)) -> Result<()> {
    let (tx, gpu) = mpsc::channel();
    std::thread::spawn(move || {
        let g = Gpu::new();
        timing::mark("graphics device");
        let _ = tx.send(g);
    });
    let wake = || {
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
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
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
        let gpu = gpu.recv().map_err(|_| Error::empty())??;
        app.engine.set_gpu(gpu.clone());
        let rend = Renderer::new(gpu, hwnd, client(hwnd))?;
        timing::mark("swap chain");
        let host = Host {
            hwnd,
            app,
            rend: Some(rend),
            gfx: None,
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

unsafe fn client(hwnd: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    let _ = GetClientRect(hwnd, &raw mut r);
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
        if !(new || resized || self.app.dirty || !self.visible) {
            return ms(wait);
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
            if self.app.moving || self.app.field.is_none() && !self.app.counting {
                return 0;
            }
            return ms(wait).min(100);
        }
        ms(wait)
    }

    fn draw(&mut self, frame: Option<Arc<Frame>>, size: (u32, u32)) -> Result<()> {
        let Some(r) = &mut self.rend else { return Err(DXGI_ERROR_DEVICE_REMOVED.into()) };
        if r.size != size {
            if let Some(g) = &mut self.gfx {
                g.release();
            }
            r.resize(size)?;
        }
        self.app.size = (size.0 as f32 / self.scale, size.1 as f32 / self.scale);
        let f = frame.as_deref().filter(|_| self.app.idx.is_some() && !self.app.error);
        let at = f.map_or((0, 0, size.0, size.1), |f| fit_box(f64::from(f.shown.0.max(1)), f64::from(f.shown.1.max(1)), size.0, size.1));
        // SAFETY: the wait object belongs to the swap chain; the rest are COM calls on live objects.
        unsafe {
            if let Some(w) = r.wait.filter(|_| self.visible) {
                WaitForSingleObject(w, 100);
            }
            // the interface comes with the second frame, so the first doesn't wait for it
            let ui = self.visible || f.is_none();
            if ui && self.gfx.is_none() {
                self.gfx = Some(Gfx::new(&r.gpu)?);
            }
            let panels = ui && (!self.app.idle || self.app.moving || self.app.open != crate::app::Open::None || self.app.ctx.is_some());
            let blur = if panels { Some(r.blurred(f, at)?) } else { None };
            r.draw(f, at)?;
            if let Some(g) = self.gfx.as_mut().filter(|_| ui) {
                g.begin(&r.swap, blur.as_ref(), self.scale)?;
                self.app.draw(g);
                g.end()?;
            }
            r.swap.Present(1, DXGI_PRESENT(0)).ok()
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
            if let Some(g) = &mut self.gfx {
                g.release();
            }
            return;
        }
        (self.gfx, self.shown) = (None, None);
        self.app.engine.drop_frames();
        self.app.lost_pictures();
        self.rend = None;
        // SAFETY: a plain window call.
        let size = unsafe { client(self.hwnd) };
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
        let (w, h) = self.app.size;
        if !self.app.full && !self.app.maxed {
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
        if self.app.drag.is_some() {
            return HTCLIENT;
        }
        match self.app.hit(x, y).map(|h| h.id) {
            Some(Id::Title) => HTCAPTION,
            // lets Windows 11 show its snap layouts
            Some(Id::Max) => HTMAXBUTTON,
            _ => HTCLIENT,
        }
    }

    fn key(&mut self, vk: VIRTUAL_KEY, repeat: bool) -> bool {
        let (shift, ctrl, alt) = (down(VK_SHIFT), down(VK_CONTROL), down(VK_MENU));
        let a = &mut self.app;
        if alt {
            return false;
        }
        if a.field.is_some() && a.ctx.is_none() {
            let k = match vk {
                VK_LEFT => EditKey::Left,
                VK_RIGHT => EditKey::Right,
                VK_HOME => EditKey::Home,
                VK_END => EditKey::End,
                VK_BACK => EditKey::Back,
                VK_DELETE => EditKey::Delete,
                VK_RETURN => EditKey::Enter,
                VK_ESCAPE => EditKey::Escape,
                VK_A if ctrl => EditKey::All,
                VK_X if ctrl => EditKey::Cut,
                VK_C if ctrl => EditKey::Copy,
                VK_V if ctrl => EditKey::Paste,
                VK_TAB => {
                    a.tab(shift);
                    return true;
                }
                _ => return false,
            };
            a.edit_key(k, shift, ctrl);
            return true;
        }
        if ctrl {
            return false;
        }
        let k = match vk {
            VK_TAB => {
                a.tab(shift);
                return true;
            }
            VK_RETURN => return a.press_tab(),
            VK_DOWN if a.menu_key(1) => return true,
            VK_UP if a.menu_key(-1) => return true,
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

    fn pixels(&self, w: u32, h: u32) -> Result<Pixels> {
        let (Some(r), Some(f)) = (&self.rend, &self.shown) else { return Err(Error::empty()) };
        let (w, h) = if w == 0 { f.shown } else { (w, h) };
        Ok(Pixels { w, h, data: r.capture(f, w, h)? })
    }
}

fn down(k: VIRTUAL_KEY) -> bool {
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
                h.app.maxed = w.0 as u32 == SIZE_MAXIMIZED;
                h.app.ctx = None;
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
                let (x, y) = h.at_screen(l);
                h.app.mouse_move(x, y);
            });
        }
        WM_NCMOUSELEAVE => {
            with(|h| {
                if !h.tracking {
                    h.app.mouse_leave();
                }
            });
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if w.0 as u32 == HTMAXBUTTON => return done,
        WM_NCLBUTTONUP if w.0 as u32 == HTMAXBUTTON => {
            with(|h| h.app.click(Id::Max));
            requests();
            return done;
        }
        WM_NCLBUTTONDOWN => {
            with(|h| (h.app.ctx, h.app.field, h.app.dirty) = (None, None, true));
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
                let (x, y) = h.at(l);
                h.app.mouse_move(x, y);
                set_cursor(h.app.cursor());
            });
            return done;
        }
        WM_MOUSELEAVE => {
            with(|h| {
                h.tracking = false;
                h.app.mouse_leave();
            });
            return done;
        }
        WM_SETCURSOR if l.0 as u32 & 0xffff == HTCLIENT => {
            with(|h| set_cursor(h.app.cursor()));
            return LRESULT(1);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            SetCapture(hwnd);
            with(|h| {
                let (x, y) = h.at(l);
                h.app.mouse_down(x, y, down(VK_SHIFT));
                if msg == WM_LBUTTONDBLCLK {
                    h.app.double_click();
                }
            });
            return done;
        }
        WM_LBUTTONUP => {
            with(|h| {
                let (x, y) = h.at(l);
                h.app.mouse_up(x, y);
            });
            let _ = ReleaseCapture();
            return done;
        }
        WM_RBUTTONUP => {
            with(|h| {
                let (x, y) = h.at(l);
                h.app.right_click(x, y);
            });
            return done;
        }
        WM_MOUSEWHEEL => {
            with(|h| h.app.wheel(f32::from((w.0 >> 16) as i16) / 120.0 * 100.0));
            return done;
        }
        WM_KEYDOWN => {
            let repeat = l.0 >> 30 & 1 == 1;
            let used = with(|h| {
                // the character message that follows this key belongs to it
                if !repeat && h.app.field.is_none() {
                    h.step_key = w.0 as u16;
                }
                h.key(VIRTUAL_KEY(w.0 as u16), repeat)
            });
            if used == Some(true) {
                return done;
            }
        }
        WM_KEYUP => {
            with(|h| {
                if h.step_key == w.0 as u16 {
                    h.app.hold_end();
                }
            });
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
                    h.app.typed(c, down(VK_SHIFT), l.0 >> 30 & 1 == 1);
                }
            });
            return done;
        }
        WM_KILLFOCUS | WM_CAPTURECHANGED if msg == WM_KILLFOCUS => {
            with(|h| h.app.cancel());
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

unsafe fn set_cursor(c: Cursor) {
    let id = match c {
        Cursor::Hidden => {
            SetCursor(None);
            return;
        }
        Cursor::Arrow => IDC_ARROW,
        Cursor::Hand => IDC_HAND,
        Cursor::Text => IDC_IBEAM,
        Cursor::Sideways => IDC_SIZEWE,
    };
    SetCursor(LoadCursorW(None, id).ok());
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
                with(|h| h.app.paste(&s));
            }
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
    with(|h| (h.app.drop, h.app.dirty) = (on, true));
}

impl IDropTarget_Impl for Drop_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: Windows passes a live data object and effect.
        unsafe {
            let ok = dropped(d).is_some();
            hover(ok);
            *e = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        let on = with(|h| h.app.drop).unwrap_or(false);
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
    use crate::gfx::{rect, text};
    use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

    /// A renderer on a hidden window, and a test video's first frame.
    fn stage(video: &str) -> (Renderer, Arc<Frame>) {
        // SAFETY: plain window and COM calls.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, 640, 360, None, None, None, None).unwrap();
            let gpu = Gpu::new().unwrap();
            let e = Engine::new(|| {});
            e.set_gpu(gpu.clone());
            e.open(&format!("{}/test/media/{video}", env!("CARGO_MANIFEST_DIR")), 0.0);
            let t = Instant::now();
            loop {
                if let Some(f) = e.now().frame {
                    return (Renderer::new(gpu, h, (640, 360)).unwrap(), f);
                }
                assert!(t.elapsed().as_secs() < 20, "no frame");
                std::thread::sleep(Duration::from_millis(5));
            }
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
        let (r, f) = stage("steps.mp4");
        assert_eq!(f.shown, (320, 180));
        check(&r.capture(&f, 320, 180).unwrap(), 320, &BARS);
    }

    #[test]
    fn rotated_videos_are_upright() {
        let (r, f) = stage("turned.mp4");
        assert_eq!(f.shown, (180, 320));
        check(&r.capture(&f, 180, 320).unwrap(), 180, &TURNED);
    }

    #[test]
    fn the_interface_draws_over_the_video() {
        let (mut r, f) = stage("steps.mp4");
        let at = (0, 0, 640, 360);
        let blur = r.blurred(Some(&f), at).unwrap();
        r.draw(Some(&f), at).unwrap();
        let mut g = Gfx::new(&r.gpu).unwrap();
        g.begin(&r.swap, Some(&blur), 1.0).unwrap();
        g.fill(rect(0.0, 0.0, 40.0, 40.0), 0.0, 0x336699ff);
        g.glass(rect(100.0, 100.0, 60.0, 60.0), 4.0, 0x00000000);
        g.text("██", 400.0, 100.0, 200.0, text(40.0), 0xffffffff);
        g.end().unwrap();
        // SAFETY: a plain COM call.
        let back: ID3D11Texture2D = unsafe { r.swap.GetBuffer(0).unwrap() };
        let px = r.read(&back, 640, 360).unwrap();
        let bars = BARS.map(|(x, y, c)| (x * 2, y * 2, c));
        check(&px, 640, &bars[1..4]);
        check(&px, 640, &[(20, 20, [0x33, 0x66, 0x99])]);
        let at = |x: usize, y: usize| px[(y * 640 + x) * 4 + 1];
        // glass over the green bar is blurred green, and text leaves white pixels
        assert!(at(150, 130) > 150, "glass: {}", at(150, 130));
        let white =
            (100..150).flat_map(|y| (400..460).map(move |x| (y * 640 + x) * 4)).filter(|i| px[*i..*i + 3].iter().all(|c| *c > 240)).count();
        assert!(white > 100, "text: {white}");
        // and again after the window is resized, with nothing holding its old buffer
        drop(back);
        g.release();
        r.resize((320, 180)).unwrap();
        r.draw(Some(&f), (0, 0, 320, 180)).unwrap();
        g.begin(&r.swap, None, 1.5).unwrap();
        g.end().unwrap();
    }
}
