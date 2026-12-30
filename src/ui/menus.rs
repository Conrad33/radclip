//! The right-click menus: the video's, an Up next row's, and a text box's.

use super::icons::{self, Icon};
use super::style::*;
use super::widgets::glass_shape;
use crate::app::{App, Req};
use egui::{Context, Event, Frame, Id, Margin, Popup, Rect, Response, Role, Sense, Shape, Ui, Vec2, WidgetInfo, pos2, vec2};

/// Events for the next frame, from a menu acting on a text box.
pub const INJECT: &str = "inject";

/// How tall a menu row is.
const ROW: f32 = 40.0;

/// A right-click menu, with YouTube's look: the blurred video under a dark tint.
fn menu(resp: &Response, rows: impl FnOnce(&mut Ui)) {
    let frame = Frame::new().inner_margin(Margin::symmetric(0, 8));
    Popup::context_menu(resp).frame(frame).show(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        // behind the rows, but as big as they turn out
        let back = ui.painter().add(Shape::Noop);
        rows(ui);
        let r = ui.min_rect().expand2(vec2(0.0, 8.0));
        ui.painter().set(back, glass_shape(ui.painter(), r, 12.0, rgba(0x00000099)));
    });
}

/// One row of a right-click menu: the icon, the label, and on the right the key, and a tick when
/// `check` is `Some(true)`. True when it was picked; the menu then closes.
fn item_row(ui: &mut Ui, icon: Icon, label: &str, key: &str, check: Option<bool>, off: bool) -> bool {
    let lw = width(ui.ctx(), label, bold(14.0));
    let kw = if key.is_empty() { 0.0 } else { width(ui.ctx(), key, text(12.5)) + 24.0 };
    let tick = if check.is_some() { 32.0 } else { 0.0 };
    let (b, resp) = row(ui, label, check, off, vec2((lw + kw + tick + 64.0).max(240.0), ROW));
    let p = ui.painter();
    if !off && (resp.hovered() || resp.has_focus()) {
        p.rect_filled(b, 0.0, rgba(0xffffff1a));
    }
    let ink = if off { rgba(0xf1f1f166) } else { INK };
    icons::paint(p, icon, Rect::from_center_size(pos2(b.min.x + 24.0, b.center().y), vec2(24.0, 24.0)), ink);
    left(p, label, Rect::from_min_size(pos2(b.min.x + 48.0, b.min.y - 1.0), vec2(lw + 4.0, ROW)), bold(14.0), ink);
    if check == Some(true) {
        icons::paint(p, icons::CHECK, Rect::from_center_size(pos2(b.max.x - 24.0, b.center().y), vec2(20.0, 20.0)), INK);
    }
    right(
        p,
        key,
        Rect::from_min_size(b.min - vec2(0.0, 1.0), vec2(b.width() - 16.0 - if check == Some(true) { tick } else { 0.0 }, ROW)),
        text(12.5),
        rgba(0xffffffb3),
    );
    resp.clicked()
}

/// One row of a list that drops from a button: a tick when `on`, and the label. True when it was
/// picked; the list then closes.
pub fn entry(ui: &mut Ui, label: &str, on: bool) -> bool {
    let lw = width(ui.ctx(), label, text(14.0));
    let (b, resp) = row(ui, label, Some(on), false, vec2((lw + 40.0).max(198.0), 36.0));
    let p = ui.painter();
    if resp.hovered() || resp.has_focus() {
        p.rect_filled(b, 8.0, rgba(0xffffff1a));
    }
    if on {
        icons::paint(p, icons::CHECK, Rect::from_min_size(pos2(b.min.x + 4.0, b.center().y - 9.0), vec2(18.0, 18.0)), INK);
    }
    left(p, label, Rect::from_min_size(pos2(b.min.x + 30.0, b.min.y), vec2(lw + 4.0, 36.0)), text(14.0), INK);
    resp.clicked()
}

/// A row's place and clicks, at least `own` big; a click closes the menu.
fn row(ui: &mut Ui, label: &str, check: Option<bool>, off: bool, own: Vec2) -> (Rect, Response) {
    // egui measures a menu once with no width limit: rows take their own width then, and fill the
    // menu's width after
    let w = if ui.is_sizing_pass() { own.x } else { own.x.max(ui.available_width()) };
    let (b, resp) = ui.allocate_exact_size(vec2(w, own.y), if off { Sense::hover() } else { Sense::click() });
    resp.widget_info(|| match check {
        Some(on) => WidgetInfo::selected(Role::CheckBox, !off, on, label),
        None => WidgetInfo::labeled(Role::Button, !off, label),
    });
    if resp.clicked() {
        ui.close();
    }
    (b, resp)
}

