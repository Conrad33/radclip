//! The Up next list: the folder, loop/shuffle, sort, search, autoplay, and the videos.

use super::bar::thumb;
use super::icons;
use super::info::when;
use super::menus;
use super::style::*;
use super::widgets::*;
use crate::app::{App, Open, Req};
use crate::logic::{format as lf, playlist as pl};
use egui::{Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

const ROW: f32 = 80.0;

pub fn draw(ui: &mut Ui, app: &mut App) {
    let k = ui.ctx().animate_bool_with_time(Id::unique("side"), app.open == Open::Side, 0.15);
    if k <= 0.0 {
        return;
    }
    ui.scope(|ui| {
        ui.set_opacity(k);
        if app.open != Open::Side {
            // fading out: nothing in it can be pressed
            ui.disable();
        }
        panel_(ui, app, 16.0 * (1.0 - k));
    });
}

fn panel_(ui: &mut Ui, app: &mut App, dx: f32) {
    let (w, h) = app.win.size;
    let sw = 420f32.min(w - 28.0);
    let r = rect(w - 14.0 - sw + dx, 52.0, sw, (h - 140.0).max(120.0));
    let p = ui.painter().clone();
    panel(&p, r, 18.0, PANEL);
    block(ui, r, "side");
    let (x, iw) = (r.min.x + 12.0, sw - 24.0);
    let mut y = r.min.y + 12.0;
    let title = if app.list.files.is_empty() || app.list.folder.is_empty() { "Up next".to_string() } else { app.list.folder.clone() };
    left(&p, &title, rect(x + 8.0, y, iw - 100.0, 26.0), bold(19.0), INK);
    let (count, place) = pl::count_text(app.list.files.len(), app.list.idx, &app.list.search, app.list.shown.len());
    let dir = app.list.files.first().map_or_else(String::new, |f| lf::dir_of(&f.path).to_string());
    if place {
        let c = format!(" · {count}");
        let cw = width(ui.ctx(), &c, text(13.0));
        let dw = width(ui.ctx(), &dir, text(13.0)).min(iw - 100.0 - cw);
        left(&p, &dir, rect(x + 8.0, y + 28.0, dw + 1.0, 20.0), text(13.0), MUTE);
        left(&p, &c, rect(x + 8.0 + dw, y + 28.0, cw + 2.0, 20.0), text(13.0), MUTE);
    } else {
        left(&p, &count, rect(x + 8.0, y + 28.0, iw - 100.0, 20.0), text(13.0), MUTE);
    }
    if button_at(ui, rect(x + iw - 82.0, y, 40.0, 40.0), icons::FOLDER, 22.0, ("Open folder", ""), false, false).clicked() {
        app.reqs.push(crate::app::Req::PickFolder);
    }
    if button_at(ui, rect(x + iw - 40.0, y, 40.0, 40.0), icons::X, 22.0, ("Close", "Esc"), false, false).clicked() {
        app.show(Open::None);
    }
    y += 54.0;
    if app.prefs.auto {
        let a = rect(x - 2.0, y, 40.0, 40.0);
        let tip_ = if app.prefs.loop_all { "Stop looping" } else { "Loop all videos" };
        if button_at(ui, a, icons::LOOP, 22.0, (tip_, ""), false, false).clicked() {
            app.modes(app.prefs.auto, app.prefs.loop_one, !app.prefs.loop_all, app.prefs.shuf);
        }
        if app.prefs.loop_all {
            p.circle_filled(a.center(), 1.8, WHITE);
        }
        let b = rect(x + 40.0, y, 40.0, 40.0);
        if button_at(ui, b, icons::SHUFFLE, 22.0, (if app.prefs.shuf { "Stop shuffling" } else { "Shuffle" }, ""), false, false).clicked() {
            app.modes(app.prefs.auto, app.prefs.loop_one, app.prefs.loop_all, !app.prefs.shuf);
        }
        if app.prefs.shuf {
            p.circle_filled(pos2(b.min.x + 13.8, b.center().y), 1.7, WHITE);
        }
    }
    let sort = rect(x + iw - 38.0, y, 40.0, 40.0);
    let menu_id = Id::unique("sort menu");
    let open = egui::Popup::is_id_open(ui.ctx(), menu_id);
    let sort_resp = button_at(ui, sort, icons::SORT, 22.0, (&format!("Sort: {}", app.list.sort.label()), ""), open, false);
    if app.list.sort != pl::Sort::Name {
        p.circle_filled(pos2(sort.max.x - 9.5, sort.min.y + 9.5), 3.5, RED);
    }
    egui::Popup::menu(&sort_resp).id(menu_id).show(|ui| {
        for (s, l) in pl::Sort::ALL {
            if menus::entry(ui, l, "", Some(s == app.list.sort), false) {
                app.set_sort(s);
            }
        }
    });
    if button_at(ui, rect(x + iw - 80.0, y, 40.0, 40.0), icons::SEARCH, 22.0, ("Search", ""), app.list.search_on, false).clicked() {
        app.show_search(!app.list.search_on);
    }
    let aw = width(ui.ctx(), "Autoplay", bold(14.0));
    let al = rect(x + iw - 86.0 - aw - 46.0, y, aw + 46.0, 40.0);
    let resp = ui.interact(al, Id::unique("autoplay switch"), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, app.prefs.auto, "Autoplay"));
    left(&p, "Autoplay", al, bold(14.0), MUTE);
    let s = rect(al.max.x - 36.0, al.center().y - 7.0, 34.0, 14.0);
    fill(&p, s, 7.0, if app.prefs.auto { rgba(0xff8080ff) } else { rgba(0x717171ff) });
    p.circle_filled(
        pos2(s.min.x + if app.prefs.auto { 26.0 } else { 8.0 }, s.center().y),
        10.0,
        if app.prefs.auto { WHITE } else { rgba(0xddddddff) },
    );
    focus_ring(&p, &resp);
    tip(&resp, (if app.prefs.auto { "Autoplay is on" } else { "Autoplay is off" }, ""));
    if resp.clicked() {
        app.set_auto(!app.prefs.auto);
    }
    y += 46.0;
    if app.list.search_on {
        search(ui, app, rect(x, y, iw, 38.0));
        y += 44.0;
    }
    list(ui, app, rect(x - 6.0, y + 4.0, iw + 12.0, r.max.y - 12.0 - y - 4.0));
}

