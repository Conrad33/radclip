//! The title bar: the video's name, the build badge, Update available, the always on top pin, and the window buttons.

use super::icons;
use super::style::*;
use super::widgets::*;
use super::Chrome;
use crate::about::Kind;
use crate::app::{App, Req};
use egui::{pos2, vec2, Id, Rect, Role, Sense, Ui, WidgetInfo};

/// Draws the title bar at `alpha`; returns where its parts are.
pub fn draw(ui: &mut Ui, app: &mut App, alpha: f32) -> Chrome {
    let mut chrome = Chrome::default();
    ui.scope(|ui| {
        ui.set_opacity(alpha);
        let w = app.win.size.0;
        let p = ui.painter().clone();
        let mut x = w;
        if !app.win.full {
            chrome.title = Some(rect(0.0, 0.0, w, 40.0));
            for (i, name) in [(2, "Close"), (1, if app.win.maxed { "Restore" } else { "Maximize" }), (0, "Minimize")] {
                x -= 46.0;
                let r = rect(x, 0.0, 46.0, 40.0);
                let resp = ui.interact(r, Id::unique(("window", i)), Sense::click());
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
                if resp.hovered() {
                    fill(&p, r, 0.0, if i == 2 { rgba(0xc42b1cff) } else { rgba(0xffffff1f) });
                }
                let b = Rect::from_center_size(r.center(), vec2(11.0, 11.0));
                // a dark line under each light one, so they show on any picture
                for (c, k) in [(rgba(0x00000080), 3.0), (WHITE, 1.0)] {
                    let s = egui::Stroke::new(k, c);
                    let (l, t) = (b.min.x, b.min.y);
                    match i {
                        0 => {
                            p.line_segment([pos2(l + 1.0, t + 5.5), pos2(l + 10.0, t + 5.5)], s);
                        }
                        1 if app.win.maxed => {
                            p.rect_stroke(rect(l + 0.5, t + 2.5, 8.0, 8.0), 1.5, s, egui::StrokeKind::Middle);
                            p.line_segment([pos2(l + 3.5, t + 0.8), pos2(l + 10.2, t + 0.8)], s);
                            p.line_segment([pos2(l + 10.2, t + 0.8), pos2(l + 10.2, t + 7.5)], s);
                        }
                        1 => {
                            p.rect_stroke(rect(l + 0.5, t + 0.5, 10.0, 10.0), 1.5, s, egui::StrokeKind::Middle);
                        }
                        _ => {
                            p.line_segment([pos2(l + 1.0, t + 1.0), pos2(l + 10.0, t + 10.0)], s);
                            p.line_segment([pos2(l + 10.0, t + 1.0), pos2(l + 1.0, t + 10.0)], s);
                        }
                    }
                }
                if i == 1 {
                    // Windows shows its snap layouts over this one, and handles its clicks
                    chrome.max = Some(r);
                } else {
                    chrome.busy.push(r);
                }
                if resp.clicked() {
                    app.reqs.push([Req::Minimize, Req::ToggleMax, Req::Close].into_iter().nth(i).unwrap_or(Req::Minimize));
                }
            }
        }
        if app.prefs.on_top && !app.win.full {
            // shown only while on, so a click here turns it off
            x -= 46.0;
            let r = rect(x, 0.0, 46.0, 40.0);
            let name = "Turn off always on top";
            let resp = ui.interact(r, Id::unique("on top"), Sense::click());
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            if resp.hovered() {
                fill(&p, r, 0.0, rgba(0xffffff1f));
            }
            icons::paint(&p, icons::PIN, Rect::from_center_size(r.center(), vec2(18.0, 18.0)), WHITE);
            tip(&resp, (name, "T"));
            if resp.clicked() {
                app.set_on_top(false);
            }
            chrome.busy.push(r);
        }
        if app.about.upd.is_some() {
            let pw = width(ui.ctx(), "Update available", bold(12.5)) + 24.0;
            x -= pw + 8.0;
            let r = rect(x, 7.0, pw, 26.0);
            if pill_at(ui, r, "Update available", bold(12.5), (rgba(0xff1f3dff), rgba(0xff4560ff), WHITE), false).clicked() {
                app.show_about(true);
            }
            chrome.busy.push(r);
        }
        let (badge, tip_) = match app.build.kind {
            Kind::Release => (String::new(), ""),
            Kind::Pr => (format!("PR #{}", app.build.pr.unwrap_or(0)), "Open this pull request on GitHub"),
            Kind::Main => ("main".into(), "Open this commit on GitHub"),
            Kind::Dev => ("dev".into(), "Development build"),
        };
        if !badge.is_empty() {
            let pw = width(ui.ctx(), &badge, bold(12.0)) + 18.0;
            x -= pw + 8.0;
            let r = rect(x, 9.0, pw, 22.0);
            let resp = ui.interact(r, Id::unique("build badge"), Sense::click());
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip_));
            fill(&p, r, 11.0, if resp.hovered() { rgba(0xffffff1f) } else { rgba(0x00000040) });
            stroke(&p, r, 11.0, rgba(0xffffff59), 1.0);
            mid(&p, &badge, r, bold(12.0), rgba(0xddddddff));
            tip(&resp, (tip_, ""));
            if resp.clicked() {
                match app.build.kind {
                    Kind::Pr => app.external("pr"),
                    Kind::Main => app.external("commit"),
                    _ => {}
                }
            }
            chrome.busy.push(r);
        }
        if let Some(n) = app.cur().map(|f| f.name.clone()) {
            // light text on any picture: a soft dark copy behind it
            let r = rect(22.0, 0.0, (x - 40.0).max(10.0), 40.0);
            left(&p, &n, r.translate(vec2(0.0, 1.0)), text(16.0), rgba(0x00000099));
            left(&p, &n, r, text(16.0), INK);
        }
    });
    chrome
}
