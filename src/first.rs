//! What the window shows before the graphics device is ready, which takes the first tenth of a second
//! or so. The first frame, decoded on the CPU, is painted with GDI, and the interface is drawn over it
//! on the CPU (`ui::soft`) while Windows shows the window, so the two come on screen together. The
//! window is cloaked until then, so its blank surface never shows. Direct3D draws over all of it from
//! its first frame on.
//!
//! The interface needs its fonts, read on their own thread from launch. If they're late, the frame is
//! painted alone and the interface follows as soon as they're in.

use crate::app::App;
use crate::engine::Early;
use crate::logic::player::fit_box;
use crate::picture::Pixels;
use crate::timing;
use crate::ui::{Prepared, Ui};
use crate::window::{client, startup_news};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmFlush, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNORMAL, SetForegroundWindow, ShowWindow};
use windows::core::BOOL;

pub struct First {
    fonts: Option<JoinHandle<Prepared>>,
    prepared: Option<Prepared>,
    /// the first frame, once painted; kept to draw the interface over if its fonts come later
    early: Option<Early>,
    /// the interface has been painted over it
    drawn: bool,
}

impl First {
    /// Starts reading the interface's fonts.
    pub fn start() -> Self {
        let fonts = std::thread::spawn(|| {
            let p = Ui::prepare();
            startup_news();
            p
        });
        Self { fonts: Some(fonts), prepared: None, early: None, drawn: false }
    }

    /// Paints what's ready: the first frame and the interface over it, or the interface alone once its
    /// fonts are in.
    pub fn step(&mut self, hwnd: HWND, app: &mut App, scale: f32) {
        if self.early.is_none() {
            let Some((p, shown)) = app.engine.take_early() else { return };
            self.take_fonts();
            let size = client(hwnd);
            cloak(hwnd, true);
            self.drawn = if let Some(u) = self.prepared.as_mut() {
                // showing the window takes a while: the interface is drawn meanwhile
                let px = std::thread::scope(|sc| {
                    let t = sc.spawn(|| with_interface(app, u, &p, shown, size, scale));
                    show(hwnd, &p, shown, size);
                    t.join().ok().flatten()
                });
                px.is_some_and(|px| paint(hwnd, &px, size))
            } else {
                show(hwnd, &p, shown, size);
                false
            };
            cloak(hwnd, false);
            on_screen(true, self.drawn);
            self.early = Some((p, shown));
        } else if !self.drawn {
            self.take_fonts();
            if let (Some(u), Some((p, shown))) = (self.prepared.as_mut(), &self.early) {
                self.drawn = true;
                let size = client(hwnd);
                if let Some(px) = with_interface(app, u, p, *shown, size, scale) {
                    paint(hwnd, &px, size);
                    on_screen(false, true);
                }
            }
        }
    }

    /// The interface as far as it got, for Direct3D's first frame: waits for the fonts if they're
    /// still being read (the device came first).
    pub fn finish(mut self) -> Option<Prepared> {
        self.prepared.or_else(|| self.fonts.take().and_then(|f| f.join().ok()))
    }

    fn take_fonts(&mut self) {
        if self.prepared.is_none() && self.fonts.as_ref().is_some_and(JoinHandle::is_finished) {
            self.prepared = self.fonts.take().and_then(|f| f.join().ok());
        }
    }
}

/// Shows the window and paints the frame into it, fitted, black around it as Direct3D draws.
fn show(hwnd: HWND, p: &Pixels, shown: (u32, u32), size: (u32, u32)) {
    // SAFETY: window and GDI calls on the window's thread.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        let dc = GetDC(Some(hwnd));
        frame_on(dc, p, shown, size);
        ReleaseDC(Some(hwnd), dc);
    }
}

/// Keeps the window off the screen while it's painted, or shows it.
fn cloak(hwnd: HWND, on: bool) {
    // SAFETY: v lives through the call, and its size is passed with it.
    unsafe {
        let v = BOOL::from(on);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, (&raw const v).cast(), size_of::<BOOL>() as u32);
    }
}

/// Notes for startup.txt when what was just painted is on screen: once the compositor has shown it,
/// waited for aside, so the window's thread can take the graphics device the moment it's ready.
fn on_screen(frame: bool, interface: bool) {
    std::thread::spawn(move || {
        // SAFETY: a plain DWM call.
        let _ = unsafe { DwmFlush() };
        if frame {
            timing::first_frame_shown();
        }
        if interface {
            timing::interface_shown();
        }
    });
}

/// The frame fitted into `size` on `dc`, black around it, stretched by GDI.
fn frame_on(dc: HDC, p: &Pixels, shown: (u32, u32), (w, h): (u32, u32)) {
    if p.data.len() < p.w as usize * p.h as usize * 4 {
        return;
    }
    // SAFETY: GDI calls; the pixels are checked above to be as many as their size says.
    unsafe {
        let (x, y, bw, bh) = fit_box(f64::from(shown.0.max(1)), f64::from(shown.1.max(1)), w, h);
        let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
        for r in [
            (0, 0, w as i32, y),
            (0, y + bh as i32, w as i32, h as i32),
            (0, y, x, y + bh as i32),
            (x + bw as i32, y, w as i32, y + bh as i32),
        ] {
            FillRect(dc, &RECT { left: r.0, top: r.1, right: r.2, bottom: r.3 }, black);
        }
        SetStretchBltMode(dc, HALFTONE);
        StretchDIBits(
            dc,
            x,
            y,
            bw as i32,
            bh as i32,
            0,
            0,
            p.w as i32,
            p.h as i32,
            Some(p.data.as_ptr().cast()),
            &bitmap_info((p.w, p.h)),
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

/// The frame as `frame_on` paints it, with the interface drawn over it: `size` pixels, BGRA.
fn with_interface(app: &mut App, u: &mut Prepared, p: &Pixels, shown: (u32, u32), size: (u32, u32), scale: f32) -> Option<Vec<u8>> {
    // take in what the engine knows by now, as every frame does
    app.tick();
    // SAFETY: GDI calls on a memory DC and bitmap made and freed here; bits is the bitmap's memory,
    // size.0 × size.1 × 4 bytes.
    unsafe {
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(None, &bitmap_info(size), DIB_RGB_COLORS, &raw mut bits, None, 0).ok()?;
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, bmp.into());
        frame_on(dc, p, shown, size);
        let _ = GdiFlush();
        let px = std::slice::from_raw_parts_mut(bits.cast::<u8>(), (size.0 * size.1 * 4) as usize);
        app.as_loaded(|app| u.soft_frame(app, px, size, scale));
        timing::mark("interface drawn");
        let out = px.to_vec();
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bmp.into());
        Some(out)
    }
}

/// 32-bit pixels, rows top down.
pub fn bitmap_info((w, h): (u32, u32)) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Paints a whole-window picture into the window.
fn paint(hwnd: HWND, bgra: &[u8], size: (u32, u32)) -> bool {
    if bgra.len() < size.0 as usize * size.1 as usize * 4 {
        return false;
    }
    // SAFETY: GDI calls; bgra is checked above to hold the whole picture.
    unsafe {
        let dc = GetDC(Some(hwnd));
        let n = SetDIBitsToDevice(dc, 0, 0, size.0, size.1, 0, 0, 0, size.1, bgra.as_ptr().cast(), &bitmap_info(size), DIB_RGB_COLORS);
        ReleaseDC(Some(hwnd), dc);
        n > 0
    }
}