fn search(ui: &mut Ui, app: &mut App, b: Rect) {
    let p = ui.painter().clone();
    fill(&p, b, 19.0, rgba(0xffffff14));
    icons::paint(&p, icons::SEARCH, rect(b.min.x + 14.0, b.min.y + 9.0, 20.0, 20.0), MUTE);
    let id = Id::unique("search");
    let edit = egui::TextEdit::singleline(&mut app.list.search)
        .id(id)
        .font(text(14.0))
        .frame(egui::Frame::NONE)
        .hint_text(egui::RichText::new(pl::search_hint(app.list.files.len())).font(text(14.0)).color(rgba(0x8a8a8aff)))
        .align(egui::Align2::LEFT_CENTER)
        .desired_width(b.width() - 60.0);
    let resp = ui.put(rect(b.min.x + 46.0, b.min.y, b.width() - 60.0, 38.0), edit);
    if std::mem::take(&mut app.list.focus_search) {
        resp.request_focus();
    }
    if resp.has_focus() {
        stroke(&p, b, 19.0, rgba(0x3ea6ffff), 1.0);
    }
    menus::text_box(&resp, ui.ctx(), app);
    if resp.changed() {
        app.relist();
        app.list.to_top = true;
    }
    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    if resp.lost_focus() && enter {
        if let Some(i) = app.list.shown.first().copied() {
            app.load(i, true);
        }
    } else if resp.lost_focus() && esc {
        // Escape empties the box first, then closes it
        if app.list.search.is_empty() {
            app.show_search(false);
        } else {
            app.list.search.clear();
            app.relist();
            resp.request_focus();
        }
    }
}

