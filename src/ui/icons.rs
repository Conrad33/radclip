//! The interface's icons: SVG paths, drawn into small textures at exactly the size they're shown so
//! they stay sharp at any display scale. Each is white; painting tints it.

use egui::{Color32, ColorImage, Context, Id, Painter, Rect, TextureHandle, TextureOptions};
use std::collections::HashMap;

/// An SVG path on a `view`×`view` grid, filled, or outlined `line` wide when that's above 0.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Icon {
    pub path: &'static str,
    pub view: f32,
    pub line: f32,
}

const fn fill(path: &'static str) -> Icon {
    Icon { path, view: 24.0, line: 0.0 }
}
const fn line(path: &'static str, width: f32) -> Icon {
    Icon { path, view: 24.0, line: width }
}

pub const PLAY: Icon = fill("M8 5v14l11-7z");
pub const PAUSE: Icon = fill("M6 19h4V5H6v14zm8-14v14h4V5h-4z");
pub const PREV: Icon = fill("M6 6h2v12H6zm3.5 6 8.5 6V6z");
pub const NEXT: Icon = fill("M6 18l8.5-6L6 6v12zM16 6v12h2V6h-2z");
pub const BACK1: Icon = line("M14.5 6.5 9 12l5.5 5.5", 2.2);
pub const FWD1: Icon = line("M9.5 6.5 15 12l-5.5 5.5", 2.2);
/// a tick of the game back and forward
pub const BACK_TICK: Icon = line("M12 6.5 6.5 12l5.5 5.5M18 6.5 12.5 12l5.5 5.5", 2.2);
pub const FWD_TICK: Icon = line("M6 6.5 11.5 12 6 17.5M12 6.5 17.5 12 12 17.5", 2.2);
pub const VOL: Icon = fill(
    "M3 9v6h4l5 5V4L7 9H3zm13.5 3A4.5 4.5 0 0 0 14 7.97v8.05c1.48-.73 2.5-2.25 2.5-4.02zM14 3.23v2.06c2.89.86 5 3.54 5 6.71s-2.11 5.85-5 6.71v2.06c4.01-.91 7-4.49 7-8.77s-2.99-7.86-7-8.77z",
);
pub const MUTED: Icon = fill(
    "M16.5 12A4.5 4.5 0 0 0 14 7.97v2.21l2.45 2.45c.03-.2.05-.41.05-.63zm2.5 0c0 .94-.2 1.82-.54 2.64l1.51 1.51A8.8 8.8 0 0 0 21 12c0-4.28-2.99-7.86-7-8.77v2.06c2.89.86 5 3.54 5 6.71zM4.27 3 3 4.27 7.73 9H3v6h4l5 5v-6.73l4.25 4.25c-.67.52-1.42.93-2.25 1.18v2.06a9 9 0 0 0 3.69-1.81L19.73 21 21 19.73l-9-9L4.27 3zM12 4 9.91 6.09 12 8.18V4z",
);
pub const FULL: Icon = fill("M7 14H5v5h5v-2H7v-3zm-2-4h2V7h3V5H5v5zm12 7h-3v2h5v-5h-2v3zM14 5v2h3v3h2V5h-5z");
pub const UNFULL: Icon = fill("M5 16h3v3h2v-5H5v2zm3-8H5v2h5V5H8v3zm6 11h2v-3h3v-2h-5v5zm2-11V5h-2v5h5V8h-3z");
pub const LIST: Icon = fill("M3 10h11v2H3zm0-4h11v2H3zm0 8h7v2H3zm13-1v8l6-4z");
/// the "i"; the ring round it is drawn with it
pub const INFO: Icon = fill("M11 7h2v2h-2zm0 4h2v6h-2zM12 2a10 10 0 1 0 0 20 10 10 0 1 0 0-20zm0 2a8 8 0 1 1 0 16 8 8 0 1 1 0-16z");
pub const X: Icon = fill("M19 6.41 17.59 5 12 10.59 6.41 5 5 6.41 10.59 12 5 17.59 6.41 19 12 13.41 17.59 19 19 17.59 13.41 12z");
/// a magnifying glass: the ring and its handle
pub const SEARCH: Icon = fill(
    "M15.5 14h-.79l-.28-.27A6.47 6.47 0 0 0 16 9.5 6.5 6.5 0 1 0 9.5 16c1.61 0 3.09-.59 4.23-1.57l.27.28v.79l5 4.99L20.49 19l-4.99-5zm-6 0C7.01 14 5 11.99 5 9.5S7.01 5 9.5 5 14 7.01 14 9.5 11.99 14 9.5 14z",
);
pub const SORT: Icon = fill("M3 18h6v-2H3v2zM3 6v2h18V6H3zm0 7h12v-2H3v2z");
pub const CUT: Icon = fill(
    "M9.64 7.64c.23-.5.36-1.05.36-1.64 0-2.21-1.79-4-4-4S2 3.79 2 6s1.79 4 4 4c.59 0 1.14-.13 1.64-.36L10 12l-2.36 2.36C7.14 14.13 6.59 14 6 14c-2.21 0-4 1.79-4 4s1.79 4 4 4 4-1.79 4-4c0-.59-.13-1.14-.36-1.64L12 14l7 7h3v-1L9.64 7.64zM6 8c-1.1 0-2-.89-2-2s.9-2 2-2 2 .89 2 2-.9 2-2 2zm0 12c-1.1 0-2-.89-2-2s.9-2 2-2 2 .89 2 2-.9 2-2 2zm6-7.5c-.28 0-.5-.22-.5-.5s.22-.5.5-.5.5.22.5.5-.22.5-.5.5zM19 3l-6 6 2 2 7-7V3z",
);
pub const GEAR: Icon = fill(
    "M19.14 12.94c.04-.3.06-.61.06-.94 0-.32-.02-.64-.07-.94l2.03-1.58a.49.49 0 0 0 .12-.61l-1.92-3.32a.49.49 0 0 0-.59-.22l-2.39.96c-.5-.38-1.03-.7-1.62-.94l-.36-2.54a.48.48 0 0 0-.48-.41h-3.84c-.24 0-.43.17-.47.41l-.36 2.54c-.59.24-1.13.57-1.62.94l-2.39-.96a.49.49 0 0 0-.59.22L2.74 8.87c-.12.21-.08.47.12.61l2.03 1.58c-.05.3-.09.63-.09.94s.02.64.07.94l-2.03 1.58a.49.49 0 0 0-.12.61l1.92 3.32c.12.22.37.29.59.22l2.39-.96c.5.38 1.03.7 1.62.94l.36 2.54c.05.24.24.41.48.41h3.84c.24 0 .44-.17.47-.41l.36-2.54c.59-.24 1.13-.56 1.62-.94l2.39.96c.22.08.47 0 .59-.22l1.92-3.32c.12-.22.07-.47-.12-.61l-2.01-1.58zM12 15.6A3.6 3.6 0 1 1 12 8.4a3.6 3.6 0 0 1 0 7.2z",
);
/// "CC" cut out of a rounded box
pub const CC: Icon = fill(
    "M19 4H5c-1.11 0-2 .9-2 2v12c0 1.1.89 2 2 2h14c1.1 0 2-.9 2-2V6c0-1.1-.9-2-2-2zm-8 7H9.5v-.5h-2v3h2V13H11v1c0 .55-.45 1-1 1H7c-.55 0-1-.45-1-1v-4c0-.55.45-1 1-1h3c.55 0 1 .45 1 1v1zm7 0h-1.5v-.5h-2v3h2V13H18v1c0 .55-.45 1-1 1h-3c-.55 0-1-.45-1-1v-4c0-.55.45-1 1-1h3c.55 0 1 .45 1 1v1z",
);
/// The settings menu's, outlined like YouTube's: a person speaking, "CC" in a box, a gauge, arrows
/// going round and a pin.
pub const SET_AUDIO: Icon = line(
    "M9 5.2a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7zM2.5 20v-1.2c0-2.2 3-3.4 6.5-3.4s6.5 1.2 6.5 3.4V20zM15.6 5.6c1.4 1.7 1.4 4.5 0 6.2M18.6 3.2c2.7 3.1 2.7 7.9 0 11",
    1.7,
);
pub const SET_CC: Icon = line(
    "M4.5 5h15A1.5 1.5 0 0 1 21 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5v-11A1.5 1.5 0 0 1 4.5 5zM10.4 10H8.2a1 1 0 0 0-1 1v2a1 1 0 0 0 1 1h2.2M16.8 10h-2.2a1 1 0 0 0-1 1v2a1 1 0 0 0 1 1h2.2",
    1.7,
);
pub const SET_SPEED: Icon = line("M20.2 8.6A9 9 0 1 1 15.4 3.7M13.4 10.6 17.6 6.4M12 10.2a1.8 1.8 0 1 0 0 3.6 1.8 1.8 0 0 0 0-3.6z", 1.7);
pub const SET_LOOP: Icon = line("M17 2.8 20.2 6 17 9.2M20 6H7a3 3 0 0 0-3 3v2.2M7 21.2 3.8 18 7 14.8M4 18h13a3 3 0 0 0 3-3v-2.2", 1.7);
pub const SET_PIN: Icon = line("M7 3.2h10M8.6 3.2V9c0 2-1.4 3.6-3.1 4.3h13C16.8 12.6 15.4 11 15.4 9V3.2M12 13.5v7.6", 1.7);
/// For what's shown of a recording: a camera, a window with a map and a chat, a mouse, a house and a tile.
pub const SET_CAMERA: Icon =
    line("M4.5 6.5h9A1.5 1.5 0 0 1 15 8v8a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 3 16V8a1.5 1.5 0 0 1 1.5-1.5zM15 11l6-3.4v8.8L15 13", 1.7);
