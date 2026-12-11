//! The clip panel: the range's length, the audio tracks, format, frame rate, resolution, max size, and
//! exporting.

use super::bar::cover;
use super::icons;
use super::style::*;
use super::widgets::*;
use crate::app::{App, Open};
use crate::clip::Format;
use crate::logic::{audio as la, clip as lc, format as lf};
use egui::{Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

/// Where the controls start, after their labels.
const LABEL: f32 = 88.0;

pub fn draw(ui: &mut Ui, app: &mut App) {
    let (w, h) = app.win.size;
    let (pw, most) = (410f32.min(w - 28.0), (h - 140.0).max(120.0));
    let (busy, done) = (app.clip.busy, app.clip.done && !app.clip.busy);
    let no_ff = app.no_ffmpeg();
    let has_err = no_ff || !app.clip.err.is_empty();
    let over = app.clip.meta.zip(app.clip.last.as_ref()).map_or(0.0, |(m, l)| if m.4 > 0.0 { l.size as f64 - m.4 } else { 0.0 });
    // each part's height, with 14 between parts
    let body = if busy {
        20.0 + 14.0 + 6.0 + 10.0 + 40.0
    } else if done {
        20.0 + 14.0 + 70.0 + 10.0 + 36.0 + if over > 0.0 { 26.0 } else { 0.0 }
    } else {
        20.0 + 14.0 + 54.0 + if no_ff { 0.0 } else { 54.0 + 54.0 } + if has_err { 80.0 } else { 0.0 } + 44.0
    };
    let ph = (body + 32.0f32).min(most);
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
                _ if busy || no_ff => lc::len_text(app.clip.e - app.clip.s),
                // the size Auto expects, before exporting
                _ => lc::len_size_text(app.clip.e - app.clip.s, &app.plan()),
            };
            right(&p, &rt, rect(x, y, iw, 20.0), bold(13.0), SOFT);
            if !busy && !done && !no_ff {
                let lw = width(ui.ctx(), &rt, bold(13.0));
                audio(ui, app, rect(x + iw - lw - 38.0, y - 4.0, 28.0, 28.0));
            }
            y += 34.0;
            if busy {
                exporting(ui, app, rect(x, y, iw, 60.0));
            } else if done {
                finished(ui, app, x, y, iw, over);
            } else {
                form(ui, app, x, y, iw, has_err, no_ff);
            }
        });
    });
}

/// The audio tracks' names, for a video; none for a GIF, which has no sound.
fn audio_labels(app: &App) -> Vec<String> {
    if app.fmt() == Format::Gif {
        return vec![];
    }
    let dvr = app.shadowplay();
    app.track_info().iter().enumerate().map(|(i, t)| la::track_label(i, &la::track_text(t, i, dvr).0)).collect()
}

