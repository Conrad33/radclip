//! The interface, drawn with egui over the video. `Ui` turns window input into egui's, runs a frame
//! and draws it; each area of the window has its own module, and `draw` puts them together.

mod about;
mod bar;
mod clip;
mod icons;
mod info;
mod menus;
mod notes;
pub use notes::CAMERA_KEYS;
mod render;
mod settings;
mod side;
mod soft;
mod style;
mod subs;
#[cfg(test)]
mod tests;
mod title;
mod widgets;

pub use style::FONTS;

use crate::app::{App, Fresh, Open, Sheet};
use crate::picture::Pixels;
use egui::{Context, CursorIcon, Event, Id, Key, Modifiers, PointerButton, Rect, TextureHandle, TextureOptions, pos2, vec2};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11ShaderResourceView};
use windows::core::Result;

/// Where the last frame put the title bar's parts, for Windows' hit testing.
#[derive(Clone, Default)]
pub struct Chrome {
    /// the strip the window is dragged by
    pub title: Option<Rect>,
    pub max: Option<Rect>,
    /// controls in the strip, which aren't for dragging
    pub busy: Vec<Rect>,
}

/// The interface before there's a graphics device: egui with its fonts read and loaded, which takes a
/// few milliseconds, and drawn on the CPU over the first frame (first.rs). `Ui::new` carries on from
/// here, so the interface on screen doesn't start over when Direct3D takes over.
pub struct Prepared {
    ctx: Context,
    /// egui's textures so far (the fonts'), for the graphics card when there is one
    delta: egui::TexturesDelta,
    t0: Instant,
    soft: soft::Soft,
}

impl Prepared {
    /// Draws the interface on the CPU over `bgra`, the window's picture, `size` pixels at `scale`.
    pub fn soft_frame(&mut self, app: &mut App, bgra: &mut [u8], size: (u32, u32), scale: f32) {
        let raw = raw_input(size, scale, self.t0, Vec::new());
        self.ctx.data_mut(|d| d.insert_temp(Id::unique("blur"), true));
        let out = self.ctx.run_ui(raw, |ui| draw(ui, app));
        self.soft.textures(&out.textures_delta);
        self.delta.append(out.textures_delta);
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        self.soft.draw(bgra, size, out.pixels_per_point, &prims);
    }
}

impl Drop for Prepared {
    /// Dropped without a graphics device to take its textures (a test, or the device failing): egui
    /// checks, in debug builds, that none are lost by mistake.
    fn drop(&mut self) {
        self.delta.clear();
    }
}

/// A frame's input for egui: the window, `size` pixels at `scale`, the time since `t0` and `events`.
fn raw_input(size: (u32, u32), scale: f32, t0: Instant, events: Vec<Event>) -> egui::RawInput {
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(size.0 as f32, size.1 as f32) / scale);
    let mut raw =
        egui::RawInput { screen_rect: Some(screen), time: Some(t0.elapsed().as_secs_f64()), events, focused: true, ..Default::default() };
    raw.viewports.entry(raw.viewport_id).or_default().native_pixels_per_point = Some(scale);
    raw
}

pub struct Ui {
    ctx: Context,
    render: render::Renderer,
    /// textures egui made before there was a renderer to take them
    pending: egui::TexturesDelta,
    events: Vec<Event>,
    mods: Modifiers,
    t0: Instant,
    pub chrome: Chrome,
    pub cursor: CursorIcon,
    /// when egui wants drawing again without anything else happening (a tooltip, a text box's caret)
    pub wake: Option<Instant>,
    /// what the last frame showed, as screen readers get it; for tests to find things by name
    #[cfg(test)]
    tree: Option<egui::accesskit::TreeUpdate>,
}

impl Ui {
    /// Reads the fonts and loads them into egui, which takes a few milliseconds.
    pub fn prepare() -> Prepared {
        let ctx = Context::default();
        style::setup(&ctx);
        #[cfg(test)]
        ctx.enable_accesskit();
        let mut delta = egui::TexturesDelta::default();
        let mut soft = soft::Soft::default();
        // egui takes new fonts at the start of a pass, and loads them in the one after
        for _ in 0..2 {
            let d = ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta;
            soft.textures(&d);
            delta.append(d);
        }
        Prepared { ctx, delta, t0: Instant::now(), soft }
    }

    /// The interface, from `prepared` if it was made while the device was starting.
    pub fn new(dev: &ID3D11Device, prepared: Option<Prepared>) -> Result<Self> {
        let mut p = prepared.unwrap_or_else(Self::prepare);
        let (ctx, delta, t0) = (p.ctx.clone(), std::mem::take(&mut p.delta), p.t0);
        Ok(Self {
            ctx,
            render: render::Renderer::new(dev)?,
            pending: delta,
            events: Vec::new(),
            mods: Modifiers::default(),
            t0,
            chrome: Chrome::default(),
            cursor: CursorIcon::Default,
            wake: None,
            #[cfg(test)]
            tree: None,
        })
    }

