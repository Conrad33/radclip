//! The controls along the bottom: the seek bar, and the row of buttons under it.

use super::icons;
use super::style::*;
use super::widgets::*;
use crate::app::{App, Drag, Edge, Open};
use crate::logic::{format as lf, player as lp, range as lr};
use egui::{CursorIcon, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

/// Remembers something about the bar between frames.
fn get(ui: &Ui, name: &str) -> bool {
    ui.data(|d| d.get_temp::<bool>(Id::unique(("bar", name)))).unwrap_or(false)
}
fn set(ui: &Ui, name: &str, v: bool) {
    ui.data_mut(|d| d.insert_temp(Id::unique(("bar", name)), v));
}

pub fn draw(ui: &mut Ui, app: &mut App, shown: f32) {
    ui.scope(|ui| {
        ui.set_opacity(shown);
        let (w, h) = app.win.size;
        shade(ui.painter(), rect(0.0, h - 90.0, w, 90.0), rgba(0x00000066));
        seek(ui, app, rect(16.0, h - 86.0, w - 32.0, 20.0));
        row(ui, app, w, h);
    });
}

fn row(ui: &mut Ui, app: &mut App, w: f32, h: f32) {
    let y = h - 60.0;
    let small = w < 700.0;
    let gap = if w < 520.0 { 4.0 } else { 8.0 };
    // the row's own area doesn't count as the video
    block(ui, rect(0.0, y, w, 60.0), "row");
    let p = ui.painter().clone();
    let pill = |x: f32, pw: f32| glass(&p, rect(x, y, pw, 48.0), 24.0, rgba(0x0000004d));
    let mut x = 14.0;

    pill(x, 48.0);
    let (pi, pt) = if app.playing { (icons::PAUSE, "Pause") } else { (icons::PLAY, "Play") };
    if button_at(ui, rect(x, y, 48.0, 48.0), pi, 30.0, (pt, "K"), false, false).clicked() {
        app.toggle();
    }
    x += 48.0 + gap;

    pill(x, 88.0);
    let (no_prev, no_next) = (app.prev_idx().is_none(), app.next_off());
    let pr = button_at(ui, rect(x + 4.0, y + 4.0, 40.0, 40.0), icons::PREV, 24.0, NO_TIP, false, no_prev);
    let nr = button_at(ui, rect(x + 44.0, y + 4.0, 40.0, 40.0), icons::NEXT, 24.0, NO_TIP, false, no_next);
    pr.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Previous video"));
    nr.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Next video"));
    if pr.clicked() {
        app.go(-1);
    }
    if nr.clicked() {
        app.go(1);
    }
    x += 88.0 + gap;

    // the volume slider and frame buttons open on hover, and stay open until the pointer leaves the
    // row or reaches its right-hand buttons
    let at = ui.ctx().pointer_hover_pos();
    let on_row = at.is_some_and(|q| rect(0.0, y - 4.0, w, 64.0).contains(q));
    let vol_open = get(ui, "vol") && (on_row || app.win.drag == Some(Drag::Volume));
    let k = ui.ctx().animate_bool_with_time(Id::unique("vol k"), vol_open && w >= 520.0, 0.2);
    let vw = 48.0 + 88.0 * k;
    pill(x, vw);
    let silent = app.prefs.muted || app.prefs.volume == 0.0;
    let mute = button_at(
        ui,
        rect(x + 4.0, y + 4.0, 40.0, 40.0),
        if silent { icons::MUTED } else { icons::VOL },
        24.0,
        (if silent { "Unmute" } else { "Mute" }, "M"),
        false,
        false,
    );
    if mute.clicked() {
        app.mute();
    }
    if k > 0.05 {
        volume(ui, app, rect(x + 48.0, y + 22.0, 72.0 * k, 4.0), y, k, silent);
    }
    let vol_pill = rect(x, y, vw, 48.0);
    if at.is_some_and(|q| vol_pill.contains(q)) {
        wheel_volume(ui, app);
    }
    x += vw + gap;

    let steps_open = small || get(ui, "steps") && on_row;
    let k = ui.ctx().animate_bool_with_time(Id::unique("steps k"), steps_open, 0.2);
    let time = format!("{} / {}", lf::fmt(app.shown_t()), lf::fmt(app.dur()));
    // as wide as the widest digits, so it doesn't jitter
    let wide: String = time.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    let tw = if small { 0.0 } else { width(ui.ctx(), &wide, bold(14.0)) + 24.0 - 16.0 * k };
    let bw = 40.0 * k;
    // a recording's has buttons for the game's ticks around those, where there's room for them
    let ticks = app.recording() && w >= 880.0;
    let edge = if ticks { bw } else { 0.0 };
    let pw = tw + 2.0 * (bw + edge) + 8.0;
    pill(x, pw);
    let time_pill = rect(x, y, pw, 48.0);
    if k > 0.0 {
        let focused = ui
            .scope(|ui| {
                ui.set_opacity(k);
                let mut button = |at: f32, icon, tip_, by| {
                    frame_button(ui, rect(x + 4.0 + at, y + 4.0, bw, 40.0), icon, 24.0 * k, tip_, by, app).has_focus()
                };
                let mut focused = ticks && button(0.0, icons::BACK_TICK, ("Previous tick", "Q"), (-1, true));
                focused |= button(edge, icons::BACK1, ("Previous frame", ","), (-1, false));
                focused |= button(edge + bw + tw, icons::FWD1, ("Next frame", "."), (1, false));
                focused | (ticks && button(edge + 2.0 * bw + tw, icons::FWD_TICK, ("Next tick", "E"), (1, true)))
            })
            .inner;
        if focused {
            set(ui, "steps", true);
        }
    }
    if !small {
        mid(ui.painter(), &time, rect(x + 4.0 + edge + bw, y, tw, 48.0), bold(14.0), INK);
    }

    let fs = if app.win.full { (icons::UNFULL, "Exit full screen") } else { (icons::FULL, "Full screen") };
    let buttons = [
        (icons::GEAR, Some(Open::Settings), "Settings", ""),
        (icons::CUT, Some(Open::Clip), "Clip", "X"),
        (icons::INFO, Some(Open::Info), "Video info", "I"),
        (icons::LIST, Some(Open::Side), "Up next", ""),
        (fs.0, None, fs.1, "F"),
    ];
    // clips are made from videos: an audio file has no Clip button
    let buttons: Vec<_> = buttons.into_iter().filter(|b| !(b.1 == Some(Open::Clip) && app.audio_only())).collect();
    // the CC button is there when the video has subtitles, as on YouTube,
    // and there's room (the menu and C are always there)
    let cc = w >= 620.0 && !app.sub_tracks().is_empty();
    let rw = 56.0 + (buttons.len() + usize::from(cc)) as f32 * 40.0 + 8.0;
    let mut x = w - 14.0 - rw;
    if app.free_camera() == Some(true) {
        // as far as the left side goes with the volume and frame buttons open, so it stays as it is
        let time = if small { 88.0 } else { width(ui.ctx(), &wide, bold(14.0)) + 96.0 + if ticks { 80.0 } else { 0.0 } };
        let left = 14.0 + 48.0 + 88.0 + if w >= 520.0 { 136.0 } else { 48.0 } + time + 3.0 * gap;
        exit_free_camera(ui, app, left + 8.0, x - 8.0, y);
    }
    pill(x, rw);
    let right = rect(x, y, rw, 48.0);
    x += 4.0;
    autoplay(ui, app, rect(x, y + 4.0, 56.0, 40.0));
    x += 56.0;
    if cc {
        subtitles(ui, app, rect(x, y + 4.0, 40.0, 40.0));
        x += 40.0;
    }
    for (icon, open, tip_, key) in buttons {
        let on = open.is_some_and(|o| app.open == o);
        // a button whose panel is open doesn't need its name
        let t = if on && open == Some(Open::Settings) { NO_TIP } else { (tip_, key) };
        if button_at(ui, rect(x, y + 4.0, 40.0, 40.0), icon, 24.0, t, on, false).clicked() {
            match open {
                Some(o) => app.flip(o),
                None => app.fullscreen(!app.win.full),
            }
        }
        x += 40.0;
    }

    if let Some(q) = at {
        if vol_pill.contains(q) {
            set(ui, "vol", true);
        } else if time_pill.contains(q) {
            set(ui, "steps", true);
        } else if right.contains(q) || !on_row {
            set(ui, "steps", false);
            if app.win.drag != Some(Drag::Volume) {
                set(ui, "vol", false);
            }
        }
    } else if app.win.drag != Some(Drag::Volume) {
        set(ui, "vol", false);
        set(ui, "steps", false);
    }
    if mute.has_focus() {
        set(ui, "vol", true);
    }

    let pressed = ui.input(|i| i.pointer.any_down());
    if !pressed {
        if pr.hovered() && !no_prev {
            card(ui, app, pr.rect, false);
        } else if nr.hovered() && !no_next {
            card(ui, app, nr.rect, true);
        }
    }
}

/// A button that steps one frame, or one of the game's ticks: pressing steps once, holding keeps stepping. `by` is
/// which way, and whether it's a tick.
fn frame_button(ui: &mut Ui, r: Rect, icon: icons::Icon, size: f32, tip_: Tip, by: (i32, bool), app: &mut App) -> egui::Response {
    let resp = button_at(ui, r, icon, size, tip_, false, false);
    let held = Id::unique(("held", by));
    if resp.hovered() && ui.input(|i| i.pointer.primary_pressed()) {
        app.hold_start(by.0, by.1);
        ui.data_mut(|d| d.insert_temp(held, true));
    }
    if ui.data(|d| d.get_temp::<bool>(held)).unwrap_or(false) {
        if !ui.input(|i| i.pointer.primary_down()) {
            app.hold_end();
            ui.data_mut(|d| d.insert_temp(held, false));
        }
    } else if resp.clicked() {
        // Space or Enter on it
        if by.1 { app.step_tick(by.0) } else { app.step(by.0) }
    }
    resp
}

/// The wheel over the volume control turns it up or down, 5% a notch like the arrow keys.
fn wheel_volume(ui: &mut Ui, app: &mut App) {
    let lines: f32 = ui.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, .. } => delta.y,
                _ => 0.0,
            })
            .sum()
    });
    if lines == 0.0 {
        return;
    }
    // a notch is three lines; a touchpad sends parts of one, which add up
    let id = Id::unique("wheel volume");
    let total = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) + lines / 3.0;
    let notches = total.trunc();
    ui.data_mut(|d| d.insert_temp(id, total - notches));
    if notches != 0.0 {
        // the slider shows the level, so no message like the arrow keys'
        app.set_volume(app.prefs.volume + 0.05 * f64::from(notches), app.prefs.muted && notches < 0.0);
        app.dirty = true;
    }
}

