//! About (version, updates, settings, links) and Diagnostics, over a dimmed window.

use super::icons;
use super::style::*;
use super::title;
use super::widgets::*;
use super::Chrome;
use crate::about::Kind;
use crate::app::App;
use crate::logic::{clip as lc, format as lf};
use crate::report::Consent;
use egui::{pos2, vec2, Id, Rect, Role, Sense, Ui, WidgetInfo};

pub fn draw(ui: &mut Ui, app: &mut App) -> Chrome {
    let (w, h) = app.size;
    let all = rect(0.0, 0.0, w, h);
    ui.painter().rect_filled(all, 0.0, rgba(0x00000080));
    // a click outside closes it
    if ui.interact(all, Id::unique("about backdrop"), Sense::CLICK).clicked() {
        app.show_about(false);
    }
    let chrome = title::draw(ui, app, 1.0);
    let pw = 380f32.min(w - 32.0);
    if app.about.diag {
        diag(ui, app, pw, pw - 40.0);
    } else {
        about(ui, app, pw, pw - 40.0);
    }
    chrome
}

/// The panel's box, its close button, and a block so clicks in it don't reach the backdrop.
fn frame(ui: &mut Ui, app: &mut App, r: Rect) {
    let p = ui.painter();
    shadow(p, r, 18.0);
    fill(p, r, 18.0, rgba(0x181818f7));
    stroke(p, r, 18.0, rgba(0xffffff1a), 1.0);
    block(ui, r, "about");
    if button_at(ui, rect(r.max.x - 42.0, r.min.y + 10.0, 32.0, 32.0), icons::X, 18.0, ("Close", "Esc"), false, false).clicked() {
        app.show_about(false);
    }
}

