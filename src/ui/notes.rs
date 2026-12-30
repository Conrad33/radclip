//! What's drawn over the video that isn't a control: the video's own clicks, the empty window, the
//! play/pause flash, the format error, the snackbar, the on-screen message, the drop overlay and the
//! spinner while a video opens.

use super::icons;
use super::menus;
use super::style::*;
use super::widgets::*;
use crate::app::{App, Open, Req};
use egui::{Id, Rect, Sense, Ui, vec2};

fn all(app: &App) -> Rect {
    rect(0.0, 0.0, app.win.size.0, app.win.size.1)
}

/// The video itself: a click plays or pauses (or only closes the open menu, panel or list), a double
/// click goes full screen, and a right click opens its menu.
pub fn video(ui: &mut Ui, app: &mut App) {
    let resp = ui.interact(all(app), Id::unique("video"), Sense::CLICK);
    if resp.clicked() && egui::Popup::is_any_open(ui.ctx()) {
        // egui closes the menu on this click, later in the frame
        app.idle_kick();
    } else if resp.double_clicked() && app.list.idx.is_some() {
        app.fullscreen(!app.win.full);
    } else if resp.clicked() {
        match app.open {
            Open::Settings | Open::Side => app.show(Open::None),
            _ if app.list.idx.is_some() => app.toggle(),
            _ => {}
        }
        app.idle_kick();
    }
    if !app.about.open {
        menus::video(&resp, app);
    }
}

pub fn empty(ui: &mut Ui, app: &mut App) {
    let a = all(app);
    let p = ui.painter().clone();
    let y = a.center().y - 80.0;
    icons::paint(&p, icons::FOLDER, rect(a.center().x - 32.0, y, 64.0, 64.0), rgba(0x555555ff));
    mid(&p, "Drop a video or folder here", rect(0.0, y + 72.0, a.width(), 40.0), bold((a.width() * 0.03).clamp(20.0, 28.0)), INK);
    let f = bold(14.0);
    let (w1, w2) = (width(ui.ctx(), "Open file", f.clone()) + 32.0, width(ui.ctx(), "Open folder", f.clone()) + 32.0);
    let x = a.center().x - (w1 + w2 + 10.0) / 2.0;
    if pill_at(ui, rect(x, y + 126.0, w1, 40.0), "Open file", f.clone(), LIGHT, false).clicked() {
        app.reqs.push(Req::PickFile);
    }
    let dark = (rgba(0x272727ff), rgba(0x3a3a3aff), INK);
    if pill_at(ui, rect(x + w1 + 10.0, y + 126.0, w2, 40.0), "Open folder", f, dark, false).clicked() {
        app.reqs.push(Req::PickFolder);
    }
}

/// The play or pause sign that grows and fades after a click on the video.
pub fn flash(ui: &mut Ui, app: &mut App) {
    let Some((play, at)) = app.win.flash else { return };
    let k = at.elapsed().as_secs_f32() / 0.55;
    if k >= 1.0 {
        app.win.flash = None;
        return;
    }
    let k = 1.0 - (1.0 - k).powi(2);
    let a = all(app);
    let s = 1.0 + 0.6 * k;
    let mut p = ui.painter().clone();
    p.multiply_opacity(1.0 - k);
    p.circle_filled(a.center(), 34.0 * s, rgba(0x0000008c));
    icons::paint(&p, if play { icons::PLAY } else { icons::PAUSE }, Rect::from_center_size(a.center(), vec2(38.0, 38.0) * s), WHITE);
    ui.ctx().request_repaint();
}

pub fn error(ui: &mut Ui, app: &App) {
    if !app.error {
        return;
    }
    let (w, h) = app.win.size;
    let r = rect((w - 520.0).max(32.0) / 2.0, h - 130.0, (w - 32.0).min(520.0), 48.0);
    fill(ui.painter(), r, 10.0, rgba(0x141414f0));
    left(ui.painter(), "This file's format isn't supported.", rect(r.min.x + 16.0, r.min.y, r.width() - 32.0, r.height()), text(14.0), INK);
}

