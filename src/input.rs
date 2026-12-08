//! What the pointer, keyboard and menus do.

use crate::app::*;
use crate::clip::Format;
use crate::gfx::{load_image, rect, Rect};
use crate::logic::keys::{self, Action};
use crate::logic::{audio as la, clip as lc, format as lf, player as lp, playlist as pl, range as lr};
use crate::{recover, report, shell, thumbs};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cursor {
    Arrow,
    Hand,
    Text,
    Sideways,
    Hidden,
}

/// A key in a text box.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditKey {
    Left,
    Right,
    Home,
    End,
    Back,
    Delete,
    Enter,
    Escape,
    All,
    Cut,
    Copy,
    Paste,
}

impl App {
    pub fn hit(&self, x: f32, y: f32) -> Option<&Hit> {
        self.hits.iter().rev().find(|h| h.r.has(x, y))
    }

    pub fn cursor(&self) -> Cursor {
        if self.idle && self.drag.is_none() {
            return Cursor::Hidden;
        }
        if let Some(Drag::Edge(_)) = self.drag {
            return Cursor::Sideways;
        }
        match self.hot {
            Some(Id::Mb | Id::Search) => Cursor::Text,
            Some(Id::Prog) if self.drag.is_none() && self.mouse.is_some_and(|m| self.edge_at(m.0).is_some()) => Cursor::Sideways,
            None | Some(Id::Video | Id::Panel | Id::Title | Id::Min | Id::Max | Id::Close | Id::Hint(_) | Id::Backdrop | Id::Bar) => {
                Cursor::Arrow
            }
            _ => Cursor::Hand,
        }
    }

    /// How far along the seek bar a pointer is, 0 to 1.
    pub fn frac(&self, x: f32) -> f64 {
        f64::from(((x - self.prog.x) / self.prog.w.max(1.0)).clamp(0.0, 1.0))
    }

    fn edge_at(&self, x: f32) -> Option<Edge> {
        let (s, e) = self.clip_range().filter(|_| !self.clip.busy)?;
        let (w, d) = (f64::from(self.prog.w), self.dur());
        (d > 0.0).then(|| lr::grab_edge(f64::from(x - self.prog.x), s / d * w, e / d * w))?
    }

    pub fn mouse_move(&mut self, x: f32, y: f32) {
        // Windows sends moves when only what's under the pointer changed
        if self.mouse == Some((x, y)) {
            return;
        }
        self.mouse = Some((x, y));
        self.idle_kick();
        self.point();
        match self.drag {
            Some(Drag::Seek) => self.scrub_to(self.frac(x) * self.dur()),
            Some(Drag::Edge(w)) => self.drag_edge(w, x),
            Some(Drag::Volume) => self.drag_volume(x),
            Some(Drag::Bar(grab)) => {
                let (view, all) = (self.list_r.h, self.list_h.max(1.0));
                self.list_scroll = ((y - self.list_r.y - grab) / view * all).clamp(0.0, (all - view).max(0.0));
            }
            Some(Drag::Text) => {
                let i = self.char_at(x);
                if let Some(e) = self.edit() {
                    e.go(i, true);
                }
            }
            None => {}
        }
        self.dirty = true;
    }

    /// Works out what's under the pointer, after it moved or the picture changed.
    pub fn point(&mut self) {
        let hot = self.mouse.and_then(|(x, y)| self.hit(x, y)).map(|h| h.id);
        if hot != self.hot {
            self.hot = hot;
            self.dirty = true;
        }
        // the volume slider and frame buttons open on hover, and stay open until the pointer leaves the
        // controls' row or reaches its right-hand buttons
        let on_row = self.mouse.is_some_and(|(x, y)| self.row.has(x, y));
        match hot {
            Some(Id::Mute | Id::Volume) => self.vol_open = true,
            Some(Id::FrameBack | Id::FrameNext | Id::Hint(9)) => self.step_open = true,
            Some(Id::Auto | Id::Gear | Id::ClipB | Id::InfoB | Id::ListB | Id::Full) => (self.vol_open, self.step_open) = (false, false),
            _ if !on_row && self.drag != Some(Drag::Volume) => (self.vol_open, self.step_open) = (false, false),
            _ => {}
        }
        if let (Some(c), Some(Id::Ctx(i))) = (&mut self.ctx, hot) {
            c.sel = Some(i);
        }
    }