pub const SET_GAME: Icon = line(
    "M4.5 5h15A1.5 1.5 0 0 1 21 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5v-11A1.5 1.5 0 0 1 4.5 5zM16.4 7.6a1.9 1.9 0 1 0 0 3.8 1.9 1.9 0 0 0 0-3.8zM3 14.2h8.6V19",
    1.7,
);
pub const SET_MOUSE: Icon = line("M12 3a6 6 0 0 1 6 6v6a6 6 0 0 1-12 0V9a6 6 0 0 1 6-6zM12 7v3.4", 1.7);
pub const SET_ROOF: Icon = line("M2.8 12 12 4l9.2 8M5.6 9.8v9.7h12.8V9.8", 1.7);
pub const SET_TILE: Icon = line("M12 5.5 21.2 12 12 18.5 2.8 12z", 1.7);
pub const PIN: Icon = fill(
    "M16 9V4h1c.55 0 1-.45 1-1s-.45-1-1-1H7c-.55 0-1 .45-1 1s.45 1 1 1h1v5c0 1.66-1.34 3-3 3v2h5.97v7l1 1 1-1v-7H19v-2c-1.66 0-3-1.34-3-3z",
);
// the right-click menus' own, outlined like the settings menu's
pub const MENU_PLAY: Icon = line("M8 5.2v13.6L18.8 12z", 1.7);
pub const MENU_IMAGE: Icon = line(
    "M5.5 4h13A1.5 1.5 0 0 1 20 5.5v13A1.5 1.5 0 0 1 18.5 20h-13A1.5 1.5 0 0 1 4 18.5v-13A1.5 1.5 0 0 1 5.5 4zM4.5 17 9 12l3.5 3.8L15 13l4.5 4.5M15 7.6a1 1 0 1 0 0 2 1 1 0 0 0 0-2z",
    1.7,
);
pub const MENU_SAVE: Icon = line("M12 4v11M7.5 10.8 12 15.3 16.5 10.8M4.5 19.5h15", 1.7);
pub const MENU_FOLDER: Icon = line("M4 18V6a1 1 0 0 1 1-1h4.5l2 2.5H19a1 1 0 0 1 1 1V18a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1z", 1.7);
pub const MENU_FILE: Icon = line("M13.5 3.5H7a1 1 0 0 0-1 1v15a1 1 0 0 0 1 1h10a1 1 0 0 0 1-1V8zM13.5 3.5V8H18", 1.7);
pub const MENU_COPY: Icon =
    line("M9 8.5h9.5a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1v-10a1 1 0 0 1 1-1zM4.5 15.5v-11a1 1 0 0 1 1-1h9.5", 1.7);
