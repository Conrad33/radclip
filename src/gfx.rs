//! Drawing the interface with Direct2D, in logical pixels. Colours are 0xRRGGBBAA.

use crate::gpu::{Gpu, BLUR_SCALE};
use std::collections::HashMap;
use std::rc::Rc;
use windows::core::{w, Interface, Result, HSTRING};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface, IDXGISwapChain1};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn has(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn cx(self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn inset(self, d: f32) -> Rect {
        rect(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
    /// A w×h box in the middle.
    pub fn centre(self, w: f32, h: f32) -> Rect {
        rect(self.cx() - w / 2.0, self.cy() - h / 2.0, w, h)
    }
    /// The part inside another rectangle.
    pub fn clip(self, o: Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        rect(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
    fn d2d(self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

/// How text looks.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Type {
    pub size: f32,
    pub bold: bool,
    /// lines to wrap onto at most; 1 cuts with an ellipsis
    pub lines: u32,
    /// line height, as a multiple of the size; 0 for the font's own
    pub lead: f32,
    /// digits all as wide as each other
    pub mono: bool,
}

pub const fn text(size: f32) -> Type {
    Type { size, bold: false, lines: 1, lead: 0.0, mono: false }
}

impl Type {
    pub const fn bold(self) -> Type {
        Type { bold: true, ..self }
    }
    pub const fn wrap(self, lines: u32, lead: f32) -> Type {
        Type { lines, lead, ..self }
    }
    pub const fn code(self) -> Type {
        Type { mono: true, ..self }
    }
}

#[derive(PartialEq, Eq, Hash)]
struct TextKey(String, u32, bool, u32, u32, bool, u32);

struct Laid {
    layout: IDWriteTextLayout,
    w: f32,
    h: f32,
    used: u32,
}

/// Decoded pixels (premultiplied BGRA), made off the main thread.
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

pub type Image = Rc<ID2D1Bitmap1>;

pub struct Gfx {
    c: ID2D1DeviceContext,
    factory: ID2D1Factory1,
    write: IDWriteFactory,
    family: HSTRING,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle1,
    target: Option<ID2D1Bitmap1>,
    glass: Option<ID2D1BitmapBrush>,
    laid: HashMap<TextKey, Laid>,
    paths: HashMap<&'static str, ID2D1PathGeometry1>,
    frame: u32,
    /// everything drawn is faded by this
    pub alpha: f32,
    pub scale: f32,
}

fn win(c: u32, alpha: f32) -> D2D1_COLOR_F {
    let f = |s: u32| (c >> s & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: f(24), g: f(16), b: f(8), a: f(0) * alpha }
}

impl Gfx {
    pub fn new(gpu: &Gpu) -> Result<Gfx> {
        // SAFETY: COM calls on objects made here, on one thread.
        unsafe {
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)?;
            let dev = factory.CreateDevice(&gpu.dev.cast::<IDXGIDevice>()?)?;
            let c = dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            c.SetUnitMode(D2D1_UNIT_MODE_DIPS);
            c.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            c.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = c.CreateSolidColorBrush(&win(0xffffffff, 1.0), None)?;
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 4.0,
                    ..Default::default()
                },
                None,
            )?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts = None;
            write.GetSystemFontCollection(&raw mut fonts, false)?;
            let has = |name: &HSTRING| {
                let (mut i, mut ok) = (0, windows::core::BOOL(0));
                fonts.as_ref().is_some_and(|f| f.FindFamilyName(name, &raw mut i, &raw mut ok).is_ok() && ok.as_bool())
            };
            let family = ["Segoe UI", "Open Sans"].map(HSTRING::from).into_iter().find(has).unwrap_or_else(|| "Tahoma".into());
            Ok(Gfx {
                c,
                factory,
                write,
                family,
                brush,
                round,
                target: None,
                glass: None,
                laid: HashMap::new(),
                paths: HashMap::new(),
                frame: 0,
                alpha: 1.0,
                scale: 1.0,
            })
        }
    }

    /// Lets go of the window's buffer, before it's resized.
    pub fn release(&mut self) {
        // SAFETY: plain COM calls.
        unsafe { self.c.SetTarget(None) };
        self.target = None;
        self.glass = None;
    }

    fn bitmap_of(&self, s: &IDXGISurface, options: D2D1_BITMAP_OPTIONS, dpi: f32) -> Result<ID2D1Bitmap1> {
        let p = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: dpi,
            dpiY: dpi,
            bitmapOptions: options,
            ..Default::default()
        };
        // SAFETY: the surface is live and the properties match it.
        unsafe { self.c.CreateBitmapFromDxgiSurface(s, Some(&raw const p)) }
    }

    /// Starts drawing on the window. `blur` is the small blurred picture for glass backgrounds.
    pub fn begin(&mut self, swap: &IDXGISwapChain1, blur: Option<&ID3D11Texture2D>, scale: f32) -> Result<()> {
        self.frame = self.frame.wrapping_add(1);
        if self.scale != scale {
            self.release();
            self.laid.clear();
        }
        self.scale = scale;
        self.alpha = 1.0;
        let dpi = 96.0 * scale;
        // SAFETY: COM calls on live objects; EndDraw follows in `end`.
        unsafe {
            if self.target.is_none() {
                let s: IDXGISurface = swap.GetBuffer(0)?;
                self.target = Some(self.bitmap_of(&s, D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, dpi)?);
            }
            self.glass = match blur {
                Some(t) => {
                    let b = self.bitmap_of(&t.cast()?, D2D1_BITMAP_OPTIONS_NONE, 96.0)?;
                    let k = BLUR_SCALE as f32 / scale;
                    let bp = D2D1_BITMAP_BRUSH_PROPERTIES {
                        extendModeX: D2D1_EXTEND_MODE_CLAMP,
                        extendModeY: D2D1_EXTEND_MODE_CLAMP,
                        interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    };
                    let p = D2D1_BRUSH_PROPERTIES { opacity: 1.0, transform: Matrix3x2::scale(k, k) };
                    let rt: &ID2D1RenderTarget = &self.c;
                    Some(rt.CreateBitmapBrush(&b, Some(&raw const bp), Some(&raw const p))?)
                }
                None => None,
            };
            if let Some(t) = &self.target {
                self.c.SetTarget(t);
            }
            self.c.SetDpi(dpi, dpi);
            self.c.BeginDraw();
            self.c.SetTransform(&Matrix3x2::identity());
        }
        Ok(())
    }

    pub fn end(&mut self) -> Result<()> {
        if self.frame.is_multiple_of(64) {
            let f = self.frame;
            self.laid.retain(|_, l| f.wrapping_sub(l.used) < 120);
        }
        self.glass = None;
        // SAFETY: ends the drawing `begin` started.
        unsafe { self.c.EndDraw(None, None) }
    }

    fn ink(&self, c: u32) -> &ID2D1SolidColorBrush {
        // SAFETY: a plain COM call.
        unsafe { self.brush.SetColor(&win(c, self.alpha)) };
        &self.brush
    }

    pub fn fill(&self, r: Rect, radius: f32, c: u32) {
        // SAFETY: plain drawing calls.
        unsafe {
            if radius > 0.0 {
                let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius.min(r.w / 2.0), radiusY: radius.min(r.h / 2.0) };
                self.c.FillRoundedRectangle(&raw const rr, self.ink(c));
            } else {
                self.c.FillRectangle(&r.d2d(), self.ink(c));
            }
        }
    }

    pub fn stroke(&self, r: Rect, radius: f32, c: u32, width: f32) {
        let r = r.inset(width / 2.0);
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        // SAFETY: a plain drawing call.
        unsafe { self.c.DrawRoundedRectangle(&raw const rr, self.ink(c), width, None) };
    }

    pub fn circle(&self, x: f32, y: f32, r: f32, c: u32) {
        let e = D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: r, radiusY: r };
        // SAFETY: a plain drawing call.
        unsafe { self.c.FillEllipse(&raw const e, self.ink(c)) };
    }

    pub fn line(&self, a: (f32, f32), b: (f32, f32), c: u32, width: f32) {
        let v = |p: (f32, f32)| Vector2 { X: p.0, Y: p.1 };
        // SAFETY: a plain drawing call.
        unsafe { self.c.DrawLine(v(a), v(b), self.ink(c), width, &self.round) };
    }

    /// Part of a ring: from `start`, clockwise, in turns.
    pub fn arc(&self, x: f32, y: f32, r: f32, start: f32, turns: f32, c: u32, width: f32) {
        let p = |a: f32| (x + r * (a * std::f32::consts::TAU).sin(), y - r * (a * std::f32::consts::TAU).cos());
        for i in 0..24 {
            let (a, b) = (start + turns * i as f32 / 24.0, start + turns * (i + 1) as f32 / 24.0);
            self.line(p(a), p(b), c, width);
        }
    }

    /// A soft dark edge around a panel.
    pub fn shadow(&self, r: Rect, radius: f32) {
        for i in 1..=8 {
            let d = i as f32 * 3.0;
            let s = rect(r.x - d, r.y - d + 6.0, r.w + 2.0 * d, r.h + 2.0 * d);
            self.fill(s, radius + d, 0x0000000a);
        }
    }

    /// A frosted panel: the blurred video, tinted.
    pub fn glass(&self, r: Rect, radius: f32, tint: u32) {
        if let Some(g) = &self.glass {
            let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius.min(r.w / 2.0), radiusY: radius.min(r.h / 2.0) };
            // SAFETY: plain drawing calls.
            unsafe {
                g.SetOpacity(self.alpha);
                self.c.FillRoundedRectangle(&raw const rr, g);
            }
        }
        self.fill(r, radius, tint);
        self.stroke(r, radius.min(r.h / 2.0), 0xffffff1a, 1.0);
    }

    /// A menu or panel over the video.
    pub fn panel(&self, r: Rect, radius: f32, tint: u32) {
        self.shadow(r, radius);
        self.glass(r, radius, tint);
    }

    /// Dark towards the bottom, behind the controls.
    pub fn shade(&self, r: Rect, c: u32) {
        let n = 30;
        for i in 0..n {
            let a = ((c & 255) as f32 * (i as f32 + 0.5) / n as f32) as u32;
            let h = r.h / n as f32;
            self.fill(rect(r.x, r.y + i as f32 * h, r.w, h), 0.0, c & 0xffffff00 | a);
        }
    }

    fn lay(&mut self, s: &str, t: Type, width: f32) -> Option<&Laid> {
        let width = width.max(1.0);
        let key = TextKey(s.into(), t.size.to_bits(), t.bold, t.lines, t.lead.to_bits(), t.mono, width.to_bits());
        if !self.laid.contains_key(&key) {
            let l = self.make_layout(s, t, width).ok()?;
            self.laid.insert(key, l);
            let key = TextKey(s.into(), t.size.to_bits(), t.bold, t.lines, t.lead.to_bits(), t.mono, width.to_bits());
            return self.touch(&key);
        }
        self.touch(&key)
    }

    fn touch(&mut self, key: &TextKey) -> Option<&Laid> {
        let l = self.laid.get_mut(key)?;
        l.used = self.frame;
        Some(l)
    }

    fn make_layout(&self, s: &str, t: Type, width: f32) -> Result<Laid> {
        let weight = if t.bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
        let mono: HSTRING = "Consolas".into();
        let family = if t.mono { &mono } else { &self.family };
        // SAFETY: COM calls on live objects.
        unsafe {
            let f =
                self.write.CreateTextFormat(family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, t.size, w!(""))?;
            if t.lead > 0.0 {
                f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, t.size * t.lead, t.size * t.lead * 0.78)?;
            }
            f.SetWordWrapping(if t.lines == 1 { DWRITE_WORD_WRAPPING_NO_WRAP } else { DWRITE_WORD_WRAPPING_WRAP })?;
            let dots = self.write.CreateEllipsisTrimmingSign(&f)?;
            let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            f.SetTrimming(&raw const trim, &dots)?;
            let wide: Vec<u16> = s.encode_utf16().collect();
            let high = if t.lines > 1 && t.lead > 0.0 { t.size * t.lead * t.lines as f32 + 0.5 } else { 100_000.0 };
            let layout = self.write.CreateTextLayout(&wide, &f, width, high)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&raw mut m)?;
            Ok(Laid { layout, w: m.widthIncludingTrailingWhitespace.min(width).ceil(), h: m.height.min(high), used: self.frame })
        }
    }

    /// The text's size when kept to a width.
    pub fn size(&mut self, s: &str, t: Type, width: f32) -> (f32, f32) {
        self.lay(s, t, width).map_or((0.0, 0.0), |l| (l.w, l.h))
    }
    pub fn width(&mut self, s: &str, t: Type) -> f32 {
        self.size(s, t, 10_000.0).0
    }

    /// Draws text from its top left corner, kept to a width. Returns its height.
    pub fn text(&mut self, s: &str, x: f32, y: f32, width: f32, t: Type, c: u32) -> f32 {
        let Some((layout, h)) = self.lay(s, t, width).map(|l| (l.layout.clone(), l.h)) else { return 0.0 };
        let o = if t.lines > 1 { D2D1_DRAW_TEXT_OPTIONS_CLIP } else { D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT };
        // SAFETY: a plain drawing call.
        unsafe { self.c.DrawTextLayout(Vector2 { X: x, Y: y }, &layout, self.ink(c), o) };
        h
    }

    /// One line, centred up and down in a box, starting at its left edge.
    pub fn left(&mut self, s: &str, r: Rect, t: Type, c: u32) {
        let h = self.size(s, t, r.w).1;
        self.text(s, r.x, r.y + (r.h - h) / 2.0, r.w, t, c);
    }
    /// One line in the middle of a box.
    pub fn mid(&mut self, s: &str, r: Rect, t: Type, c: u32) {
        let w = self.size(s, t, r.w + 2.0).0;
        self.left(s, rect(r.cx() - w / 2.0, r.y, w + 2.0, r.h), t, c);
    }
    /// One line ending at a box's right edge.
    pub fn right(&mut self, s: &str, r: Rect, t: Type, c: u32) {
        let w = self.size(s, t, r.w).0;
        self.left(s, rect(r.right() - w, r.y, w + 1.0, r.h), t, c);
    }
    /// One line with a dark edge, readable over any picture.
    pub fn over(&mut self, s: &str, r: Rect, t: Type, c: u32) {
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (0.0, 1.5)] {
            self.left(s, rect(r.x + dx, r.y + dy, r.w, r.h), t, 0x00000050);
        }
        self.left(s, r, t, c);
    }

    fn geometry(&mut self, path: &'static str) -> Option<ID2D1PathGeometry1> {
        if let Some(g) = self.paths.get(path) {
            return Some(g.clone());
        }
        // SAFETY: the sink is opened, filled and closed here.
        let g = unsafe {
            let g = self.factory.CreatePathGeometry().ok()?;
            let s = g.Open().ok()?;
            s.SetFillMode(D2D1_FILL_MODE_WINDING);
            svg_path(path, &s);
            s.Close().ok()?;
            g
        };
        self.paths.insert(path, g.clone());
        Some(g)
    }

    fn at(&self, r: Rect, view: f32, turn: f32) {
        let k = r.w / view;
        let m = Matrix3x2::scale(k, k) * Matrix3x2::translation(r.x, r.y);
        let m = if turn == 0.0 { m } else { m * rotation(turn, r.cx(), r.cy()) };
        // SAFETY: a plain COM call.
        unsafe { self.c.SetTransform(&raw const m) };
    }

    /// Fills an SVG path drawn for a `view`-sized square, scaled to a box. `turn` is in degrees.
    pub fn icon(&mut self, path: &'static str, r: Rect, view: f32, turn: f32, c: u32) {
        let Some(g) = self.geometry(path) else { return };
        self.at(r, view, turn);
        // SAFETY: plain drawing calls.
        unsafe {
            self.c.FillGeometry(&g, self.ink(c), None);
            self.c.SetTransform(&Matrix3x2::identity());
        }
    }

    /// Outlines an SVG path.
    pub fn outline(&mut self, path: &'static str, r: Rect, view: f32, c: u32, width: f32) {
        let Some(g) = self.geometry(path) else { return };
        self.at(r, view, 0.0);
        // SAFETY: plain drawing calls.
        unsafe {
            self.c.DrawGeometry(&g, self.ink(c), width, &self.round);
            self.c.SetTransform(&Matrix3x2::identity());
        }
    }

    pub fn image(&self, p: &Pixels) -> Option<Image> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        if p.data.len() < (p.w * p.h * 4) as usize {
            return None;
        }
        // SAFETY: the pixels are w×h×4 bytes, checked above.
        unsafe {
            self.c
                .CreateBitmap(D2D_SIZE_U { width: p.w, height: p.h }, Some(p.data.as_ptr().cast()), p.w * 4, &raw const props)
                .ok()
                .map(Rc::new)
        }
    }

    /// Draws part of an image (in its own pixels) into a rounded box.
    pub fn picture(&self, img: &Image, src: Rect, dst: Rect, radius: f32) {
        let (kx, ky) = (dst.w / src.w, dst.h / src.h);
        let bp = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        };
        let m = Matrix3x2::translation(-src.x, -src.y) * Matrix3x2::scale(kx, ky) * Matrix3x2::translation(dst.x, dst.y);
        let p = D2D1_BRUSH_PROPERTIES { opacity: self.alpha, transform: m };
        let rr = D2D1_ROUNDED_RECT { rect: dst.d2d(), radiusX: radius, radiusY: radius };
        // SAFETY: plain COM and drawing calls.
        unsafe {
            let rt: &ID2D1RenderTarget = &self.c;
            let b: &ID2D1Bitmap1 = img;
            if let Ok(br) = rt.CreateBitmapBrush(b, Some(&raw const bp), Some(&raw const p)) {
                self.c.FillRoundedRectangle(&raw const rr, &br);
            }
        }
    }

    /// Fills a rounded box with an image, cutting off what doesn't fit.
    pub fn cover(&self, img: &Image, dst: Rect, radius: f32) {
        // SAFETY: a plain COM call.
        let s = unsafe { img.GetPixelSize() };
        let (w, h) = (s.width as f32, s.height as f32);
        let k = (dst.w / w).max(dst.h / h);
        self.picture(img, rect(0.0, 0.0, w, h).centre(dst.w / k, dst.h / k), dst, radius);
    }

    /// Keeps drawing inside a box until `unclip`.
    pub fn clip(&self, r: Rect) {
        // SAFETY: a plain COM call, matched by PopAxisAlignedClip.
        unsafe { self.c.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }
    pub fn unclip(&self) {
        // SAFETY: as above.
        unsafe { self.c.PopAxisAlignedClip() };
    }
}