    pub fn mouse_leave(&mut self) {
        (self.mouse, self.hot) = (None, None);
        (self.vol_open, self.step_open) = (false, false);
        if self.playing && self.drag.is_none() {
            self.idle = true;
        }
        self.dirty = true;
    }

    fn drag_edge(&mut self, w: Edge, x: f32) {
        let t = self.frac(x) * self.dur();
        (self.clip.s, self.clip.e) = lr::drag_edge((self.clip.s, self.clip.e), w, t, self.dur(), self.fd());
        self.back_to_form();
        self.scrub_to(if w == Edge::Start { self.clip.s } else { self.clip.e });
    }
    fn drag_volume(&mut self, x: f32) {
        let v = f64::from(((x - self.vol_r.x) / self.vol_r.w.max(1.0)).clamp(0.0, 1.0));
        self.set_volume(v, v == 0.0);
    }

    pub fn mouse_down(&mut self, x: f32, y: f32, shift: bool) {
        self.mouse_move(x, y);
        self.tab = None;
        self.dirty = true;
        self.blink = Instant::now();
        let id = self.hot.unwrap_or(Id::Video);
        if self.ctx.is_some() && !matches!(id, Id::Ctx(_)) {
            self.ctx = None;
        }
        if !matches!(id, Id::SortB | Id::Sort(_)) {
            self.sort_open = false;
        }
        if !matches!(id, Id::Mb | Id::Search | Id::Ctx(_)) {
            self.field = None;
        }
        self.press = Some(id);
        match id {
            Id::Prog if self.ready() => {
                if let Some(w) = self.edge_at(x) {
                    if self.playing {
                        self.set_playing(false);
                        self.flash = None;
                    }
                    self.drag = Some(Drag::Edge(w));
                } else {
                    self.drag = Some(Drag::Seek);
                    self.scrub_to(self.frac(x) * self.dur());
                }
            }
            Id::Volume => {
                self.drag = Some(Drag::Volume);
                self.drag_volume(x);
            }
            Id::FrameBack => self.hold_start(-1),
            Id::FrameNext => self.hold_start(1),
            Id::Bar => {
                let top = self.list_r.y + self.list_scroll / self.list_h.max(1.0) * self.list_r.h;
                self.drag = Some(Drag::Bar(y - top));
            }
            Id::Mb | Id::Search => {
                self.field = Some(if id == Id::Mb { Field::Mb } else { Field::Search });
                // the box's letter positions come with the next drawing when it wasn't the active one
                let i = self.char_at(x);
                if let Some(e) = self.edit() {
                    e.go(i, shift);
                }
                self.drag = Some(Drag::Text);
            }
            _ => {}
        }
    }

    pub fn mouse_up(&mut self, x: f32, y: f32) {
        self.mouse_move(x, y);
        self.hold_end();
        let (drag, press) = (self.drag.take(), self.press.take());
        self.dirty = true;
        if drag.is_some() {
            return self.point();
        }
        if let Some(id) = press.filter(|p| self.hot.unwrap_or(Id::Video) == *p) {
            self.click(id);
        }
    }

    /// The press was taken away (another window came up).
    pub fn cancel(&mut self) {
        (self.drag, self.press, self.ctx) = (None, None, None);
        self.hold_end();
        self.dirty = true;
    }

    pub fn double_click(&mut self) {
        if self.hot == Some(Id::Video) && self.idx.is_some() {
            self.fullscreen(!self.full);
        }
    }

    pub fn wheel(&mut self, d: f32) {
        self.dirty = true;
        let (x, y) = self.mouse.unwrap_or((0.0, 0.0));
        if self.about.open {
            self.about.scroll = (self.about.scroll - d).max(0.0);
        } else if self.open == Open::Side && self.list_r.has(x, y) {
            self.list_scroll = (self.list_scroll - d).clamp(0.0, (self.list_h - self.list_r.h).max(0.0));
            self.ctx = None;
        } else if self.open == Open::Clip && !matches!(self.hot, Some(Id::Video)) {
            self.clip.scroll = (self.clip.scroll - d).max(0.0);
        }
        self.point();
    }