fn volume(ui: &mut Ui, app: &mut App, t: Rect, y: f32, k: f32, silent: bool) {
    let hit = rect(t.min.x - 4.0, y + 8.0, t.width() + 12.0, 32.0);
    let resp = ui.interact(hit, Id::unique("volume"), Sense::CLICK | Sense::DRAG);
    resp.widget_info(|| WidgetInfo::slider(true, app.prefs.volume, "Volume"));
    if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()) {
        app.win.drag = Some(Drag::Volume);
    }
    if let Some(q) = resp.interact_pointer_pos().filter(|_| app.win.drag == Some(Drag::Volume)) {
        let v = f64::from(((q.x - t.min.x) / t.width().max(1.0)).clamp(0.0, 1.0));
        app.set_volume(v, v == 0.0);
    }
    if app.win.drag == Some(Drag::Volume) && !ui.input(|i| i.pointer.primary_down()) {
        app.win.drag = None;
    }
    let v = if silent { 0.0 } else { app.prefs.volume as f32 };
    let p = ui.painter();
    fill(p, t, 2.0, rgba(0xffffff4d));
    fill(p, rect(t.min.x, t.min.y, t.width() * v, 4.0), 2.0, WHITE);
    p.circle_filled(pos2(t.min.x + t.width() * v, y + 24.0), 6.0 * k, WHITE);
}

