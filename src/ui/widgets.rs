//! The pieces the interface is built from: glass panels, round icon buttons, pills, switches.

use super::icons::{self, Icon};
use super::style::*;
use egui::epaint::{RectShape, Shadow};
use egui::{
    Color32, CornerRadius, Id, Painter, Rect, RectAlign, Response, Role, Sense, Shape, Stroke, StrokeKind, TextureId, Ui, WidgetInfo, pos2,
    vec2,
};

/// A tooltip and the key that does the same.
pub type Tip<'a> = (&'a str, &'static str);
pub const NO_TIP: Tip<'static> = ("", "");

/// A rectangle from its top left corner and size, the way the layout is written.
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// The blurred copy of the video, which window.rs hands the renderer each frame panels are open.
pub const BLUR: TextureId = TextureId::User(1);

fn radius(r: f32) -> CornerRadius {
    CornerRadius::same(r.clamp(0.0, 255.0).round() as u8)
}

pub fn shadow(p: &Painter, r: Rect, rad: f32) {
    p.add(Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(0x50) }.as_shape(r, radius(rad)));
}

/// A frosted panel: the blurred video under a tint, with a faint edge.
pub fn glass(p: &Painter, r: Rect, rad: f32, tint: Color32) {
    p.add(glass_shape(p, r, rad, tint));
}

/// What `glass` draws, for a panel whose size is known only after what's on it.
pub fn glass_shape(p: &Painter, r: Rect, rad: f32, tint: Color32) -> Shape {
    let mut v = Vec::with_capacity(3);
    let rad = radius(rad.min(r.height() / 2.0).min(r.width() / 2.0));
    if p.ctx().data(|d| d.get_temp::<bool>(Id::unique("blur"))).unwrap_or(false) {
        let s = p.ctx().content_rect();
        let uv = Rect::from_min_max(pos2(r.min.x / s.width(), r.min.y / s.height()), pos2(r.max.x / s.width(), r.max.y / s.height()));
        v.push(RectShape::filled(r, rad, Color32::WHITE).with_texture(BLUR, uv).into());
    }
    // the tint and the edge apart: a shape with both shrinks its fill inside the edge, which would let
    // untinted picture show through
    v.push(Shape::rect_filled(r, rad, tint));
    v.push(Shape::rect_stroke(r, rad, Stroke::new(1.0, rgba(0xffffff1a)), StrokeKind::Inside));
    Shape::Vec(v)
}

/// A menu or panel over the video.
pub fn panel(p: &Painter, r: Rect, rad: f32, tint: Color32) {
    shadow(p, r, rad);
    glass(p, r, rad, tint);
}

/// Dark towards the bottom, behind the controls.
pub fn shade(p: &Painter, r: Rect, c: Color32) {
    let mut m = egui::Mesh::default();
    for (pt, col) in
        [(r.left_top(), Color32::TRANSPARENT), (r.right_top(), Color32::TRANSPARENT), (r.right_bottom(), c), (r.left_bottom(), c)]
    {
        m.colored_vertex(pt, col);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}

pub fn fill(p: &Painter, r: Rect, rad: f32, c: Color32) {
    p.rect_filled(r, radius(rad), c);
}
pub fn stroke(p: &Painter, r: Rect, rad: f32, c: Color32, w: f32) {
    p.rect_stroke(r, radius(rad), Stroke::new(w, c), StrokeKind::Inside);
}

/// The ring round whatever Tab reached.
pub fn focus_ring(p: &Painter, resp: &Response) {
    if resp.has_focus() {
        let r = resp.rect.expand(3.0);
        p.rect_stroke(r, radius((r.height() / 2.0).min(24.0)), Stroke::new(2.0, WHITE), StrokeKind::Inside);
    }
}

/// A dark tooltip above `resp` (below when there's no room), with its key in a box.
pub fn tip(resp: &Response, (s, key): Tip) {
    if s.is_empty() || !resp.hovered() && !resp.has_focus() {
        return;
    }
    let mut t = egui::Tooltip::for_enabled(resp);
    let frame = egui::Frame::new()
        .fill(rgba(0x3a3a3aff))
        .stroke(Stroke::new(1.0, rgba(0xffffff14)))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .shadow(Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(0x60) });
    t.popup = t.popup.align(RectAlign::TOP).align_alternatives(&[RectAlign::BOTTOM]).gap(10.0).frame(frame);
    t.show(|ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.set_max_width(250.0);
            ui.add(egui::Label::new(egui::RichText::new(s).font(bold(13.0)).color(INK)).wrap());
            if !key.is_empty() {
                let w = width(ui.ctx(), key, bold(12.0)) + 12.0;
                let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
                fill(ui.painter(), r, 4.0, rgba(0xffffff2e));
                mid(ui.painter(), key, r, bold(12.0), WHITE);
            }
        });
    });
}