    pub fn click(&mut self, id: Id) {
        self.dirty = true;
        match id {
            // a click on the video plays or pauses, or closes the open menu or list
            Id::Video => match self.open {
                Open::Settings | Open::Side => self.show(Open::None),
                _ => self.toggle(),
            },
            Id::Panel | Id::Title | Id::Prog | Id::Volume | Id::FrameBack | Id::FrameNext | Id::Hint(_) | Id::Bar | Id::Mb | Id::Search => {
            }
            Id::Min => self.reqs.push(Req::Minimize),
            Id::Max => self.reqs.push(Req::ToggleMax),
            Id::Close => self.reqs.push(Req::Close),
            Id::Update => self.show_about(true),
            Id::Build => match self.build.kind {
                crate::about::Kind::Pr => self.external("pr"),
                crate::about::Kind::Main => self.external("commit"),
                _ => {}
            },
            Id::Play => self.toggle(),
            Id::Prev => self.go(-1),
            Id::Next => self.go(1),
            Id::Mute => self.mute(),
            Id::Auto | Id::AutoSwitch => self.set_auto(!self.auto),
            Id::Gear => self.flip(Open::Settings),
            Id::ClipB => self.flip(Open::Clip),
            Id::InfoB => self.flip(Open::Info),
            Id::ListB => self.flip(Open::Side),
            Id::Full => self.fullscreen(!self.full),
            Id::Go(p) => self.page = p,
            Id::Rate(i) => {
                self.set_rate(lp::RATES[i]);
                self.show(Open::None);
            }
            Id::Track(i) => {
                self.a_sel = Some(la::pick_track(&self.play_tracks(), i));
                self.a_n = self.n_tracks();
                self.clip.tracks = None;
                self.audio_apply();
            }
            Id::LoopOne => self.set_loop_one(!self.looping_one()),
            Id::OpenFile => self.reqs.push(Req::PickFile),
            Id::OpenFolder => self.reqs.push(Req::PickFolder),
            Id::MbClear => {
                self.mb.set("");
                self.mb_changed();
            }
            Id::Fmt(f) => self.set_format(f),
            Id::Mode => self.flip_custom(),
            Id::Res(h) => {
                self.clip.res = Some(h);
                self.back_to_form();
            }
            Id::Fps(f) => {
                self.clip.fps = Some(f);
                self.back_to_form();
            }
            Id::ClipTrack(i) => {
                let now = self.clip_tracks();
                self.clip.tracks = Some(la::toggle_track(&now, i, !now.contains(&i)));
                self.audio_apply();
            }
            Id::Export => self.export(),
            Id::Cancel => self.exporter.cancel(),
            Id::CopyClip => {
                if let Some(c) = &self.clip.last {
                    self.reqs.push(Req::CopyFile(c.path.clone()));
                }
            }
            Id::SaveClip => {
                if let (Some(c), Some(f)) = (&self.clip.last, self.files.iter().find(|f| f.path == self.clip_source_path())) {
                    let gif = c.path.to_lowercase().ends_with(".gif");
                    let to = lc::save_path(&f.path, &f.name, if gif { "_clip.gif" } else { "_clip.mp4" });
                    self.reqs.push(Req::SaveClip { from: c.path.clone(), to, gif });
                }
            }
            Id::ShowClip => {
                let r = self.clip.saved.as_deref().map_or(Ok(()), shell::show_in_folder);
                self.fail(r);
            }
            Id::NewClip => {
                if self.cur().is_some_and(|f| f.path == self.clip.file) {
                    self.back_to_form();
                } else {
                    self.show(Open::None);
                    self.show(Open::Clip);
                }
            }
            Id::InfoClose | Id::SideClose => self.show(Open::None),
            Id::LoopAll => self.modes(self.auto, self.loop_one, !self.loop_all, self.shuf),
            Id::Shuffle => self.modes(self.auto, self.loop_one, self.loop_all, !self.shuf),
            Id::SearchB => self.show_search(!self.search_on),
            Id::SortB => self.sort_open = !self.sort_open,
            Id::Sort(s) => {
                self.sort = s;
                self.sort_open = false;
                self.keep("sort", s.key());
                self.resort();
            }
            Id::Item(i) => self.load(i, true),
            Id::Backdrop | Id::AboutClose => self.show_about(false),
            Id::AutoUpdate => {
                let on = !self.set.get("autoUpdate", true);
                self.keep("autoUpdate", on);
            }
            Id::Reports => self.set_reports(self.consent != report::Consent::On),
            Id::Check if self.about.upd.is_some() => self.install_update(),
            Id::Check => self.check_update(true),
            Id::Github => self.external("github"),
            Id::Licences => self.external("notices"),
            Id::Diag => {
                (self.about.diag, self.about.scroll) = (true, 0.0);
                self.load_encoders();
                self.spawn(|| Msg::Cache(thumbs::cache_info()));
            }
            Id::DiagBack => (self.about.diag, self.about.scroll) = (false, 0.0),
            Id::DiagCopy => self.reqs.push(Req::CopyText(self.diag_text(), false)),
            Id::CacheFolder => {
                let d = thumbs::list_dir();
                let r = std::fs::create_dir_all(&d).map_err(|e| e.to_string()).and_then(|()| shell::open(d.as_os_str()));
                self.fail(r);
            }
            Id::BuildPart(p) => self.external(p),
            Id::Ctx(i) => {
                if let Some(c) = self.ctx.take() {
                    if let Some(it) = c.items.into_iter().nth(i).filter(|it| !it.off) {
                        self.run(it.act);
                    }
                }
            }
            Id::Snack(i) => {
                if let Some((_, d)) = self.snack.take().and_then(|s| s.buttons.get(i).copied()) {
                    match d {
                        SnackDo::Send => self.set_reports(true),
                        SnackDo::DontSend => self.set_reports(false),
                        SnackDo::Logs => self.fail(recover::open_folder()),
                    }
                }
            }
            Id::SnackClose => self.snack = None,
        }
        self.idle_kick();
    }