fn autoplay(ui: &mut Ui, app: &mut App, ab: Rect) {
    let resp = hit(ui, ab, "autoplay", Role::CheckBox, "Autoplay", Some(app.prefs.auto));
    let p = ui.painter();
    if resp.hovered() {
        fill(p, ab, 20.0, HOVER);
    }
    let k = ui.ctx().animate_bool_with_time(Id::unique("auto k"), app.prefs.auto, 0.15);
    switch(p, ab.min.x + 10.0, ab.center().y, k);
    let icon = if app.prefs.auto { icons::PLAY } else { icons::PAUSE };
    icons::paint(p, icon, rect(ab.min.x + 10.0 + 24.0 * k, ab.center().y - 6.0, 12.0, 12.0), DARK);
    focus_ring(p, &resp);
    tip(&resp, (if app.prefs.auto { "Autoplay is on" } else { "Autoplay is off" }, ""));
    if resp.clicked() {
        app.set_auto(!app.prefs.auto);
    }
}

/// The button that goes back to a recording's own camera, or to the player if it has none, at the right of what's free of the row, between
/// `from` and `to`: only its icon if its name doesn't fit, and above the row if that doesn't either.
fn exit_free_camera(ui: &mut Ui, app: &mut App, from: f32, to: f32, y: f32) {
    let name = "Free camera";
    let tw = width(ui.ctx(), name, bold(13.5));
    let whole = 12.0 + 24.0 + 8.0 + tw + 8.0 + 14.0 + 14.0;
    let named = to - from >= whole;
    let r = if named {
        rect(to - whole, y, whole, 48.0)
    } else if to - from >= 48.0 {
        rect(to - 48.0, y, 48.0, 48.0)
    } else {
        // over the time that shows above the seek bar
        rect(app.win.size.0 - 14.0 - 48.0, y - 114.0, 48.0, 48.0)
    };
    let p = ui.painter().clone();
    glass(&p, r, 24.0, rgba(0x0000004d));
    let resp = hit(ui, r, "exit free camera", Role::Button, "Exit free camera", None);
    if resp.hovered() {
        fill(&p, r.shrink(4.0), 20.0, HOVER);
    }
    icons::paint(&p, icons::SET_CAMERA, rect(r.min.x + 12.0, r.min.y + 12.0, 24.0, 24.0), WHITE);
    if named {
        left(&p, name, rect(r.min.x + 44.0, r.min.y, tw + 2.0, 48.0), bold(13.5), INK);
        icons::paint(&p, icons::X, rect(r.max.x - 28.0, r.center().y - 7.0, 14.0, 14.0), SOFT);
    }
    focus_ring(&p, &resp);
    tip(&resp, ("Exit free camera", ""));
    if resp.clicked() {
        app.see_as_recorded(true);
    }
}