fn list(ui: &mut Ui, app: &mut App, r: Rect) {
    if r.height() <= 0.0 {
        return;
    }
    if app.list.shown.is_empty() {
        let s = if app.list.files.is_empty() { "No videos" } else { "No matches" };
        left(ui.painter(), s, rect(r.min.x + 14.0, r.min.y + 10.0, r.width(), 24.0), text(14.0), MUTE);
        return;
    }
    let id = Id::unique("up next");
    let mut area = egui::ScrollArea::vertical().id_salt(id).max_height(r.height()).auto_shrink(false);
    if std::mem::take(&mut app.list.to_top) {
        area = area.vertical_scroll_offset(0.0);
    }
    if std::mem::take(&mut app.list.show_cur) {
        // the open video comes into view, scrolling as little as it can
        let at = app.list.idx.and_then(|i| app.list.shown.iter().position(|s| *s == i));
        let now = ui.ctx().data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
        if let Some(i) = at {
            let top = i as f32 * ROW;
            area = area.vertical_scroll_offset(now.clamp((top + ROW - r.height()).max(0.0), top));
        }
    }
    ui.scope_builder(egui::UiBuilder::new().max_rect(r).id_salt("up next list"), |ui| {
        let out = area.show_rows(ui, ROW, app.list.shown.len(), |ui, rows| {
            let top = ui.max_rect().min.y;
            let first = rows.start;
            ui.allocate_exact_size(vec2(r.width(), rows.len() as f32 * ROW), Sense::hover());
            for n in rows {
                let i = app.list.shown[n];
                let Some(f) = app.list.files.get(i).cloned() else { continue };
                let b = rect(r.min.x, top + (n - first) as f32 * ROW, r.width() - 8.0, ROW);
                row(ui, app, i, &f, b);
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(id, out.state.clamped_offset().y));
    });
}

fn row(ui: &mut Ui, app: &mut App, i: usize, f: &pl::VideoFile, b: Rect) {
    let resp = ui.interact(b, Id::unique(("item", i)), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &f.name));
    let p = ui.painter().clone();
    let cur = app.list.idx == Some(i);
    if cur || resp.hovered() {
        fill(&p, b, 10.0, if cur { rgba(0xffffff1a) } else { rgba(0xffffff0f) });
    }
    let nr = rect(b.min.x + 2.0, b.min.y, 24.0, ROW);
    if cur {
        icons::paint(&p, icons::PLAY, Rect::from_center_size(nr.center(), vec2(14.0, 14.0)), WHITE);
    } else {
        mid(&p, &(i + 1).to_string(), nr, text(if i >= 999 { 10.0 } else { 12.0 }), MUTE);
    }
    let th = rect(b.min.x + 32.0, b.min.y + 6.0, 120.0, 68.0);
    thumb(&p, app, &f.path, th);
    if let Some(d) = app.list.thumbs.get(&f.path).and_then(|t| t.dur) {
        let s = lf::dur_str(d);
        let lw = width(ui.ctx(), &s, bold(11.5)) + 8.0;
        let l = rect(th.max.x - 4.0 - lw, th.max.y - 22.0, lw, 18.0);
        fill(&p, l, 4.0, rgba(0x000000cc));
        mid(&p, &s, l, bold(11.5), INK);
    }
    let tx = th.max.x + 8.0;
    let nh = para(&p, &f.name, pos2(tx, b.min.y + 7.0), b.max.x - tx - 8.0, bold(14.0), INK, 2, 1.35);
    let sub = format!("{} · {}", when(f.mtime, false), lf::size(f.size));
    para(&p, &sub, pos2(tx, b.min.y + 10.0 + nh), b.max.x - tx - 8.0, text(12.5), MUTE, 1, 0.0);
    focus_ring(&p, &resp);
    if resp.clicked() {
        app.load(i, true);
    } else if resp.middle_clicked() {
        app.reqs.push(Req::NewWindow(Some(f.path.clone())));
    }
    menus::item(&resp, app, i);
}