    fn set_reports(&mut self, on: bool) {
        let r = report::set_consent(on, recover::state().restarted());
        self.consent = report::consent();
        self.fail(r);
    }

    fn mb_changed(&mut self) {
        let n = lc::parse_mb(&self.mb.text());
        self.keep("clipMb", n);
        self.clip.err.clear();
    }

    fn set_format(&mut self, now: Format) {
        let was = self.fmt();
        self.keep("clipFormat", now);
        if (was == Format::Gif) != (now == Format::Gif) {
            // GIF and video frame rates don't carry over either
            self.clip.fps = None;
            let res = self.clip.res.take();
            let auto = self.plan().h;
            self.clip.res = lc::res_after_format(was, now, res, self.source().h, auto);
        }
        self.clip.err.clear();
        self.audio_apply();
    }

    /// Customize starts from what Auto picked, so nothing changes until you pick something else; Auto
    /// puts resolution, frame rate and audio back to automatic.
    fn flip_custom(&mut self) {
        if self.custom() {
            (self.clip.res, self.clip.fps, self.clip.tracks) = (None, None, None);
            self.audio_apply();
        } else {
            let p = self.plan();
            (self.clip.res, self.clip.fps) = (Some(p.h), Some(p.f));
        }
        self.clip.err.clear();
    }

    pub fn show_search(&mut self, on: bool) {
        self.search_on = on;
        self.field = on.then_some(Field::Search);
        if !on && !self.search.is_empty() {
            self.search.set("");
            self.relist();
        }
    }

    // ---------- right-click menus ----------