fn rotation(deg: f32, x: f32, y: f32) -> Matrix3x2 {
    let (s, c) = deg.to_radians().sin_cos();
    Matrix3x2 { M11: c, M12: s, M21: -s, M22: c, M31: x - c * x + s * y, M32: y - s * x - c * y }
}

/// The numbers in an SVG path: "0-2.5.94" is 0, -2.5, 0.94.
struct Numbers<'a>(&'a [u8]);
impl Numbers<'_> {
    fn skip(&mut self) {
        while self.0.first().is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            self.0 = &self.0[1..];
        }
    }
    fn next(&mut self) -> f32 {
        self.skip();
        let (mut n, mut dot) = (0, false);
        for c in self.0 {
            match c {
                b'-' if n == 0 => {}
                b'.' if !dot => dot = true,
                b'0'..=b'9' => {}
                _ => break,
            }
            n += 1;
        }
        let s = std::str::from_utf8(&self.0[..n]).unwrap_or("0");
        self.0 = &self.0[n.max(1).min(self.0.len())..];
        s.parse().unwrap_or(0.0)
    }
}

type Point = (f32, f32);

/// A circle's arc as curves, the way SVG describes one: its ends, radius, and which of the four ways
/// between them.
fn arc_curves(a: Point, b: Point, r: f32, large: bool, sweep: bool) -> Vec<[Point; 3]> {
    let (dx, dy) = ((a.0 - b.0) / 2.0, (a.1 - b.1) / 2.0);
    let half = dx.hypot(dy);
    if half == 0.0 {
        return vec![];
    }
    let r = r.max(half);
    let k = ((r * r - half * half).max(0.0)).sqrt() / half * if large == sweep { -1.0 } else { 1.0 };
    let c = (f32::midpoint(a.0, b.0) + k * dy, f32::midpoint(a.1, b.1) - k * dx);
    let angle = |p: Point| (p.1 - c.1).atan2(p.0 - c.0);
    let from = angle(a);
    let turn = std::f32::consts::TAU;
    let mut by = (angle(b) - from).rem_euclid(turn);
    if !sweep {
        by -= turn;
    }
    let n = (by.abs() / 1.6).ceil().max(1.0);
    let d = by / n;
    let h = 4.0 / 3.0 * (d / 4.0).tan() * r;
    (0..n as usize)
        .map(|i| {
            let ((s0, c0), (s1, c1)) = ((from + d * i as f32).sin_cos(), (from + d * (i + 1) as f32).sin_cos());
            let (p0, p1) = ((c.0 + r * c0, c.1 + r * s0), (c.0 + r * c1, c.1 + r * s1));
            [(p0.0 - h * s0, p0.1 + h * c0), (p1.0 + h * s1, p1.1 - h * c1), p1]
        })
        .collect()
}