/// Text that opens a page or a panel.
fn link(ui: &mut Ui, s: &str, at: Rect, idle: egui::Color32, line: bool) -> egui::Response {
    let resp = ui.interact(at, Id::unique(("link", s)), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Link, true, s));
    let c = if resp.hovered() { WHITE } else { idle };
    left(ui.painter(), s, rect(at.min.x, at.min.y, at.width() + 2.0, at.height()), text(13.0), c);
    if line {
        let u = if resp.hovered() { WHITE } else { rgba(0xffffff59) };
        ui.painter().rect_filled(rect(at.min.x, at.max.y - 1.0, at.width() - 1.0, 1.0), 0.0, u);
    }
    focus_ring(ui.painter(), &resp);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn about(ui: &mut Ui, app: &mut App, pw: f32, iw: f32) {
    let (w, h) = app.size;
    let ctx = ui.ctx().clone();
    let notes = app.about.upd.as_ref().map(|u| u.notes.trim().to_string()).filter(|n| !n.is_empty());
    let full = notes.as_ref().map_or(0.0, |n| para_height(&ctx, n, iw - 24.0, text(12.5), 200, 1.5));
    let nh = full.min(140.0) + 20.0;
    let (s1, s2) = app.about.stat.clone();
    let check = if app.about.upd.is_some() { "Install and restart" } else { "Check for updates" };
    let cw = width(&ctx, check, bold(14.0)) + 36.0;
    let sh = if s2.is_empty() { 0.0 } else { para_height(&ctx, &s2, iw - cw - 12.0, text(12.5), 3, 1.35) + 2.0 };
    let st = (20.0 + sh).max(36.0);
    let ph = 40.0 + 56.0 + 16.0 + 20.0 + 16.0 + 20.0 + 16.0 + st + if notes.is_some() { nh + 16.0 } else { 0.0 } + 16.0 + 20.0;
    let r = rect((w - pw) / 2.0, (h - ph) / 2.0, pw, ph);
    frame(ui, app, r);
    let p = ui.painter().clone();
    let x = r.min.x + 20.0;
    let mut y = r.min.y + 20.0;
    let logo = rect(x, y, 56.0, 56.0);
    fill(&p, logo, 12.5, rgba(0x151515ff));
    stroke(&p, logo, 12.5, rgba(0xffffff24), 1.0);
    icons::paint(&p, icons::LOGO, logo, WHITE);
    icons::paint(&p, icons::LOGO_PLAY, logo, rgba(0xff1f3dff));
    left(&p, "RadClip", rect(x + 70.0, y + 5.0, 200.0, 26.0), bold(20.0), INK);
    // the version, and for test builds where they came from; each part opens its page
    let mut vx = x + 70.0;
    let label = app.build.label();
    for (i, part) in label.split(" · ").enumerate() {
        let pre = if i == 0 { "Version " } else { " · " };
        let a = width(&ctx, pre, text(13.0));
        left(&p, pre, rect(vx, y + 32.0, a + 2.0, 18.0), text(13.0), SOFT);
        vx += a;
        let page = match part {
            _ if i == 0 && app.build.kind == Kind::Release => "version",
            _ if part.starts_with("PR #") => "pr",
            _ if part.starts_with("build ") => "run",
            _ if i > 0 && part.len() == 7 && part.chars().all(|c| c.is_ascii_hexdigit()) => "commit",
            _ => "",
        };
        let b = rect(vx, y + 32.0, width(&ctx, part, text(13.0)) + 1.0, 18.0);
        if page.is_empty() {
            left(&p, part, rect(b.min.x, b.min.y, b.width() + 2.0, b.height()), text(13.0), SOFT);
        } else if link(ui, part, b, SOFT, true).clicked() {
            app.external(page);
        }
        vx = b.max.x - 1.0;
    }
    y += 72.0;
    let auto = app.set.get("autoUpdate", true);
    for (i, (s, on)) in
        [("Check for updates automatically", auto), ("Send crash reports", app.consent == Consent::On)].into_iter().enumerate()
    {
        let b = rect(x, y - 4.0, iw, 28.0);
        let resp = ui.interact(b, Id::unique(("about tick", i)), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, s));
        tickbox(&p, rect(x, y, 20.0, 20.0), on);
        left(&p, s, rect(x + 30.0, y, iw - 30.0, 20.0), text(13.5), INK);
        focus_ring(&p, &resp);
        if resp.clicked() {
            if i == 0 {
                app.keep("autoUpdate", !auto);
            } else {
                app.set_reports(!on);
            }
        }
        y += 36.0;
    }
    left(&p, &s1, rect(x, y + (st - 20.0 - sh) / 2.0, iw - cw - 12.0, 20.0), text(13.5), INK);
    if !s2.is_empty() {
        para(&p, &s2, pos2(x, y + (st - 20.0 - sh) / 2.0 + 22.0), iw - cw - 12.0, text(12.5), SOFT, 3, 1.35);
    }
    if pill_at(ui, rect(x + iw - cw, y + (st - 36.0) / 2.0, cw, 36.0), check, bold(14.0), LIGHT, app.about.busy).clicked() {
        if app.about.upd.is_some() {
            app.install_update();
        } else {
            app.check_update(true);
        }
    }
    y += st + 16.0;
    if let Some(n) = notes {
        let b = rect(x, y, iw, nh);
        fill(&p, b, 10.0, rgba(0xffffff0d));
        ui.scope_builder(egui::UiBuilder::new().max_rect(b.shrink2(vec2(12.0, 10.0))).id_salt("notes"), |ui| {
            egui::ScrollArea::vertical().max_height(nh - 20.0).auto_shrink(false).show(ui, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(&n).font(text(12.5)).color(rgba(0xd0d0d0ff)).line_height(Some(18.75))).wrap());
            });
        });
        y += nh + 16.0;
    }
    let warn = app.enc.as_ref().is_some_and(lc::diag_warn);
    let mut lx = x;
    for (i, s) in ["GitHub", "Licences", "Diagnostics"].into_iter().enumerate() {
        if i > 0 {
            left(&p, "·", rect(lx + 8.0, y, 8.0, 20.0), text(13.0), rgba(0x8a8a8aff));
            lx += 20.0;
        }
        let amber = warn && i == 2;
        if amber {
            p.circle_filled(pos2(lx + 4.0, y + 10.0), 3.5, rgba(0xffb74dff));
            lx += 14.0;
        }
        let b = rect(lx, y, width(&ctx, s, text(13.0)) + 2.0, 20.0);
        if link(ui, s, b, if amber { rgba(0xffc46bff) } else { SOFT }, false).clicked() {
            match i {
                0 => app.external("github"),
                1 => app.external("notices"),
                _ => app.show_diag(true),
            }
        }
        lx = b.max.x;
    }
}