/// The CC button: white while subtitles are on, grey while they're off.
fn subtitles(ui: &mut Ui, app: &mut App, b: Rect) {
    let on = app.sub_on().is_some();
    let was = ui.opacity();
    if !on {
        ui.multiply_opacity(0.55);
    }
    let resp = button_at(ui, b, icons::CC, 24.0, ("Subtitles/closed captions", "C"), false, false);
    ui.set_opacity(was);
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, "Subtitles/closed captions"));
    if resp.clicked() {
        app.flip_subs();
    }
}

/// Hovering next or previous video shows that video's thumbnail and the shortcut.
fn card(ui: &mut Ui, app: &mut App, b: Rect, next: bool) {
    let j = if next { app.peek_next() } else { app.prev_idx() };
    let Some(path) = j.and_then(|j| app.list.files.get(j)).map(|f| f.path.clone()) else { return };
    let (w, h) = app.win.size;
    let r = rect(lp::centre_in(b.center().x, 138.0, w) - 130.0, h - 90.0 - 186.0, 260.0, 186.0);
    let p = ui.painter().clone();
    panel(&p, r, 12.0, rgba(0x1c1c1ceb));
    let (a, k) = if next { ("NEXT", "SHIFT+N") } else { ("PREVIOUS", "SHIFT+P") };
    let (aw, kw) = (width(ui.ctx(), a, bold(13.0)), width(ui.ctx(), k, bold(13.0)));
    let x = r.center().x - (aw + kw + 10.0) / 2.0;
    left(&p, a, rect(x, r.min.y + 10.0, aw + 2.0, 20.0), bold(13.0), MUTE);
    left(&p, k, rect(x + aw + 10.0, r.min.y + 10.0, kw + 2.0, 20.0), bold(13.0), INK);
    thumb(&p, app, &path, rect(r.min.x + 12.0, r.min.y + 40.0, 236.0, 133.0));
}