fn form(ui: &mut Ui, app: &mut App, x: f32, mut y: f32, iw: f32, has_err: bool, no_ff: bool) {
    let p = ui.painter().clone();
    let (cx, cw) = (x + LABEL, iw - LABEL);
    left(&p, "Format", rect(x, y, LABEL, 40.0), bold(13.0), SOFT);
    let f = [
        (Format::Av1, "Best quality · Least compatible"),
        (Format::H264, "Most compatible · Lower quality"),
        (Format::Hevc, "Better quality · Less compatible"),
        (Format::Gif, "Plays anywhere · No sound"),
    ];
    let on = f.iter().position(|x| x.0 == app.fmt()).unwrap_or(0);
    let items: Vec<(String, &str)> = f.iter().map(|(f, t)| (lc::name(*f).to_string(), *t)).collect();
    if let Some(i) = segments(ui, rect(cx, y, cw, 40.0), &items, on) {
        app.set_format(f[i].0);
    }
    y += 54.0;
    let plan = app.plan();
    if !no_ff {
        left(&p, "Frame rate", rect(x, y, LABEL, 40.0), bold(13.0), SOFT);
        frame_rate(ui, app, rect(cx, y, cw, 40.0), &plan);
        y += 54.0;
        left(&p, "Resolution", rect(x, y, LABEL, 40.0), bold(13.0), SOFT);
        resolution(ui, app, rect(cx, y, cw, 40.0), &plan);
        y += 54.0;
    }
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
    max_size(ui, app, rect(x, y, iw, 44.0));
    let s = if app.clip.err.is_empty() { "Export" } else { "Try again" };
    let bw = width(ui.ctx(), s, bold(15.0)) + 44.0;
    let b = rect(x + iw - bw, y, bw, 44.0);
    if pill_at(ui, b, s, bold(15.0), LIGHT, !app.can_export()).clicked() {
        app.export();
    }
    if let Some(mb) = plan.low.filter(|_| !no_ff) {
        let c = rect(b.max.x - 15.0, b.min.y - 7.0, 22.0, 22.0);
        p.circle_filled(c.center(), 14.0, rgba(0x161616ff));
        p.circle_filled(c.center(), 11.0, AMBER);
        mid(&p, "!", c, bold(14.0), rgba(0x1a1300ff));
        let resp = ui.interact(c, Id::unique("low"), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Low quality"));
        tip(&resp, (&lc::low_text(mb, plan.h), ""));
    }
}

/// Auto, then the frame rates you can pick. Auto shows the rate it will use.
fn frame_rate(ui: &mut Ui, app: &mut App, r: Rect, plan: &lc::Plan) {
    let pin = app.plan_in();
    let fs = lc::fps_choices(pin.src.fps, plan.fmt);
    let auto_f = lc::plan(&lc::PlanIn { fps: None, ..pin }).f;
    let why = match (plan.fmt == Format::Gif, plan.mb > 0.0) {
        (true, _) => "Uses 20 fps, or the original frame rate when it's lower",
        (false, true) => {
            "Keeps the original frame rate, at most 60 fps. Uses 30 fps when the max size is too small for 720p at the original rate."
        }
        (false, false) => "Keeps the original frame rate, at most 60 fps",
    };
    let items: Vec<(String, &str)> =
        std::iter::once((format!("Auto\n{}", lf::fps_str(auto_f)), why)).chain(fs.iter().map(|f| (lf::fps_str(*f), ""))).collect();
    let on = app.clip.fps.map_or(0, |f| lc::nearest(&fs, f) + 1);
    if let Some(i) = segments(ui, r, &items, on) {
        app.set_clip_fps(if i == 0 { None } else { Some(fs[i - 1]) });
    }
}

/// Auto, then the sizes you can pick. Auto shows the size it will use. A GIF size that wouldn't fit
/// the max size is greyed out.
fn resolution(ui: &mut Ui, app: &mut App, r: Rect, plan: &lc::Plan) {
    let gif = plan.fmt == Format::Gif;
    let pin = app.plan_in();
    let hs = lc::res_options(pin.src.h, plan.fmt);
    let limited = plan.mb > 0.0;
    let auto_h = lc::plan(&lc::PlanIn { res: None, ..pin.clone() }).h;
    let auto = format!("Auto\n{auto_h}p");
    let why = match (gif, limited) {
        (false, true) => "Uses the highest resolution that looks good at this max size and frame rate",
        (true, true) => "Uses the highest resolution that fits the max size at this frame rate",
        _ => "Keeps the original resolution",
    };
    let full =
        format!("Doesn't fit {} at {} fps. Raise the max size or lower the frame rate.", lf::mb_str(plan.mb * 1e6), lf::fps_str(plan.f));
    let off: Vec<bool> = std::iter::once(false).chain(hs.iter().map(|h| gif && !lc::gif_fits(&pin, *h))).collect();
    let items: Vec<(String, &str)> = std::iter::once((auto, why))
        .chain(hs.iter().zip(&off[1..]).map(|(h, o)| (h.to_string(), if *o { full.as_str() } else { "" })))
        .collect();
    let on = app.clip.res.and_then(|h| hs.iter().position(|x| *x == h)).map_or(0, |i| i + 1);
    if let Some(i) = segments_with(ui, r, &items, on, &off) {
        app.set_clip_res(if i == 0 { None } else { Some(hs[i - 1]) });
    }
}

/// A speaker button that opens a menu of the audio tracks, crossed out when none is ticked; its
/// tooltip names the ticked ones. A GIF has no sound, and a video with no tracks has none to pick.
fn audio(ui: &mut Ui, app: &mut App, b: Rect) {
    let labels = audio_labels(app);
    if labels.is_empty() {
        return;
    }
    let sel = app.clip_tracks();
    let names: Vec<&str> = labels.iter().enumerate().filter(|(i, _)| sel.contains(i)).map(|(_, l)| l.as_str()).collect();
    let what = if names.is_empty() { "No sound".to_string() } else { format!("Audio: {}", names.join(", ")) };
    let id = Id::unique("audio menu");
    let open = egui::Popup::is_id_open(ui.ctx(), id);
    let icon = if names.is_empty() { icons::MUTED } else { icons::VOL };
    let resp = button_at(ui, b, icon, 18.0, (&what, ""), open, false);
    let (tracks, dvr) = (app.track_info(), app.shadowplay());
    egui::Popup::menu(&resp).id(id).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        for (i, t) in tracks.iter().enumerate() {
            let sub = la::track_text(t, i, dvr).1;
            let label = &labels[i];
            let w = (width(ui.ctx(), label, bold(13.5)).max(width(ui.ctx(), &sub, text(12.0))) + 52.0).max(200.0);
            let (r, row) = ui.allocate_exact_size(vec2(w, 48.0), Sense::click());
            let on = sel.contains(&i);
            row.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, label.clone()));
            let p = ui.painter();
            if row.hovered() || row.has_focus() {
                p.rect_filled(r, 8.0, rgba(0xffffff1a));
            }
            tickbox(p, rect(r.min.x + 8.0, r.center().y - 9.0, 18.0, 18.0), on);
            left(p, label, rect(r.min.x + 36.0, r.min.y + 5.0, w - 40.0, 20.0), bold(13.5), INK);
            left(p, &sub, rect(r.min.x + 36.0, r.min.y + 25.0, w - 40.0, 18.0), text(12.0), rgba(0x9a9a9aff));
            if row.clicked() {
                app.toggle_clip_track(i);
            }
        }
    });
}