struct Row {
    name: String,
    value: String,
    light: lc::Light,
    note: String,
    err: String,
}

enum Line {
    Section(&'static str),
    Row(Row),
    /// the thumbnail cache, with its Open folder button
    Cache(String),
}

fn row(name: &str, value: &str, light: lc::Light, note: String) -> Line {
    Line::Row(Row { name: name.into(), value: value.into(), light, note, err: String::new() })
}

fn diag(ui: &mut Ui, app: &mut App, pw: f32, iw: f32) {
    let (w, h) = app.size;
    let ctx = ui.ctx().clone();
    let mut lines = vec![];
    match &app.enc {
        Some(e) if e.ffmpeg => {
            lines.push(row("ffmpeg", &e.version.clone().unwrap_or_default(), lc::Light::Ok, String::new()));
            lines.push(Line::Section("Encoding"));
            lines.extend(
                lc::diag_rows(e)
                    .into_iter()
                    .map(|r| Line::Row(Row { name: r.name, value: r.value, light: r.light, note: r.note, err: r.error })),
            );
        }
        Some(_) => lines.push(row("ffmpeg", "Missing", lc::Light::Warn, "ffmpeg.exe isn't in the RadClip folder.".into())),
        None => lines.push(row("Checking…", "", lc::Light::Grey, String::new())),
    }
    lines.push(Line::Section("Playback"));
    if let Some(m) = &app.media {
        let (v, l) = if m.on_card { ("Graphics card", lc::Light::Ok) } else { ("CPU", lc::Light::Grey) };
        lines.push(row("Decoding", v, l, String::new()));
    }
    if let Some((last, mid, n)) = crate::timing::recent() {
        let note = if n > 1 { format!("From opening RadClip. Median {mid} ms over the last {n}.") } else { String::new() };
        lines.push(row("First frame", &format!("{last} ms"), lc::Light::Grey, note));
    }
    lines.push(Line::Section("Storage"));
    let note = app.about.cache.as_ref().map_or_else(String::new, |c| {
        format!("{} video{} · {}", lf::thousands(c.videos as usize), if c.videos == 1 { "" } else { "s" }, lf::mb_str(c.bytes as f64))
    });
    lines.push(Line::Cache(note));
    let tall = |s: &str, f: egui::FontId, rows: usize, lead: f32| {
        if s.is_empty() {
            0.0
        } else {
            para_height(&ctx, s, iw - 18.0, f, rows, lead) + 3.0
        }
    };
    let heights: Vec<f32> = lines
        .iter()
        .map(|l| match l {
            Line::Section(_) => 34.0,
            Line::Row(r) => 38.0 + tall(&r.note, text(12.5), 4, 1.4) + tall(&r.err, code(12.0), 6, 1.3),
            Line::Cache(n) => 48.0 + tall(n, text(12.5), 4, 1.4),
        })
        .collect();
    let all: f32 = heights.iter().sum();
    let ph = (all + 108.0).min(h - 60.0);
    let r = rect((w - pw) / 2.0, (h - ph) / 2.0, pw, ph);
    frame(ui, app, r);
    let p = ui.painter().clone();
    let x = r.min.x + 20.0;
    let b = rect(x - 6.0, r.min.y + 10.0, 70.0, 32.0);
    let resp = ui.interact(b, Id::unique("diag back"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Back"));
    if resp.hovered() {
        fill(&p, b, 16.0, rgba(0xffffff14));
    }
    icons::paint(&p, icons::LEFT, rect(b.min.x + 4.0, b.min.y + 6.0, 20.0, 20.0), SOFT);
    left(&p, "Back", rect(b.min.x + 26.0, b.min.y, 44.0, 32.0), bold(13.5), INK);
    focus_ring(&p, &resp);
    if resp.clicked() {
        app.show_diag(false);
    }
    let s = if app.about.copied.is_some() { "✓ Copied" } else { "Copy details" };
    let cw = width(&ctx, s, bold(13.0)) + 24.0;
    let grey = (rgba(0xffffff1a), rgba(0xffffff29), INK);
    if pill_at(ui, rect(r.max.x - 50.0 - cw, r.min.y + 11.0, cw, 30.0), s, bold(13.0), grey, false).clicked() {
        app.copy_diag();
    }
    left(&p, "Diagnostics", rect(x, r.min.y + 52.0, iw, 26.0), bold(17.0), INK);
    let view = rect(r.min.x, r.min.y + 84.0, pw, ph - 96.0);
    ui.scope_builder(egui::UiBuilder::new().max_rect(view).id_salt("diag"), |ui| {
        egui::ScrollArea::vertical().max_height(view.height()).auto_shrink(false).show(ui, |ui| {
            let (area, _) = ui.allocate_exact_size(vec2(pw, all), Sense::hover());
            let p = ui.painter().clone();
            let mut y = area.min.y;
            for (l, rh) in lines.iter().zip(heights) {
                let (name, value, light, note, err) = match l {
                    Line::Section(s) => {
                        left(&p, s, rect(x, y + 14.0, iw, 16.0), bold(12.0), SOFT);
                        y += rh;
                        continue;
                    }
                    Line::Row(r) => (r.name.as_str(), r.value.as_str(), r.light, r.note.as_str(), r.err.as_str()),
                    Line::Cache(n) => ("Thumbnail cache", "", lc::Light::Grey, n.as_str(), ""),
                };
                let cache = matches!(l, Line::Cache(_));
                fill(&p, rect(x, y, iw, 1.0), 0.0, rgba(0xffffff14));
                let lh = if cache { 30.0 } else { 20.0 };
                let dot = [rgba(0x9fd65aff), rgba(0xffb74dff), rgba(0x8a8a8aff)][light as usize];
                p.circle_filled(pos2(x + 4.0, y + 9.0 + lh / 2.0), 4.0, dot);
                left(&p, name, rect(x + 18.0, y + 9.0, iw - 18.0, lh), bold(13.5), INK);
                if cache {
                    let bw = width(&ctx, "Open folder", bold(13.0)) + 24.0;
                    if pill_at(ui, rect(x + iw - bw, y + 9.0, bw, 30.0), "Open folder", bold(13.0), grey, false).clicked() {
                        app.open_cache_folder();
                    }
                } else {
                    let c = if light == lc::Light::Warn { rgba(0xffc46bff) } else { rgba(0xc8c8c8ff) };
                    right(&p, value, rect(x + 100.0, y + 9.0, iw - 100.0, lh), text(13.0), c);
                }
                let mut ny = y + 12.0 + lh;
                if !note.is_empty() {
                    ny += para(&p, note, pos2(x + 18.0, ny), iw - 18.0, text(12.5), SOFT, 4, 1.4) + 2.0;
                }
                if !err.is_empty() {
                    para(&p, err, pos2(x + 18.0, ny), iw - 18.0, code(12.0), rgba(0x8a8a8aff), 6, 1.3);
                }
                y += rh;
            }
        });
    });
}
