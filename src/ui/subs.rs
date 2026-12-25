//! The subtitles over the video, looking as YouTube's do: each line in its own dark box, in the middle
//! near the bottom, and above the controls while they show.

use super::style::*;
use super::widgets::*;
use crate::app::App;
use crate::logic::{player as lp, subs as ls};
use egui::text::LayoutJob;
use egui::{Align, Color32, Ui, pos2, vec2};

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
    // the clip's times are over the seek bar
    let bar = if app.clip_range().is_some() { 120.0 } else { 98.0 };
    let mut y = (top as f32 + vh * 0.95).min(h - bar * shown);
    let p = ui.painter();
    // from the last up, so each sits on the one after it
    for s in app.subs.shown.iter().rev() {
        let mut job = LayoutJob::simple(s.clone(), text(size), ink, vw * 0.8);
        job.halign = Align::Center;
        let g = p.ctx().fonts_mut(|f| f.layout_job(job));
        y -= g.size().y;
        let at = pos2(w / 2.0, y);
        for row in &g.rows {
            fill(p, row.rect().translate(at.to_vec2()).expand2(vec2(size * 0.25, 0.0)), 0.0, back);
        }
        p.galley(at, g, ink);
    }
}