/// The max size box: a number of MB, or empty for no limit.
fn max_size(ui: &mut Ui, app: &mut App, r: Rect) {
    let p = ui.painter().clone();
    left(&p, "Max size", rect(r.min.x, r.min.y, LABEL, r.height()), bold(13.0), SOFT);
    let b = rect(r.min.x + LABEL, r.min.y, 140.0, r.height());
    fill(&p, b, 10.0, rgba(0xffffff14));
    let full = !app.mb.is_empty();
    let field = rect(b.min.x + 12.0, b.min.y, if full { 64.0 } else { 110.0 }, b.height());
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
        let c = rect(b.max.x - 62.0, b.center().y - 12.0, 24.0, 24.0);
        if button_at(ui, c, icons::X, 16.0, ("No limit", ""), false, false).clicked() {
            app.mb.clear();
            app.mb_changed();
        }
        right(&p, "MB", rect(b.min.x, b.min.y, b.width() - 10.0, b.height()), bold(15.0), SOFT);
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
        let mut s = format!("{h}p · {} fps · {}", lf::fps_str(f), lc::name(fmt));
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
        (lf::base_of(&last.path).to_string(), format!("{h}p · {} fps · {}", lf::fps_str(f), lc::len_text(len)))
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
    let (saved, saving) = (app.clip.saved.is_some(), app.clip.saving);
    let s = if saving {
        "Saving…"
    } else if saved {
        "Show in folder"
    } else {
        "Save as…"
    };
    let w2 = width(ui.ctx(), s, bold(14.0)) + 28.0;
    if pill_at(ui, rect(x + w1 + 8.0, y, w2, 36.0), s, bold(14.0), GREY, saving).clicked() {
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
