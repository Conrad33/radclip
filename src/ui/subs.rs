//! The subtitles over the video, looking as YouTube's do: each line in its own dark box, in the middle
//! near the bottom, and above the controls while they show, with its options.

use super::style::*;
use super::widgets::*;
use crate::app::App;
use crate::logic::{player as lp, subs as ls};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, FontId, Rect, Ui, Vec2, pos2, vec2};

/// `shown` is how far the controls have faded in.
pub fn draw(ui: &mut Ui, app: &App, shown: f32) {
    let Some((mw, mh)) = app.media.as_ref().map(|m| m.size).filter(|s| s.0 > 0 && s.1 > 0) else { return };
    if app.subs.shown.is_empty() || app.error {
        return;
    }
    let (w, h) = app.win.size;
    // where the video is in the window
    let (_, top, vw, vh) = lp::fit_box(f64::from(mw), f64::from(mh), w as u32, h as u32);
    let (vw, vh) = (vw as f32, vh as f32);
    let look = &app.prefs.sub_look;
    let colour = |what: usize, opacity: usize| {
        let [_, r, g, b] = ls::value(look, what).to_be_bytes();
        Color32::from_rgba_unmultiplied(r, g, b, (ls::value(look, opacity) * 255 / 100) as u8)
    };
    let (ink, back) = (colour(ls::COLOUR, ls::OPACITY), colour(ls::BACK_COLOUR, ls::BACK_OPACITY));
    let size = ls::font_size(vw, vh, ls::value(look, ls::SIZE));
    let family = ls::value(look, ls::FAMILY);
    let font = match ls::font_file(family) {
        Some(file) => other(ui.ctx(), file, app.subs.fonts.iter().find(|f| f.0 == file).and_then(|f| f.1), size),
        None if family == ls::MONO_SANS => code(size),
        None => text(size),
    };
    // the clip's times are over the seek bar
    let bar = if app.clip_range().is_some() { 120.0 } else { 98.0 };
    let mut y = (top as f32 + vh * 0.95).min(h - bar * shown);
    let p = ui.painter();
    let (mut lines, mut boxes) = (vec![], vec![]);
    // from the last up, so each sits on the one after it
    for s in app.subs.shown.iter().rev() {
        let mut job = if family == ls::SMALL_CAPS {
            small_caps(s, &font, ink, p.ctx().fonts_mut(|f| f.row_height(&font)))
        } else {
            LayoutJob::simple(s.clone(), font.clone(), ink, f32::INFINITY)
        };
        job.wrap.max_width = vw * 0.8;
        job.halign = Align::Center;
        let g = p.ctx().fonts_mut(|f| f.layout_job(job));
        y -= g.size().y;
        let at = pos2(w / 2.0, y);
        boxes.extend(g.rows.iter().map(|row| row.rect().translate(at.to_vec2()).expand2(vec2(size * 0.25, 0.0))));
        lines.push((at, g));
    }
    let window = boxes.iter().fold(Rect::NOTHING, |all, b| all.union(*b));
    fill(p, window.expand(size * 0.25), 0.0, colour(ls::WINDOW_COLOUR, ls::WINDOW_OPACITY));
    for b in boxes {
        fill(p, b, 0.0, back);
    }
    let edge = edge(ls::value(look, ls::EDGE), (size / 32.0).max(1.0));
    for (at, g) in lines {
        for (by, grey, alpha) in &edge {
            let c = Color32::from_gray(*grey).gamma_multiply(alpha * f32::from(ink.a()) / 255.0);
            p.galley_with_override_text_color(at + *by, g.clone(), c);
        }
        p.galley(at, g, ink);
    }
}

/// Small letters as capitals of a smaller size, on the same baseline. `row` is the font's line height.
fn small_caps(s: &str, font: &FontId, ink: Color32, row: f32) -> LayoutJob {
    let big = TextFormat { font_id: font.clone(), color: ink, ..Default::default() };
    let small = TextFormat {
        font_id: FontId::new(font.size * 0.8, font.family.clone()),
        // puts Segoe UI's baseline, 81% down a line, where the big letters have theirs
        line_height: Some(row * 0.876),
        valign: Align::BOTTOM,
        ..big.clone()
    };
    let mut job = LayoutJob::default();
    for part in s.chars().collect::<Vec<_>>().chunk_by(|a, b| a.is_lowercase() == b.is_lowercase()) {
        if part[0].is_lowercase() {
            job.append(&part.iter().flat_map(|c| c.to_uppercase()).collect::<String>(), 0.0, small.clone());
        } else {
            job.append(&part.iter().collect::<String>(), 0.0, big.clone());
        }
    }
    job
}

/// The copies of the text under it that make an edge style: how far off, how light and how solid.
/// `e` is the edge's size.
fn edge(style: u32, e: f32) -> Vec<(Vec2, u8, f32)> {
    let ring = |r: f32| (0..8).map(move |i| Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4) * r);
    let (dark, light) = (0x22, 0xcc);
    match style {
        // soft, as a blur would be
        ls::DROP_SHADOW => {
            let by = Vec2::splat(2.0 * e);
            let soft = ring(2.0 * e).map(|v| (by + v, dark, 0.12)).chain(ring(e).map(|v| (by + v, dark, 0.25)));
            soft.chain([(by, dark, 1.0)]).collect()
        }
        ls::RAISED => [3.0, 2.0, 1.0].map(|n| (Vec2::splat(n * e), dark, 1.0)).to_vec(),
        ls::DEPRESSED => vec![(Vec2::splat(e), light, 1.0), (Vec2::splat(-e), dark, 1.0)],
        ls::OUTLINE => ring(1.5 * e).map(|v| (v, dark, 1.0)).collect(),
        _ => vec![],
    }
}
