//! The right-click menus: the video's, an Up next row's, and a text box's.

use super::icons;
use super::style::*;
use crate::app::{App, Req};
use egui::{Context, Event, Id, Rect, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};

/// Events for the next frame, from a menu acting on a text box.
pub const INJECT: &str = "inject";

/// One menu row: a tick when `check` is `Some(true)`, the label, and the key on the right. True
/// when it was picked; the menu then closes.
pub fn entry(ui: &mut Ui, label: &str, key: &str, check: Option<bool>, off: bool) -> bool {
    let lw = width(ui.ctx(), label, text(14.0));
    let kw = if key.is_empty() { 0.0 } else { width(ui.ctx(), key, text(12.5)) + 24.0 };
    // egui measures a menu once with no width limit: rows take their own width then, and fill the
    // menu's width after
    let own = (lw + 40.0 + kw).max(198.0);
    let w = if ui.is_sizing_pass() { own } else { own.max(ui.available_width()) };
    let sense = if off { Sense::hover() } else { Sense::click() };
    let (b, resp) = ui.allocate_exact_size(vec2(w, 36.0), sense);
    resp.widget_info(|| match check {
        Some(on) => WidgetInfo::selected(Role::CheckBox, !off, on, label),
        None => WidgetInfo::labeled(Role::Button, !off, label),
    });
    let p = ui.painter();
    if !off && (resp.hovered() || resp.has_focus()) {
        p.rect_filled(b, 8.0, rgba(0xffffff1a));
    }
    if check == Some(true) {
        icons::paint(p, icons::CHECK, Rect::from_min_size(pos2(b.min.x + 4.0, b.center().y - 9.0), vec2(18.0, 18.0)), INK);
    }
    let ink = if off { rgba(0xf1f1f166) } else { INK };
    left(p, label, Rect::from_min_size(pos2(b.min.x + 30.0, b.min.y), vec2(lw + 4.0, 36.0)), text(14.0), ink);
    right(p, key, Rect::from_min_size(b.min, vec2(b.width() - 10.0, 36.0)), text(12.5), rgba(0x9a9a9aff));
    if resp.clicked() {
        ui.close();
    }
    resp.clicked()
}

fn line(ui: &mut Ui) {
    let w = if ui.is_sizing_pass() { 0.0 } else { ui.available_width() };
    let (r, _) = ui.allocate_exact_size(vec2(w, 13.0), Sense::hover());
    ui.painter().rect_filled(Rect::from_min_size(pos2(r.min.x - 6.0, r.center().y), vec2(r.width() + 12.0, 1.0)), 0.0, rgba(0xffffff1a));
}

/// Show in folder, Copy file, Copy file path.
fn file(ui: &mut Ui, app: &mut App, path: &str) {
    if entry(ui, "Show in folder", "", None, false) {
        app.fail(crate::shell::show_in_folder(path));
    }
    if entry(ui, "Copy file", "", None, false) {
        app.reqs.push(Req::CopyFile(path.into()));
    }
    if entry(ui, "Copy file path", "", None, false) {
        app.reqs.push(Req::CopyText(path.into(), true));
    }
}

fn new_window(ui: &mut Ui, app: &mut App) {
    if entry(ui, "New window", "Ctrl+N", None, false) {
        app.reqs.push(Req::NewWindow(None));
    }
}

fn on_top(ui: &mut Ui, app: &mut App) {
    if entry(ui, "Always on top", "T", Some(app.prefs.on_top), false) {
        app.set_on_top(!app.prefs.on_top);
    }
}

/// The menu for the video, or for the window with nothing open.
pub fn video(resp: &Response, app: &mut App) {
    resp.context_menu(|ui| {
        let Some(f) = app.cur().cloned() else {
            if entry(ui, "Open file…", "", None, false) {
                app.reqs.push(Req::PickFile);
            }
            if entry(ui, "Open folder…", "", None, false) {
                app.reqs.push(Req::PickFolder);
            }
            new_window(ui, app);
            line(ui);
            on_top(ui, app);
            if entry(ui, "About RadPlayer", "", None, false) {
                app.show_about(true);
            }
            return;
        };
        let off = !app.ready();
        if entry(ui, "Loop", "", Some(app.looping_one()), false) {
            app.set_loop_one(!app.looping_one());
        }
        on_top(ui, app);
        let recorded = app.recorded_view();
        if let Some(on) = recorded
            && entry(ui, "Recorded camera", "", Some(on), off)
        {
            app.see_as_recorded(!on);
        }
        if app.recording() && entry(ui, "Reset camera", "", None, off || recorded == Some(true)) {
            app.engine.look(|v| v.camera = crate::e4d::Camera::default());
        }
        if let Some((show, has)) = app.game_interface() {
            if has.screen && entry(ui, "Game interface", "", Some(show.screen), false) {
                app.show_game_interface(crate::e4d::Show { screen: !show.screen, ..show });
            }
            if has.clicks && entry(ui, "Mouse clicks", "", Some(show.clicks), false) {
                app.show_game_interface(crate::e4d::Show { clicks: !show.clicks, ..show });
            }
        }
        line(ui);
        if entry(ui, "Copy frame", "", None, off) {
            app.reqs.push(Req::CopyFrame);
        }
        if entry(ui, "Save frame as…", "", None, off) {
            app.save_frame();
        }
        line(ui);
        file(ui, app, &f.path);
        line(ui);
        new_window(ui, app);
        if entry(ui, "About RadPlayer", "", None, false) {
            app.show_about(true);
        }
    });
}

/// The menu for a row of Up next.
pub fn item(resp: &Response, app: &mut App, i: usize) {
    resp.context_menu(|ui| {
        let Some(f) = app.list.files.get(i).cloned() else { return };
        if entry(ui, "Play", "", None, false) {
            app.load(i, true);
        }
        if entry(ui, "Open in new window", "", None, false) {
            app.reqs.push(Req::NewWindow(Some(f.path.clone())));
        }
        line(ui);
        file(ui, app, &f.path);
    });
}

/// Cut, Copy, Paste and Select all for a text box.
pub fn text_box(resp: &Response, ctx: &Context, app: &mut App) {
    let id = resp.id;
    resp.context_menu(|ui| {
        let state = egui::TextEdit::load_state(ctx, id);
        let none = state.as_ref().and_then(|s| s.cursor.char_range()).is_none_or(|r| r.is_empty());
        let send = |e: Event| {
            ctx.memory_mut(|m| m.request_focus(id));
            ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Event>>(Id::unique(INJECT)).push(e));
            ctx.request_repaint();
        };
        if entry(ui, "Cut", "Ctrl+X", None, none) {
            send(Event::Cut);
        }
        if entry(ui, "Copy", "Ctrl+C", None, none) {
            send(Event::Copy);
        }
        if entry(ui, "Paste", "Ctrl+V", None, false) {
            ctx.memory_mut(|m| m.request_focus(id));
            app.reqs.push(Req::PasteInto);
        }
        line(ui);
        if entry(ui, "Select all", "Ctrl+A", None, false) {
            let key = egui::Key::A;
            let modifiers = egui::Modifiers::COMMAND;
            send(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
        }
    });
}