/// A video's thumbnail, asked for if it isn't there yet.
pub fn thumb(p: &egui::Painter, app: &mut App, path: &str, r: Rect) {
    fill(p, r, 8.0, rgba(0x262626ff));
    app.list.visible.push(path.into());
    let tick = app.list.thumb_tick;
    if let Some(t) = app.list.thumbs.get_mut(path) {
        t.used = tick;
        if let Some(i) = &t.img {
            cover(p, i, r, 8.0);
        }
    }
}

/// An image filling `r`, cropped to keep its shape, with rounded corners.
pub fn cover(p: &egui::Painter, img: &egui::TextureHandle, r: Rect, rad: f32) {
    let [iw, ih] = img.resolution().map(|v| v as f32);
    let (a, b) = (iw / ih.max(1.0), r.width() / r.height().max(1.0));
    // the middle part of the image, as wide (or tall) as `r`'s shape allows
    let uv = if a > b {
        Rect::from_center_size(pos2(0.5, 0.5), vec2(b / a, 1.0))
    } else {
        Rect::from_center_size(pos2(0.5, 0.5), vec2(1.0, a / b))
    };
    picture(p, img, uv, r, rad);
}

/// Part `uv` of an image drawn in `r`, with rounded corners.
pub fn picture(p: &egui::Painter, img: &egui::TextureHandle, uv: Rect, r: Rect, rad: f32) {
    let rad = egui::CornerRadius::same(rad.round() as u8);
    p.add(egui::epaint::RectShape::filled(r, rad, egui::Color32::WHITE).with_texture(img.id(), uv));
}

/// Which end of the clip is under `x`, if either.
fn edge_at(app: &App, r: Rect, x: f32) -> Option<Edge> {
    let (s, e) = app.clip_range().filter(|_| !app.clip.busy)?;
    let (w, d) = (f64::from(r.width()), app.dur());
    (d > 0.0).then(|| lr::grab_edge(f64::from(x - r.min.x), s / d * w, e / d * w))?
}

