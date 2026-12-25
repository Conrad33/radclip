//! Colours, fonts and text helpers shared by the interface.

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align2, Color32, Context, FontData, FontFamily, FontId, Galley, Painter, Pos2, Rect};
use std::sync::Arc;

/// The folder of Windows' own fonts.
pub const FONTS: &str = r"C:\Windows\Fonts";

/// Windows' font for a script Segoe UI lacks, by the first character egui couldn't draw. egui asks
/// only for characters no font it has can draw, so a font (a CJK one is 20 MB) is read only when a
/// name needs it, and kept for the other text styles that ask for it.
fn script_font(req: &egui::epaint::text::FallbackRequest<'_>) -> Option<egui::epaint::text::FontInsert> {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    static READ: std::sync::Mutex<Vec<(&str, &[u8])>> = std::sync::Mutex::new(Vec::new());
    let c = req.cluster.chars().next()? as u32;
    let file = match c {
        0x0900..=0x0DFF => "Nirmala.ttc",
        0x0E00..=0x0EFF => "LeelawUI.ttf",
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => "malgun.ttf",
        0x1200..=0x139F | 0x2D80..=0x2DDF => "ebrima.ttf",
        0x3040..=0x30FF | 0x31F0..=0x31FF => "YuGothM.ttc",
        0x2E80..=0x2FFF | 0x3000..=0x303F | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF => "msyh.ttc",
        _ => return None,
    };
    let mut read = READ.lock().ok()?;
    let bytes = if let Some(r) = read.iter().find(|r| r.0 == file) {
        r.1
    } else {
        // kept for the life of the app, like every font egui has
        let b: &'static [u8] = std::fs::read(std::path::Path::new(FONTS).join(file)).ok()?.leak();
        read.push((file, b));
        b
    };
    let mut families = vec![FontFamily::Proportional, FontFamily::Name(BOLD.into()), FontFamily::Name(CODE.into())];
    if !families.contains(req.family) {
        families.push(req.family.clone());
    }
    let families = families.into_iter().map(|family| InsertFontFamily { family, priority: FontPriority::Lowest }).collect();
    Some(FontInsert::new(file, FontData::from_static(bytes), families))
}

/// A colour from 0xRRGGBBAA, the way the design writes them.
pub const fn rgba(c: u32) -> Color32 {
    const fn k(v: u32, a: u32) -> u8 {
        ((v * a + 127) / 255) as u8
    }
    let a = c & 0xff;
    Color32::from_rgba_premultiplied(k(c >> 24, a), k((c >> 16) & 0xff, a), k((c >> 8) & 0xff, a), a as u8)
}

pub const INK: Color32 = rgba(0xf1f1f1ff);
pub const DARK: Color32 = rgba(0x0f0f0fff);
pub const MUTE: Color32 = rgba(0xaaaaaaff);
pub const SOFT: Color32 = rgba(0xb5b5b5ff);
pub const RED: Color32 = rgba(0xff0000ff);
pub const AMBER: Color32 = rgba(0xffb020ff);
pub const WHITE: Color32 = Color32::WHITE;
pub const PANEL: Color32 = rgba(0x161616eb);
/// what a pointer over something lights it with
pub const HOVER: Color32 = rgba(0xffffff26);

const BOLD: &str = "bold";
const CODE: &str = "code";

pub fn text(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}
pub fn code(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(CODE.into()))
}

/// Windows' own fonts: Segoe UI, its semibold for bold, and Consolas for code.
pub fn setup(ctx: &Context) {
    let mut fonts = egui::FontDefinitions::empty();
    let dir = std::path::Path::new(FONTS);
    for (name, file, family) in [
        ("segoe", "segoeui.ttf", FontFamily::Proportional),
        (BOLD, "seguisb.ttf", FontFamily::Name(BOLD.into())),
        (CODE, "consola.ttf", FontFamily::Name(CODE.into())),
        // a box of last resort: Segoe UI Symbol has arrows, ticks and the like
        ("symbol", "seguisym.ttf", FontFamily::Proportional),
    ] {
        if let Ok(b) = std::fs::read(dir.join(file)) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(b)));
            fonts.families.entry(family).or_default().push(name.into());
        }
    }
    // every family falls back on the others
    let all: Vec<String> = ["segoe", "symbol"].iter().filter(|n| fonts.font_data.contains_key(**n)).map(|n| (*n).into()).collect();
    for f in [FontFamily::Monospace, FontFamily::Name(BOLD.into()), FontFamily::Name(CODE.into())] {
        let v = fonts.families.entry(f).or_default();
        v.extend(all.iter().cloned());
    }
    ctx.set_fonts(fonts);
    ctx.add_font_provider(Arc::new(script_font));
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.0;
        s.interaction.show_tooltips_only_when_still = false;
        s.visuals.override_text_color = Some(INK);
        s.visuals.panel_fill = Color32::TRANSPARENT;
        s.visuals.window_fill = PANEL;
        s.visuals.extreme_bg_color = rgba(0xffffff14);
        s.visuals.selection.bg_fill = rgba(0x3ea6ff73);
        s.visuals.selection.stroke = egui::Stroke::new(1.0, rgba(0x3ea6ffff));
        s.visuals.text_cursor.stroke = egui::Stroke::new(1.0, INK);
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.scroll.bar_width = 4.0;
        s.spacing.scroll.floating = true;
    });
}