    pub fn right_click(&mut self, x: f32, y: f32) {
        self.mouse_move(x, y);
        self.ctx = None;
        self.dirty = true;
        let it = |label, act| CtxItem { label, key: "", check: None, off: false, act };
        let line = || it("", Do::Line);
        let file = |f: &pl::VideoFile| {
            [
                it("Show in folder", Do::Show(f.path.clone())),
                it("Copy file", Do::CopyFile(f.path.clone())),
                it("Copy file path", Do::CopyPath(f.path.clone())),
            ]
        };
        let items = match self.hot {
            Some(id @ (Id::Mb | Id::Search)) => {
                self.field = Some(if id == Id::Mb { Field::Mb } else { Field::Search });
                let (none, empty) = self.edit().map_or((true, true), |e| (e.selected().is_empty(), e.is_empty()));
                let t = |label, key, off, act| CtxItem { label, key, check: None, off, act };
                vec![
                    t("Cut", "Ctrl+X", none, Do::Cut),
                    t("Copy", "Ctrl+C", none, Do::Copy),
                    t("Paste", "Ctrl+V", false, Do::Paste),
                    line(),
                    t("Select all", "Ctrl+A", empty, Do::SelectAll),
                ]
            }
            Some(Id::Item(i)) if i < self.files.len() => {
                let mut v = vec![it("Play", Do::Play(i)), line()];
                v.extend(file(&self.files[i]));
                v
            }
            Some(Id::Video) | None if !self.about.open => match self.cur() {
                None => vec![it("Open file…", Do::OpenFile), it("Open folder…", Do::OpenFolder), line(), it("About RadClip", Do::About)],
                Some(f) => {
                    let off = !self.ready();
                    let mut v = vec![
                        CtxItem { check: Some(self.looping_one()), ..it("Loop", Do::Loop) },
                        line(),
                        CtxItem { off, ..it("Copy frame", Do::CopyFrame) },
                        CtxItem { off, ..it("Save frame as…", Do::SaveFrame) },
                        line(),
                    ];
                    v.extend(file(f));
                    v.extend([line(), it("About RadClip", Do::About)]);
                    v
                }
            },
            _ => return,
        };
        self.ctx = Some(Ctx { at: (x, y), items, sel: None });
    }

    fn run(&mut self, d: Do) {
        match d {
            Do::Play(i) => self.load(i, true),
            Do::OpenFile => self.reqs.push(Req::PickFile),
            Do::OpenFolder => self.reqs.push(Req::PickFolder),
            Do::About => self.show_about(true),
            Do::Loop => self.set_loop_one(!self.looping_one()),
            Do::CopyFrame => self.reqs.push(Req::CopyFrame),
            Do::SaveFrame => {
                if let Some(f) = self.cur() {
                    let to = lc::save_path(&f.path, &f.name, &format!("_{}.png", lf::stamp(self.t)));
                    self.reqs.push(Req::SaveFrame { to });
                }
            }
            Do::Show(p) => self.fail(shell::show_in_folder(&p)),
            Do::CopyFile(p) => self.reqs.push(Req::CopyFile(p)),
            Do::CopyPath(p) => self.reqs.push(Req::CopyText(p, true)),
            Do::Cut => self.edit_key(EditKey::Cut, false, false),
            Do::Copy => self.edit_key(EditKey::Copy, false, false),
            Do::Paste => self.edit_key(EditKey::Paste, false, false),
            Do::SelectAll => self.edit_key(EditKey::All, false, false),
            Do::Line => {}
        }
    }

    // ---------- text boxes ----------

    fn edit(&mut self) -> Option<&mut crate::edit::Edit> {
        match self.field? {
            Field::Mb => Some(&mut self.mb),
            Field::Search => Some(&mut self.search),
        }
    }

    /// The letter a pointer is nearest in the active box.
    fn char_at(&self, x: f32) -> usize {
        let x = x - self.text_x;
        (0..self.stops.len()).min_by(|a, b| (self.stops[*a] - x).abs().total_cmp(&(self.stops[*b] - x).abs())).unwrap_or(usize::MAX)
    }

    fn edited(&mut self) {
        self.blink = Instant::now();
        self.dirty = true;
        match self.field {
            Some(Field::Mb) => self.mb_changed(),
            Some(Field::Search) => {
                self.list_scroll = 0.0;
                self.relist();
            }
            None => {}
        }
    }

    pub fn paste(&mut self, s: &str) {
        let s: String =
            if self.field == Some(Field::Mb) { s.chars().filter(|c| c.is_ascii_digit() || ".,".contains(*c)).collect() } else { s.into() };
        if let Some(e) = self.edit() {
            e.put(&s);
            self.edited();
        }
    }

