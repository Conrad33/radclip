//! The settings menu (the gear): loop this video, always on top, audio tracks, subtitles and how they
//! look, playback speed, and what's shown of a recording.

use super::icons;
use super::style::*;
use super::widgets::*;
use crate::app::{App, Open, Page};
use crate::e4d::Show;
use crate::logic::{audio as la, player as lp, subs as ls};
use egui::{Rect, Role, Sense, Ui, pos2, vec2};

enum Row {
    Go(Page),
    Rate(usize),
    Track(usize),
    /// a subtitle track, or off
    Sub(Option<usize>),
    /// a choice of one of the subtitle options
    SubStyle(usize, usize),
    SubReset,
    LoopOne,
    OnTop,
    /// whether a recording is seen from the game's own camera
    Camera(bool),
    /// one thing that's shown of it, whether it is, and what to show once it's switched
    Shown(icons::Icon, bool, Show),
}

/// The icon beside a row; only the first page's have one.
fn icon(row: &Row) -> Option<icons::Icon> {
    match row {
        Row::Go(Page::Audio) => Some(icons::SET_AUDIO),
        Row::Go(Page::Subs) => Some(icons::SET_CC),
        Row::Go(Page::Speed) => Some(icons::SET_SPEED),
        Row::LoopOne => Some(icons::SET_LOOP),
        Row::OnTop => Some(icons::SET_PIN),
        Row::Camera(_) => Some(icons::SET_CAMERA),
        Row::Shown(i, ..) => Some(*i),
        _ => None,
    }
}

/// A page's title and the one Back goes to; the first page has neither.
fn header(page: Page) -> Option<(&'static str, Page)> {
    Some(match page {
        Page::Main => return None,
        Page::Speed => ("Playback speed", Page::Main),
        Page::Audio => ("Audio track", Page::Main),
        Page::Subs => ("Subtitles/CC", Page::Main),
        Page::SubLook => ("Options", Page::Subs),
        Page::SubStyle(i) => (ls::STYLES[i].name, Page::SubLook),
    })
}