pub const MENU_LINK: Icon = line("M10 7.5H7.5a4.5 4.5 0 0 0 0 9H10M14 7.5h2.5a4.5 4.5 0 0 1 0 9H14M8.5 12h7", 1.7);
pub const MENU_WINDOW: Icon = line("M11 4.5H5.5a1 1 0 0 0-1 1v13a1 1 0 0 0 1 1h13a1 1 0 0 0 1-1V13M14.5 4.5h5v5M19.5 4.5 11 13", 1.7);
pub const MENU_CUT: Icon = line(
    "M6.5 4.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM6.5 14.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM8.6 8.4 19.5 18M8.6 15.6 19.5 6",
    1.7,
);
pub const MENU_PASTE: Icon = line("M9 5H6.5a1 1 0 0 0-1 1v13.5a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1H15M9.5 3.5h5v3h-5z", 1.7);
pub const MENU_SELECT: Icon = line("M4.5 7V4.5H7M17 4.5h2.5V7M19.5 17v2.5H17M7 19.5H4.5V17M8.5 8.5h7v7h-7z", 1.7);
pub const CHECK: Icon = fill("M9 16.17 4.83 12l-1.42 1.41L9 19 21 7l-1.41-1.41z");
pub const FOLDER: Icon = fill("M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z");
pub const LEFT: Icon = fill("M15.4 7.4 14 6l-6 6 6 6 1.4-1.4L10.8 12z");
pub const RIGHT: Icon = fill("M8.6 16.6 10 18l6-6-6-6-1.4 1.4 4.6 4.6z");
pub const LOOP: Icon = fill("M7 7h10v3l4-4-4-4v3H5v6h2V7zm10 10H7v-3l-4 4 4 4v-3h12v-6h-2v4z");
pub const SHUFFLE: Icon = fill(
    "M10.59 9.17 5.41 4 4 5.41l5.17 5.17 1.42-1.41zM14.5 4l2.04 2.04L4 18.59 5.41 20 17.96 7.46 20 9.5V4h-5.5zm.33 9.41-1.41 1.41 3.13 3.13L14.5 20H20v-5.5l-2.04 2.04-3.13-3.13z",
);
pub const TICK: Icon = Icon { path: "M4 10 8 14 16 5.5", view: 20.0, line: 2.5 };
/// The app's mark: the letter and the play triangle are drawn in different colours.
pub const LOGO: Icon =
    Icon { path: "M64 54H100V204H64ZM96 54H142A47 47 0 0 1 142 148H96ZM122 142H158L196 202H160Z", view: 256.0, line: 0.0 };