    pub fn edit_key(&mut self, k: EditKey, shift: bool, ctrl: bool) {
        self.blink = Instant::now();
        self.dirty = true;
        let field = self.field;
        let Some(e) = self.edit() else { return };
        match k {
            EditKey::Left => e.step(-1, shift, ctrl),
            EditKey::Right => e.step(1, shift, ctrl),
            EditKey::Home => e.go(0, shift),
            EditKey::End => e.end(shift),
            EditKey::All => e.all(),
            EditKey::Back | EditKey::Delete => {
                e.delete(if k == EditKey::Back { -1 } else { 1 }, ctrl);
                self.edited();
            }
            EditKey::Cut | EditKey::Copy => {
                let s = e.selected();
                if s.is_empty() {
                    return;
                }
                if k == EditKey::Cut {
                    e.put("");
                    self.edited();
                }
                self.reqs.push(Req::CopyText(s, false));
            }
            EditKey::Paste => self.reqs.push(Req::PasteInto),
            EditKey::Enter if field == Some(Field::Mb) => self.export(),
            EditKey::Enter => {
                if let Some(i) = self.shown.first().copied() {
                    self.load(i, true);
                }
            }
            EditKey::Escape if field == Some(Field::Search) && !self.search.is_empty() => {
                self.search.set("");
                self.edited();
            }
            EditKey::Escape if field == Some(Field::Search) => self.show_search(false),
            EditKey::Escape => self.field = None,
        }
    }

    // ---------- the keyboard ----------

