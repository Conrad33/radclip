//! The settings menu (the gear): playback speed, audio tracks, loop this video, always on top, and what's
//! shown of a recording.

use super::icons;
use super::style::*;
use super::widgets::*;
use crate::app::{App, Open, Page};
use crate::e4d::Show;
use crate::logic::{audio as la, player as lp};
use egui::{Rect, Role, Ui, pos2};

enum Row {
    Go(Page),
    Rate(usize),
    Track(usize),
    LoopOne,
    OnTop,
    /// whether a recording is seen from the game's own camera
    Camera(bool),
    /// whether something of it is shown, and what to show once it's switched
    Shown(bool, Show),
}

pub fn draw(ui: &mut Ui, app: &mut App) {
    let (w, h) = app.win.size;
    let names = app.track_names();
    if app.page == Page::Audio && names.len() < 2 {
        app.page = Page::Main;
    }
    let rows: Vec<(String, Row)> = match app.page {
        Page::Main => {
            let mut v = vec![("Playback speed".into(), Row::Go(Page::Speed))];
            if names.len() > 1 {
                v.push(("Audio".into(), Row::Go(Page::Audio)));
            }
            v.push(("Loop this video".into(), Row::LoopOne));
            v.push(("Always on top".into(), Row::OnTop));
            v
        }
        Page::Speed => lp::RATES.iter().enumerate().map(|(i, r)| (lp::rate_label(*r), Row::Rate(i))).collect(),
        Page::Audio => names.iter().enumerate().map(|(i, n)| (la::track_label(i, n), Row::Track(i))).collect(),
    };
    // what's only for recordings comes after a line
    let general = rows.len();
    let mut rows = rows;
    if app.page == Page::Main {
        rows.extend(app.recorded_view().map(|on| ("Recorded camera".into(), Row::Camera(on))));
        if let Some((show, has)) = app.game_shown() {
            let all = [
                (has.screen, "Game interface", show.screen, Show { screen: !show.screen, ..show }),
                (has.clicks, "Mouse clicks", show.clicks, Show { clicks: !show.clicks, ..show }),
                (has.roofs, "Roofs", show.roofs, Show { roofs: !show.roofs, ..show }),
            ];
            rows.extend(all.into_iter().filter(|r| r.0).map(|(_, name, on, to)| (name.into(), Row::Shown(on, to))));
        }
    }
    let sub = app.page != Page::Main;
    let extra = if sub {
        49.0
    } else if rows.len() > general {
        9.0
    } else {
        0.0
    };
    // rows are lower where they wouldn't fit
    let rh = if sub { 36.0 } else { ((h - 120.0 - extra) / rows.len() as f32).clamp(18.0, 40.0) };
    let need = rows.iter().map(|r| width(ui.ctx(), &r.0, text(14.0))).fold(0.0, f32::max) + 60.0;
    let (pw, ph) = (need.clamp(250.0, 400.0).min(w - 28.0), 16.0 + rows.len() as f32 * rh + extra);
    let r = rect(w - 14.0 - pw, h - 90.0 - ph, pw, ph);
    let p = ui.painter().clone();
    panel(&p, r, 12.0, rgba(0x1c1c1ceb));
    block(ui, r, "settings");
    let mut y = r.min.y + 8.0;
    let row = |ui: &mut Ui, b: Rect, name: &str, kind: Role| {
        let resp = hit(ui, b, ("setting", name), kind, name, None);
        if resp.hovered() || resp.has_focus() {
            fill(ui.painter(), b, 0.0, rgba(0xffffff1a));
        }
        resp
    };
    if sub {
        let title = if app.page == Page::Speed { "Playback speed" } else { "Audio" };
        let b = rect(r.min.x, y, pw, 40.0);
        if row(ui, b, "Back", Role::Button).clicked() {
            app.page = Page::Main;
        }
        icons::paint(&p, icons::LEFT, rect(r.min.x + 10.0, y + 10.0, 20.0, 20.0), INK);
        left(&p, title, rect(r.min.x + 38.0, y, pw - 50.0, 40.0), bold(14.0), INK);
        fill(&p, rect(r.min.x, y + 44.0, pw, 1.0), 0.0, rgba(0xffffff1f));
        y += 49.0;
    }
    let playing = app.play_tracks();
    for (i, (s, kind)) in rows.into_iter().enumerate() {
        if !sub && i == general {
            fill(&p, rect(r.min.x, y + 4.0, pw, 1.0), 0.0, rgba(0xffffff1f));
            y += 9.0;
        }
        let b = rect(r.min.x, y, pw, rh);
        let resp = row(ui, b, &s, Role::Button);
        left(&p, &s, rect(r.min.x + if sub { 36.0 } else { 16.0 }, y, pw - 48.0, rh), text(14.0), INK);
        let val = rect(r.min.x + pw / 2.0, y, pw / 2.0 - 34.0, rh);
        match kind {
            Row::Go(pg) => {
                icons::paint(&p, icons::RIGHT, rect(b.max.x - 30.0, b.center().y - 10.0, 20.0, 20.0), MUTE);
                let v = if pg == Page::Speed { lp::rate_label(app.prefs.rate) } else { la::audio_label(&playing, &names) };
                right(&p, &v, val, text(14.0), MUTE);
                if resp.clicked() {
                    app.page = pg;
                }
            }
            Row::LoopOne => {
                switch(&p, b.max.x - 54.0, b.center().y, if app.looping_one() { 1.0 } else { 0.0 });
                if resp.clicked() {
                    app.set_loop_one(!app.looping_one());
                }
            }
            Row::OnTop => {
                switch(&p, b.max.x - 54.0, b.center().y, if app.prefs.on_top { 1.0 } else { 0.0 });
                if resp.clicked() {
                    app.set_on_top(!app.prefs.on_top);
                }
            }
            Row::Camera(on) => {
                switch(&p, b.max.x - 54.0, b.center().y, if on { 1.0 } else { 0.0 });
                if resp.clicked() {
                    app.see_as_recorded(!on);
                }
            }
            Row::Shown(on, to) => {
                switch(&p, b.max.x - 54.0, b.center().y, if on { 1.0 } else { 0.0 });
                if resp.clicked() {
                    app.show_game(to);
                }
            }
            Row::Rate(i) => {
                if lp::RATES[i] == app.prefs.rate {
                    p.circle_filled(pos2(r.min.x + 18.0, b.center().y), 4.0, RED);
                }
                if resp.clicked() {
                    app.set_rate(lp::RATES[i]);
                    app.show(Open::None);
                }
            }
            Row::Track(i) => {
                if playing.contains(&i) {
                    icons::paint(&p, icons::CHECK, rect(r.min.x + 10.0, b.center().y - 10.0, 20.0, 20.0), INK);
                }
                if resp.clicked() {
                    app.pick_track(i);
                }
            }
        }
        y += rh;
    }
}