/// The notice in the bottom left, with its buttons.
pub fn snack(ui: &mut Ui, app: &mut App) {
    let Some((s, buttons)) = app.win.snack.as_ref().map(|s| (s.text.clone(), s.buttons.clone())) else { return };
    let ctx = ui.ctx().clone();
    let bw: Vec<f32> = buttons.iter().map(|b| width(&ctx, b.0, bold(13.5)) + 16.0).collect();
    let rest = bw.iter().sum::<f32>() + 44.0;
    let tw = width(&ctx, &s, text(13.5)).min(app.win.size.0 - 60.0 - rest);
    let r = rect(14.0, app.win.size.1 - 86.0 - 44.0, tw + 18.0 + rest, 42.0);
    let p = ui.painter().clone();
    fill(&p, r, 8.0, INK);
    block(ui, r, "snack");
    left(&p, &s, rect(r.min.x + 14.0, r.min.y, tw + 2.0, r.height()), text(13.5), DARK);
    let mut x = r.min.x + 18.0 + tw;
    for (i, (b, _)) in buttons.iter().enumerate() {
        let q = rect(x, r.min.y + 6.0, bw[i], 30.0);
        if pill_at(ui, q, b, bold(13.5), (Color::TRANSPARENT, rgba(0x065fd41a), rgba(0x065fd4ff)), false).clicked() {
            app.snack_do(i);
        }
        x += bw[i];
    }
    let q = rect(r.max.x - 36.0, r.min.y + 6.0, 30.0, 30.0);
    let resp = hit(ui, q, "snack close", egui::Role::Button, "Close", None);
    icons::paint(&p, icons::X, Rect::from_center_size(q.center(), vec2(18.0, 18.0)), rgba(0x555555ff));
    focus_ring(&p, &resp);
    if resp.clicked() {
        app.win.snack = None;
    }
}

type Color = egui::Color32;

/// A short message at the top, like the volume after a key.
pub fn osd(ui: &mut Ui, app: &App) {
    let Some((s, _)) = &app.win.osd else { return };
    let tw = width(ui.ctx(), s, bold(15.0)).min(app.win.size.0 - 60.0);
    let r = rect((app.win.size.0 - tw) / 2.0 - 14.0, 18.0, tw + 28.0, 32.0);
    fill(ui.painter(), r, 6.0, rgba(0x000000b3));
    mid(ui.painter(), s, r, bold(15.0), INK);
}

pub fn dropping(ui: &mut Ui, app: &App) {
    if !app.win.drop {
        return;
    }
    let r = all(app).shrink(12.0);
    let p = ui.painter();
    fill(p, r, 16.0, rgba(0x000000b3));
    stroke(p, r, 16.0, WHITE, 2.0);
    mid(p, "Drop to open", r, bold(24.0), WHITE);
}

/// A spinner, only if opening a video takes a while. True while it shows.
pub fn spinner(ui: &mut Ui, app: &App) -> bool {
    let Some(t) = app.starting else { return false };
    let s = t.elapsed().as_secs_f32();
    if s <= 0.6 {
        // nothing yet, but look again when it would show
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32(0.6 - s + 0.01));
        return false;
    }
    let c = all(app).center();
    let p = ui.painter();
    p.circle_stroke(c, 18.0, egui::Stroke::new(3.0, rgba(0xffffff26)));
    let start = s / 0.9 * std::f32::consts::TAU;
    let pts: Vec<_> =
        (0..=24).map(|i| start + i as f32 / 24.0 * std::f32::consts::FRAC_PI_2).map(|a| c + 18.0 * vec2(a.cos(), a.sin())).collect();
    p.add(egui::Shape::line(pts, egui::Stroke::new(3.0, rgba(0xffffffcc))));
    true
}