    /// Tab moves between the buttons on screen, in the order they're drawn.
    pub fn tab(&mut self, back: bool) {
        let ids: Vec<Id> = self.hits.iter().filter(|h| h.tab).map(|h| h.id).collect();
        self.idle_kick();
        self.dirty = true;
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        let i = self.tab.and_then(|t| ids.iter().position(|x| *x == t));
        let next = match (i, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        self.tab = Some(ids[next]);
        self.field = match ids[next] {
            Id::Mb => Some(Field::Mb),
            Id::Search => Some(Field::Search),
            _ => None,
        };
    }

    /// Enter, or Space on a button reached with Tab. False when there's nothing to press.
    pub fn press_tab(&mut self) -> bool {
        if let Some(i) = self.ctx.as_ref().and_then(|c| c.sel) {
            self.click(Id::Ctx(i));
            return true;
        }
        let Some(t) = self.tab.filter(|t| self.hits.iter().any(|h| h.tab && h.id == *t)) else { return false };
        match t {
            Id::FrameBack => self.step(-1),
            Id::FrameNext => self.step(1),
            t => self.click(t),
        }
        true
    }

    /// Up and down in an open right-click menu. False when there's none.
    pub fn menu_key(&mut self, d: i32) -> bool {
        let Some(c) = &mut self.ctx else { return false };
        let can: Vec<usize> = (0..c.items.len()).filter(|i| !c.items[*i].off && !matches!(c.items[*i].act, Do::Line)).collect();
        let n = can.len() as i32;
        let at = c.sel.and_then(|s| can.iter().position(|x| *x == s)).map_or(if d > 0 { -1 } else { 0 }, |x| x as i32);
        c.sel = can.get((at + d).rem_euclid(n.max(1)) as usize).copied();
        self.dirty = true;
        true
    }

    pub fn act(&mut self, a: Action, repeat: bool) {
        self.dirty = true;
        match a {
            Action::Toggle if repeat => {}
            Action::Toggle => self.toggle(),
            Action::SeekBy(s) if self.ready() => {
                self.seek_to(self.shown_t() + s);
                self.say(lp::seek_text(s));
            }
            Action::Volume(d) => {
                self.set_volume(self.volume + d, self.muted && d < 0.0);
                self.say(format!("{:.0}%", self.volume * 100.0));
            }
            Action::Step(d) => {
                if !repeat {
                    self.hold_start(d);
                }
            }
            Action::Rate(d) => self.set_rate(lp::step_rate(self.rate, d)),
            Action::Go(d) => self.go(d),
            Action::Fullscreen if !repeat => self.fullscreen(!self.full),
            Action::Mute if !repeat => self.mute(),
            Action::SeekFrac(f) => self.seek_to(self.dur() * f),
            Action::Info if !repeat => self.flip(Open::Info),
            Action::Clip if !repeat => self.flip(Open::Clip),
            Action::ClipSet(w) => self.clip_set(w),
            Action::Escape => self.escape(),
            _ => {}
        }
        self.idle_kick();
    }

    /// Escape closes the topmost open thing.
    fn escape(&mut self) {
        if self.ctx.is_some() {
            self.ctx = None;
        } else if self.about.open {
            self.show_about(false);
        } else if self.sort_open {
            self.sort_open = false;
        } else if self.open != Open::None {
            self.show(Open::None);
        } else if self.full {
            self.fullscreen(false);
        }
        self.tab = None;
    }

    pub fn typed(&mut self, c: char, shift: bool, repeat: bool) {
        if self.field.is_some() {
            if !c.is_control() {
                self.paste(&c.to_string());
            }
            return;
        }
        if c == ' ' && self.tab.is_some() && self.press_tab() {
            return;
        }
        if self.about.open {
            return;
        }
        if let Some(a) = keys::typed(c, shift) {
            self.act(a, repeat);
        }
    }

    // ---------- pictures made in the background ----------

    pub fn load_sheet(&mut self) {
        let (Some(f), Some(m)) = (self.cur(), &self.media) else { return };
        let (p, d, (w, h)) = (f.path.clone(), m.duration, m.size);
        self.spawn(move || {
            match thumbs::timeline(&p, d, w, h).and_then(|t| load_image(&t.sheet).map(|i| (t, i)).map_err(|e| e.message())) {
                Ok((t, px)) => Msg::Sheet(p, t, px),
                Err(_) => Msg::Path(String::new()),
            }
        });
    }

    /// Starts thumbnails: rows on screen first, else the video nearest the open one, one at a time.
    pub fn run_thumbs(&mut self) {
        // an export gets the CPU to itself, and so does opening a video
        if self.clip.busy || self.files.is_empty() || !self.ready() {
            return;
        }
        let side = self.open == Open::Side;
        let most = if side { std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(2, 6)) } else { 1 };
        while self.thumb_jobs < most {
            let t = &self.thumbs;
            let no_picture =
                |p: &&String| t.get(*p).is_none_or(|x| !x.loading && !x.bad && x.img.is_none() && (!x.known || x.path.is_some()));
            let picked = self.visible.iter().find(no_picture).cloned().map(|p| (p, true)).or_else(|| {
                let near = pl::nearest_first(self.idx.unwrap_or(0), self.files.len().min(4000));
                near.filter_map(|i| self.files.get(i))
                    .find(|f| t.get(&f.path).is_none_or(|x| !x.known && !x.loading))
                    .map(|f| (f.path.clone(), false))
            });
            let Some((p, picture)) = picked else { return };
            let x = self.thumbs.entry(p.clone()).or_default();
            (x.loading, x.wanted) = (true, picture);
            self.thumb_jobs += 1;
            self.spawn(move || {
                let t = thumbs::list_thumb(&p).unwrap_or(thumbs::ListThumb { thumb: None, dur: None });
                let px = t.thumb.as_deref().filter(|_| picture).and_then(|j| load_image(j).ok());
                Msg::Thumb(p, t, px)
            });
        }
    }

    /// Lets go of list pictures that haven't been on screen for a while.
    pub fn prune_pictures(&mut self) {
        let tick = self.thumb_tick;
        if self.thumbs.values().filter(|t| t.img.is_some()).count() > 250 {
            for t in self.thumbs.values_mut() {
                if tick.saturating_sub(t.used) > 2 {
                    t.img = None;
                }
            }
        }
    }

    fn clip_source_path(&self) -> &str {
        &self.clip.file
    }
    fn resort(&mut self) {
        self.sort_files();
    }
}

/// Where a tooltip for a box goes.
pub fn tip_spot(b: Rect, (w, h): (f32, f32), (ww, _): (f32, f32)) -> Rect {
    let y = b.y - h - 10.0;
    rect((b.cx() - w / 2.0).min(ww - w - 8.0).max(8.0), if y < 44.0 { b.bottom() + 10.0 } else { y }, w, h)
}

/// How long a "Copied" label stays.
pub fn copied_until() -> Instant {
    Instant::now() + Duration::from_secs(2)
}