pub fn draw(ui: &mut Ui, app: &mut App) {
    let (w, h) = app.win.size;
    let names = app.track_names();
    if app.page == Page::Audio && names.len() < 2 {
        app.page = Page::Main;
    }
    let subs = ls::labels(&app.sub_tracks());
    if app.page == Page::Subs && subs.is_empty() {
        app.page = Page::Main;
    }
    let mut rows: Vec<(String, Row)> = match app.page {
        Page::Main => {
            // YouTube's order: its switches first, then these
            let mut v = vec![("Loop this video".into(), Row::LoopOne), ("Always on top".into(), Row::OnTop)];
            if names.len() > 1 {
                v.push(("Audio track".into(), Row::Go(Page::Audio)));
            }
            if !subs.is_empty() {
                v.push(("Subtitles/CC".into(), Row::Go(Page::Subs)));
            }
            v.push(("Playback speed".into(), Row::Go(Page::Speed)));
            v
        }
        Page::Speed => lp::RATES.iter().enumerate().map(|(i, r)| (lp::rate_label(*r), Row::Rate(i))).collect(),
        Page::Audio => names.iter().enumerate().map(|(i, n)| (la::track_label(i, n), Row::Track(i))).collect(),
        Page::Subs => {
            let off = ("Off".to_string(), Row::Sub(None));
            std::iter::once(off).chain(subs.iter().enumerate().map(|(i, n)| (n.clone(), Row::Sub(Some(i))))).collect()
        }
        Page::SubLook => {
            let mut v: Vec<_> = ls::STYLES.iter().enumerate().map(|(i, s)| (s.name.into(), Row::Go(Page::SubStyle(i)))).collect();
            v.push(("Reset".into(), Row::SubReset));
            v
        }
        Page::SubStyle(i) => ls::STYLES[i].choices.iter().enumerate().map(|(n, c)| (c.0.into(), Row::SubStyle(i, n))).collect(),
    };
    let page = app.page;
    // what's only for recordings comes after a line
    let general = rows.len();
    if page == Page::Main {
        rows.extend(app.recorded_view().map(|recorded| ("Manual camera".into(), Row::Camera(!recorded))));
        if let Some((show, has)) = app.game_shown() {
            let all = [
                (has.screen, "Game interface", icons::SET_GAME, show.screen, Show { screen: !show.screen, ..show }),
                (has.clicks, "Mouse clicks", icons::SET_MOUSE, show.clicks, Show { clicks: !show.clicks, ..show }),
                (has.roofs, "Roofs", icons::SET_ROOF, show.roofs, Show { roofs: !show.roofs, ..show }),
            ];
            rows.extend(all.into_iter().filter(|r| r.0).map(|(_, name, icon, on, to)| (name.into(), Row::Shown(icon, on, to))));
        }
    }
    let gap = if rows.len() > general { 9.0 } else { 0.0 };
    let head = header(page);
    let sub = head.is_some();
    let rh = if sub { 36.0 } else { 40.0 };
    let need = rows.iter().map(|r| width(ui.ctx(), &r.0, text(14.0))).fold(0.0, f32::max) + 60.0;
    let above = if sub { 49.0 } else { 0.0 };
    // a long list (a film's subtitles) scrolls
    let all = rows.len() as f32 * rh + gap;
    let lh = all.min((h - 90.0 - 56.0 - 16.0 - above).max(rh * 3.0));
    // room for each option's name and its longest choice
    let least = match page {
        Page::Main => 290.0,
        Page::SubLook => 310.0,
        _ => 250.0,
    };
    let (pw, ph) = (need.clamp(least, 400.0).min(w - 28.0), 16.0 + lh + above);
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
    if let Some((title, back)) = head {
        let b = rect(r.min.x, y, pw, 40.0);
        if row(ui, b, "Back", Role::Button).clicked() {
            app.page = back;
        }
        icons::paint(&p, icons::LEFT, rect(r.min.x + 10.0, y + 10.0, 20.0, 20.0), INK);
        left(&p, title, rect(r.min.x + 38.0, y, pw - 50.0, 40.0), bold(14.0), INK);
        if page == Page::Subs {
            let tw = width(ui.ctx(), "Options", text(13.0));
            let b = rect(r.max.x - tw - 24.0, y, tw + 24.0, 40.0);
            let resp = hit(ui, b, "subtitle options", Role::Button, "Options", None);
            mid(&p, "Options", b, text(13.0), if resp.hovered() || resp.has_focus() { WHITE } else { MUTE });
            fill(&p, rect(b.min.x + 12.0, y + 29.0, tw, 1.0), 0.0, MUTE);
            if resp.clicked() {
                app.page = Page::SubLook;
            }
        }
        fill(&p, rect(r.min.x, y + 44.0, pw, 1.0), 0.0, rgba(0xffffff1f));
        y += 49.0;
    }
    let playing = app.play_tracks();
    let area = egui::ScrollArea::vertical().id_salt(("settings", page)).max_height(lh).auto_shrink(false);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect(r.min.x, y, pw, lh)).id_salt("settings list"), |ui| {
        area.show(ui, |ui| {
            let (list, _) = ui.allocate_exact_size(vec2(pw, all), Sense::hover());
            let p = ui.painter().clone();
            let mut y = list.min.y;
            let tick = |b: Rect| icons::paint(&p, icons::CHECK, rect(b.min.x + 10.0, b.center().y - 10.0, 20.0, 20.0), INK);
            for (i, (s, kind)) in rows.into_iter().enumerate() {
                if gap > 0.0 && i == general {
                    fill(&p, rect(r.min.x, y + 4.0, pw, 1.0), 0.0, rgba(0xffffff1f));
                    y += gap;
                }
                let b = rect(r.min.x, y, pw, rh);
                let resp = row(ui, b, &s, Role::Button);
                if let Some(i) = icon(&kind) {
                    icons::paint(&p, i, rect(b.min.x + 14.0, b.center().y - 11.0, 22.0, 22.0), INK);
                }
                let sx = if sub { 36.0 } else { 50.0 };
                left(&p, &s, rect(r.min.x + sx, y, pw - sx - 12.0, rh), text(14.0), INK);
                // a row's value has the room its name leaves
                let vx = sx + 12.0 + width(ui.ctx(), &s, text(14.0));
                let val = rect(r.min.x + vx, y, pw - vx - 34.0, rh);
                match kind {
                    Row::Go(pg) => {
                        icons::paint(&p, icons::RIGHT, rect(b.max.x - 30.0, b.center().y - 10.0, 20.0, 20.0), MUTE);
                        let v = match pg {
                            Page::Speed => lp::rate_label(app.prefs.rate),
                            Page::Subs => app.sub_on().map_or_else(|| "Off".into(), |i| subs[i].clone()),
                            Page::SubStyle(i) => ls::STYLES[i].choices[app.prefs.sub_look[i]].0.into(),
                            _ => la::audio_label(&playing, &names),
                        };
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
                            app.see_as_recorded(on);
                        }
                    }
                    Row::Shown(_, on, to) => {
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
                    Row::Sub(i) => {
                        if app.sub_on() == i {
                            tick(b);
                        }
                        if resp.clicked() {
                            app.set_subs(i);
                            app.page = Page::Main;
                        }
                    }
                    Row::SubStyle(i, n) => {
                        let mut look = app.prefs.sub_look;
                        if look[i] == n {
                            tick(b);
                        }
                        if resp.clicked() {
                            look[i] = n;
                            app.set_sub_look(look);
                            app.page = Page::SubLook;
                        }
                    }
                    Row::SubReset => {
                        if resp.clicked() {
                            app.set_sub_look(ls::start_look());
                        }
                    }
                    Row::Track(i) => {
                        if playing.contains(&i) {
                            tick(b);
                        }
                        if resp.clicked() {
                            app.pick_track(i);
                        }
                    }
                }
                y += rh;
            }
        });
    });
}