pub const LOGO_PLAY: Icon = Icon { path: "M110 80L152 101L110 122Z", view: 256.0, line: 0.0 };

type Cache = HashMap<(usize, u32), TextureHandle>;

/// Paints `icon` filling `r`, in `c`.
pub fn paint(p: &Painter, icon: Icon, r: Rect, c: Color32) {
    if r.width() < 1.0 || c.a() == 0 {
        return;
    }
    let ctx = p.ctx();
    let ppp = ctx.pixels_per_point();
    let px = (r.width() * ppp).round().max(1.0) as u32;
    let tex = texture(ctx, icon, px);
    // whole pixels, so it isn't smeared across two
    let min = (r.min.to_vec2() * ppp).round() / ppp;
    let r = Rect::from_min_size(min.to_pos2(), egui::vec2(px as f32, px as f32) / ppp);
    p.image(tex.id(), r, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), c);
}

fn texture(ctx: &Context, icon: Icon, px: u32) -> TextureHandle {
    let key = (std::ptr::from_ref(icon.path).cast::<u8>() as usize, px);
    let id = Id::unique("icons");
    if let Some(t) = ctx.memory_mut(|m| m.data.get_temp_mut_or_default::<Cache>(id).get(&key).cloned()) {
        return t;
    }
    let t = ctx.load_texture(format!("icon {px}"), draw(icon, px), TextureOptions::LINEAR);
    ctx.memory_mut(|m| m.data.get_temp_mut_or_default::<Cache>(id).insert(key, t.clone()));
    t
}

