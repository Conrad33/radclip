//! The clip panel: the range's length, max size, format, quality, and exporting.

use super::bar::cover;
use super::icons;
use super::style::*;
use super::widgets::*;
use crate::app::{App, Open};
use crate::clip::Format;
use crate::logic::{audio as la, clip as lc, format as lf};
use crate::probe::TrackInfo;
use egui::{Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

pub fn draw(ui: &mut Ui, app: &mut App) {
    let (w, h) = app.win.size;
    let (pw, most) = (410f32.min(w - 28.0), (h - 140.0).max(120.0));
    let tracks = app.track_info();
    let (busy, done) = (app.clip.busy, app.clip.done && !app.clip.busy);
    let custom = app.custom();
    let no_ff = app.no_ffmpeg();
    let has_err = no_ff || !app.clip.err.is_empty();
    let rows = if app.fmt() == Format::Gif { 0 } else { tracks.len() };
    // each part's height, with 14 between parts
    let card = if custom {
        66.0 + 14.0 + 64.0 + 14.0 + 64.0 + if rows > 0 { 14.0 + 22.0 + rows as f32 * 56.0 - 6.0 } else { 0.0 } + 12.0
    } else {
        78.0
    };
    let over = app.clip.meta.zip(app.clip.last.as_ref()).map_or(0.0, |(m, l)| if m.4 > 0.0 { l.size as f64 - m.4 } else { 0.0 });
    let body = if busy {
        20.0 + 14.0 + 6.0 + 10.0 + 40.0
    } else if done {
        20.0 + 14.0 + 70.0 + 10.0 + 36.0 + if over > 0.0 { 26.0 } else { 0.0 }
    } else {
        20.0 + 14.0 + 40.0 + 14.0 + 40.0 + 14.0 + if has_err { 66.0 + 14.0 } else { 0.0 } + if no_ff { 0.0 } else { card + 14.0 } + 44.0
    };
    let ph = (body + 32.0).min(most);
    let r = rect(w - 14.0 - pw, h - 112.0 - ph, pw, ph);
    panel(ui.painter(), r, 18.0, PANEL);
    block(ui, r, "clip");
    ui.scope_builder(egui::UiBuilder::new().max_rect(r).id_salt("clip panel"), |ui| {
        egui::ScrollArea::vertical().max_height(ph).auto_shrink(false).show(ui, |ui| {
            let (all, _) = ui.allocate_exact_size(vec2(pw, body + 32.0), Sense::hover());
            let (x, iw) = (all.min.x + 16.0, pw - 32.0);
            let mut y = all.min.y + 16.0;
            let p = ui.painter().clone();
            left(&p, if done { "Done" } else { "Clip" }, rect(x, y, iw, 20.0), bold(15.0), INK);
            let rt = match &app.clip.last {
                Some(l) if done => lf::mb_str(l.size as f64),
                _ => lc::len_text(app.clip.e - app.clip.s),
            };
            right(&p, &rt, rect(x, y, iw, 20.0), bold(13.0), SOFT);
            y += 34.0;
            if busy {
                exporting(ui, app, rect(x, y, iw, 60.0));
            } else if done {
                finished(ui, app, x, y, iw, over);
            } else {
                form(ui, app, x, y, iw, card, &tracks, rows, has_err, no_ff, custom);
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn form(
    ui: &mut Ui,
    app: &mut App,
    x: f32,
    mut y: f32,
    iw: f32,
    card: f32,
    tracks: &[TrackInfo],
    rows: usize,
    has_err: bool,
    no_ff: bool,
    custom: bool,
) {
    let p = ui.painter().clone();
    left(&p, "Max size", rect(x, y, 62.0, 40.0), bold(13.0), SOFT);
    let b = rect(x + 72.0, y, 150.0, 40.0);
    fill(&p, b, 10.0, rgba(0xffffff14));
    let full = !app.mb.is_empty();
    let field = rect(b.min.x + 12.0, b.min.y, if full { 74.0 } else { 120.0 }, 40.0);
    let edit = egui::TextEdit::singleline(&mut app.mb)
        .id(Id::unique("max size"))
        .font(bold(15.0))
        .frame(egui::Frame::NONE)
        .hint_text(egui::RichText::new("No limit").font(text(15.0)).color(rgba(0x8a8a8aff)))
        .align(egui::Align2::LEFT_CENTER)
        .char_limit(8)
        .desired_width(field.width());
    let resp = ui.put(field, edit);
    if resp.has_focus() {
        stroke(&p, b, 10.0, rgba(0x3ea6ffff), 1.0);
    }
    if resp.changed() {
        // only digits and one decimal point
        app.mb.retain(|c| c.is_ascii_digit() || c == '.' || c == ',');
        app.mb_changed();
    }
    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        app.export();
    }
    if full {
        let c = rect(b.max.x - 62.0, b.min.y + 8.0, 24.0, 24.0);
        if button_at(ui, c, icons::X, 16.0, ("No limit", ""), false, false).clicked() {
            app.mb.clear();
            app.mb_changed();
        }
        right(&p, "MB", rect(b.min.x, b.min.y, b.width() - 10.0, 40.0), bold(15.0), SOFT);
    }
    y += 54.0;
    left(&p, "Format", rect(x, y, 62.0, 40.0), bold(13.0), SOFT);
    let f = [
        (Format::Av1, "Best quality · Least compatible"),
        (Format::H264, "Most compatible · Lower quality"),
        (Format::Hevc, "Better quality · Less compatible"),
        (Format::Gif, "Plays anywhere · No sound"),
    ];
    let on = f.iter().position(|x| x.0 == app.fmt()).unwrap_or(0);
    let items: Vec<(String, &str)> = f.iter().map(|(f, t)| (lc::name(*f).to_string(), *t)).collect();
    if let Some(i) = segments(ui, rect(x + 72.0, y, iw - 72.0, 40.0), &items, on) {
        app.set_format(f[i].0);
    }
    y += 54.0;
    if has_err {
        let b = rect(x, y, iw, 66.0);
        fill(&p, b, 12.0, rgba(0xff6b6b14));
        stroke(&p, b, 12.0, rgba(0xff6b6b40), 1.0);
        let (a, c) = if no_ff {
            ("Can't export", "ffmpeg.exe isn't in the RadClip folder".to_string())
        } else {
            ("Export failed", app.clip.err.clone())
        };
        para(&p, a, pos2(x + 14.0, y + 8.0), iw - 28.0, bold(20.0), rgba(0xff8a80ff), 1, 0.0);
        para(&p, &c, pos2(x + 14.0, y + 38.0), iw - 28.0, text(12.5), rgba(0xe0b4b0ff), 1, 0.0);
        y += 80.0;
    }
    let plan = app.plan();
    if !no_ff {
        quality(ui, app, rect(x, y, iw, card), &plan, custom, tracks, rows);
        y += card + 14.0;
    }
    let s = if app.clip.err.is_empty() { "Export" } else { "Try again" };
    let bw = width(ui.ctx(), s, bold(15.0)) + 44.0;
    let b = rect(x + iw - bw, y, bw, 44.0);
    if pill_at(ui, b, s, bold(15.0), LIGHT, !app.can_export()).clicked() {
        app.export();
    }
    if plan.low && !no_ff {
        let c = rect(b.max.x - 15.0, b.min.y - 7.0, 22.0, 22.0);
        p.circle_filled(c.center(), 14.0, rgba(0x161616ff));
        p.circle_filled(c.center(), 11.0, AMBER);
        mid(&p, "!", c, bold(14.0), rgba(0x1a1300ff));
        let resp = ui.interact(c, Id::unique("low"), Sense::hover());
        tip(&resp, ("Low quality: max size may be too small for this clip", ""));
    }
}

fn quality(ui: &mut Ui, app: &mut App, r: Rect, plan: &lc::Plan, custom: bool, tracks: &[TrackInfo], rows: usize) {
    let p = ui.painter().clone();
    fill(&p, r, 12.0, rgba(0xffffff0d));
    let (x, iw) = (r.min.x + 14.0, r.width() - 28.0);
    // Auto with a max size compares sizes when exporting
    let big = if plan.picks.is_empty() {
        format!("{}p · {} fps", plan.h, lf::fps_str(plan.f))
    } else {
        format!("Best of {} sizes", plan.picks.len())
    };
    let bw = width(ui.ctx(), &big, bold(22.0));
    left(&p, &big, rect(x, r.min.y + 10.0, bw + 4.0, 30.0), bold(22.0), INK);
    let (s, bg, ink) = if custom { ("CUSTOM", rgba(0xffffff24), rgba(0xe8e8e8ff)) } else { ("AUTO", rgba(0x3ea6ff2e), rgba(0x7cc0ffff)) };
    let b = rect(x + bw + 8.0, r.min.y + 17.0, width(ui.ctx(), s, bold(11.0)) + 14.0, 18.0);
    fill(&p, b, 5.0, bg);
    mid(&p, s, b, bold(11.0), ink);
    if !custom {
        let t = match (plan.fmt == Format::Gif, plan.mb > 0.0) {
            (false, true) => match (plan.picks.first(), plan.picks.last()) {
                (Some(top), Some(end)) => format!(
                    "Exports each size from {}p to {}p, scores each against the original with VMAF, and keeps the best",
                    top.0, end.0
                ),
                _ => "Fits the max size at this size".into(),
            },
            (false, false) => "Keeps the original quality, at about the original's bitrate".into(),
            (true, true) => "Picks the size and frame rate to fit the max size".into(),
            (true, false) => "Uses RadClip's default size and frame rate for GIFs".into(),
        };
        tip(&ui.interact(b, Id::unique("auto"), Sense::hover()), (&t, ""));
    }
    let est = format!("{}{}", if plan.mb > 0.0 { "" } else { "About " }, lf::mb_str(plan.est));
    left(&p, &est, rect(x, r.min.y + 44.0, iw, 20.0), text(13.0), SOFT);
    let s = if custom { "Auto" } else { "Customize" };
    let mw = width(ui.ctx(), s, bold(13.0)) + 24.0;
    if pill_at(ui, rect(r.max.x - 14.0 - mw, r.min.y + 12.0, mw, 30.0), s, bold(13.0), (rgba(0xffffff1a), rgba(0xffffff29), INK), false)
        .clicked()
    {
        app.flip_custom();
    }
    if !custom {
        return;
    }
    let src = app.source();
    let mut y = r.min.y + 80.0;
    para(&p, "Resolution", pos2(x, y), iw, bold(12.0), SOFT, 1, 0.0);
    let hs = lc::res_choices(src.h);
    let on = lc::nearest(&hs.iter().map(|h| f64::from(*h)).collect::<Vec<_>>(), f64::from(plan.h));
    let items: Vec<(String, &str)> = hs.iter().map(|h| (format!("{h}p"), "")).collect();
    if let Some(i) = segments(ui, rect(x, y + 24.0, iw, 40.0), &items, on) {
        app.clip.res = Some(hs[i]);
        app.back_to_form();
    }
    y += 78.0;
    para(&p, "Frame rate (fps)", pos2(x, y), iw, bold(12.0), SOFT, 1, 0.0);
    let fs = lc::fps_choices(src.fps, plan.fmt);
    let items: Vec<(String, &str)> = fs.iter().map(|f| (lf::fps_str(*f), "")).collect();
    if let Some(i) = segments(ui, rect(x, y + 24.0, iw, 40.0), &items, lc::nearest(&fs, plan.f)) {
        app.clip.fps = Some(fs[i]);
        app.back_to_form();
    }
    y += 78.0;
    if rows == 0 {
        return;
    }
    para(&p, "Audio", pos2(x, y), iw, bold(12.0), SOFT, 1, 0.0);
    y += 22.0;
    let (sel, dvr) = (app.clip_tracks(), app.shadowplay());
    for (i, t) in tracks.iter().enumerate() {
        let b = rect(x, y, iw, 50.0);
        let (name, sub) = la::track_text(t, i, dvr);
        let label = la::track_label(i, &name);
        let resp = ui.interact(b, Id::unique(("clip track", i)), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, sel.contains(&i), label.clone()));
        fill(&p, b, 10.0, if resp.hovered() { rgba(0xffffff1a) } else { rgba(0xffffff0d) });
        tickbox(&p, rect(b.min.x + 10.0, b.center().y - 10.0, 20.0, 20.0), sel.contains(&i));
        left(&p, &label, rect(b.min.x + 42.0, b.min.y + 5.0, iw - 50.0, 20.0), bold(14.0), INK);
        left(&p, &sub, rect(b.min.x + 42.0, b.min.y + 25.0, iw - 50.0, 18.0), text(12.0), rgba(0xa8a8a8ff));
        focus_ring(&p, &resp);
        if resp.clicked() {
            app.toggle_clip_track(i);
        }
        y += 56.0;
    }
}

fn exporting(ui: &mut Ui, app: &mut App, r: Rect) {
    let p = ui.painter().clone();
    fill(&p, rect(r.min.x, r.min.y, r.width(), 6.0), 3.0, rgba(0xffffff26));
    let pct = (app.clip.pct * 100.0).round();
    if pct == 0.0 {
        // no progress to show yet: a bar that moves across
        let k = (ui.input(|i| i.time) as f32 / 1.1).fract();
        let k = k * k * (3.0 - 2.0 * k);
        let bar = rect(r.min.x - r.width() * 0.3 + k * r.width() * 1.3, r.min.y, r.width() * 0.3, 6.0).intersect(r);
        fill(&p, bar, 3.0, INK);
        // the bar below starts from empty, not from where the last export's ended
        ui.ctx().animate_value_with_time(Id::unique("export"), 0.0, 0.0);
        ui.ctx().request_repaint();
    } else {
        // ffmpeg reports every quarter second: glide between reports at about that pace
        let v = ui.ctx().animate_value_with_time(Id::unique("export"), app.clip.pct as f32, 0.3);
        fill(&p, rect(r.min.x, r.min.y, r.width() * v, 6.0), 3.0, INK);
    }
    let s = if pct > 0.0 { format!("Exporting · {pct:.0}%") } else { "Exporting".into() };
    left(&p, &s, rect(r.min.x, r.min.y + 14.0, r.width() - 90.0, 20.0), bold(13.0), INK);
    if let Some((h, f, fmt, ..)) = app.clip.meta {
        // comparing sizes: the one being exported or scored, by how far the bar is
        let n = app.clip.picks.len();
        let (h, f, of) = match app.clip.picks.get(((app.clip.pct * n as f64) as usize).min(n.saturating_sub(1))) {
            Some(&(h, f)) => (h, f, format!(" · {} of {n}", ((app.clip.pct * n as f64) as usize).min(n - 1) + 1)),
            None => (h, f, String::new()),
        };
        let mut s = format!("{h}p · {} fps{of} · {}", lf::fps_str(f), lc::name(fmt));
        let enc = lc::enc_info(app.enc.as_ref(), fmt);
        if enc.is_some() {
            s.push_str(" · ");
        }
        let row = rect(r.min.x, r.min.y + 34.0, r.width() - 90.0, 18.0);
        left(&p, &s, row, text(12.5), SOFT);
        if let Some((gpu, warn, why)) = enc {
            let x = row.min.x + width(ui.ctx(), &s, text(12.5));
            let b = rect(x, row.min.y, 34.0, 18.0);
            left(&p, if gpu { "GPU" } else { "CPU" }, b, bold(12.5), if warn { rgba(0xffc46bff) } else { SOFT });
            tip(&ui.interact(b, Id::unique("encoder"), Sense::hover()), (&why, ""));
        }
    }
    if pill_at(ui, rect(r.max.x - 76.0, r.min.y + 16.0, 76.0, 36.0), "Cancel", bold(14.0), GREY, false).clicked() {
        app.exporter.cancel();
    }
}

fn finished(ui: &mut Ui, app: &mut App, x: f32, mut y: f32, iw: f32, over: f64) {
    let p = ui.painter().clone();
    fill(&p, rect(x, y, iw, 70.0), 12.0, rgba(0xffffff0d));
    let pic = rect(x + 8.0, y + 8.0, 96.0, 54.0);
    fill(&p, pic, 7.0, rgba(0x000000ff));
    if let Some(i) = &app.clip.still {
        cover(&p, i, pic, 7.0);
    }
    // dragged out, it drops a copy of the clip in a folder or another app
    let grab = ui.interact(pic, Id::unique("drag clip"), Sense::drag());
    grab.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Finished clip"));
    if grab.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    tip(&grab, ("Click and drag to copy", ""));
    if grab.drag_started() {
        app.drag_clip();
    }
    let (Some(last), Some((h, f, _, len, _))) = (app.clip.last.clone(), app.clip.meta) else { return };
    let (name, sub) = if let Some(s) = &app.clip.saved {
        (lf::base_of(s).to_string(), format!("Saved to {}", lf::base_of(lf::dir_of(s))))
    } else {
        let score = last.picked.map_or_else(String::new, |(.., v)| format!(" · VMAF {v:.0}"));
        (lf::base_of(&last.path).to_string(), format!("{h}p · {} fps · {}{score}", lf::fps_str(f), lc::len_text(len)))
    };
    left(&p, &name, rect(x + 116.0, y + 14.0, iw - 126.0, 20.0), bold(13.0), INK);
    left(&p, &sub, rect(x + 116.0, y + 35.0, iw - 126.0, 18.0), text(12.5), SOFT);
    y += 80.0;
    if over > 0.0 {
        left(&p, &format!("{} over", lf::mb_str(over)), rect(x, y - 4.0, iw, 20.0), bold(12.5), AMBER);
        y += 26.0;
    }
    let s = if app.clip.copied.is_some() { "✓ Copied" } else { "Copy" };
    let w1 = width(ui.ctx(), s, bold(14.0)) + 36.0;
    if pill_at(ui, rect(x, y, w1, 36.0), s, bold(14.0), LIGHT, false).clicked() {
        app.copy_clip();
    }
    let saved = app.clip.saved.is_some();
    let s = if saved { "Show in folder" } else { "Save as…" };
    let w2 = width(ui.ctx(), s, bold(14.0)) + 28.0;
    if pill_at(ui, rect(x + w1 + 8.0, y, w2, 36.0), s, bold(14.0), GREY, false).clicked() {
        if saved {
            app.show_clip();
        } else {
            app.save_clip();
        }
    }
    let w3 = width(ui.ctx(), "New clip", bold(14.0)) + 28.0;
    if pill_at(ui, rect(x + iw - w3, y, w3, 36.0), "New clip", bold(14.0), GREY, false).clicked() {
        app.new_clip();
    }
    let _ = Open::None;
}
