//! What's drawn over the video that isn't a control: the video's own clicks, the empty window, the
//! play/pause flash, the format error, the snackbar, the on-screen message, the drop overlay and the
//! spinner while a video opens.

use super::icons;
use super::menus;
use super::style::*;
use super::widgets::*;
use crate::app::{App, Open, Req};
use crate::e4d;
use egui::{Id, Key, Rect, Sense, Ui, vec2};

fn all(app: &App) -> Rect {
    rect(0.0, 0.0, app.win.size.0, app.win.size.1)
}

/// The video itself: a click plays or pauses (or only closes the open menu, panel or list), a double
/// click goes full screen, and a right click opens its menu. In a recording, dragging with the middle button
/// and the arrow keys turn the camera, as in the game, and the wheel zooms, from where the recorded camera was if that's what
/// is shown. W, A, S and D move what it looks at away from the player.
pub fn video(ui: &mut Ui, app: &mut App) {
    let recording = app.recording() && app.ready();
    let sense = if recording { Sense::CLICK | Sense::DRAG } else { Sense::CLICK };
    let resp = ui.interact(all(app), Id::unique("video"), sense);
    if recording {
        let turn = turned(ui, app, &resp);
        let wheel = |e: &egui::Event| if let egui::Event::MouseWheel { delta, .. } = e { delta.y / 3.0 } else { 0.0 };
        let steps: f32 = if resp.hovered() { ui.input(|i| i.events.iter().map(wheel).sum()) } else { 0.0 };
        if (turn != [0.0; 2] || steps != 0.0) && app.free_camera() == Some(false) {
            app.see_as_recorded(false);
        }
        roamed(ui, app);
        app.engine.look(|v| {
            v.camera.turn(turn);
            v.camera.zoom(f64::from(steps));
        });
    }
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

/// Whether keys are for a recording's camera, and not for a menu or something that has the keyboard.
fn camera_has_keys(ui: &Ui, app: &App) -> bool {
    !app.about.open && !ui.ctx().egui_wants_keyboard_input() && !egui::Popup::is_any_open(ui.ctx())
}

/// Which of two opposite keys is held, as 1 or -1: of both the first counts, as in the game.
fn one(i: &egui::InputState, a: Key, b: Key) -> i32 {
    if i.key_down(a) { 1 } else { -i32::from(i.key_down(b)) }
}

/// How far the middle mouse button and the arrow keys turn a recording's camera in this frame.
fn turned(ui: &Ui, app: &mut App, video: &egui::Response) -> [f64; 2] {
    let (down, from, at, dt) = ui.input(|i| (i.pointer.middle_down(), i.pointer.press_origin(), i.pointer.latest_pos(), i.unstable_dt));
    let dots = |p: Option<egui::Pos2>| p.map_or([0; 2], |p| [p.x as i32, p.y as i32]);
    let going = app.turn.active();
    let has_keys = camera_has_keys(ui, app);
    app.turn.keys(if has_keys {
        ui.input(|i| [-one(i, Key::ArrowLeft, Key::ArrowRight), one(i, Key::ArrowUp, Key::ArrowDown)])
    } else {
        [0; 2]
    });
    if !down {
        app.turn.release();
    } else if video.is_pointer_button_down_on() {
        app.turn.press(dots(from));
    }
    if !app.turn.active() {
        return [0.0; 2];
    }
    ui.ctx().request_repaint();
    // it starts now, however long ago the last frame was
    if going { app.turn.go(f64::from(dt), dots(at.or(from))) } else { [0.0; 2] }
}

/// The keys that move a recording's camera.
pub const CAMERA_KEYS: [Key; 12] = [
    Key::W,
    Key::S,
    Key::A,
    Key::D,
    Key::R,
    Key::F,
    Key::PageUp,
    Key::PageDown,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::ArrowUp,
    Key::ArrowDown,
];

/// Moves what a recording's camera looks at by the keys that are held.
fn roamed(ui: &Ui, app: &mut App) {
    let on = app.free_camera() == Some(true);
    let (mut held, mut faster, dt) = (e4d::Held::default(), 0, ui.input(|i| i.unstable_dt));
    if camera_has_keys(ui, app) {
        ui.input(|i| {
            // up only once it's on, and down once it has left the player: until then F is full screen
            let up = if on && (app.away() || i.key_down(Key::R)) { one(i, Key::R, Key::F) } else { 0 };
            held = e4d::Held { to: [-one(i, Key::A, Key::D), one(i, Key::W, Key::S), up], slow: i.modifiers.shift };
            faster = i.num_presses(Key::PageUp) as i32 - i.num_presses(Key::PageDown) as i32;
        });
    }
    if on && faster != 0 {
        app.roam.faster(faster);
    }
    let Some(pose) = app.engine.pose() else { return };
    let v = app.engine.view();
    let at = match v.loose {
        // the player went to another place altogether: it goes along
        Some(at) if pose.room.keep(at).is_none() => {
            app.engine.look(|v| v.loose = None);
            return;
        }
        Some(at) => at,
        None if held.to != [0; 3] => {
            // from what's on screen: the recorded camera, or else the one that's moved, which may have turned
            // since that was drawn
            let recorded = app.free_camera() == Some(false);
            app.see_as_recorded(false);
            if recorded {
                app.engine.look(|v| v.camera = pose.camera);
            }
            pose.at
        }
        None => return,
    };
    let going = app.roam.active();
    if !going && held.to == [0; 3] {
        return;
    }
    // it starts now, however long ago the last frame was
    let dt = if going { f64::from(dt) } else { f64::from(dt).min(1.0 / 60.0) };
    let by = app.roam.go(dt, app.engine.view().camera.yaw, held);
    let to = pose.room.keep(std::array::from_fn(|i| at[i] + by[i]));
    app.engine.look(|v| v.loose = to.or(Some(at)));
    ui.ctx().request_repaint();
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
    // a recording says what's wrong with it
    let why = app.engine.error().filter(|_| app.recording());
    let why = why.as_deref().unwrap_or("This file's format isn't supported.");
    left(ui.painter(), why, rect(r.min.x + 16.0, r.min.y, r.width() - 32.0, r.height()), text(14.0), INK);
}

/// How the download of the game files a recording needs goes, or that it failed.
pub fn game_files(ui: &mut Ui, app: &mut App) {
    let s = app.engine.supply();
    if !app.recording() || !app.ready() || !s.missing {
        return;
    }
    if s.bar {
        progress(ui, app, s.part);
        return;
    }
    // the clip panel says so itself once an export fails
    if !s.failed || app.open == Open::Clip {
        return;
    }
    let w = 440f32.min(app.win.size.0 - 32.0);
    let r = rect((app.win.size.0 - w) / 2.0, 56.0, w, 96.0);
    let p = ui.painter().clone();
    fill(&p, r, 14.0, rgba(0x141414f0));
    block(ui, r, "game files");
    left(&p, "Download failed", rect(r.min.x + 16.0, r.min.y + 14.0, w - 32.0, 20.0), bold(14.5), INK);
    let b = "Try again";
    let bw = width(ui.ctx(), b, bold(13.5)) + 32.0;
    if pill_at(ui, rect(r.min.x + 16.0, r.max.y - 50.0, bw, 36.0), b, bold(13.5), LIGHT, false).clicked() {
        app.game_files_again();
    }
}

/// How much of what's to be shown has been downloaded (0 to 1), or only that something is until that's known.
fn progress(ui: &Ui, app: &App, part: Option<f32>) {
    const NAME: &str = "Downloading game files";
    const RED: Color = Color::from_rgb(0x8c, 0x11, 0x11);
    const TEXT: f32 = 14.0;
    let size = vec2(304.0, 34.0);
    let c = all(app).center();
    let p = ui.painter();
    let top = c.y - (TEXT + 12.0 + size.y) / 2.0;
    p.text(egui::pos2(c.x, top), egui::Align2::CENTER_TOP, NAME, bold(TEXT), Color::WHITE);
    let r = Rect::from_min_size(egui::pos2((c.x - size.x / 2.0).round(), (top + TEXT + 12.0).round()), size);
    fill(p, r, 0.0, RED);
    fill(p, r.shrink(1.0), 0.0, Color::BLACK);
    let inside = r.shrink(2.0);
    let (from, to) = part.map_or_else(
        || {
            // a piece that goes across
            let at = (ui.input(|i| i.time) / 1.4).fract() as f32 * 1.3 - 0.3;
            (at.max(0.0), (at + 0.3).min(1.0))
        },
        |n| (0.0, n),
    );
    if to > from {
        let across = |v: f32| inside.min.x + v * inside.width();
        fill(p, Rect::from_x_y_ranges(across(from)..=across(to), inside.y_range()), 0.0, RED);
    }
    if let Some(n) = part {
        // all of it is only there at the end
        p.text(r.center(), egui::Align2::CENTER_CENTER, format!("{}%", (n * 100.0) as i32), bold(TEXT), Color::WHITE);
    }
    let bar = ui.interact(r, egui::Id::unique("game files bar"), egui::Sense::hover());
    bar.widget_info(|| {
        let mut w = egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, NAME);
        w.value = part.map(f64::from);
        w
    });
    // otherwise the engine says when there's more
    if part.is_none() {
        ui.ctx().request_repaint();
    }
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