    pub fn pointer_moved(&mut self, x: f32, y: f32) {
        self.events.push(Event::PointerMoved(pos2(x, y)));
    }
    pub fn pointer_gone(&mut self) {
        self.events.push(Event::PointerGone);
    }
    pub fn button(&mut self, x: f32, y: f32, button: PointerButton, pressed: bool) {
        self.events.push(Event::PointerButton { pos: pos2(x, y), button, pressed, modifiers: self.mods });
    }
    /// The wheel turned `lines` lines (positive is away from the user), sideways with `sideways`.
    pub fn wheel(&mut self, lines: f32, sideways: bool) {
        let delta = if sideways { vec2(-lines, 0.0) } else { vec2(0.0, lines) };
        self.events.push(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta,
            phase: egui::TouchPhase::Move,
            modifiers: self.mods,
            source: egui::MouseWheelSource::Wheel,
        });
    }
    pub fn modifiers(&mut self, shift: bool, ctrl: bool, alt: bool) {
        let mods = Modifiers { alt, ctrl, shift, mac_cmd: false, command: ctrl };
        if std::mem::replace(&mut self.mods, mods) != mods {
            self.events.push(Event::ModifiersChanged(mods));
        }
    }
    pub fn key(&mut self, key: Key, pressed: bool, repeat: bool) {
        self.events.push(Event::Key { key, physical_key: None, pressed, repeat, modifiers: self.mods });
    }
    pub fn text(&mut self, s: String) {
        self.events.push(Event::Text(s));
    }
    pub fn copy(&mut self) {
        self.events.push(Event::Copy);
    }
    pub fn cut(&mut self) {
        self.events.push(Event::Cut);
    }
    pub fn paste(&mut self, s: String) {
        self.events.push(Event::Paste(s));
    }
    pub fn focus(&mut self, on: bool) {
        if !on {
            // egui lets go of them too
            self.mods = Modifiers::default();
        }
        self.events.push(Event::WindowFocused(on));
    }

    /// A text box has the keyboard, so keys are for it and not shortcuts.
    pub fn typing(&self) -> bool {
        self.ctx.egui_wants_keyboard_input()
    }
    /// Something reached with Tab has the keyboard, so Space and Enter press it.
    pub fn focused(&self) -> bool {
        self.ctx.memory(|m| m.focused().is_some())
    }
    /// A menu is open, so arrows and Enter are for it.
    pub fn menu_open(&self) -> bool {
        egui::Popup::is_any_open(&self.ctx)
    }
    /// Closes any open menu; true if there was one.
    pub fn close_menu(&mut self) -> bool {
        let open = self.menu_open();
        if open {
            egui::Popup::close_all(&self.ctx);
        }
        open
    }

    /// Where the things named `name` were in the last frame drawn, in points.
    #[cfg(test)]
    pub fn named(&self, name: &str) -> Vec<Rect> {
        let nodes = self.tree.iter().flat_map(|t| &t.nodes);
        let found = nodes.filter(|(_, n)| n.label() == Some(name)).filter_map(|(_, n)| n.bounds());
        found.map(|b| Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32))).collect()
    }

    /// Makes tooltips wait `s` seconds, so a test can see a frame egui asks for later.
    #[cfg(test)]
    pub fn tooltip_delay(&self, s: f32) {
        self.ctx.all_styles_mut(|st| st.interaction.tooltip_delay = s);
    }

    /// Whether the last frame drawn showed a tooltip.
    #[cfg(test)]
    pub fn tooltip(&self) -> bool {
        self.ctx.memory(|m| m.areas().visible_layer_ids().iter().any(|l| l.order == egui::Order::Tooltip))
    }

    /// Draws the interface over what's in `rtv`, which is `size` pixels at `scale` pixels per point.
    pub fn frame(
        &mut self,
        app: &mut App,
        x: &ID3D11DeviceContext,
        rtv: &ID3D11RenderTargetView,
        size: (u32, u32),
        scale: f32,
        blur: Option<ID3D11ShaderResourceView>,
    ) -> Result<()> {
        if let Some(b) = &blur {
            self.render.set_user_texture(1, b.clone());
        }
        let raw = raw_input(size, scale, self.t0, std::mem::take(&mut self.events));
        self.ctx.data_mut(|d| d.insert_temp(Id::unique("blur"), blur.is_some()));
        let mut out = self.ctx.run_ui(raw, |ui| draw(ui, app));
        self.chrome = self.ctx.data(|d| d.get_temp::<Chrome>(Id::unique("chrome"))).unwrap_or_default();
        self.cursor = out.platform_output.cursor_icon;
        #[cfg(test)]
        {
            self.tree = out.platform_output.accesskit_update.take();
        }
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(s) = c {
                app.reqs.push(crate::app::Req::CopyText(s.clone(), false));
            }
        }
        let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        if delay.is_zero() {
            app.dirty = true;
        }
        self.wake = (delay < Duration::from_secs(60)).then(|| Instant::now() + delay);
        let mut delta = std::mem::take(&mut self.pending);
        delta.append(std::mem::take(&mut out.textures_delta));
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let r = self.render.render(x, rtv, size, out.pixels_per_point, &prims, &delta);
        // used or not (a failed frame starts over with a new device), egui's changes are done with
        delta.clear();
        r
    }
}