fn seek(ui: &mut Ui, app: &mut App, r: Rect) {
    let resp = ui.interact(r.expand2(vec2(4.0, 2.0)), Id::unique("seek"), Sense::CLICK | Sense::DRAG);
    let d = app.dur();
    resp.widget_info(|| WidgetInfo::slider(true, app.shown_t(), "Seek"));
    let frac = |x: f32| f64::from(((x - r.min.x) / r.width().max(1.0)).clamp(0.0, 1.0));
    let (pressed, down) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
    if let Some(q) = resp.interact_pointer_pos() {
        if pressed && app.win.drag.is_none() && app.ready() {
            if let Some(w) = edge_at(app, r, q.x) {
                if app.playing {
                    app.set_playing(false);
                    app.win.flash = None;
                }
                app.win.drag = Some(Drag::Edge(w));
            } else {
                app.win.drag = Some(Drag::Seek);
            }
        }
        match app.win.drag {
            Some(Drag::Seek) => app.scrub_to(frac(q.x) * d),
            Some(Drag::Edge(w)) => app.drag_edge(w, frac(q.x) * d),
            _ => {}
        }
    }
    if matches!(app.win.drag, Some(Drag::Seek | Drag::Edge(_))) && !down {
        app.win.drag = None;
    }
    let hover = resp.hover_pos();
    if matches!(app.win.drag, Some(Drag::Edge(_))) || hover.is_some_and(|q| app.win.drag.is_none() && edge_at(app, r, q.x).is_some()) {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    let dragging = matches!(app.win.drag, Some(Drag::Seek | Drag::Edge(_)));
    let on = dragging || (resp.hovered() && app.win.drag.is_none());
    let k = ui.ctx().animate_bool_with_time(Id::unique("seek k"), on, 0.12);
    let th = 4.0 + 2.0 * k;
    let rail = |a: f32, b: f32| rect(r.min.x + r.width() * a, r.center().y - th / 2.0, r.width() * (b - a).max(0.0), th);
    let p = ui.painter().clone();
    fill(&p, rail(0.0, 1.0), th / 2.0, rgba(0xffffff4d));
    let m = ui.ctx().pointer_hover_pos().filter(|_| on && d > 0.0).map(|q| frac(q.x) as f32);
    if let Some(f) = m {
        fill(&p, rail(0.0, f), th / 2.0, rgba(0xffffff73));
    }
    let at = if d > 0.0 { (app.shown_t() / d).clamp(0.0, 1.0) as f32 } else { 0.0 };
    fill(&p, rail(0.0, at), th / 2.0, RED);
    let clip = app.clip_range().filter(|_| d > 0.0);
    if let Some((s, e)) = clip {
        fill(&p, rail(0.0, (s / d) as f32), 0.0, rgba(0x0000009e));
        fill(&p, rail((e / d) as f32, 1.0), 0.0, rgba(0x0000009e));
    }
    if k > 0.0 {
        p.circle_filled(pos2(r.min.x + r.width() * at, r.center().y), 7.0 * k, RED);
    }
    if let Some((s, e)) = clip {
        let (a, b) = ((s / d) as f32 * r.width(), (e / d) as f32 * r.width());
        for x in [a, b] {
            fill(&p, rect(r.min.x + x - 3.0, r.min.y, 6.0, 20.0), 3.0, AMBER);
        }
        let (xa, xb) = lr::label_spots(f64::from(a), f64::from(b), f64::from(r.width()));
        for (x, t) in [(xa, s), (xb, e)] {
            let s = lf::fmt3(t);
            let lw = width(ui.ctx(), &s, bold(12.0)) + 14.0;
            let l = rect(r.min.x + x as f32 - lw / 2.0, r.min.y - 24.0, lw, 22.0);
            fill(&p, l, 6.0, AMBER);
            mid(&p, &s, l, bold(12.0), rgba(0x1a1300ff));
        }
    }
    let Some(f) = m else { return };
    if clip.is_none() {
        let s = lf::fmt(f64::from(f) * d);
        let tw = (width(ui.ctx(), &s, bold(13.0)) + 24.0).max(48.0);
        let b = rect(r.min.x + lp::centre_in(f * r.width(), 32.0, r.width()) - tw / 2.0, r.min.y - 34.0, tw, 28.0);
        glass(&p, b, 14.0, rgba(0x00000099));
        mid(&p, &s, b, bold(13.0), INK);
    }
    if let Some(sh) = &app.sheet {
        let t = &sh.t;
        let i = ((f64::from(f) * d / t.interval) as u32).min(t.count.saturating_sub(1));
        let (tw, th) = (t.w as f32, t.h as f32);
        let b = rect(r.min.x + lp::centre_in(f * r.width(), tw / 2.0, r.width()) - tw / 2.0, r.max.y - 62.0 - th, tw, th);
        fill(&p, b.expand(2.0), 14.0, rgba(0x000000d9));
        let [sw, sh_] = sh.img.resolution().map(|v| v as f32);
        let (cx, cy) = ((i % t.cols) as f32 * tw, (i / t.cols) as f32 * th);
        let uv = Rect::from_min_max(pos2(cx / sw, cy / sh_), pos2((cx + tw) / sw, (cy + th) / sh_));
        picture(&p, &sh.img, uv, b, 12.0);
    }
}