/// Names a control for screen readers and tests.
fn describe(resp: &Response, kind: Role, enabled: bool, name: &str) {
    let name = name.to_owned();
    resp.widget_info(move || WidgetInfo::labeled(kind, enabled, name.clone()));
}

/// A round button with an icon, `size` big, filling `r`. `on` shows what it opens is open; `off`
/// greys it out.
pub fn button_at(ui: &mut Ui, r: Rect, icon: Icon, size: f32, tip_: Tip, on: bool, off: bool) -> Response {
    let id = ui.scope_id().with((icon.path, tip_.0, (r.min.x as i32, r.min.y as i32)));
    let resp = ui.interact(r, id, if off { Sense::hover() } else { Sense::click() });
    let p = ui.painter();
    if on {
        p.circle_filled(r.center(), r.height() / 2.0, rgba(0xffffff2e));
    } else if !off && resp.hovered() {
        p.circle_filled(r.center(), r.height() / 2.0, HOVER);
    }
    let c = if off { rgba(0xffffff59) } else { WHITE };
    icons::paint(p, icon, Rect::from_center_size(r.center(), vec2(size, size)), c);
    focus_ring(p, &resp);
    describe(&resp, Role::Button, !off, tip_.0);
    if !off {
        tip(&resp, tip_);
    }
    resp
}

/// A text button filling `r`, in (background, hovered, text) colours.
pub fn pill_at(ui: &mut Ui, r: Rect, s: &str, font: egui::FontId, (bg, hot, ink): (Color32, Color32, Color32), off: bool) -> Response {
    let resp = ui.interact(r, ui.scope_id().with(("pill", s)), if off { Sense::hover() } else { Sense::click() });
    let mut p = ui.painter().clone().with_clip_rect(ui.clip_rect());
    if off {
        p.multiply_opacity(0.4);
    }
    fill(&p, r, r.height() / 2.0, if !off && resp.hovered() { hot } else { bg });
    mid(&p, s, r, font, ink);
    focus_ring(ui.painter(), &resp);
    describe(&resp, Role::Button, !off, s);
    resp
}

/// The grey and white pills most panels use.
pub const GREY: (Color32, Color32, Color32) = (rgba(0xffffff1f), rgba(0xffffff33), INK);
pub const LIGHT: (Color32, Color32, Color32) = (INK, WHITE, DARK);

/// A switch: a 36×14 track with a knob; `k` goes from 0 (off) to 1 (on).
pub fn switch(p: &Painter, x: f32, cy: f32, k: f32) {
    fill(p, Rect::from_min_size(pos2(x, cy - 7.0), vec2(36.0, 14.0)), 7.0, if k > 0.5 { rgba(0xffffff8c) } else { rgba(0xffffff4d) });
    p.circle_filled(pos2(x + 6.0 + 24.0 * k, cy), 10.0, if k > 0.5 { WHITE } else { rgba(0xbbbbbbff) });
}