/// Show in folder, Copy file, Copy file path.
fn file(ui: &mut Ui, app: &mut App, path: &str) {
    if item_row(ui, icons::MENU_FOLDER, "Show in folder", "", None, false) {
        app.fail(crate::shell::show_in_folder(path));
    }
    if item_row(ui, icons::MENU_COPY, "Copy file", "", None, false) {
        app.reqs.push(Req::CopyFile(path.into()));
    }
    if item_row(ui, icons::MENU_LINK, "Copy file path", "", None, false) {
        app.reqs.push(Req::CopyText(path.into(), true));
    }
}

fn new_window(ui: &mut Ui, app: &mut App) {
    if item_row(ui, icons::MENU_WINDOW, "New window", "Ctrl+N", None, false) {
        app.reqs.push(Req::NewWindow(None));
    }
}

fn on_top(ui: &mut Ui, app: &mut App) {
    if item_row(ui, icons::SET_PIN, "Always on top", "T", Some(app.prefs.on_top), false) {
        app.set_on_top(!app.prefs.on_top);
    }
}

/// The menu for the video, or for the window with nothing open.
pub fn video(resp: &Response, app: &mut App) {
    menu(resp, |ui| {
        let Some(f) = app.cur().cloned() else {
            if item_row(ui, icons::MENU_FILE, "Open file…", "", None, false) {
                app.reqs.push(Req::PickFile);
            }
            if item_row(ui, icons::MENU_FOLDER, "Open folder…", "", None, false) {
                app.reqs.push(Req::PickFolder);
            }
            new_window(ui, app);
            on_top(ui, app);
            if item_row(ui, icons::INFO, "About RadPlayer", "", None, false) {
                app.show_about(true);
            }
            return;
        };
        let off = !app.ready();
        if item_row(ui, icons::SET_LOOP, "Loop", "", Some(app.looping_one()), false) {
            app.set_loop_one(!app.looping_one());
        }
        on_top(ui, app);
        if item_row(ui, icons::MENU_IMAGE, "Copy frame", "", None, off) {
            app.reqs.push(Req::CopyFrame);
        }
        if item_row(ui, icons::MENU_SAVE, "Save frame as…", "", None, off) {
            app.save_frame();
        }
        file(ui, app, &f.path);
        new_window(ui, app);
        if item_row(ui, icons::INFO, "About RadPlayer", "", None, false) {
            app.show_about(true);
        }
    });
}

/// The menu for a row of Up next.
pub fn item(resp: &Response, app: &mut App, i: usize) {
    menu(resp, |ui| {
        let Some(f) = app.list.files.get(i).cloned() else { return };
        if item_row(ui, icons::MENU_PLAY, "Play", "", None, false) {
            app.load(i, true);
        }
        if item_row(ui, icons::MENU_WINDOW, "Open in new window", "", None, false) {
            app.reqs.push(Req::NewWindow(Some(f.path.clone())));
        }
        file(ui, app, &f.path);
    });
}

/// Cut, Copy, Paste and Select all for a text box.
pub fn text_box(resp: &Response, ctx: &Context, app: &mut App) {
    let id = resp.id;
    menu(resp, |ui| {
        let state = egui::TextEdit::load_state(ctx, id);
        let none = state.as_ref().and_then(|s| s.cursor.char_range()).is_none_or(|r| r.is_empty());
        let send = |e: Event| {
            ctx.memory_mut(|m| m.request_focus(id));
            ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Event>>(Id::unique(INJECT)).push(e));
            ctx.request_repaint();
        };
        if item_row(ui, icons::MENU_CUT, "Cut", "Ctrl+X", None, none) {
            send(Event::Cut);
        }
        if item_row(ui, icons::MENU_COPY, "Copy", "Ctrl+C", None, none) {
            send(Event::Copy);
        }
        if item_row(ui, icons::MENU_PASTE, "Paste", "Ctrl+V", None, false) {
            ctx.memory_mut(|m| m.request_focus(id));
            app.reqs.push(Req::PasteInto);
        }
        if item_row(ui, icons::MENU_SELECT, "Select all", "Ctrl+A", None, false) {
            let key = egui::Key::A;
            let modifiers = egui::Modifiers::COMMAND;
            send(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
        }
    });
}