unsafe fn svg_path(d: &str, s: &ID2D1GeometrySink) {
    let mut n = Numbers(d.as_bytes());
    let v = |p: (f32, f32)| Vector2 { X: p.0, Y: p.1 };
    let (mut p, mut start, mut ctrl, mut open) = ((0.0, 0.0), (0.0, 0.0), (0.0, 0.0), false);
    let mut cmd = b'M';
    loop {
        n.skip();
        let Some(&c) = n.0.first() else { break };
        if c.is_ascii_alphabetic() {
            cmd = c;
            n.0 = &n.0[1..];
        }
        let rel = cmd.is_ascii_lowercase();
        let o = if rel { p } else { (0.0, 0.0) };
        let last = ctrl;
        match cmd.to_ascii_uppercase() {
            b'M' => {
                if open {
                    s.EndFigure(D2D1_FIGURE_END_OPEN);
                }
                p = (o.0 + n.next(), o.1 + n.next());
                start = p;
                s.BeginFigure(v(p), D2D1_FIGURE_BEGIN_FILLED);
                open = true;
                cmd = if rel { b'l' } else { b'L' };
            }
            b'Z' => {
                if open {
                    s.EndFigure(D2D1_FIGURE_END_CLOSED);
                }
                open = false;
                p = start;
            }
            k => {
                if !open {
                    s.BeginFigure(v(p), D2D1_FIGURE_BEGIN_FILLED);
                    (open, start) = (true, p);
                }
                match k {
                    b'H' => p.0 = o.0 + n.next(),
                    b'V' => p.1 = o.1 + n.next(),
                    b'L' => p = (o.0 + n.next(), o.1 + n.next()),
                    b'C' | b'S' => {
                        let a = if k == b'C' { (o.0 + n.next(), o.1 + n.next()) } else { (2.0 * p.0 - last.0, 2.0 * p.1 - last.1) };
                        let b = (o.0 + n.next(), o.1 + n.next());
                        p = (o.0 + n.next(), o.1 + n.next());
                        s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(a), point2: v(b), point3: v(p) });
                        ctrl = b;
                        continue;
                    }
                    b'A' => {
                        let (r, _, _, large, sweep) = (n.next(), n.next(), n.next(), n.next() > 0.5, n.next() > 0.5);
                        let from = p;
                        p = (o.0 + n.next(), o.1 + n.next());
                        for c in arc_curves(from, p, r, large, sweep) {
                            s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(c[0]), point2: v(c[1]), point3: v(c[2]) });
                        }
                        ctrl = p;
                        continue;
                    }
                    _ => break,
                }
                s.AddLine(v(p));
            }
        }
        ctrl = p;
    }
    if open {
        s.EndFigure(D2D1_FIGURE_END_OPEN);
    }
}