/// Turns decoded pixels into a texture.
fn texture(ctx: &Context, name: &str, p: &Pixels) -> Option<TextureHandle> {
    if p.w == 0 || p.data.len() < (p.w * p.h * 4) as usize {
        return None;
    }
    // they're BGRA; egui wants RGBA
    let rgba: Vec<u8> = p.data.as_chunks::<4>().0.iter().flat_map(|c| [c[2], c[1], c[0], 255]).collect();
    let img = egui::ColorImage::from_rgba_premultiplied([p.w as usize, p.h as usize], &rgba);
    Some(ctx.load_texture(name, img, TextureOptions::LINEAR))
}

/// Puts pictures that arrived since the last frame on the graphics card.
fn take_pictures(ctx: &Context, app: &mut App) {
    for (what, px) in std::mem::take(&mut app.fresh) {
        let Some(img) = texture(ctx, "picture", &px) else { continue };
        match what {
            Fresh::Thumb(p) => {
                let tick = app.list.thumb_tick;
                let t = app.list.thumbs.entry(p).or_default();
                (t.img, t.used) = (Some(img), tick);
            }
            Fresh::Sheet(t) => app.sheet = Some(Sheet { t, img }),
            Fresh::Still => (app.clip.still, app.clip.still_px) = (Some(img), Some(px)),
        }
    }
    app.prune_pictures();
}

fn draw(ui: &mut egui::Ui, app: &mut App) {
    let ctx = ui.ctx().clone();
    take_pictures(&ctx, app);
    app.list.thumb_tick += 1;
    app.list.visible.clear();
    let s = ctx.content_rect();
    app.win.size = (s.width(), s.height());
    // the controls fade out together when the pointer rests
    let shown = ctx.animate_bool_with_time(Id::unique("controls"), !app.win.idle, 0.25);
    let empty = app.list.idx.is_none() && app.starting.is_none();
    notes::video(ui, app);
    if empty {
        notes::empty(ui, app);
    } else if app.starting.is_none() {
        subs::draw(ui, app, shown);
        notes::flash(ui, app);
        notes::error(ui, app);
        notes::game_files(ui, app);
        if shown > 0.0 {
            bar::draw(ui, app, shown);
        }
    }
    let mut chrome = Chrome::default();
    if shown > 0.0 || empty {
        chrome = title::draw(ui, app, if empty { 1.0 } else { shown });
    }
    match app.open {
        Open::Settings => settings::draw(ui, app),
        Open::Clip => clip::draw(ui, app),
        Open::Info => info::draw(ui, app),
        _ => {}
    }
    side::draw(ui, app);
    notes::snack(ui, app);
    notes::osd(ui, app);
    if app.about.open {
        // the title bar stays usable over About's backdrop
        chrome = about::draw(ui, app);
    }
    notes::dropping(ui, app);
    if notes::spinner(ui, app) {
        ctx.request_repaint();
    }
    // the controls and the blurred video stay while a menu is open
    let menu = egui::Popup::is_any_open(&ctx);
    app.dirty |= menu != app.win.menu;
    app.win.menu = menu;
    ctx.data_mut(|d| d.insert_temp(Id::unique("chrome"), chrome));
}

/// The keys egui understands, from Windows' key codes.
pub fn key_of(vk: u16) -> Option<Key> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let k = windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk);
    Some(match k {
        VK_LEFT => Key::ArrowLeft,
        VK_RIGHT => Key::ArrowRight,
        VK_UP => Key::ArrowUp,
        VK_DOWN => Key::ArrowDown,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_TAB => Key::Tab,
        VK_SPACE => Key::Space,
        VK_A => Key::A,
        VK_C => Key::C,
        VK_D => Key::D,
        VK_F => Key::F,
        VK_R => Key::R,
        VK_S => Key::S,
        VK_V => Key::V,
        VK_W => Key::W,
        VK_X => Key::X,
        VK_Z => Key::Z,
        VK_Y => Key::Y,
        _ => return None,
    })
}
