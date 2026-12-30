//! The Video info panel: the video's details, its audio tracks, the file, and the frame counter.

use super::icons;
use super::style::*;
use super::widgets::*;
use crate::app::{App, Open};
use crate::logic::{frames as lfr, info as li};
use egui::{Ui, vec2};
use std::time::Duration;

pub fn draw(ui: &mut Ui, app: &mut App) {
    let (w, h) = app.win.size;
    let pw = 400f32.min(w - 28.0);
    let iw = pw - 32.0;
    let Some(f) = app.cur().cloned() else {
        let r = rect(w - 14.0 - pw, h - 112.0 - 90.0, pw, 90.0);
        panel(ui.painter(), r, 16.0, rgba(0x141414db));
        block(ui, r, "info");
        left(ui.painter(), "No video open", rect(r.min.x + 16.0, r.min.y + 46.0, iw, 20.0), text(12.0), MUTE);
        return;
    };
    let p = app.info.probe.clone();
    let v = p.iter().flat_map(|p| &p.tracks).find(|t| t.kind == "Video");
    let drawn = if app.recording() { app.track_info() } else { vec![] };
    let audio: Vec<_> = p.iter().flat_map(|p| &p.tracks).filter(|t| t.kind == "Audio").chain(&drawn).collect();
    let m = app.media.clone();
    let m = m.as_ref();
    let tiles = li::tiles(&li::Tiles {
        // an audio file's still isn't a video
        height: v.and_then(|v| v.height).unwrap_or_else(|| m.filter(|m| m.video && !app.recording()).map_or(0, |m| u64::from(m.size.1))),
        fps: v.and_then(|v| v.fps).or(m.map(|m| m.fps)).unwrap_or(0.0),
        codec: v.map(|v| v.codec.as_str()),
        dur: m.map(|m| m.duration).or(p.as_ref().and_then(|p| p.duration)).unwrap_or(0.0),
        file_size: f.size,
        container: li::container_name(p.as_ref().map_or("", |p| &p.container), &f.name),
        ft: app.info.times.as_deref(),
    });
    let muxer = p.as_ref().and_then(|p| p.app.as_deref()).map(li::muxed_by).filter(|a| !a.is_empty());
    let state = match (&p, app.info.probe_err) {
        (Some(_), _) => String::new(),
        (None, true) => " · couldn't read details".into(),
        (None, false) => " · reading…".into(),
    };
    let file =
        format!("{}\nModified {}{}{state}", f.path, when(f.mtime, true), muxer.map_or_else(String::new, |a| format!(" · muxed by {a}")));
    let fh = para_height(ui.ctx(), &file, iw, text(12.0), 6, 1.5);
    let ah = if audio.is_empty() { 0.0 } else { 22.0 + audio.len() as f32 * 38.0 - 6.0 + 12.0 };
    let body = 124.0 + 12.0 + ah + fh + 12.0 + 28.0 + 14.0;
    // the title, then the body in a view that scrolls only when the window is too short for it
    let ph = (52.0 + body).min(h - 140.0);
    let r = rect(w - 14.0 - pw, h - 112.0 - ph, pw, ph);
    panel(ui.painter(), r, 16.0, rgba(0x141414db));
    block(ui, r, "info");
    let x = r.min.x + 16.0;
    left(ui.painter(), "Info", rect(x, r.min.y + 8.0, 100.0, 36.0), bold(15.0), INK);
    if button_at(ui, rect(r.max.x - 42.0, r.min.y + 8.0, 36.0, 36.0), icons::X, 20.0, ("Close", "I"), false, false).clicked() {
        app.show(Open::None);
    }
    let view = rect(r.min.x, r.min.y + 46.0, pw, ph - 50.0);
    ui.scope_builder(egui::UiBuilder::new().max_rect(view).id_salt("info panel"), |ui| {
        egui::ScrollArea::vertical().max_height(view.height()).auto_shrink(false).show(ui, |ui| {
            let (all, _) = ui.allocate_exact_size(vec2(pw, body), egui::Sense::hover());
            let p = ui.painter().clone();
            let mut y = all.min.y + 4.0;
            let tw = (iw - 16.0) / 3.0;
            for (i, (big, small)) in tiles.iter().enumerate() {
                let b = rect(x + (i % 3) as f32 * (tw + 8.0), y + (i / 3) as f32 * 66.0, tw, 58.0);
                fill(&p, b, 10.0, rgba(0xffffff12));
                left(&p, big, rect(b.min.x + 12.0, b.min.y + 8.0, tw - 20.0, 24.0), bold(17.0), INK);
                left(&p, small, rect(b.min.x + 12.0, b.min.y + 34.0, tw - 16.0, 16.0), text(11.5), MUTE);
            }
            y += 136.0;
            if !audio.is_empty() {
                left(&p, "Audio tracks", rect(x, y, iw, 16.0), bold(11.5), MUTE);
                y += 22.0;
                for (i, t) in audio.iter().enumerate() {
                    let b = rect(x, y, iw, 32.0);
                    fill(&p, b, 8.0, rgba(0xffffff0d));
                    let (name, d) = li::audio_row(t, i);
                    let dw = width(ui.ctx(), &d, text(13.0));
                    left(&p, &(i + 1).to_string(), rect(b.min.x + 10.0, y, 16.0, 32.0), text(13.0), MUTE);
                    left(&p, &name, rect(b.min.x + 36.0, y, iw - dw - 56.0, 32.0), bold(13.0), INK);
                    right(&p, &d, rect(b.min.x, y, iw - 10.0, 32.0), text(13.0), MUTE);
                    y += 38.0;
                }
                y += 6.0;
            }
            // the path can be selected and copied
            let label = egui::Label::new(egui::RichText::new(&file).font(text(12.0)).color(MUTE).line_height(Some(18.0)));
            let at = egui::UiBuilder::new().max_rect(rect(x, y, iw, fh)).layout(egui::Layout::top_down(egui::Align::Min));
            ui.scope_builder(at, |ui| ui.add(label.wrap().selectable(true)));
            y += fh + 12.0;
            fill(&p, rect(x, y, iw, 1.0), 0.0, rgba(0xffffff1a));
            if app.recording() {
                return;
            }
            // only an exact count from the file's own frame list is shown
            let s = match (&app.info.times, app.info.counting) {
                (Some(t), _) => li::counter(lfr::frame_at(t, app.shown_t() - m.map_or(0.0, |m| m.first)), t.len()),
                (None, true) => {
                    ui.ctx().request_repaint_after(Duration::from_millis(400));
                    let n = (ui.input(|i| i.time) / 0.4) as usize % 4;
                    format!("Counting frames{}", ["", ".", "..", "..."][n])
                }
                (None, false) => "Couldn't count frames".into(),
            };
            left(&p, &s, rect(x, y + 8.0, iw, 20.0), text(12.5), INK);
        });
    });
}

/// A file's date in the user's format: "Dec 8, 11:41 AM", with the year for `full`.
pub fn when(ms: f64, full: bool) -> String {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::Globalization::{ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    use windows::core::w;
    let t = ((ms + 11_644_473_600_000.0) * 1e4) as u64;
    let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let (mut d, mut c) = ([0u16; 64], [0u16; 64]);
    // SAFETY: every pointer is a live local; the buffers' sizes go with them.
    unsafe {
        let _ = FileTimeToSystemTime(&raw const f, &raw mut u);
        let _ = SystemTimeToTzSpecificLocalTime(None, &raw const u, &raw mut l);
        let day = if full { w!("MMM d, yyyy") } else { w!("MMM d") };
        let a = GetDateFormatEx(None, ENUM_DATE_FORMATS_FLAGS(0), Some(&raw const l), day, Some(&mut d), None);
        let b = GetTimeFormatEx(None, TIME_NOSECONDS, Some(&raw const l), None, Some(&mut c));
        let s = |x: &[u16], n: i32| String::from_utf16_lossy(&x[..(n - 1).max(0) as usize]);
        format!("{}, {}", s(&d, a), s(&c, b))
    }
}
