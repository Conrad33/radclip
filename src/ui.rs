//! Draws the interface and notes where everything is, so input.rs knows what's under the pointer.

use crate::app::*;
use crate::clip::Format;
use crate::gfx::{rect, text, Gfx, Rect, Type};
use crate::input::tip_spot;
use crate::logic::{audio as la, clip as lc, format as lf, frames as lfr, info as li, player as lp, playlist as pl, range as lr};
use crate::report::Consent;
use std::time::Instant;

const INK: u32 = 0xf1f1f1ff;
const DARK: u32 = 0x0f0f0fff;
const MUTE: u32 = 0xaaaaaaff;
const SOFT: u32 = 0xb5b5b5ff;
const RED: u32 = 0xff0000ff;
const AMBER: u32 = 0xffb020ff;
const WHITE: u32 = 0xffffffff;
const PANEL: u32 = 0x161616eb;

mod ic {
    pub const PLAY: &str = "M8 5v14l11-7z";
    pub const PAUSE: &str = "M6 19h4V5H6v14zm8-14v14h4V5h-4z";
    pub const PREV: &str = "M6 6h2v12H6zm3.5 6 8.5 6V6z";
    pub const NEXT: &str = "M6 18l8.5-6L6 6v12zM16 6v12h2V6h-2z";
    pub const BACK1: &str = "M14.5 6.5 9 12l5.5 5.5";
    pub const FWD1: &str = "M9.5 6.5 15 12l-5.5 5.5";
    pub const VOL: &str = "M3 9v6h4l5 5V4L7 9H3zm13.5 3A4.5 4.5 0 0 0 14 7.97v8.05c1.48-.73 2.5-2.25 2.5-4.02zM14 3.23v2.06c2.89.86 5 3.54 5 6.71s-2.11 5.85-5 6.71v2.06c4.01-.91 7-4.49 7-8.77s-2.99-7.86-7-8.77z";
    pub const MUTED: &str = "M16.5 12A4.5 4.5 0 0 0 14 7.97v2.21l2.45 2.45c.03-.2.05-.41.05-.63zm2.5 0c0 .94-.2 1.82-.54 2.64l1.51 1.51A8.8 8.8 0 0 0 21 12c0-4.28-2.99-7.86-7-8.77v2.06c2.89.86 5 3.54 5 6.71zM4.27 3 3 4.27 7.73 9H3v6h4l5 5v-6.73l4.25 4.25c-.67.52-1.42.93-2.25 1.18v2.06a9 9 0 0 0 3.69-1.81L19.73 21 21 19.73l-9-9L4.27 3zM12 4 9.91 6.09 12 8.18V4z";
    pub const FULL: &str = "M7 14H5v5h5v-2H7v-3zm-2-4h2V7h3V5H5v5zm12 7h-3v2h5v-5h-2v3zM14 5v2h3v3h2V5h-5z";
    pub const UNFULL: &str = "M5 16h3v3h2v-5H5v2zm3-8H5v2h5V5H8v3zm6 11h2v-3h3v-2h-5v5zm2-11V5h-2v5h5V8h-3z";
    pub const LIST: &str = "M3 10h11v2H3zm0-4h11v2H3zm0 8h7v2H3zm13-1v8l6-4z";
    pub const INFO: &str = "M11 7h2v2h-2zm0 4h2v6h-2z";
    pub const X: &str = "M19 6.41 17.59 5 12 10.59 6.41 5 5 6.41 10.59 12 5 17.59 6.41 19 12 13.41 17.59 19 19 17.59 13.41 12z";
    pub const SEARCH: &str = "M15.5 14h-.79l-.28-.27l4.99 5L20.49 19l-4.99-5z";
    pub const SORT: &str = "M3 18h6v-2H3v2zM3 6v2h18V6H3zm0 7h12v-2H3v2z";
    pub const CUT: &str = "M9.64 7.64c.23-.5.36-1.05.36-1.64 0-2.21-1.79-4-4-4S2 3.79 2 6s1.79 4 4 4c.59 0 1.14-.13 1.64-.36L10 12l-2.36 2.36C7.14 14.13 6.59 14 6 14c-2.21 0-4 1.79-4 4s1.79 4 4 4 4-1.79 4-4c0-.59-.13-1.14-.36-1.64L12 14l7 7h3v-1L9.64 7.64zM6 8c-1.1 0-2-.89-2-2s.9-2 2-2 2 .89 2 2-.9 2-2 2zm0 12c-1.1 0-2-.89-2-2s.9-2 2-2 2 .89 2 2-.9 2-2 2zm6-7.5c-.28 0-.5-.22-.5-.5s.22-.5.5-.5.5.22.5.5-.22.5-.5.5zM19 3l-6 6 2 2 7-7V3z";
    pub const GEAR: &str = "M19.14 12.94c.04-.3.06-.61.06-.94 0-.32-.02-.64-.07-.94l2.03-1.58a.49.49 0 0 0 .12-.61l-1.92-3.32a.49.49 0 0 0-.59-.22l-2.39.96c-.5-.38-1.03-.7-1.62-.94l-.36-2.54a.48.48 0 0 0-.48-.41h-3.84c-.24 0-.43.17-.47.41l-.36 2.54c-.59.24-1.13.57-1.62.94l-2.39-.96a.49.49 0 0 0-.59.22L2.74 8.87c-.12.21-.08.47.12.61l2.03 1.58c-.05.3-.09.63-.09.94s.02.64.07.94l-2.03 1.58a.49.49 0 0 0-.12.61l1.92 3.32c.12.22.37.29.59.22l2.39-.96c.5.38 1.03.7 1.62.94l.36 2.54c.05.24.24.41.48.41h3.84c.24 0 .44-.17.47-.41l.36-2.54c.59-.24 1.13-.56 1.62-.94l2.39.96c.22.08.47 0 .59-.22l1.92-3.32c.12-.22.07-.47-.12-.61l-2.01-1.58zM12 15.6A3.6 3.6 0 1 1 12 8.4a3.6 3.6 0 0 1 0 7.2z";
    pub const CHECK: &str = "M9 16.17 4.83 12l-1.42 1.41L9 19 21 7l-1.41-1.41z";
    pub const FOLDER: &str = "M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z";
    pub const LEFT: &str = "M15.4 7.4 14 6l-6 6 6 6 1.4-1.4L10.8 12z";
    pub const RIGHT: &str = "M8.6 16.6 10 18l6-6-6-6-1.4 1.4 4.6 4.6z";
    pub const LOOP: &str = "M7 7h10v3l4-4-4-4v3H5v6h2V7zm10 10H7v-3l-4 4 4 4v-3h12v-6h-2v4z";
    pub const SHUFFLE: &str = "M10.59 9.17 5.41 4 4 5.41l5.17 5.17 1.42-1.41zM14.5 4l2.04 2.04L4 18.59 5.41 20 17.96 7.46 20 9.5V4h-5.5zm.33 9.41-1.41 1.41 3.13 3.13L14.5 20H20v-5.5l-2.04 2.04-3.13-3.13z";
    pub const TICK: &str = "M4 10 8 14 16 5.5";
    pub const LOGO: [&str; 3] = ["M64 54H100V204H64Z", "M96 54H142A47 47 0 0 1 142 148H96Z", "M122 142H158L196 202H160Z"];
    pub const LOGO_PLAY: &str = "M110 80L152 101L110 122Z";
}

/// A tooltip and its key.
type Tip<'a> = (&'a str, &'static str);
const NO_TIP: Tip = ("", "");

impl App {
    fn spot(&mut self, r: Rect, id: Id, tip: Tip, tab: bool) {
        self.hits.push(Hit { r, id, tip: tip.0.into(), key: tip.1, tab });
    }
    fn hot(&self, id: Id) -> bool {
        self.hot == Some(id) && (self.drag.is_none() || self.press == Some(id))
    }

    /// Moves a named value towards a target, taking `ms` for the whole way.
    fn ease(&mut self, name: &'static str, to: f32, ms: f32, dt: f32) -> f32 {
        let v = self.anim.entry(name).or_insert(to);
        let step = dt * 1000.0 / ms;
        *v = if *v < to { (*v + step).min(to) } else { (*v - step).max(to) };
        self.moving |= *v != to;
        *v
    }

    /// A round button with an icon.
    fn button(&mut self, g: &mut Gfx, r: Rect, icon: &'static str, size: f32, id: Id, tip: Tip, on: bool, off: bool) {
        if on {
            g.fill(r, r.h / 2.0, 0xffffff2e);
        } else if !off && self.hot(id) {
            g.fill(r, r.h / 2.0, 0xffffff26);
        }
        let c = if off { 0xffffff59 } else { WHITE };
        let b = r.centre(size, size);
        match icon {
            ic::BACK1 | ic::FWD1 => g.outline(icon, b, 24.0, c, 2.2),
            _ => g.icon(icon, b, 24.0, 0.0, c),
        }
        if icon == ic::INFO {
            let k = size / 24.0;
            g.stroke(b.centre(20.0 * k, 20.0 * k), 10.0 * k, c, 2.0 * k);
        } else if icon == ic::SEARCH {
            let k = size / 24.0;
            g.stroke(rect(b.x + 3.0 * k, b.y + 3.0 * k, 13.0 * k, 13.0 * k), 6.5 * k, c, 2.0 * k);
        }
        self.spot(r, if off { Id::Panel } else { id }, if off { NO_TIP } else { tip }, !off);
    }

    /// A text button; returns its width.
    fn pill(&mut self, g: &mut Gfx, at: Rect, s: &str, t: Type, id: Id, (bg, hot, ink): (u32, u32, u32), off: bool) {
        let c = if !off && self.hot(id) { hot } else { bg };
        let a = g.alpha;
        g.alpha = if off { a * 0.4 } else { a };
        g.fill(at, at.h / 2.0, c);
        g.mid(s, at, t, ink);
        g.alpha = a;
        self.spot(at, if off { Id::Panel } else { id }, NO_TIP, !off);
    }

    fn tickbox(g: &mut Gfx, r: Rect, on: bool) {
        if on {
            g.fill(r, 5.0, INK);
            g.outline(ic::TICK, r, 20.0, DARK, 2.5);
        } else {
            g.stroke(r, 5.0, 0x8a8a8aff, 2.0);
        }
    }

    /// A switch: a 36×14 track with a knob.
    fn switch(g: &Gfx, x: f32, cy: f32, k: f32) {
        g.fill(rect(x, cy - 7.0, 36.0, 14.0), 7.0, if k > 0.5 { 0xffffff8c } else { 0xffffff4d });
        g.circle(x + 6.0 + 24.0 * k, cy, 10.0, if k > 0.5 { WHITE } else { 0xbbbbbbff });
    }

