//! The clip panel: the range's length, the audio tracks, what kind of clip (video, GIF, or the sound
//! alone), the Output box (Auto, or the codec, file type, resolution, and frame rate under Custom),
//! max size, and exporting. An audio file's clips are sound only: M4A or MP3.

use super::bar::cover;
use super::icons;
use super::style::*;
use super::widgets::*;
use crate::app::{App, Open};
use crate::clip::{Container, Format};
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
    let over =
        app.clip.meta.as_ref().zip(app.clip.last.as_ref()).map_or(0.0, |(m, l)| if m.limit > 0.0 { l.size as f64 - m.limit } else { 0.0 });
    // each part's height, with 14 between parts
    let body = if busy {
        20.0 + 14.0 + 6.0 + 10.0 + 40.0
    } else if done {
        20.0 + 14.0 + 70.0 + 10.0 + 36.0 + if over > 0.0 { 26.0 } else { 0.0 }
    } else {
        20.0 + 10.0 + middle_h(app, no_ff) + if has_err { 76.0 } else { 0.0 } + 40.0
    };
    let ph = (body + 28.0f32).min(most);
    let r = rect(w - 14.0 - pw, h - 112.0 - ph, pw, ph);
    panel(ui.painter(), r, 18.0, PANEL);
    block(ui, r, "clip");
    ui.scope_builder(egui::UiBuilder::new().max_rect(r).id_salt("clip panel"), |ui| {
        egui::ScrollArea::vertical().max_height(ph).auto_shrink(false).show(ui, |ui| {
            let (all, _) = ui.allocate_exact_size(vec2(pw, body + 28.0), Sense::hover());
            let (x, iw) = (all.min.x + 14.0, pw - 28.0);
            let mut y = all.min.y + 14.0;
            let p = ui.painter().clone();
            left(&p, if done { "Done" } else { "Clip" }, rect(x, y, iw, 20.0), bold(15.0), INK);
            let rt = match &app.clip.last {
                Some(l) if done => lf::mb_str(l.size as f64),
                _ => lc::len_text(app.clip.e - app.clip.s),
            };
            right(&p, &rt, rect(x, y, iw, 20.0), bold(13.0), SOFT);
            if !busy && !done && !no_ff {
                let lw = width(ui.ctx(), &rt, bold(13.0));
                audio(ui, app, rect(x + iw - lw - 38.0, y - 4.0, 28.0, 28.0));
            }
            y += if busy || done { 34.0 } else { 30.0 };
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
    let fmt = app.fmt();
    // an audio file's clips are only ever sound, so it has no Format row
    if !app.audio_only() {
        left(&p, "Format", rect(x, y, LABEL, 40.0), bold(13.0), SOFT);
        let mut f = vec![(app.video_fmt(), "Video", "Picture and sound"), (Format::Gif, "GIF", "Plays anywhere · No sound")];
        // a video with no sound has no sound to clip
        if app.n_tracks() > 0 {
            f.push((app.sound_fmt(), "Audio", "Sound only · No picture"));
        }
        let on = if fmt.is_audio() { 2 } else { usize::from(fmt == Format::Gif) };
        let items: Vec<(String, &str)> = f.iter().map(|(_, n, t)| ((*n).to_string(), *t)).collect();
        if let Some(i) = segments(ui, rect(cx, y, cw, 40.0), &items, on) {
            app.set_format(f[i].0);
        }
        y += 50.0;
    }
    let plan = app.plan();
    if !no_ff {
        y += output(ui, app, x, y, cw, &plan) + 10.0;
    }
    if has_err {
        let b = rect(x, y, iw, 66.0);
        fill(&p, b, 12.0, rgba(0xff6b6b14));
        stroke(&p, b, 12.0, rgba(0xff6b6b40), 1.0);
        let (a, c) = if no_ff {
            ("Can't export", "ffmpeg.exe isn't in the RadPlayer folder".to_string())
        } else {
            ("Export failed", app.clip.err.clone())
        };
        para(&p, a, pos2(x + 14.0, y + 8.0), iw - 28.0, bold(20.0), rgba(0xff8a80ff), 1, 0.0);
        para(&p, &c, pos2(x + 14.0, y + 38.0), iw - 28.0, text(12.5), rgba(0xe0b4b0ff), 1, 0.0);
        y += 76.0;
    }
    max_size(ui, app, rect(x, y, iw, 40.0));
    let s = if app.clip.err.is_empty() { "Export" } else { "Try again" };
    let bw = width(ui.ctx(), s, bold(15.0)) + 44.0;
    let b = rect(x + iw - bw, y, bw, 40.0);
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

/// What goes between the top line and the max size: the Format row (not for an audio file) and the
/// Output box.
fn middle_h(app: &App, no_ff: bool) -> f32 {
    let format = if app.audio_only() { 0.0 } else { 50.0 };
    format + if no_ff { 0.0 } else { output_h(app) + 10.0 }
}

/// The Output box: Auto, showing what it will make (codec, file type, and what Auto picked), with a
/// tooltip of how Auto picks. Clicked, it opens: a video's codec, file type, resolution, and frame
/// rate (Custom), a GIF's frame rate, or a sound clip's file type. Clicked again, it closes, and
/// resolution and frame rate go back to Auto.
fn output(ui: &mut Ui, app: &mut App, x: f32, y: f32, cw: f32, plan: &lc::Plan) -> f32 {
    let p = ui.painter().clone();
    let open = app.clip.more;
    let (gif, sound) = (plan.fmt == Format::Gif, plan.fmt.is_audio());
    let measuring = app.gif_measuring();
    let cx = x + LABEL;
    let h = output_h(app);
    left(&p, "Output", rect(x, y, LABEL, 40.0), bold(13.0), SOFT);
    fill(&p, rect(cx, y, cw, h), 12.0, rgba(0xffffff14));
    let head = rect(cx, y, cw, 40.0);
    // a sound clip's bitrate is always worked out from the max size
    let mode = if open && !sound { "Custom" } else { "Auto" };
    let resp = hit(ui, head, "output", Role::Button, &format!("Output: {mode}"), None);
    if resp.hovered() {
        fill(&p, head, 12.0, rgba(0xffffff0a));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    focus_ring(&p, &resp);
    left(&p, mode, rect(cx + 12.0, y, 80.0, 40.0), bold(13.0), INK);
    chevron(&p, pos2(head.max.x - 18.0, head.center().y), open);
    let grey = rgba(0x9a9a9aff);
    if measuring {
        // a GIF's height isn't known until the test GIF is done
        let s = "Measuring";
        let tw = width(ui.ctx(), s, text(13.0));
        right(&p, s, rect(cx, y, cw - 34.0, 40.0), text(13.0), grey);
        spin(ui, pos2(head.max.x - 34.0 - tw - 12.0, head.center().y));
    } else if !open || sound {
        let shape = lc::shape_text(plan.fmt, plan.h, plan.f, plan.audio_kbps);
        let out = lc::output_text(plan.fmt, plan.file);
        let s = if out.is_empty() { shape } else { format!("{out} · {shape}") };
        let tw = width(ui.ctx(), &s, text(13.0));
        right(&p, &s, rect(cx, y, cw - 34.0, 40.0), text(13.0), grey);
        // what it will make, for screen readers (the box's name says Auto or Custom)
        let said = ui.interact(rect(head.max.x - 34.0 - tw, y + 10.0, tw, 20.0), Id::unique("output text"), Sense::hover());
        said.widget_info(move || WidgetInfo::labeled(Role::Label, true, s.clone()));
        // only over the word Auto, so the tooltip doesn't cover the panel while you reach for the box
        let word = rect(cx + 12.0, y + 8.0, width(ui.ctx(), mode, bold(13.0)), 24.0).expand(4.0);
        let over = resp.hover_pos().is_some_and(|at| word.contains(at));
        if let Some(bar) = lc::auto_bar(&app.plan_in(), plan).filter(|_| over || resp.has_focus()) {
            auto_tip(&resp, &bar);
        }
    }
    if resp.clicked() {
        app.set_custom(!open);
    }
    if !open {
        return h;
    }
    let row = |k: f32| rect(cx, y + 50.0 * k, cw, 40.0);
    let label = |s: &str, k: f32| left(&p, s, rect(x, y + 50.0 * k, LABEL, 40.0), bold(13.0), SOFT);
    if gif {
        left(&p, "Frame rate", rect(x, y + 54.0, LABEL, 44.0), bold(13.0), SOFT);
        gif_rates(ui, app, rect(cx, y + 50.0, cw, 52.0));
    } else if sound {
        label("File type", 1.0);
        let f = [(Format::M4a, "Good quality · Very compatible"), (Format::Mp3, "Plays anywhere · Lower quality")];
        pick(ui, row(1.0), &f, plan.fmt, lc::name, App::set_format, app);
    } else {
        label("Codec", 1.0);
        let f = [
            (Format::Av1, "Best quality · Least compatible"),
            (Format::H264, "Most compatible · Lower quality"),
            (Format::Hevc, "Better quality · Less compatible"),
        ];
        pick(ui, row(1.0), &f, plan.fmt, lc::name, App::set_format, app);
        label("File type", 2.0);
        let f = [(Container::Mp4, "Plays almost anywhere"), (Container::Mkv, "Plays in fewer apps and websites")];
        pick(ui, row(2.0), &f, plan.file, lc::file_name, App::set_container, app);
        label("Resolution", 3.0);
        label("Frame rate", 4.0);
        custom_rows(ui, app, row(3.0), row(4.0), plan);
    }
    h
}

/// One row of choices in the Output box, each with its tooltip, `on` lit.
fn pick<T: Copy + PartialEq>(
    ui: &mut Ui,
    r: Rect,
    f: &[(T, &str)],
    on: T,
    name: impl Fn(T) -> &'static str,
    set: impl Fn(&mut App, T),
    app: &mut App,
) {
    let at = f.iter().position(|x| x.0 == on).unwrap_or(0);
    let items: Vec<(String, &str)> = f.iter().map(|(v, t)| (name(*v).to_string(), *t)).collect();
    if let Some(i) = segments_bare(ui, r, &items, at, &[]) {
        set(app, f[i].0);
    }
}

/// The Output box's height: one line closed, or the rows under it open.
fn output_h(app: &App) -> f32 {
    let f = app.fmt();
    match (app.clip.more, f == Format::Gif, f.is_audio()) {
        (false, ..) => 40.0,
        (true, true, _) => 102.0,
        (true, _, true) => 90.0,
        (true, ..) => 240.0,
    }
}

/// A GIF's Custom: the frame rates, each with the height it gets, the largest that fits.
fn gif_rates(ui: &mut Ui, app: &mut App, r: Rect) {
    let pin = app.plan_in();
    let fs = lc::fps_choices(pin.src.fps, Format::Gif);
    let Some(f) = app.clip.fps else { return };
    let measuring = app.gif_measuring();
    let items: Vec<(String, &str)> = fs
        .iter()
        .map(|f| {
            let h = if measuring { "…".to_string() } else { format!("{}p", lc::gif_height(&pin, *f)) };
            (format!("{} fps\n{h}", lf::fps_str(*f)), "")
        })
        .collect();
    if let Some(i) = segments_bare(ui, r, &items, lc::nearest(&fs, f), &[]) {
        app.set_clip_fps(fs[i]);
    }
}

/// Custom's rows. For a GIF, a size or rate that wouldn't fit the max size is greyed out.
fn custom_rows(ui: &mut Ui, app: &mut App, res_r: Rect, fps_r: Rect, plan: &lc::Plan) {
    let pin = app.plan_in();
    let gif = plan.fmt == Format::Gif;
    let (hs, fs) = (lc::res_options(pin.src.h, plan.fmt), lc::fps_choices(pin.src.fps, plan.fmt));
    let (Some(h), Some(f)) = (app.clip.res, app.clip.fps) else { return };
    let mb = lf::mb_str(plan.mb * 1e6);
    let no_res = format!("Doesn't fit {mb} at {} fps. Raise the max size or lower the frame rate.", lf::fps_str(f));
    let off: Vec<bool> = hs.iter().map(|h| gif && !lc::gif_fits(&pin, *h, f)).collect();
    let items: Vec<(String, &str)> = hs.iter().zip(&off).map(|(h, o)| (format!("{h}p"), if *o { no_res.as_str() } else { "" })).collect();
    let on = hs.iter().position(|x| *x == h).unwrap_or(0);
    if let Some(i) = segments_bare(ui, res_r, &items, on, &off) {
        app.set_clip_res(hs[i]);
    }
    let least = hs[hs.len() - 1];
    let no_fps = format!("Doesn't fit {mb} even at {least}p. Raise the max size.");
    let off: Vec<bool> = fs.iter().map(|f| gif && !lc::gif_fits(&pin, least, *f)).collect();
    let items: Vec<(String, &str)> =
        fs.iter().zip(&off).map(|(f, o)| (format!("{} fps", lf::fps_str(*f)), if *o { no_fps.as_str() } else { "" })).collect();
    if let Some(i) = segments_bare(ui, fps_r, &items, lc::nearest(&fs, f), &off) {
        app.set_clip_fps(fs[i]);
    }
}

/// A chevron pointing down, or up when `open`.
fn chevron(p: &egui::Painter, c: egui::Pos2, open: bool) {
    let k = if open { -1.0 } else { 1.0 };
    let pts = vec![c + vec2(-4.5, -2.25 * k), c + vec2(0.0, 2.25 * k), c + vec2(4.5, -2.25 * k)];
    p.add(egui::Shape::line(pts, egui::Stroke::new(1.5, SOFT)));
}

/// A small spinner centred on `c`.
fn spin(ui: &Ui, c: egui::Pos2) {
    let p = ui.painter();
    let t = ui.input(|i| i.time) as f32;
    p.circle_stroke(c, 6.0, egui::Stroke::new(1.5, rgba(0xffffff26)));
    let start = t / 0.9 * std::f32::consts::TAU;
    let pts: Vec<_> =
        (0..=12).map(|i| start + i as f32 / 12.0 * std::f32::consts::FRAC_PI_2).map(|a| c + 6.0 * vec2(a.cos(), a.sin())).collect();
    p.add(egui::Shape::line(pts, egui::Stroke::new(1.5, rgba(0xffffffcc))));
    ui.ctx().request_repaint();
}

/// The bar's colours, from the lowest step up.
const STEPS: [u32; 7] = [0x6b4a14ff, 0x3d4b59ff, 0x3b5f80ff, 0x3e7fbfff, 0x3ea6ffff, 0x5cb4ffff, 0x7cc0ffff];
const GIF_STEPS: [u32; 4] = [0x3b5f80ff, 0x3ea6ffff, 0x5cb4ffff, 0x7cc0ffff];

/// The colour of step `k` of `n`: the top steps get the bright ones, and a video's lowest the amber.
fn step_colour(k: usize, n: usize, gif: bool) -> egui::Color32 {
    if gif {
        return rgba(GIF_STEPS[(GIF_STEPS.len() + k).saturating_sub(n).min(GIF_STEPS.len() - 1)]);
    }
    // five steps take the amber, grey, two blues and the light blue
    const FIVE: [usize; 5] = [0, 1, 2, 4, 6];
    let i = if n == 5 { FIVE[k] } else { (STEPS.len() + k).saturating_sub(n).min(STEPS.len() - 1) };
    rgba(STEPS[i])
}

/// Where `at` kbps goes along steps from `from`, 0 to 1: each step takes the same width, and within
/// one, kbps run on a log scale.
fn bar_pos(from: &[f64], at: f64) -> f32 {
    let n = from.len();
    let k = from.iter().rposition(|f| at >= *f).unwrap_or(0);
    let lo = if k == 0 { from.get(1).map_or(at, |x| x / 2.0) } else { from[k] };
    let hi = from.get(k + 1).copied().unwrap_or(from[k].max(1.0) * 2.0);
    let t = if hi > lo && lo > 0.0 { ((at.max(lo).ln() - lo.ln()) / (hi.ln() - lo.ln())).clamp(0.0, 1.0) } else { 0.5 };
    ((k as f64 + t) / n as f64) as f32
}

/// Auto's tooltip: what it aims at, then its steps along a bar, with where this clip is.
fn auto_tip(resp: &egui::Response, bar: &lc::Bar) {
    let mut t = egui::Tooltip::for_enabled(resp);
    let frame = egui::Frame::new()
        .fill(rgba(0x3a3a3aff))
        .stroke(egui::Stroke::new(1.0, rgba(0xffffff14)))
        .corner_radius(8)
        .inner_margin(egui::Margin { left: 14, right: 14, top: 10, bottom: 12 })
        .shadow(egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: egui::Color32::from_black_alpha(0x60) });
    t.popup = t.popup.align(egui::RectAlign::TOP).align_alternatives(&[egui::RectAlign::BOTTOM]).gap(10.0).frame(frame);
    let gif = bar.text[0].contains("GIF");
    t.show(|ui| {
        let w = 316.0;
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 10.0;
        let mut job = egui::text::LayoutJob::default();
        for (k, s) in bar.text.iter().enumerate() {
            let f = egui::TextFormat {
                font_id: if k == 1 { bold(13.0) } else { text(13.0) },
                color: if k == 1 { WHITE } else { INK },
                line_height: Some(18.0),
                ..Default::default()
            };
            job.append(s, 0.0, f);
        }
        job.wrap.max_width = w;
        ui.add(egui::Label::new(job).wrap());
        let (r, _) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
        let p = ui.painter();
        let n = bar.steps.len().max(1);
        let sw = (w - 2.0 * (n as f32 - 1.0)) / n as f32;
        let from: Vec<f64> = bar.steps.iter().map(|s| s.2).collect();
        let by = r.min.y + 16.0;
        for (k, (a, b, _)) in bar.steps.iter().enumerate() {
            let sx = r.min.x + k as f32 * (sw + 2.0);
            let round = egui::CornerRadius {
                nw: if k == 0 { 4 } else { 0 },
                sw: if k == 0 { 4 } else { 0 },
                ne: if k + 1 == n { 4 } else { 0 },
                se: if k + 1 == n { 4 } else { 0 },
            };
            p.rect_filled(rect(sx, by, sw, 14.0), round, step_colour(k, n, gif));
            let (font, ink) = if k == bar.on { (bold(11.5), WHITE) } else { (text(11.5), rgba(0xd6d6d6ff)) };
            left(p, a, rect(sx, by + 24.0, sw, 15.0), font.clone(), ink);
            if !b.is_empty() {
                left(p, b, rect(sx, by + 39.0, sw, 15.0), font, ink);
            }
            if k > 0 {
                let mut s = lf::thousands(bar.steps[k].2.round() as usize);
                if k + 1 == n {
                    s.push_str(" kbps");
                }
                let tw = width(ui.ctx(), &s, text(11.0));
                let tx = (sx - 1.0 - tw / 2.0).clamp(r.min.x, r.max.x - tw);
                left(p, &s, rect(tx, r.min.y, tw + 2.0, 14.0), text(11.0), SOFT);
            }
        }
        let mx = r.min.x + bar_pos(&from, bar.at) * w;
        p.rect_filled(rect(mx - 1.0, by - 5.0, 2.0, 24.0), 1.0, WHITE);
    });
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
    if let Some(m) = &app.clip.meta {
        let mut s = m.what.clone();
        let enc = lc::enc_info(app.enc.as_ref(), m.fmt);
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
        app.cancel_export();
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
    let (Some(last), Some(m)) = (app.clip.last.clone(), app.clip.meta.clone()) else { return };
    let (name, sub) = if let Some(s) = &app.clip.saved {
        (lf::base_of(s).to_string(), format!("Saved to {}", lf::base_of(lf::dir_of(s))))
    } else {
        (lf::base_of(&last.path).to_string(), format!("{} · {}", m.shape, lc::len_text(m.len)))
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