pub fn tickbox(p: &Painter, r: Rect, on: bool) {
    if on {
        fill(p, r, 5.0, INK);
        icons::paint(p, icons::TICK, r, DARK);
    } else {
        stroke(p, r, 5.0, rgba(0x8a8a8aff), 2.0);
    }
}

/// A row of choices in a rounded bar; returns the one clicked.
pub fn segments(ui: &mut Ui, r: Rect, items: &[(String, &str)], on: usize) -> Option<usize> {
    segments_with(ui, r, items, on, &[])
}

/// Segments, some of which may be greyed out (`off`): they show their tooltip but can't be picked. A
/// label with a line break shows its second line smaller, under the first; its name is both lines
/// ("Auto 720p"), as the second says what the first will do.
pub fn segments_with(ui: &mut Ui, r: Rect, items: &[(String, &str)], on: usize, off: &[bool]) -> Option<usize> {
    fill(ui.painter(), r, 20.0, rgba(0xffffff14));
    segments_bare(ui, r, items, on, off)
}

/// Segments with no background of their own, for a row inside a box that has one.
pub fn segments_bare(ui: &mut Ui, r: Rect, items: &[(String, &str)], on: usize, off: &[bool]) -> Option<usize> {
    let p = ui.painter().clone();
    let n = items.len().max(1) as f32;
    let sw = (r.width() - 8.0 - 2.0 * (n - 1.0)) / n;
    // two rows can both have an "Auto", so a segment's id is its row's first lines and its place
    let row: Vec<&str> = items.iter().map(|(s, _)| s.split_once('\n').map_or(s.as_str(), |x| x.0)).collect();
    let mut picked = None;
    for (i, (s, tip_)) in items.iter().enumerate() {
        let b = Rect::from_min_size(pos2(r.min.x + 4.0 + i as f32 * (sw + 2.0), r.min.y + 4.0), vec2(sw, r.height() - 8.0));
        let grey = off.get(i).copied().unwrap_or(false);
        let (name, sub) = s.split_once('\n').unwrap_or((s, ""));
        let resp = ui.interact(b, ui.scope_id().with(("seg", &row, i)), if grey { Sense::hover() } else { Sense::click() });
        if i == on {
            fill(&p, b, 16.0, INK);
        } else if resp.hovered() && !grey {
            fill(&p, b, 16.0, rgba(0xffffff14));
        }
        let ink = if i == on {
            DARK
        } else if grey {
            rgba(0x5c5c5cff)
        } else {
            rgba(0xd0d0d0ff)
        };
        if sub.is_empty() {
            mid(&p, name, b, bold(13.0), ink);
        } else {
            mid(&p, name, Rect::from_min_size(b.min, vec2(b.width(), b.height() * 0.6)), bold(13.0), ink);
            let small = if i == on { rgba(0x555555ff) } else { rgba(0x9a9a9aff) };
            mid(&p, sub, Rect::from_min_max(pos2(b.min.x, b.min.y + b.height() * 0.5), b.max), bold(11.0), small);
        }
        focus_ring(&p, &resp);
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, !grey, i == on, s.replace('\n', " ")));
        tip(&resp, (tip_, ""));
        if resp.clicked() && !grey {
            picked = Some(i);
        }
    }
    picked
}

/// An area that takes clicks, named for screen readers and tests; ticked or not when `ticked` is set.
pub fn hit(ui: &mut Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug, role: Role, name: &str, ticked: Option<bool>) -> Response {
    let resp = ui.interact(r, egui::Id::unique(id), Sense::click());
    let name = name.to_owned();
    resp.widget_info(move || match ticked {
        Some(on) => WidgetInfo::selected(role, true, on, name.clone()),
        None => WidgetInfo::labeled(role, true, name.clone()),
    });
    resp
}

/// A plain area that takes clicks, so they don't fall through to the video.
pub fn block(ui: &mut Ui, r: Rect, salt: &str) -> Response {
    ui.interact(r, ui.scope_id().with(("block", salt)), Sense::CLICK)
}