/// The icon in white, `px` square.
pub fn draw(icon: Icon, px: u32) -> ColorImage {
    use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};
    let blank = || ColorImage::new([px as usize, px as usize], vec![Color32::TRANSPARENT; (px * px) as usize]);
    let Some(mut pixmap) = Pixmap::new(px, px) else { return blank() };
    let Ok(bez) = kurbo::BezPath::from_svg(icon.path) else { return blank() };
    let mut b = PathBuilder::new();
    for el in bez.elements() {
        let f = |p: kurbo::Point| (p.x as f32, p.y as f32);
        match *el {
            kurbo::PathEl::MoveTo(p) => b.move_to(f(p).0, f(p).1),
            kurbo::PathEl::LineTo(p) => b.line_to(f(p).0, f(p).1),
            kurbo::PathEl::QuadTo(a, p) => b.quad_to(f(a).0, f(a).1, f(p).0, f(p).1),
            kurbo::PathEl::CurveTo(a, c, p) => b.cubic_to(f(a).0, f(a).1, f(c).0, f(c).1, f(p).0, f(p).1),
            kurbo::PathEl::ClosePath => b.close(),
        }
    }
    let Some(path) = b.finish() else { return blank() };
    let k = px as f32 / icon.view;
    let at = Transform::from_scale(k, k);
    let mut paint = Paint::default();
    paint.set_color_rgba8(255, 255, 255, 255);
    paint.anti_alias = true;
    if icon.line > 0.0 {
        let s = Stroke { width: icon.line, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        pixmap.stroke_path(&path, &paint, &s, at, None);
    } else {
        pixmap.fill_path(&path, &paint, FillRule::Winding, at, None);
    }
    ColorImage::from_rgba_premultiplied([px as usize, px as usize], pixmap.data())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_draws_something() {
        for i in [
            PLAY,
            PAUSE,
            PREV,
            NEXT,
            BACK1,
            FWD1,
            BACK_TICK,
            FWD_TICK,
            VOL,
            MUTED,
            FULL,
            UNFULL,
            LIST,
            INFO,
            X,
            SEARCH,
            SORT,
            CUT,
            GEAR,
            CC,
            CHECK,
            FOLDER,
            LEFT,
            RIGHT,
            LOOP,
            SHUFFLE,
            TICK,
            LOGO,
            LOGO_PLAY,
            SET_AUDIO,
            SET_CC,
            SET_SPEED,
            SET_LOOP,
            SET_PIN,
            SET_CAMERA,
            SET_GAME,
            SET_MOUSE,
            SET_ROOF,
            SET_TILE,
            MENU_PLAY,
            MENU_IMAGE,
            MENU_SAVE,
            MENU_FOLDER,
            MENU_FILE,
            MENU_COPY,
            MENU_LINK,
            MENU_WINDOW,
            MENU_CUT,
            MENU_PASTE,
            MENU_SELECT,
        ] {
            let img = draw(i, 24);
            assert!(img.as_raw().chunks(4).any(|p| p[3] > 0), "{} drew nothing", i.path);
        }
    }

    #[test]
    fn play_is_drawn_where_its_path_is() {
        let img = draw(PLAY, 24);
        let at = |x: usize, y: usize| img.as_raw()[(y * 24 + x) * 4 + 3];
        // inside the triangle, and outside it
        assert!(at(11, 12) > 200);
        assert_eq!(at(3, 3), 0);
    }
}