/// One of Windows' other fonts, or the usual one until egui has it. `data` is what's in its file.
pub fn other(ctx: &Context, file: &'static str, data: Option<&'static [u8]>, size: f32) -> FontId {
    let family = FontFamily::Name(file.into());
    if ctx.fonts(|f| f.definitions().families.contains_key(&family)) {
        return FontId::new(size, family);
    }
    if let Some(b) = data {
        let mut d = ctx.fonts(|f| f.definitions().clone());
        d.font_data.insert(file.into(), Arc::new(FontData::from_static(b)));
        // what it can't draw comes from the usual ones
        let mut all = vec![file.to_owned()];
        all.extend(d.families.get(&FontFamily::Proportional).into_iter().flatten().cloned());
        d.families.insert(family, all);
        // from the next frame
        ctx.set_fonts(d);
        ctx.request_repaint();
    }
    text(size)
}

/// Laid out text: `rows` lines at most, cut with an ellipsis, `width` wide; `lead` sets the line
/// height as a multiple of the size (0 for the font's own).
pub fn lay(ctx: &Context, s: &str, font: FontId, c: Color32, width: f32, rows: usize, lead: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(
        s.to_owned(),
        TextFormat { line_height: (lead > 0.0).then_some(font.size * lead), font_id: font, color: c, ..Default::default() },
    );
    job.wrap =
        TextWrapping { max_width: width.max(1.0), max_rows: rows.max(1), break_anywhere: rows <= 1, overflow_character: Some('…') };
    ctx.fonts_mut(|f| f.layout_job(job))
}

pub fn width(ctx: &Context, s: &str, font: FontId) -> f32 {
    ctx.fonts_mut(|f| f.layout_no_wrap(s.to_owned(), font, INK).size().x)
}

/// One line in `r`, cut to fit; `align` picks left, centre or right, always centred up and down.
pub fn line(p: &Painter, s: &str, r: Rect, font: FontId, c: Color32, align: Align2) {
    let g = lay(p.ctx(), s, font, c, r.width(), 1, 0.0);
    let x = match align.x() {
        egui::Align::Min => r.min.x,
        egui::Align::Center => r.center().x - g.size().x / 2.0,
        egui::Align::Max => r.max.x - g.size().x,
    };
    p.galley(Pos2::new(x, r.center().y - g.size().y / 2.0), g, c);
}

pub fn left(p: &Painter, s: &str, r: Rect, font: FontId, c: Color32) {
    line(p, s, r, font, c, Align2::LEFT_CENTER);
}
pub fn mid(p: &Painter, s: &str, r: Rect, font: FontId, c: Color32) {
    line(p, s, r, font, c, Align2::CENTER_CENTER);
}
pub fn right(p: &Painter, s: &str, r: Rect, font: FontId, c: Color32) {
    line(p, s, r, font, c, Align2::RIGHT_CENTER);
}

/// Wrapped text from the top left of `at`; returns its height.
pub fn para(p: &Painter, s: &str, at: Pos2, width: f32, font: FontId, c: Color32, rows: usize, lead: f32) -> f32 {
    let g = lay(p.ctx(), s, font, c, width, rows, lead);
    let h = g.size().y;
    p.galley(at, g, c);
    h
}

/// How tall wrapped text would be.
pub fn para_height(ctx: &Context, s: &str, width: f32, font: FontId, rows: usize, lead: f32) -> f32 {
    lay(ctx, s, font, INK, width, rows, lead).size().y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_premultiplied() {
        assert_eq!(rgba(0xffffffff), Color32::WHITE);
        assert_eq!(rgba(0x00000000), Color32::TRANSPARENT);
        let c = rgba(0xff000080);
        assert_eq!((c.r(), c.g(), c.b(), c.a()), (128, 0, 0, 128));
    }
}