    /// Draws everything. The video is already on the window.
    pub fn draw(&mut self, g: &mut Gfx) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_draw).as_secs_f32().min(0.05);
        self.last_draw = now;
        self.moving = false;
        self.take_pictures(g);
        self.hits.clear();
        self.visible.clear();
        self.thumb_tick += 1;
        let (w, h) = self.size;
        let all = rect(0.0, 0.0, w, h);
        self.spot(all, Id::Video, NO_TIP, false);
        let empty = self.idx.is_none() && self.starting.is_none();
        let starting = self.starting.is_some();
        if empty {
            self.draw_empty(g, all);
        }
        if let Some(t) = self.starting {
            let s = t.elapsed().as_secs_f32();
            // a spinner only if starting takes a while
            if s > 0.6 {
                g.arc(w / 2.0, h / 2.0, 18.0, s / 0.9, 1.0, 0xffffff26, 3.0);
                g.arc(w / 2.0, h / 2.0, 18.0, s / 0.9, 0.25, 0xffffffcc, 3.0);
                self.moving = true;
            }
        }
        let vis = self.ease("controls", if self.idle { 0.0 } else { 1.0 }, 250.0, dt);
        if !empty && !starting {
            self.draw_flash(g, all);
            if self.error {
                let r = rect((w - 520.0).max(32.0) / 2.0, h - 130.0, (w - 32.0).min(520.0), 48.0);
                g.fill(r, 10.0, 0x141414f0);
                g.left("This file's format isn't supported.", rect(r.x + 16.0, r.y, r.w - 32.0, r.h), text(14.0), INK);
            }
            if vis > 0.0 {
                g.alpha = vis;
                g.shade(rect(0.0, h - 90.0, w, 90.0), 0x00000066);
                self.draw_controls(g, dt);
                g.alpha = 1.0;
            }
        }
        if vis > 0.0 || empty {
            g.alpha = if empty { 1.0 } else { vis };
            self.draw_title(g);
            g.alpha = 1.0;
        }
        match self.open {
            Open::Settings => self.draw_settings(g),
            Open::Clip => self.draw_clip(g, dt),
            Open::Info => self.draw_info(g),
            _ => {}
        }
        let side = self.ease("side", if self.open == Open::Side { 1.0 } else { 0.0 }, 150.0, dt);
        if side > 0.0 {
            g.alpha = side;
            self.draw_side(g, 16.0 * (1.0 - side));
            g.alpha = 1.0;
        }
        self.draw_snack(g);
        if let Some((s, _)) = self.osd.clone() {
            let tw = g.width(&s, text(15.0).bold()).min(w - 60.0);
            let r = rect((w - tw) / 2.0 - 14.0, 18.0, tw + 28.0, 32.0);
            g.fill(r, 6.0, 0x000000b3);
            g.mid(&s, r, text(15.0).bold(), INK);
        }
        if self.about.open {
            self.draw_about(g);
        }
        self.draw_ctx(g);
        if let Some(r) = self.tab.and_then(|t| self.hits.iter().rev().find(|h| h.id == t)).map(|h| h.r) {
            g.stroke(r.inset(-3.0), (r.h / 2.0 + 3.0).min(24.0), WHITE, 2.0);
        }
        self.draw_tip(g);
        if self.drop {
            let r = all.inset(12.0);
            g.fill(r, 16.0, 0x000000b3);
            g.stroke(r, 16.0, WHITE, 2.0);
            g.mid("Drop to open", r, text(24.0).bold(), WHITE);
        }
        // the layout may have moved under a still pointer
        self.point();
        if self.moving {
            self.dirty = true;
        }
    }

    /// Puts pictures that arrived since the last drawing on the graphics card.
    fn take_pictures(&mut self, g: &Gfx) {
        for (what, px) in std::mem::take(&mut self.fresh) {
            let Some(img) = g.image(&px) else { continue };
            match what {
                Fresh::Thumb(p) => {
                    let t = self.thumbs.entry(p).or_default();
                    (t.img, t.used) = (Some(img), self.thumb_tick);
                }
                Fresh::Sheet(t) => self.sheet = Some(Sheet { t, img }),
                Fresh::Still => self.clip.still = Some(img),
            }
        }
        self.prune_pictures();
    }

    fn draw_empty(&mut self, g: &mut Gfx, all: Rect) {
        let y = all.cy() - 80.0;
        g.icon(ic::FOLDER, rect(all.cx() - 32.0, y, 64.0, 64.0), 24.0, 0.0, 0x555555ff);
        g.mid("Drop a video or folder here", rect(0.0, y + 72.0, all.w, 40.0), text((all.w * 0.03).clamp(20.0, 28.0)).bold(), INK);
        let t = text(14.0).bold();
        let (a, b) = (g.width("Open file", t) + 32.0, g.width("Open folder", t) + 32.0);
        let x = all.cx() - (a + b + 10.0) / 2.0;
        self.pill(g, rect(x, y + 126.0, a, 40.0), "Open file", t, Id::OpenFile, (INK, 0xd9d9d9ff, DARK), false);
        self.pill(g, rect(x + a + 10.0, y + 126.0, b, 40.0), "Open folder", t, Id::OpenFolder, (0x272727ff, 0x3a3a3aff, INK), false);
    }

    fn draw_flash(&mut self, g: &mut Gfx, all: Rect) {
        let Some((play, at)) = self.flash else { return };
        let k = at.elapsed().as_secs_f32() / 0.55;
        if k >= 1.0 {
            self.flash = None;
            return;
        }
        let k = 1.0 - (1.0 - k).powi(2);
        g.alpha = 1.0 - k;
        let s = 1.0 + 0.6 * k;
        g.circle(all.cx(), all.cy(), 34.0 * s, 0x0000008c);
        g.icon(if play { ic::PLAY } else { ic::PAUSE }, all.centre(38.0 * s, 38.0 * s), 24.0, 0.0, WHITE);
        g.alpha = 1.0;
        self.moving = true;
    }

    fn draw_title(&mut self, g: &mut Gfx) {
        let w = self.size.0;
        if !self.full {
            self.spot(rect(0.0, 0.0, w, 40.0), Id::Title, NO_TIP, false);
        }
        let mut x = w;
        if !self.full {
            for (id, i) in [(Id::Close, 2), (Id::Max, 1), (Id::Min, 0)] {
                x -= 46.0;
                let r = rect(x, 0.0, 46.0, 40.0);
                if self.hot(id) {
                    g.fill(r, 0.0, if i == 2 { 0xc42b1cff } else { 0xffffff1f });
                }
                let b = r.centre(11.0, 11.0);
                // a dark line under each light one, so they show on any picture
                for (d, c, k) in [(0.0, 0x00000080, 3.0), (0.0, WHITE, 1.0)] {
                    let (l, t) = (b.x + d, b.y + d);
                    match i {
                        0 => g.line((l + 1.0, t + 5.5), (l + 10.0, t + 5.5), c, k),
                        1 if self.maxed => {
                            g.stroke(rect(l + 0.5, t + 2.5, 8.0, 8.0), 1.5, c, k);
                            g.line((l + 3.5, t + 0.8), (l + 10.2, t + 0.8), c, k);
                            g.line((l + 10.2, t + 0.8), (l + 10.2, t + 7.5), c, k);
                        }
                        1 => g.stroke(rect(l + 0.5, t + 0.5, 10.0, 10.0), 1.5, c, k),
                        _ => {
                            g.line((l + 1.0, t + 1.0), (l + 10.0, t + 10.0), c, k);
                            g.line((l + 10.0, t + 1.0), (l + 1.0, t + 10.0), c, k);
                        }
                    }
                }
                self.spot(r, id, NO_TIP, false);
            }
        }
        if self.about.upd.is_some() {
            let t = text(12.5).bold();
            let pw = g.width("Update available", t) + 24.0;
            x -= pw + 8.0;
            self.pill(g, rect(x, 7.0, pw, 26.0), "Update available", t, Id::Update, (0xff1f3dff, 0xff4560ff, WHITE), false);
        }
        use crate::about::Kind;
        let (badge, tip) = match self.build.kind {
            Kind::Release => (String::new(), ""),
            Kind::Pr => (format!("PR #{}", self.build.pr.unwrap_or(0)), "Open this pull request on GitHub"),
            Kind::Main => ("main".into(), "Open this commit on GitHub"),
            Kind::Dev => ("dev".into(), "Development build"),
        };
        if !badge.is_empty() {
            let pw = g.width(&badge, text(12.0).bold()) + 18.0;
            x -= pw + 8.0;
            let r = rect(x, 9.0, pw, 22.0);
            g.fill(r, 11.0, if self.hot(Id::Build) { 0xffffff1f } else { 0x00000040 });
            g.stroke(r, 11.0, 0xffffff59, 1.0);
            g.mid(&badge, r, text(12.0).bold(), 0xddddddff);
            self.spot(r, Id::Build, (tip, ""), false);
        }
        if let Some(n) = self.cur().map(|f| f.name.clone()) {
            g.over(&n, rect(22.0, 0.0, (x - 40.0).max(10.0), 40.0), text(16.0), INK);
        }
    }

    fn draw_controls(&mut self, g: &mut Gfx, dt: f32) {
        let (w, h) = self.size;
        self.draw_seek(g, rect(16.0, h - 86.0, w - 32.0, 20.0), dt);
        let y = h - 60.0;
        self.row = rect(0.0, y - 4.0, w, 64.0);
        let small = w < 700.0;
        let gap = if w < 520.0 { 4.0 } else { 8.0 };
        let pill = |g: &Gfx, x: f32, w: f32| g.glass(rect(x, y, w, 48.0), 24.0, 0x0000004d);
        let mut x = 14.0;
        // the controls' own area doesn't count as the video
        self.spot(rect(0.0, y, w, 60.0), Id::Panel, NO_TIP, false);

        pill(g, x, 48.0);
        let (pi, pt) = if self.playing { (ic::PAUSE, "Pause") } else { (ic::PLAY, "Play") };
        self.button(g, rect(x, y, 48.0, 48.0), pi, 30.0, Id::Play, (pt, "K"), false, false);
        x += 48.0 + gap;

        pill(g, x, 88.0);
        let (no_prev, no_next) = (self.prev_idx().is_none(), self.next_off());
        let (pr, nr) = (rect(x + 4.0, y + 4.0, 40.0, 40.0), rect(x + 44.0, y + 4.0, 40.0, 40.0));
        self.button(g, pr, ic::PREV, 24.0, Id::Prev, NO_TIP, false, no_prev);
        self.button(g, nr, ic::NEXT, 24.0, Id::Next, NO_TIP, false, no_next);
        x += 88.0 + gap;

        let open = self.vol_open || matches!(self.tab, Some(Id::Mute)) || self.drag == Some(Drag::Volume);
        let k = self.ease("vol", if open && w >= 520.0 { 1.0 } else { 0.0 }, 200.0, dt);
        let vw = 48.0 + 88.0 * k;
        pill(g, x, vw);
        let silent = self.muted || self.volume == 0.0;
        self.button(
            g,
            rect(x + 4.0, y + 4.0, 40.0, 40.0),
            if silent { ic::MUTED } else { ic::VOL },
            24.0,
            Id::Mute,
            (if silent { "Unmute" } else { "Mute" }, "M"),
            false,
            false,
        );
        if k > 0.05 {
            let t = rect(x + 48.0, y + 22.0, 72.0 * k, 4.0);
            let v = if silent { 0.0 } else { self.volume as f32 };
            g.fill(t, 2.0, 0xffffff4d);
            g.fill(rect(t.x, t.y, t.w * v, 4.0), 2.0, WHITE);
            g.circle(t.x + t.w * v, y + 24.0, 6.0 * k, WHITE);
            self.vol_r = t;
            self.spot(rect(t.x - 4.0, y + 8.0, t.w + 12.0, 32.0), Id::Volume, NO_TIP, false);
        }
        x += vw + gap;

        // the frame buttons sit either side of the time, shown on hover
        let open = small || self.step_open || matches!(self.tab, Some(Id::FrameBack | Id::FrameNext));
        let k = self.ease("steps", if open { 1.0 } else { 0.0 }, 200.0, dt);
        let time = format!("{} / {}", lf::fmt(self.shown_t()), lf::fmt(self.dur()));
        let tt = text(14.0).bold();
        // as wide as the widest digits, so it doesn't jitter
        let wide: String = time.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
        let tw = if small { 0.0 } else { g.width(&wide, tt) + 24.0 - 16.0 * k };
        let bw = 40.0 * k;
        let pw = tw + 2.0 * bw + 8.0;
        pill(g, x, pw);
        self.spot(rect(x, y, pw, 48.0), Id::Hint(9), NO_TIP, false);
        if k > 0.0 {
            let a = g.alpha;
            g.alpha = a * k;
            self.button(g, rect(x + 4.0, y + 4.0, bw, 40.0), ic::BACK1, 24.0 * k, Id::FrameBack, ("Previous frame", ","), false, false);
            self.button(
                g,
                rect(x + 4.0 + bw + tw, y + 4.0, bw, 40.0),
                ic::FWD1,
                24.0 * k,
                Id::FrameNext,
                ("Next frame", "."),
                false,
                false,
            );
            g.alpha = a;
        }
        if !small {
            g.mid(&time, rect(x + 4.0 + bw, y, tw, 48.0), tt, INK);
        }

        let rw = 56.0 + 5.0 * 40.0 + 8.0;
        let mut x = w - 14.0 - rw;
        pill(g, x, rw);
        x += 4.0;
        let ab = rect(x, y + 4.0, 56.0, 40.0);
        if self.hot(Id::Auto) {
            g.fill(ab, 20.0, 0xffffff26);
        }
        let k = self.ease("auto", if self.auto { 1.0 } else { 0.0 }, 150.0, dt);
        Self::switch(g, x + 10.0, y + 24.0, k);
        g.icon(if self.auto { ic::PLAY } else { ic::PAUSE }, rect(x + 10.0 + 24.0 * k, y + 18.0, 12.0, 12.0), 24.0, 0.0, DARK);
        self.spot(ab, Id::Auto, (if self.auto { "Autoplay is on" } else { "Autoplay is off" }, ""), true);
        x += 56.0;
        let fs = if self.full { (ic::UNFULL, "Exit full screen") } else { (ic::FULL, "Full screen") };
        for (icon, id, tip, key, on) in [
            (ic::GEAR, Id::Gear, "Settings", "", self.open == Open::Settings),
            (ic::CUT, Id::ClipB, "Clip", "C", self.open == Open::Clip),
            (ic::INFO, Id::InfoB, "Video info", "I", self.open == Open::Info),
            (ic::LIST, Id::ListB, "Up next", "", self.open == Open::Side),
            (fs.0, Id::Full, fs.1, "F", false),
        ] {
            self.button(g, rect(x, y + 4.0, 40.0, 40.0), icon, 24.0, id, (tip, key), on, false);
            x += 40.0;
        }
        let card = if self.hot == Some(Id::Next) { Some((nr, true)) } else { (self.hot == Some(Id::Prev)).then_some((pr, false)) };
        if let Some((b, next)) = card.filter(|_| self.press.is_none()) {
            self.draw_card(g, b, next);
        }
    }

    /// Hovering next or previous video shows that video's thumbnail and the shortcut.
    fn draw_card(&mut self, g: &mut Gfx, b: Rect, next: bool) {
        let j = if next { self.peek_next() } else { self.prev_idx() };
        let Some(p) = j.and_then(|j| self.files.get(j)).map(|f| f.path.clone()) else { return };
        let (w, h) = self.size;
        let r = rect(lp::centre_in(b.cx(), 138.0, w) - 130.0, h - 90.0 - 186.0, 260.0, 186.0);
        g.panel(r, 12.0, 0x1c1c1ceb);
        let (a, k) = if next { ("NEXT", "SHIFT+N") } else { ("PREVIOUS", "SHIFT+P") };
        let t = text(13.0).bold();
        let (aw, kw) = (g.width(a, t), g.width(k, t));
        let x = r.cx() - (aw + kw + 10.0) / 2.0;
        g.left(a, rect(x, r.y + 10.0, aw + 2.0, 20.0), t, MUTE);
        g.left(k, rect(x + aw + 10.0, r.y + 10.0, kw + 2.0, 20.0), t, INK);
        self.draw_thumb(g, &p, rect(r.x + 12.0, r.y + 40.0, 236.0, 133.0));
    }

    /// A video's thumbnail, asked for if it isn't there yet.
    fn draw_thumb(&mut self, g: &Gfx, path: &str, r: Rect) {
        g.fill(r, 8.0, 0x262626ff);
        self.visible.push(path.into());
        let tick = self.thumb_tick;
        if let Some(t) = self.thumbs.get_mut(path) {
            t.used = tick;
            if let Some(i) = &t.img {
                g.cover(i, r, 8.0);
            }
        }
    }

    fn draw_seek(&mut self, g: &mut Gfx, r: Rect, dt: f32) {
        self.prog = r;
        self.spot(rect(r.x - 4.0, r.y - 2.0, r.w + 8.0, r.h + 4.0), Id::Prog, NO_TIP, false);
        let dragging = matches!(self.drag, Some(Drag::Seek | Drag::Edge(_)));
        let on = dragging || (self.hot == Some(Id::Prog) && self.drag.is_none());
        let k = self.ease("seek", if on { 1.0 } else { 0.0 }, 120.0, dt);
        let d = self.dur();
        let th = 4.0 + 2.0 * k;
        let rail = |a: f32, b: f32| rect(r.x + r.w * a, r.cy() - th / 2.0, r.w * (b - a).max(0.0), th);
        g.fill(rail(0.0, 1.0), th / 2.0, 0xffffff4d);
        let m = self.mouse.filter(|_| on && d > 0.0).map(|m| self.frac(m.0) as f32);
        if let Some(f) = m {
            g.fill(rail(0.0, f), th / 2.0, 0xffffff73);
        }
        let at = if d > 0.0 { (self.shown_t() / d).clamp(0.0, 1.0) as f32 } else { 0.0 };
        g.fill(rail(0.0, at), th / 2.0, RED);
        let clip = self.clip_range().filter(|_| d > 0.0);
        if let Some((s, e)) = clip {
            g.fill(rail(0.0, (s / d) as f32), 0.0, 0x0000009e);
            g.fill(rail((e / d) as f32, 1.0), 0.0, 0x0000009e);
        }
        if k > 0.0 {
            g.circle(r.x + r.w * at, r.cy(), 7.0 * k, RED);
        }
        if let Some((s, e)) = clip {
            let (a, b) = ((s / d) as f32 * r.w, (e / d) as f32 * r.w);
            for x in [a, b] {
                g.fill(rect(r.x + x - 3.0, r.y, 6.0, 20.0), 3.0, AMBER);
            }
            let (xa, xb) = lr::label_spots(f64::from(a), f64::from(b), f64::from(r.w));
            for (x, t) in [(xa, s), (xb, e)] {
                let s = lf::fmt3(t);
                let t = text(12.0).bold();
                let lw = g.width(&s, t) + 14.0;
                let l = rect(r.x + x as f32 - lw / 2.0, r.y - 24.0, lw, 22.0);
                g.fill(l, 6.0, AMBER);
                g.mid(&s, l, t, 0x1a1300ff);
            }
        }
        if let Some(f) = m {
            if clip.is_none() {
                let s = lf::fmt(f64::from(f) * d);
                let t = text(13.0).bold();
                let tw = (g.width(&s, t) + 24.0).max(48.0);
                let b = rect(r.x + lp::centre_in(f * r.w, 32.0, r.w) - tw / 2.0, r.y - 34.0, tw, 28.0);
                g.glass(b, 14.0, 0x00000099);
                g.mid(&s, b, t, INK);
            }
            if let Some(sh) = &self.sheet {
                let t = &sh.t;
                let i = ((f64::from(f) * d / t.interval) as u32).min(t.count - 1);
                let (tw, th) = (t.w as f32, t.h as f32);
                let b = rect(r.x + lp::centre_in(f * r.w, tw / 2.0, r.w) - tw / 2.0, r.bottom() - 62.0 - th, tw, th);
                g.fill(b.inset(-2.0), 14.0, 0x000000d9);
                g.picture(&sh.img, rect((i % t.cols) as f32 * tw, (i / t.cols) as f32 * th, tw, th), b, 12.0);
            }
        }
    }

    // ---------- settings ----------

    fn draw_settings(&mut self, g: &mut Gfx) {
        let (w, h) = self.size;
        let names = self.track_names();
        if self.page == Page::Audio && names.len() < 2 {
            self.page = Page::Main;
        }
        let rows: Vec<(String, Id)> = match self.page {
            Page::Main => {
                let mut v = vec![("Playback speed".into(), Id::Go(Page::Speed))];
                if names.len() > 1 {
                    v.push(("Audio".into(), Id::Go(Page::Audio)));
                }
                v.push(("Loop this video".into(), Id::LoopOne));
                v
            }
            Page::Speed => lp::RATES.iter().enumerate().map(|(i, r)| (lp::rate_label(*r), Id::Rate(i))).collect(),
            Page::Audio => names.iter().enumerate().map(|(i, n)| (la::track_label(i, n), Id::Track(i))).collect(),
        };
        let t = text(14.0);
        let sub = self.page != Page::Main;
        let rh = if sub { 36.0 } else { 40.0 };
        let need = rows.iter().map(|r| g.width(&r.0, t)).fold(0.0, f32::max) + 60.0;
        let (pw, ph) = (need.clamp(250.0, 400.0).min(w - 28.0), 16.0 + rows.len() as f32 * rh + if sub { 49.0 } else { 0.0 });
        let r = rect(w - 14.0 - pw, h - 90.0 - ph, pw, ph);
        g.panel(r, 12.0, 0x1c1c1ceb);
        self.spot(r, Id::Panel, NO_TIP, false);
        let mut y = r.y + 8.0;
        if sub {
            let b = rect(r.x, y, pw, 40.0);
            let id = Id::Go(Page::Main);
            if self.hot(id) {
                g.fill(b, 0.0, 0xffffff1a);
            }
            g.icon(ic::LEFT, rect(r.x + 10.0, y + 10.0, 20.0, 20.0), 24.0, 0.0, INK);
            g.left(if self.page == Page::Speed { "Playback speed" } else { "Audio" }, rect(r.x + 38.0, y, pw - 50.0, 40.0), t.bold(), INK);
            self.spot(b, id, NO_TIP, true);
            g.fill(rect(r.x, y + 44.0, pw, 1.0), 0.0, 0xffffff1f);
            y += 49.0;
        }
        let playing = self.play_tracks();
        for (s, id) in rows {
            let b = rect(r.x, y, pw, rh);
            if self.hot(id) {
                g.fill(b, 0.0, 0xffffff1a);
            }
            g.left(&s, rect(r.x + if sub { 36.0 } else { 16.0 }, y, pw - 48.0, rh), t, INK);
            let val = rect(r.x + pw / 2.0, y, pw / 2.0 - 34.0, rh);
            match id {
                Id::Go(p) => {
                    g.icon(ic::RIGHT, rect(b.right() - 30.0, b.cy() - 10.0, 20.0, 20.0), 24.0, 0.0, MUTE);
                    let v = if p == Page::Speed { lp::rate_label(self.rate) } else { la::audio_label(&playing, &names) };
                    g.right(&v, val, t, MUTE);
                }
                Id::LoopOne => Self::switch(g, b.right() - 54.0, b.cy(), if self.looping_one() { 1.0 } else { 0.0 }),
                Id::Rate(i) if lp::RATES[i] == self.rate => g.circle(r.x + 18.0, b.cy(), 4.0, RED),
                Id::Track(i) if playing.contains(&i) => g.icon(ic::CHECK, rect(r.x + 10.0, b.cy() - 10.0, 20.0, 20.0), 24.0, 0.0, INK),
                _ => {}
            }
            self.spot(b, id, NO_TIP, true);
            y += rh;
        }
    }

    // ---------- the clip panel ----------

    /// A row of choices in a rounded bar.
    fn segments(&mut self, g: &mut Gfx, r: Rect, items: &[(String, Id, &'static str)], on: usize) {
        g.fill(r, 20.0, 0xffffff14);
        let n = items.len().max(1) as f32;
        let sw = (r.w - 8.0 - 2.0 * (n - 1.0)) / n;
        for (i, (s, id, tip)) in items.iter().enumerate() {
            let b = rect(r.x + 4.0 + i as f32 * (sw + 2.0), r.y + 4.0, sw, r.h - 8.0);
            if i == on {
                g.fill(b, 16.0, INK);
            } else if self.hot(*id) {
                g.fill(b, 16.0, 0xffffff14);
            }
            g.mid(s, b, text(13.0).bold(), if i == on { DARK } else { 0xd0d0d0ff });
            self.spot(b, *id, (tip, ""), true);
        }
    }

    /// A text box's contents, selection and caret.
    fn draw_edit(&mut self, g: &mut Gfx, r: Rect, which: Field, hint: &str, t: Type) {
        let e = if which == Field::Mb { &self.mb } else { &self.search }.clone();
        let s = e.text();
        let active = self.field == Some(which);
        if active {
            let stops: Vec<f32> = (0..=s.chars().count()).map(|i| if i == 0 { 0.0 } else { g.width(&e.before(i), t) }).collect();
            // keep the caret in view
            let over = (stops[e.caret()] - r.w + 4.0).max(0.0);
            self.text_x = r.x - over;
            let (a, b) = e.range();
            g.clip(rect(r.x - 1.0, r.y, r.w + 2.0, r.h));
            if a != b {
                g.fill(rect(self.text_x + stops[a], r.cy() - 10.0, stops[b] - stops[a], 20.0), 2.0, 0x3ea6ff73);
            }
            g.left(&s, rect(self.text_x, r.y, 10_000.0, r.h), t, INK);
            if self.blink.elapsed().as_millis() % 1060 < 530 {
                g.fill(rect(self.text_x + stops[e.caret()], r.cy() - 9.0, 1.0, 18.0), 0.0, INK);
            }
            g.unclip();
            self.stops = stops;
            self.dirty = true;
        } else if !s.is_empty() {
            g.left(&s, r, t, INK);
        }
        if s.is_empty() {
            g.left(hint, rect(r.x + 2.0, r.y, r.w, r.h), Type { bold: false, ..t }, 0x8a8a8aff);
        }
    }

    fn draw_clip(&mut self, g: &mut Gfx, dt: f32) {
        let (w, h) = self.size;
        let (pw, most) = (410f32.min(w - 28.0), (h - 140.0).max(120.0));
        let tracks = self.track_info();
        let (busy, done) = (self.clip.busy, self.clip.done && !self.clip.busy);
        let custom = self.custom();
        let no_ff = self.no_ffmpeg();
        let has_err = no_ff || !self.clip.err.is_empty();
        let gif = self.fmt() == Format::Gif;
        let rows = if gif { 0 } else { tracks.len() };
        // each part's height, with 14 between parts
        let card = if custom {
            66.0 + 14.0 + 64.0 + 14.0 + 64.0 + if rows > 0 { 14.0 + 22.0 + rows as f32 * 56.0 - 6.0 } else { 0.0 } + 12.0
        } else {
            78.0
        };
        let over = self.clip.meta.zip(self.clip.last.as_ref()).map_or(0.0, |(m, l)| if m.4 > 0.0 { l.size as f64 - m.4 } else { 0.0 });
        let body = if busy {
            20.0 + 14.0 + 6.0 + 10.0 + 40.0
        } else if done {
            20.0 + 14.0 + 70.0 + 10.0 + 36.0 + if over > 0.0 { 26.0 } else { 0.0 }
        } else {
            20.0 + 14.0 + 40.0 + 14.0 + 40.0 + 14.0 + if has_err { 66.0 + 14.0 } else { 0.0 } + if no_ff { 0.0 } else { card + 14.0 } + 44.0
        };
        let ph = (body + 32.0).min(most);
        let r = rect(w - 14.0 - pw, h - 112.0 - ph, pw, ph);
        self.clip.scroll = self.clip.scroll.min(body + 32.0 - ph);
        g.panel(r, 18.0, PANEL);
        self.spot(r, Id::Panel, NO_TIP, false);
        let from = self.hits.len();
        g.clip(r);
        let (x, iw) = (r.x + 16.0, pw - 32.0);
        let mut y = r.y + 16.0 - self.clip.scroll;
        let len = self.clip.e - self.clip.s;
        g.left(if done { "Done" } else { "Clip" }, rect(x, y, iw, 20.0), text(15.0).bold(), INK);
        let rt = match &self.clip.last {
            Some(l) if done => lf::mb_str(l.size as f64),
            _ => lc::len_text(len),
        };
        g.right(&rt, rect(x, y, iw, 20.0), text(13.0).bold(), SOFT);
        y += 34.0;
        if busy {
            self.draw_export(g, rect(x, y, iw, 60.0), dt);
        } else if done {
            self.draw_done(g, x, y, iw, over);
        } else {
            let t13 = text(13.0).bold();
            g.left("Max size", rect(x, y, 62.0, 40.0), t13, SOFT);
            let b = rect(x + 72.0, y, 150.0, 40.0);
            g.fill(b, 10.0, 0xffffff14);
            if self.field == Some(Field::Mb) {
                g.stroke(b, 10.0, 0x3ea6ffff, 1.0);
            }
            self.spot(b, Id::Mb, NO_TIP, true);
            let full = !self.mb.is_empty();
            self.draw_edit(g, rect(b.x + 12.0, b.y, if full { 74.0 } else { 120.0 }, 40.0), Field::Mb, "No limit", text(15.0).bold());
            if full {
                let c = rect(b.right() - 62.0, b.y + 8.0, 24.0, 24.0);
                if self.hot(Id::MbClear) {
                    g.fill(c, 12.0, 0xffffff1f);
                }
                g.icon(ic::X, c.centre(16.0, 16.0), 24.0, 0.0, SOFT);
                self.spot(c, Id::MbClear, ("No limit", ""), false);
                g.right("MB", rect(b.x, b.y, b.w - 10.0, 40.0), text(15.0).bold(), SOFT);
            }
            y += 54.0;
            g.left("Format", rect(x, y, 62.0, 40.0), t13, SOFT);
            let f = [
                (Format::Av1, "Best quality · Least compatible"),
                (Format::H264, "Most compatible · Lower quality"),
                (Format::Hevc, "Better quality · Less compatible"),
                (Format::Gif, "Plays anywhere · No sound"),
            ];
            let on = f.iter().position(|x| x.0 == self.fmt()).unwrap_or(0);
            self.segments(g, rect(x + 72.0, y, iw - 72.0, 40.0), &f.map(|(f, t)| (lc::name(f).into(), Id::Fmt(f), t)), on);
            y += 54.0;
            if has_err {
                let b = rect(x, y, iw, 66.0);
                g.fill(b, 12.0, 0xff6b6b14);
                g.stroke(b, 12.0, 0xff6b6b40, 1.0);
                let (a, c) = if no_ff {
                    ("Can't export", "ffmpeg.exe isn't in the RadClip folder".to_string())
                } else {
                    ("Export failed", self.clip.err.clone())
                };
                g.text(a, x + 14.0, y + 8.0, iw - 28.0, text(20.0).bold(), 0xff8a80ff);
                g.text(&c, x + 14.0, y + 38.0, iw - 28.0, text(12.5), 0xe0b4b0ff);
                y += 80.0;
            }
            let p = self.plan();
            if !no_ff {
                self.draw_quality(g, rect(x, y, iw, card), &p, custom, &tracks, rows);
                y += card + 14.0;
            }
            let s = if self.clip.err.is_empty() { "Export" } else { "Try again" };
            let t = text(15.0).bold();
            let bw = g.width(s, t) + 44.0;
            let b = rect(x + iw - bw, y, bw, 44.0);
            self.pill(g, b, s, t, Id::Export, (INK, WHITE, DARK), !self.can_export());
            if p.low && !no_ff {
                let c = rect(b.right() - 15.0, b.y - 7.0, 22.0, 22.0);
                g.circle(c.cx(), c.cy(), 14.0, 0x161616ff);
                g.circle(c.cx(), c.cy(), 11.0, AMBER);
                g.mid("!", c, text(14.0).bold(), 0x1a1300ff);
                self.spot(c, Id::Hint(1), ("Max size may be too small for this clip", ""), false);
            }
        }
        g.unclip();
        // scrolled-off parts can't be pressed
        for h in &mut self.hits[from..] {
            h.r = h.r.clip(rect(r.x, r.y, r.w + 10.0, r.h));
        }
    }

    fn draw_quality(&mut self, g: &mut Gfx, r: Rect, p: &lc::Plan, custom: bool, tracks: &[crate::probe::TrackInfo], rows: usize) {
        g.fill(r, 12.0, 0xffffff0d);
        let (x, iw) = (r.x + 14.0, r.w - 28.0);
        let big = format!("{}p · {} fps", p.h, lf::fps_str(p.f));
        let t = text(22.0).bold();
        let bw = g.width(&big, t);
        g.left(&big, rect(x, r.y + 10.0, bw + 4.0, 30.0), t, INK);
        let (s, bg, ink) = if custom { ("CUSTOM", 0xffffff24, 0xe8e8e8ff) } else { ("AUTO", 0x3ea6ff2e, 0x7cc0ffff) };
        let t = text(11.0).bold();
        let b = rect(x + bw + 8.0, r.y + 17.0, g.width(s, t) + 14.0, 18.0);
        g.fill(b, 5.0, bg);
        g.mid(s, b, t, ink);
        if !custom {
            let tip = if p.mb > 0.0 {
                "Quality is set automatically to fit the max size"
            } else {
                "Quality is set automatically to match the original"
            };
            self.spot(b, Id::Hint(2), (tip, ""), false);
        }
        let est = format!("{}{}", if p.mb > 0.0 { "" } else { "About " }, lf::mb_str(p.est));
        g.left(&est, rect(x, r.y + 44.0, iw, 20.0), text(13.0), SOFT);
        let s = if custom { "Auto" } else { "Customize" };
        let t = text(13.0).bold();
        let mw = g.width(s, t) + 24.0;
        self.pill(g, rect(r.right() - 14.0 - mw, r.y + 12.0, mw, 30.0), s, t, Id::Mode, (0xffffff1a, 0xffffff29, INK), false);
        if !custom {
            return;
        }
        let src = self.source();
        let mut y = r.y + 80.0;
        let label = text(12.0).bold();
        g.text("Resolution", x, y, iw, label, SOFT);
        let hs = lc::res_choices(src.h);
        let on = lc::nearest(&hs.iter().map(|h| f64::from(*h)).collect::<Vec<_>>(), f64::from(p.h));
        let items: Vec<_> = hs.iter().map(|h| (format!("{h}p"), Id::Res(*h), "")).collect();
        self.segments(g, rect(x, y + 24.0, iw, 40.0), &items, on);
        y += 78.0;
        g.text("Frame rate (fps)", x, y, iw, label, SOFT);
        let fs = lc::fps_choices(src.fps, p.fmt);
        let items: Vec<_> = fs.iter().map(|f| (lf::fps_str(*f), Id::Fps(*f), "")).collect();
        self.segments(g, rect(x, y + 24.0, iw, 40.0), &items, lc::nearest(&fs, p.f));
        y += 78.0;
        if rows == 0 {
            return;
        }
        g.text("Audio", x, y, iw, label, SOFT);
        y += 22.0;
        let (sel, dvr) = (self.clip_tracks(), self.shadowplay());
        for (i, t) in tracks.iter().enumerate() {
            let b = rect(x, y, iw, 50.0);
            g.fill(b, 10.0, if self.hot(Id::ClipTrack(i)) { 0xffffff1a } else { 0xffffff0d });
            Self::tickbox(g, rect(b.x + 10.0, b.cy() - 10.0, 20.0, 20.0), sel.contains(&i));
            let (name, sub) = la::track_text(t, i, dvr);
            g.left(&la::track_label(i, &name), rect(b.x + 42.0, b.y + 5.0, iw - 50.0, 20.0), text(14.0).bold(), INK);
            g.left(&sub, rect(b.x + 42.0, b.y + 25.0, iw - 50.0, 18.0), text(12.0), 0xa8a8a8ff);
            self.spot(b, Id::ClipTrack(i), NO_TIP, true);
            y += 56.0;
        }
    }

    fn draw_export(&mut self, g: &mut Gfx, r: Rect, dt: f32) {
        g.fill(rect(r.x, r.y, r.w, 6.0), 3.0, 0xffffff26);
        let pct = (self.clip.pct * 100.0).round();
        if pct == 0.0 {
            // no progress to show yet: a bar that moves across
            let k = (self.last_draw.duration_since(self.blink).as_secs_f32() / 1.1).fract();
            let k = k * k * (3.0 - 2.0 * k);
            g.fill(rect(r.x - r.w * 0.3 + k * r.w * 1.3, r.y, r.w * 0.3, 6.0).clip(r), 3.0, INK);
            self.moving = true;
            self.anim.insert("export", 0.0);
        } else {
            let v = self.ease("export", self.clip.pct as f32, 1500.0, dt);
            g.fill(rect(r.x, r.y, r.w * v, 6.0), 3.0, INK);
        }
        let s = if pct > 0.0 { format!("Exporting · {pct:.0}%") } else { "Exporting".into() };
        g.left(&s, rect(r.x, r.y + 14.0, r.w - 90.0, 20.0), text(13.0).bold(), INK);
        if let Some((h, f, fmt, ..)) = self.clip.meta {
            let t = text(12.5);
            let mut s = format!("{h}p · {} fps · {}", lf::fps_str(f), lc::name(fmt));
            let enc = lc::enc_info(self.enc.as_ref(), fmt);
            if enc.is_some() {
                s.push_str(" · ");
            }
            let row = rect(r.x, r.y + 34.0, r.w - 90.0, 18.0);
            g.left(&s, row, t, SOFT);
            if let Some((gpu, warn, tip)) = enc {
                let x = row.x + g.width(&s, t);
                let b = rect(x, row.y, 34.0, 18.0);
                g.left(if gpu { "GPU" } else { "CPU" }, b, t.bold(), if warn { 0xffc46bff } else { SOFT });
                self.spot(b, Id::Hint(3), (&tip, ""), false);
            }
        }
        self.pill(
            g,
            rect(r.right() - 76.0, r.y + 16.0, 76.0, 36.0),
            "Cancel",
            text(14.0).bold(),
            Id::Cancel,
            (0xffffff1f, 0xffffff33, INK),
            false,
        );
    }

    fn draw_done(&mut self, g: &mut Gfx, x: f32, mut y: f32, iw: f32, over: f64) {
        let b = rect(x, y, iw, 70.0);
        g.fill(b, 12.0, 0xffffff0d);
        let pic = rect(x + 8.0, y + 8.0, 96.0, 54.0);
        g.fill(pic, 7.0, 0x000000ff);
        if let Some(i) = &self.clip.still {
            g.cover(i, pic, 7.0);
        }
        let (Some(last), Some((h, f, _, len, _))) = (self.clip.last.clone(), self.clip.meta) else { return };
        let (name, sub) = match &self.clip.saved {
            Some(p) => (lf::base_of(p).to_string(), format!("Saved to {}", lf::base_of(lf::dir_of(p)))),
            None => (lf::base_of(&last.path).to_string(), format!("{h}p · {} fps · {}", lf::fps_str(f), lc::len_text(len))),
        };
        g.left(&name, rect(x + 116.0, y + 14.0, iw - 126.0, 20.0), text(13.0).bold(), INK);
        g.left(&sub, rect(x + 116.0, y + 35.0, iw - 126.0, 18.0), text(12.5), SOFT);
        y += 80.0;
        if over > 0.0 {
            g.left(&format!("{} over", lf::mb_str(over)), rect(x, y - 4.0, iw, 20.0), text(12.5).bold(), AMBER);
            y += 26.0;
        }
        let t = text(14.0).bold();
        let grey = (0xffffff1f, 0xffffff33, INK);
        let s = if self.clip.copied.is_some() { "✓ Copied" } else { "Copy" };
        let w = g.width(s, t) + 36.0;
        self.pill(g, rect(x, y, w, 36.0), s, t, Id::CopyClip, (INK, WHITE, DARK), false);
        let (s, id) = if self.clip.saved.is_some() { ("Show in folder", Id::ShowClip) } else { ("Save as…", Id::SaveClip) };
        let w2 = g.width(s, t) + 28.0;
        self.pill(g, rect(x + w + 8.0, y, w2, 36.0), s, t, id, grey, false);
        let w3 = g.width("New clip", t) + 28.0;
        self.pill(g, rect(x + iw - w3, y, w3, 36.0), "New clip", t, Id::NewClip, grey, false);
    }

    // ---------- info ----------

    fn draw_info(&mut self, g: &mut Gfx) {
        let (w, h) = self.size;
        let pw = 400f32.min(w - 28.0);
        let iw = pw - 32.0;
        let Some(f) = self.cur().cloned() else {
            let r = rect(w - 14.0 - pw, h - 112.0 - 90.0, pw, 90.0);
            g.panel(r, 16.0, 0x141414db);
            self.spot(r, Id::Panel, NO_TIP, false);
            g.left("No video open", rect(r.x + 16.0, r.y + 46.0, iw, 20.0), text(12.0), MUTE);
            return;
        };
        let p = self.probe.clone();
        let v = p.iter().flat_map(|p| &p.tracks).find(|t| t.kind == "Video");
        let audio: Vec<_> = p.iter().flat_map(|p| &p.tracks).filter(|t| t.kind == "Audio").collect();
        let m = self.media.clone();
        let m = m.as_ref();
        let tiles = li::tiles(&li::Tiles {
            height: v.and_then(|v| v.height).unwrap_or_else(|| m.map_or(0, |m| u64::from(m.size.1))),
            fps: v.and_then(|v| v.fps).or(m.map(|m| m.fps)).unwrap_or(0.0),
            codec: v.map(|v| v.codec.as_str()),
            dur: m.map(|m| m.duration).or(p.as_ref().and_then(|p| p.duration)).unwrap_or(0.0),
            file_size: f.size,
            container: li::container_name(p.as_ref().map_or("", |p| &p.container), &f.name),
            ft: self.times.as_deref(),
        });
        let app = p.as_ref().and_then(|p| p.app.as_deref()).map(li::muxed_by).filter(|a| !a.is_empty());
        let state = match (&p, self.probe_err) {
            (Some(_), _) => String::new(),
            (None, true) => " · couldn't read details".into(),
            (None, false) => " · reading…".into(),
        };
        let file =
            format!("{}\nModified {}{}{state}", f.path, when(f.mtime, true), app.map_or_else(String::new, |a| format!(" · muxed by {a}")));
        let ft = text(12.0).wrap(6, 1.5);
        let fh = g.size(&file, ft, iw).1;
        let ah = if audio.is_empty() { 0.0 } else { 22.0 + audio.len() as f32 * 38.0 - 6.0 + 12.0 };
        let ph = (48.0 + 124.0 + 12.0 + ah + fh + 12.0 + 28.0 + 14.0).min(h - 140.0);
        let r = rect(w - 14.0 - pw, h - 112.0 - ph, pw, ph);
        g.panel(r, 16.0, 0x141414db);
        self.spot(r, Id::Panel, NO_TIP, false);
        let x = r.x + 16.0;
        g.left("Info", rect(x, r.y + 8.0, 100.0, 36.0), text(15.0).bold(), INK);
        self.button(g, rect(r.right() - 42.0, r.y + 8.0, 36.0, 36.0), ic::X, 20.0, Id::InfoClose, NO_TIP, false, false);
        g.clip(rect(r.x, r.y + 46.0, pw, ph - 50.0));
        let mut y = r.y + 50.0;
        let tw = (iw - 16.0) / 3.0;
        for (i, (big, small)) in tiles.iter().enumerate() {
            let b = rect(x + (i % 3) as f32 * (tw + 8.0), y + (i / 3) as f32 * 66.0, tw, 58.0);
            g.fill(b, 10.0, 0xffffff12);
            g.left(big, rect(b.x + 12.0, b.y + 8.0, tw - 20.0, 24.0), text(17.0).bold(), INK);
            g.left(small, rect(b.x + 12.0, b.y + 34.0, tw - 16.0, 16.0), text(11.5), MUTE);
        }
        y += 136.0;
        if !audio.is_empty() {
            g.left("Audio tracks", rect(x, y, iw, 16.0), text(11.5).bold(), MUTE);
            y += 22.0;
            for (i, t) in audio.iter().enumerate() {
                let b = rect(x, y, iw, 32.0);
                g.fill(b, 8.0, 0xffffff0d);
                let (name, d) = li::audio_row(t, i);
                let dw = g.width(&d, text(13.0));
                g.left(&(i + 1).to_string(), rect(b.x + 10.0, y, 16.0, 32.0), text(13.0), MUTE);
                g.left(&name, rect(b.x + 36.0, y, iw - dw - 56.0, 32.0), text(13.0).bold(), INK);
                g.right(&d, rect(b.x, y, iw - 10.0, 32.0), text(13.0), MUTE);
                y += 38.0;
            }
            y += 6.0;
        }
        y += g.text(&file, x, y, iw, ft, MUTE) + 12.0;
        g.fill(rect(x, y, iw, 1.0), 0.0, 0xffffff1a);
        // only an exact count from the file's own frame list is shown
        let s = match (&self.times, self.counting) {
            (Some(t), _) => li::counter(lfr::frame_at(t, self.shown_t() - m.map_or(0.0, |m| m.first)), t.len()),
            (None, true) => format!("Counting frames{}", ["", ".", "..", "..."][(self.blink.elapsed().as_millis() / 400 % 4) as usize]),
            (None, false) => "Couldn't count frames".into(),
        };
        g.left(&s, rect(x, y + 8.0, iw, 20.0), text(12.5), INK);
        g.unclip();
        self.dirty |= self.counting;
    }

    // ---------- up next ----------

    fn draw_side(&mut self, g: &mut Gfx, dx: f32) {
        let (w, h) = self.size;
        let sw = 420f32.min(w - 28.0);
        let r = rect(w - 14.0 - sw + dx, 52.0, sw, (h - 140.0).max(120.0));
        g.panel(r, 18.0, PANEL);
        self.spot(r, Id::Panel, NO_TIP, false);
        let (x, iw) = (r.x + 12.0, sw - 24.0);
        let mut y = r.y + 12.0;
        let title = if self.files.is_empty() || self.folder.is_empty() { "Up next".to_string() } else { self.folder.clone() };
        g.left(&title, rect(x + 8.0, y, iw - 100.0, 26.0), text(19.0).bold(), INK);
        let (count, place) = pl::count_text(self.files.len(), self.idx, &self.search.text(), self.shown.len());
        let dir = self.files.first().map_or_else(String::new, |f| lf::dir_of(&f.path).to_string());
        let t = text(13.0);
        if place {
            let c = format!(" · {count}");
            let cw = g.width(&c, t);
            let dw = g.width(&dir, t).min(iw - 100.0 - cw);
            g.left(&dir, rect(x + 8.0, y + 28.0, dw + 1.0, 20.0), t, MUTE);
            g.left(&c, rect(x + 8.0 + dw, y + 28.0, cw + 2.0, 20.0), t, MUTE);
        } else {
            g.left(&count, rect(x + 8.0, y + 28.0, iw - 100.0, 20.0), t, MUTE);
        }
        self.button(g, rect(x + iw - 82.0, y, 40.0, 40.0), ic::FOLDER, 22.0, Id::OpenFolder, ("Open folder", ""), false, false);
        self.button(g, rect(x + iw - 40.0, y, 40.0, 40.0), ic::X, 22.0, Id::SideClose, ("Close", "Esc"), false, false);
        y += 54.0;
        if self.auto {
            let a = rect(x - 2.0, y, 40.0, 40.0);
            self.button(
                g,
                a,
                ic::LOOP,
                22.0,
                Id::LoopAll,
                (if self.loop_all { "Stop looping" } else { "Loop all videos" }, ""),
                false,
                false,
            );
            if self.loop_all {
                g.circle(a.cx(), a.cy(), 1.8, WHITE);
            }
            let b = rect(x + 40.0, y, 40.0, 40.0);
            self.button(g, b, ic::SHUFFLE, 22.0, Id::Shuffle, (if self.shuf { "Stop shuffling" } else { "Shuffle" }, ""), false, false);
            if self.shuf {
                g.circle(b.x + 9.0 + 4.8, b.cy(), 1.7, WHITE);
            }
        }
        let sort = rect(x + iw - 38.0, y, 40.0, 40.0);
        self.button(g, sort, ic::SORT, 22.0, Id::SortB, (&format!("Sort: {}", self.sort.label()), ""), self.sort_open, false);
        if self.sort != pl::Sort::Name {
            g.circle(sort.right() - 9.5, sort.y + 9.5, 3.5, RED);
        }
        self.button(g, rect(x + iw - 80.0, y, 40.0, 40.0), ic::SEARCH, 22.0, Id::SearchB, ("Search", ""), self.search_on, false);
        let aw = g.width("Autoplay", text(14.0).bold());
        let al = rect(x + iw - 86.0 - aw - 46.0, y, aw + 46.0, 40.0);
        g.left("Autoplay", al, text(14.0).bold(), MUTE);
        let s = rect(al.right() - 36.0, al.cy() - 7.0, 34.0, 14.0);
        g.fill(s, 7.0, if self.auto { 0xff8080ff } else { 0x717171ff });
        g.circle(s.x + if self.auto { 26.0 } else { 8.0 }, s.cy(), 10.0, if self.auto { WHITE } else { 0xddddddff });
        self.spot(al, Id::AutoSwitch, (if self.auto { "Autoplay is on" } else { "Autoplay is off" }, ""), true);
        y += 46.0;
        if self.search_on {
            let b = rect(x, y, iw, 38.0);
            g.fill(b, 19.0, 0xffffff14);
            if self.field == Some(Field::Search) {
                g.stroke(b, 19.0, 0x3ea6ffff, 1.0);
            }
            g.icon(ic::SEARCH, rect(x + 14.0, y + 9.0, 20.0, 20.0), 24.0, 0.0, MUTE);
            g.stroke(rect(x + 16.5, y + 11.5, 10.8, 10.8), 5.4, MUTE, 1.7);
            self.spot(b, Id::Search, NO_TIP, true);
            self.draw_edit(g, rect(x + 46.0, y, iw - 60.0, 38.0), Field::Search, &pl::search_hint(self.files.len()), text(14.0));
            y += 44.0;
        }
        self.draw_list(g, rect(x - 6.0, y + 4.0, iw + 12.0, r.bottom() - 12.0 - y - 4.0));
        if self.sort_open {
            let m = rect(sort.right() - 180.0, sort.bottom() + 2.0, 180.0, 12.0 + 3.0 * 38.0);
            g.panel(m, 14.0, 0x161616f0);
            self.spot(m, Id::Panel, NO_TIP, false);
            for (i, (s, l)) in pl::Sort::ALL.into_iter().enumerate() {
                let b = rect(m.x + 6.0, m.y + 6.0 + i as f32 * 38.0, 168.0, 38.0);
                if self.hot(Id::Sort(s)) {
                    g.fill(b, 8.0, 0xffffff1a);
                }
                if s == self.sort {
                    g.circle(b.x + 15.0, b.cy(), 4.0, RED);
                }
                g.left(l, rect(b.x + 30.0, b.y, 130.0, 38.0), text(14.0), INK);
                self.spot(b, Id::Sort(s), NO_TIP, true);
            }
        }
    }

    fn draw_list(&mut self, g: &mut Gfx, r: Rect) {
        const ROW: f32 = 80.0;
        self.list_r = r;
        self.list_h = self.shown.len() as f32 * ROW;
        if std::mem::take(&mut self.show_cur) && r.h > 0.0 {
            if let Some(i) = self.idx.and_then(|i| self.shown.iter().position(|s| *s == i)) {
                let top = i as f32 * ROW;
                self.list_scroll = self.list_scroll.clamp((top + ROW - r.h).max(0.0), top.max(0.0).max(top + ROW - r.h));
            }
        }
        self.list_scroll = self.list_scroll.clamp(0.0, (self.list_h - r.h).max(0.0));
        if self.shown.is_empty() {
            g.left(
                if self.files.is_empty() { "No videos" } else { "No matches" },
                rect(r.x + 14.0, r.y + 10.0, r.w, 24.0),
                text(14.0),
                MUTE,
            );
            return;
        }
        g.clip(r);
        let first = (self.list_scroll / ROW) as usize;
        let last = ((self.list_scroll + r.h) / ROW) as usize + 1;
        for n in first..last.min(self.shown.len()) {
            let i = self.shown[n];
            let Some(f) = self.files.get(i).cloned() else { continue };
            let b = rect(r.x, r.y + n as f32 * ROW - self.list_scroll, r.w - 8.0, ROW);
            let cur = self.idx == Some(i);
            if cur || self.hot(Id::Item(i)) {
                g.fill(b, 10.0, if cur { 0xffffff1a } else { 0xffffff0f });
            }
            let nr = rect(b.x + 2.0, b.y, 24.0, ROW);
            if cur {
                g.icon(ic::PLAY, nr.centre(14.0, 14.0), 24.0, 0.0, WHITE);
            } else {
                g.mid(&(i + 1).to_string(), nr, text(if i >= 999 { 10.0 } else { 12.0 }), MUTE);
            }
            let th = rect(b.x + 32.0, b.y + 6.0, 120.0, 68.0);
            self.draw_thumb(g, &f.path, th);
            if let Some(d) = self.thumbs.get(&f.path).and_then(|t| t.dur) {
                let s = lf::dur_str(d);
                let t = text(11.5).bold();
                let lw = g.width(&s, t) + 8.0;
                let l = rect(th.right() - 4.0 - lw, th.bottom() - 22.0, lw, 18.0);
                g.fill(l, 4.0, 0x000000cc);
                g.mid(&s, l, t, INK);
            }
            let tx = th.right() + 8.0;
            let nh = g.text(&f.name, tx, b.y + 7.0, b.right() - tx - 8.0, text(14.0).bold().wrap(2, 1.35), INK);
            g.text(
                &format!("{} · {}", when(f.mtime, false), lf::size(f.size)),
                tx,
                b.y + 10.0 + nh,
                b.right() - tx - 8.0,
                text(12.5),
                MUTE,
            );
            self.spot(b.clip(r), Id::Item(i), NO_TIP, true);
        }
        g.unclip();
        if self.list_h > r.h {
            let bh = (r.h * r.h / self.list_h).max(24.0);
            let by = r.y + (r.h - bh) * self.list_scroll / (self.list_h - r.h);
            let hot = self.hot == Some(Id::Bar) || matches!(self.drag, Some(Drag::Bar(_)));
            g.fill(rect(r.right() - 5.0, by, 4.0, bh), 2.0, if hot { 0xffffff80 } else { 0xffffff40 });
            self.spot(rect(r.right() - 8.0, r.y, 8.0, r.h), Id::Bar, NO_TIP, false);
        }
    }

    // ---------- notices, About, menus, tooltips ----------

    fn draw_snack(&mut self, g: &mut Gfx) {
        let Some((s, buttons)) = self.snack.as_ref().map(|s| (s.text.clone(), s.buttons.clone())) else { return };
        let t = text(13.5);
        let bw: Vec<f32> = buttons.iter().map(|b| g.width(b.0, t.bold()) + 16.0).collect();
        let rest = bw.iter().sum::<f32>() + 44.0;
        let tw = g.width(&s, t).min(self.size.0 - 60.0 - rest);
        let r = rect(14.0, self.size.1 - 86.0 - 44.0, tw + 18.0 + rest, 42.0);
        g.fill(r, 8.0, INK);
        self.spot(r, Id::Panel, NO_TIP, false);
        g.left(&s, rect(r.x + 14.0, r.y, tw + 2.0, r.h), t, DARK);
        let mut x = r.x + 18.0 + tw;
        for (i, (b, _)) in buttons.iter().enumerate() {
            let q = rect(x, r.y + 6.0, bw[i], 30.0);
            if self.hot(Id::Snack(i)) {
                g.fill(q, 4.0, 0x065fd41a);
            }
            g.mid(b, q, t.bold(), 0x065fd4ff);
            self.spot(q, Id::Snack(i), NO_TIP, true);
            x += bw[i];
        }
        let q = rect(r.right() - 36.0, r.y + 6.0, 30.0, 30.0);
        g.icon(ic::X, q.centre(18.0, 18.0), 24.0, 0.0, 0x555555ff);
        self.spot(q, Id::SnackClose, NO_TIP, true);
    }

    fn draw_about(&mut self, g: &mut Gfx) {
        let (w, h) = self.size;
        g.fill(rect(0.0, 0.0, w, h), 0.0, 0x00000080);
        self.hits.clear();
        self.spot(rect(0.0, 0.0, w, h), Id::Backdrop, NO_TIP, false);
        self.draw_title(g);
        let pw = 380f32.min(w - 32.0);
        let iw = pw - 40.0;
        if self.about.diag {
            return self.draw_diag(g, pw, iw);
        }
        let notes = self.about.upd.as_ref().map(|u| u.notes.trim().to_string()).filter(|n| !n.is_empty());
        let nt = text(12.5).wrap(200, 1.5);
        let full = notes.as_ref().map_or(0.0, |n| g.size(n, nt, iw - 24.0).1);
        let nh = full.min(140.0) + 20.0;
        let sub = text(12.5).wrap(3, 1.35);
        let (s1, s2) = self.about.stat.clone();
        let check = if self.about.upd.is_some() { "Install and restart" } else { "Check for updates" };
        let cw = g.width(check, text(14.0).bold()) + 36.0;
        let sh = if s2.is_empty() { 0.0 } else { g.size(&s2, sub, iw - cw - 12.0).1 + 2.0 };
        let st = (20.0 + sh).max(36.0);
        let ph = 40.0 + 56.0 + 16.0 + 20.0 + 16.0 + 20.0 + 16.0 + st + if notes.is_some() { nh + 16.0 } else { 0.0 } + 16.0 + 20.0;
        let r = rect((w - pw) / 2.0, (h - ph) / 2.0, pw, ph);
        g.shadow(r, 18.0);
        g.fill(r, 18.0, 0x181818f7);
        g.stroke(r, 18.0, 0xffffff1a, 1.0);
        self.spot(r, Id::Panel, NO_TIP, false);
        self.button(g, rect(r.right() - 42.0, r.y + 10.0, 32.0, 32.0), ic::X, 18.0, Id::AboutClose, NO_TIP, false, false);
        let x = r.x + 20.0;
        let mut y = r.y + 20.0;
        let logo = rect(x, y, 56.0, 56.0);
        g.fill(logo, 12.5, 0x151515ff);
        g.stroke(logo, 12.5, 0xffffff24, 1.0);
        for p in ic::LOGO {
            g.icon(p, logo, 256.0, 0.0, WHITE);
        }
        g.icon(ic::LOGO_PLAY, logo, 256.0, 0.0, 0xff1f3dff);
        g.left("RadClip", rect(x + 70.0, y + 5.0, 200.0, 26.0), text(20.0).bold(), INK);
        // the version, and for test builds where they came from; each part opens its page
        let mut vx = x + 70.0;
        let t = text(13.0);
        let label = self.build.label();
        for (i, p) in label.split(" · ").enumerate() {
            let pre = if i == 0 { "Version " } else { " · " };
            let a = g.width(pre, t);
            g.left(pre, rect(vx, y + 32.0, a + 2.0, 18.0), t, SOFT);
            vx += a;
            let link = match p {
                _ if i == 0 && self.build.kind == crate::about::Kind::Release => "version",
                _ if p.starts_with("PR #") => "pr",
                _ if p.starts_with("build ") => "run",
                _ if i > 0 && p.len() == 7 && p.chars().all(|c| c.is_ascii_hexdigit()) => "commit",
                _ => "",
            };
            let b = rect(vx, y + 32.0, g.width(p, t) + 1.0, 18.0);
            let hot = !link.is_empty() && self.hot(Id::BuildPart(link));
            g.left(p, rect(b.x, b.y, b.w + 2.0, b.h), t, if hot { WHITE } else { SOFT });
            if !link.is_empty() {
                g.fill(rect(b.x, b.bottom() - 1.0, b.w - 1.0, 1.0), 0.0, if hot { WHITE } else { 0xffffff59 });
                self.spot(b, Id::BuildPart(link), NO_TIP, true);
            }
            vx = b.right() - 1.0;
        }
        y += 72.0;
        for (s, id, on) in [
            ("Check for updates automatically", Id::AutoUpdate, self.set.get("autoUpdate", true)),
            ("Send crash reports", Id::Reports, self.consent == Consent::On),
        ] {
            Self::tickbox(g, rect(x, y, 20.0, 20.0), on);
            g.left(s, rect(x + 30.0, y, iw - 30.0, 20.0), text(13.5), INK);
            self.spot(rect(x, y - 4.0, iw, 28.0), id, NO_TIP, true);
            y += 36.0;
        }
        g.left(&s1, rect(x, y + (st - 20.0 - sh) / 2.0, iw - cw - 12.0, 20.0), text(13.5), INK);
        if !s2.is_empty() {
            g.text(&s2, x, y + (st - 20.0 - sh) / 2.0 + 22.0, iw - cw - 12.0, sub, SOFT);
        }
        self.pill(
            g,
            rect(x + iw - cw, y + (st - 36.0) / 2.0, cw, 36.0),
            check,
            text(14.0).bold(),
            Id::Check,
            (INK, WHITE, DARK),
            self.about.busy,
        );
        y += st + 16.0;
        if let Some(n) = notes {
            let b = rect(x, y, iw, nh);
            g.fill(b, 10.0, 0xffffff0d);
            self.about.scroll = self.about.scroll.min((full - 140.0).max(0.0));
            g.clip(b.inset(6.0));
            g.text(&n, x + 12.0, y + 10.0 - self.about.scroll, iw - 24.0, nt, 0xd0d0d0ff);
            g.unclip();
            y += nh + 16.0;
        }
        let warn = self.enc.as_ref().is_some_and(lc::diag_warn);
        let mut lx = x;
        for (i, (s, id)) in [("GitHub", Id::Github), ("Licences", Id::Licences), ("Diagnostics", Id::Diag)].into_iter().enumerate() {
            if i > 0 {
                g.left("·", rect(lx + 8.0, y, 8.0, 20.0), t, 0x8a8a8aff);
                lx += 20.0;
            }
            let amber = warn && id == Id::Diag;
            if amber {
                g.circle(lx + 4.0, y + 10.0, 3.5, 0xffb74dff);
                lx += 14.0;
            }
            let b = rect(lx, y, g.width(s, t) + 2.0, 20.0);
            let c = if self.hot(id) {
                WHITE
            } else if amber {
                0xffc46bff
            } else {
                SOFT
            };
            g.left(s, b, t, c);
            self.spot(b, id, NO_TIP, true);
            lx = b.right();
        }
    }

    fn draw_diag(&mut self, g: &mut Gfx, pw: f32, iw: f32) {
        let (w, h) = self.size;
        struct Row(String, String, lc::Light, String, String);
        let mut rows: Vec<Row> = vec![];
        let none = String::new;
        let section = |s: &str| Row(s.into(), none(), lc::Light::Grey, "#".into(), none());
        if let Some(e) = &self.enc {
            if e.ffmpeg {
                rows.push(Row("ffmpeg".into(), e.version.clone().unwrap_or_default(), lc::Light::Ok, none(), none()));
                rows.push(section("Encoding"));
                rows.extend(lc::diag_rows(e).into_iter().map(|r| Row(r.name, r.value, r.light, r.note, r.error)));
            } else {
                rows.push(Row(
                    "ffmpeg".into(),
                    "Missing".into(),
                    lc::Light::Warn,
                    "ffmpeg.exe isn't in the RadClip folder.".into(),
                    none(),
                ));
            }
        } else {
            rows.push(Row("Checking…".into(), none(), lc::Light::Grey, none(), none()));
        }
        rows.push(section("Playback"));
        if let Some(m) = &self.media {
            let (v, l) = if m.on_card { ("Graphics card", lc::Light::Ok) } else { ("CPU", lc::Light::Grey) };
            rows.push(Row("Decoding".into(), v.into(), l, none(), none()));
        }
        if let Some((last, mid, n)) = crate::timing::recent() {
            let note = format!("From opening RadClip. Median {mid} ms over the last {n}.");
            rows.push(Row("First frame".into(), format!("{last} ms"), lc::Light::Grey, if n > 1 { note } else { none() }, none()));
        }
        rows.push(section("Storage"));
        let note = self.about.cache.as_ref().map_or_else(none, |c| {
            format!("{} video{} · {}", lf::thousands(c.videos as usize), if c.videos == 1 { "" } else { "s" }, lf::mb_str(c.bytes as f64))
        });
        rows.push(Row("Thumbnail cache".into(), "@".into(), lc::Light::Grey, note, none()));
        let nt = text(12.5).wrap(4, 1.4);
        let ct = text(12.0).code().wrap(6, 1.3);
        let heights: Vec<f32> = rows
            .iter()
            .map(|r| {
                if r.3 == "#" {
                    return 34.0;
                }
                let a = if r.3.is_empty() { 0.0 } else { g.size(&r.3, nt, iw - 18.0).1 + 3.0 };
                let b = if r.4.is_empty() { 0.0 } else { g.size(&r.4, ct, iw - 18.0).1 + 2.0 };
                18.0 + if r.1 == "@" { 30.0 } else { 20.0 } + a + b
            })
            .collect();
        let all: f32 = heights.iter().sum();
        let ph = (all + 108.0).min(h - 60.0);
        let r = rect((w - pw) / 2.0, (h - ph) / 2.0, pw, ph);
        g.shadow(r, 18.0);
        g.fill(r, 18.0, 0x181818f7);
        g.stroke(r, 18.0, 0xffffff1a, 1.0);
        self.spot(r, Id::Panel, NO_TIP, false);
        self.button(g, rect(r.right() - 42.0, r.y + 10.0, 32.0, 32.0), ic::X, 18.0, Id::AboutClose, NO_TIP, false, false);
        let x = r.x + 20.0;
        let b = rect(x - 6.0, r.y + 10.0, 70.0, 32.0);
        if self.hot(Id::DiagBack) {
            g.fill(b, 16.0, 0xffffff14);
        }
        g.icon(ic::LEFT, rect(b.x + 4.0, b.y + 6.0, 20.0, 20.0), 24.0, 0.0, SOFT);
        g.left("Back", rect(b.x + 26.0, b.y, 44.0, 32.0), text(13.5).bold(), INK);
        self.spot(b, Id::DiagBack, NO_TIP, true);
        let s = if self.about.copied.is_some() { "✓ Copied" } else { "Copy details" };
        let t13 = text(13.0).bold();
        let grey = (0xffffff1a, 0xffffff29, INK);
        let cw = g.width(s, t13) + 24.0;
        self.pill(g, rect(r.right() - 50.0 - cw, r.y + 11.0, cw, 30.0), s, t13, Id::DiagCopy, grey, false);
        g.left("Diagnostics", rect(x, r.y + 52.0, iw, 26.0), text(17.0).bold(), INK);
        let view = rect(r.x, r.y + 84.0, pw, ph - 96.0);
        self.about.scroll = self.about.scroll.min((all - view.h + 4.0).max(0.0));
        g.clip(view);
        let mut y = view.y - self.about.scroll;
        for (row, rh) in rows.iter().zip(heights) {
            let Row(k, v, light, note, err) = row;
            if note == "#" {
                g.left(k, rect(x, y + 14.0, iw, 16.0), text(12.0).bold(), SOFT);
                y += rh;
                continue;
            }
            g.fill(rect(x, y, iw, 1.0), 0.0, 0xffffff14);
            let line = if v == "@" { 30.0 } else { 20.0 };
            let dot = [0x9fd65aff, 0xffb74dff, 0x8a8a8aff][*light as usize];
            g.circle(x + 4.0, y + 9.0 + line / 2.0, 4.0, dot);
            g.left(k, rect(x + 18.0, y + 9.0, iw - 18.0, line), text(13.5).bold(), INK);
            if v == "@" {
                let bw = g.width("Open folder", t13) + 24.0;
                let b = rect(x + iw - bw, y + 9.0, bw, 30.0);
                self.pill(g, b, "Open folder", t13, Id::CacheFolder, grey, false);
                if let Some(h) = self.hits.last_mut() {
                    h.r = h.r.clip(view);
                }
            } else {
                g.right(
                    v,
                    rect(x + 100.0, y + 9.0, iw - 100.0, line),
                    text(13.0),
                    if *light == lc::Light::Warn { 0xffc46bff } else { 0xc8c8c8ff },
                );
            }
            let mut ny = y + 12.0 + line;
            if !note.is_empty() {
                ny += g.text(note, x + 18.0, ny, iw - 18.0, nt, SOFT) + 2.0;
            }
            if !err.is_empty() {
                g.text(err, x + 18.0, ny, iw - 18.0, ct, 0x8a8a8aff);
            }
            y += rh;
        }
        g.unclip();
    }

    fn draw_ctx(&mut self, g: &mut Gfx) {
        let Some(c) = self.ctx.take() else { return };
        let (t, kt) = (text(14.0), text(12.5));
        let lw = c.items.iter().map(|i| g.width(i.label, t)).fold(0.0, f32::max);
        let kw = c.items.iter().map(|i| g.width(i.key, kt)).fold(0.0, f32::max);
        let mw = (lw + 40.0 + if kw > 0.0 { kw + 24.0 } else { 0.0 } + 12.0).max(210.0);
        let rh = |i: &CtxItem| if matches!(i.act, Do::Line) { 13.0 } else { 36.0 };
        let mh = c.items.iter().map(rh).sum::<f32>() + 12.0;
        let (x, y) = lp::menu_spot(c.at.0, c.at.1, (mw, mh), self.size);
        let r = rect(x, y, mw, mh);
        g.panel(r, 14.0, 0x161616e6);
        self.spot(r, Id::Panel, NO_TIP, false);
        let mut y = r.y + 6.0;
        for (n, i) in c.items.iter().enumerate() {
            if matches!(i.act, Do::Line) {
                g.fill(rect(r.x, y + 6.0, mw, 1.0), 0.0, 0xffffff1a);
                y += 13.0;
                continue;
            }
            let b = rect(r.x + 6.0, y, mw - 12.0, 36.0);
            if !i.off && c.sel == Some(n) {
                g.fill(b, 8.0, 0xffffff1a);
            }
            let ink = if i.off { 0xf1f1f166 } else { INK };
            if i.check == Some(true) {
                g.icon(ic::CHECK, rect(b.x + 4.0, b.cy() - 9.0, 18.0, 18.0), 24.0, 0.0, INK);
            }
            g.left(i.label, rect(b.x + 30.0, y, lw + 4.0, 36.0), t, ink);
            g.right(i.key, rect(b.x, y, b.w - 10.0, 36.0), kt, 0x9a9a9aff);
            self.spot(b, if i.off { Id::Panel } else { Id::Ctx(n) }, NO_TIP, false);
            y += 36.0;
        }
        self.ctx = Some(c);
    }

    fn draw_tip(&mut self, g: &mut Gfx) {
        if self.press.is_some() || self.ctx.is_some() || self.idle {
            return;
        }
        let by_tab = self.tab.and_then(|t| self.hits.iter().rev().find(|h| h.id == t));
        let Some(h) = by_tab.or_else(|| self.mouse.and_then(|(x, y)| self.hit(x, y))) else { return };
        // a button that already has its panel open doesn't need its name
        let open = matches!((h.id, self.open), (Id::Gear, Open::Settings));
        if h.tip.is_empty() || open {
            return;
        }
        let (s, key, b) = (h.tip.clone(), h.key, h.r);
        let t = if s.chars().count() > 40 { text(13.0).bold().wrap(4, 1.4) } else { text(13.0).bold() };
        let (tw, th) = g.size(&s, t, 250.0);
        let kt = text(12.0).bold();
        let kw = if key.is_empty() { 0.0 } else { g.width(key, kt) + 12.0 };
        let size = (tw + 20.0 + if kw > 0.0 { kw + 8.0 } else { 0.0 }, th.max(18.0) + 12.0);
        let r = tip_spot(b, size, self.size);
        g.shadow(r, 8.0);
        g.fill(r, 8.0, 0x3a3a3aff);
        g.stroke(r, 8.0, 0xffffff14, 1.0);
        g.text(&s, r.x + 10.0, r.cy() - th / 2.0, tw + 2.0, t, INK);
        if kw > 0.0 {
            let k = rect(r.right() - 10.0 - kw, r.cy() - 10.0, kw, 20.0);
            g.fill(k, 4.0, 0xffffff2e);
            g.mid(key, k, kt, WHITE);
        }
    }
}

/// A file's date in the user's format: "Dec 8, 11:41 AM", with the year for `full`.
fn when(ms: f64, full: bool) -> String {
    use windows::core::w;
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, ENUM_DATE_FORMATS_FLAGS, TIME_NOSECONDS};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let t = ((ms + 11_644_473_600_000.0) * 1e4) as u64;
    let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let (mut d, mut c) = ([0u16; 64], [0u16; 64]);
    // SAFETY: every pointer is a live local; the buffers' sizes go with them.
    unsafe {
        let _ = FileTimeToSystemTime(&raw const f, &raw mut u);
        let _ = SystemTimeToTzSpecificLocalTime(None, &raw const u, &raw mut l);
        let day = if full { w!("MMM d, yyyy") } else { w!("MMM d") };
        let a = GetDateFormatEx(None, ENUM_DATE_FORMATS_FLAGS(0), Some(&raw const l), day, Some(&mut d), None);
        let b = GetTimeFormatEx(None, TIME_NOSECONDS, Some(&raw const l), None, Some(&mut c));
        let s = |x: &[u16], n: i32| String::from_utf16_lossy(&x[..(n - 1).max(0) as usize]);
        format!("{}, {}", s(&d, a), s(&c, b))
    }
}