fn wic() -> Result<IWICImagingFactory> {
    // SAFETY: COM is running on every thread that draws or decodes images.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// Reads an image file. COM must be running on this thread.
pub fn load_image(path: &str) -> Result<Pixels> {
    // SAFETY: the buffer is the size CopyPixels is told.
    unsafe {
        let f = wic()?;
        let d = f.CreateDecoderFromFilename(
            &HSTRING::from(path),
            None,
            windows::Win32::Foundation::GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&d.GetFrame(0)?, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        c.GetSize(&raw mut w, &raw mut h)?;
        let mut data = vec![0; (w * h * 4) as usize];
        c.CopyPixels(std::ptr::null(), w * 4, &mut data)?;
        Ok(Pixels { w, h, data })
    }
}

/// The picture as a PNG file's bytes.
pub fn png(p: &Pixels) -> Result<Vec<u8>> {
    use windows::Win32::System::Com::{StructuredStorage::CreateStreamOnHGlobal, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
    // opaque 24-bit pixels
    let rgb: Vec<u8> = p.data.as_chunks::<4>().0.iter().flat_map(|x| [x[0], x[1], x[2]]).collect();
    // SAFETY: COM calls on objects made here; the stream is read back at its own length.
    unsafe {
        let f = wic()?;
        let s = CreateStreamOnHGlobal(windows::Win32::Foundation::HGLOBAL::default(), true)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut fr = None;
        e.CreateNewFrame(&raw mut fr, std::ptr::null_mut())?;
        let fr = fr.ok_or_else(windows::core::Error::empty)?;
        fr.Initialize(None)?;
        fr.SetSize(p.w, p.h)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        fr.SetPixelFormat(&raw mut format)?;
        fr.WritePixels(p.h, p.w * 3, &rgb)?;
        fr.Commit()?;
        e.Commit()?;
        let mut st = STATSTG::default();
        s.Stat(&raw mut st, STATFLAG_NONAME)?;
        s.Seek(0, STREAM_SEEK_SET, None)?;
        let mut out = vec![0u8; st.cbSize as usize];
        let mut got = 0;
        s.Read(out.as_mut_ptr().cast(), out.len() as u32, Some(&raw mut got)).ok()?;
        out.truncate(got as usize);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_numbers_run_together() {
        let mut n = Numbers(b"1.5-2 .94-.34,7z");
        assert_eq!([n.next(), n.next(), n.next(), n.next(), n.next()], [1.5, -2.0, 0.94, -0.34, 7.0]);
    }

    #[test]
    fn arcs_go_the_right_way_round() {
        // clockwise on screen over the top of a circle, and back under it
        let over = arc_curves((0., 0.), (2., 0.), 1., false, true);
        assert!(over.iter().all(|c| c[0].1 <= 0.001) && (over[over.len() - 1][2].0 - 2.0).abs() < 1e-4);
        let under = arc_curves((0., 0.), (2., 0.), 1., false, false);
        assert!(under.iter().all(|c| c[0].1 >= -0.001));
        // the long way round passes the far side
        let long = arc_curves((0., 0.), (1., 1.), 1., true, true);
        assert!(long.len() >= 3);
    }

    #[test]
    fn rects() {
        let r = rect(10., 10., 100., 50.);
        assert_eq!(r.centre(20., 10.), rect(50., 30., 20., 10.));
        assert_eq!(r.clip(rect(0., 0., 30., 30.)), rect(10., 10., 20., 20.));
        assert!(r.has(10., 10.) && !r.has(110., 10.));
    }
}
