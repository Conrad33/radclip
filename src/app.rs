//! The app's state and what everything does. ui/ draws it; window.rs passes it input and carries out
//! what it asks of Windows.

use crate::about::BuildInfo;
use crate::clip::{ClipDone, ClipState, Format};
use crate::encoders::Encoders;
use crate::engine::{Engine, Media, Now};
use crate::logic::{audio as la, clip as lc, format as lf, frames as lfr, player as lp, playlist as pl, range as lr, subs as ls};
use crate::picture::Pixels;
use crate::probe::{Probe, TrackInfo};
use crate::recover::{Cause, Resume};
use crate::report::Consent;
use crate::settings::Settings;
use crate::thumbs::{CacheInfo, Thumbs};
use crate::update::UpdateInfo;
use crate::{clip, e4d, folder, frames, probe, recover, report, shell, subs, thumbs, update};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

pub use lr::Edge;

/// A picture on the graphics card.
pub type Image = egui::TextureHandle;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Page {
    Main,
    Speed,
    Audio,
    Subs,
    /// how subtitles look
    SubLook,
    /// the choices of one of those, by its place in `subs::STYLES`
    SubStyle(usize),
}

/// One open panel at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Open {
    None,
    Settings,
    Clip,
    Info,
    Side,
}

/// Things only the window can do.
#[derive(Debug)]
pub enum Req {
    Minimize,
    ToggleMax,
    Close,
    Fullscreen(bool),
    /// keep the window above other windows, or not
    OnTop(bool),
    Title(String),
    PickFile,
    PickFolder,
    /// another window, in a copy of the app of its own, with this video in it or none
    NewWindow(Option<String>),
    SaveClip {
        from: String,
        to: String,
        gif: bool,
    },
    SaveFrame {
        to: String,
    },
    CopyFrame,
    CopyText(String, bool),
    CopyFile(String),
    /// drag the finished clip out to a folder or another app, as a copy
    DragClip(String),
    PasteInto,
    /// a small still of the frame on screen, for the finished clip
    Still,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SnackDo {
    Send,
    DontSend,
    Logs,
}
pub struct Snack {
    pub text: String,
    pub buttons: Vec<(&'static str, SnackDo)>,
    pub until: Option<Instant>,
}

#[derive(Default)]
pub struct ClipUi {
    pub s: f64,
    pub e: f64,
    /// the video the range is for
    pub file: String,
    /// tracks picked; None for Auto
    pub tracks: Option<Vec<usize>>,
    pub busy: bool,
    pub pct: f64,
    pub done: bool,
    pub err: String,
    pub last: Option<ClipDone>,
    pub saved: Option<String>,
    /// the finished clip is being copied to where it was saved
    pub saving: bool,
    /// height, rate, format, length and size limit of the last export
    pub meta: Option<(u32, f64, Format, f64, f64)>,
    pub still: Option<Image>,
    /// the same still's pixels, for the picture under the pointer while it's dragged out
    pub still_px: Option<Pixels>,
    pub copied: Option<Instant>,
    /// resolution and rate picks under Custom (a GIF's only the rate); both None for Auto
    pub res: Option<u32>,
    pub fps: Option<f64>,
    /// the video the test GIF measured, and its bytes per pixel per frame (None if it failed, so Auto
    /// guesses)
    pub gif_bpp: Option<(String, Option<f64>)>,
    /// a test GIF is being made
    pub gif_testing: bool,
    /// Export was pressed for a GIF before the test GIF was done: it starts when it is
    pub waiting: bool,
}

#[derive(Default)]
pub struct About {
    pub open: bool,
    pub diag: bool,
    pub stat: (String, String),
    pub upd: Option<UpdateInfo>,
    pub busy: bool,
    pub installing: bool,
    pub cache: Option<CacheInfo>,
    pub copied: Option<Instant>,
}

#[derive(Default)]
pub struct Thumb {
    pub path: Option<String>,
    pub dur: Option<f64>,
    pub img: Option<Image>,
    /// when it was last on screen
    pub used: u64,
    pub loading: bool,
    pub known: bool,
    pub wanted: bool,
    pub bad: bool,
    /// some of the game's files weren't here for a recording's picture, and how often it was tried with
    /// downloading them
    pub lacks: bool,
    pub tries: u8,
}

/// Pictures that arrived and need putting on the graphics card.
pub enum Fresh {
    Thumb(String),
    Sheet(Thumbs),
    Still,
}

pub struct Sheet {
    pub t: Thumbs,
    pub img: Image,
}

pub struct Target {
    folder: String,
    files: Vec<pl::VideoFile>,
    start: Option<String>,
}

pub enum Msg {
    Target(Result<Target, String>, Opened),
    Times(String, Option<Vec<f64>>),
    Probe(String, Result<Probe, String>),
    /// the subtitle files beside a video
    Subs(String, Vec<(ls::Track, Vec<ls::Cue>)>),
    /// a font for the subtitles
    SubFont(&'static str, Option<&'static [u8]>),
    Thumb(String, thumbs::ListThumb, Option<Pixels>),
    /// a recording's files were downloaded ahead of time
    Fetched(String, Result<(), String>),
    /// the timeline previews, or None if they couldn't be made
    Sheet(String, Option<(Thumbs, Pixels)>),
    Encoders(Box<Encoders>),
    Progress(f64),
    /// the test GIF's video and bytes per pixel per frame, or why it failed
    GifTest(String, Result<f64, String>),
    Exported(Result<ClipDone, String>),
    /// a finished clip, copied to where it was saved, or why not
    Saved(String, String, Result<(), String>),
    Update(Result<Option<UpdateInfo>, String>, bool),
    Installed(Result<(), String>),
    Cache(CacheInfo),
    /// another start of the app passed on its file (or nothing)
    Path(String),
    /// a new window started, or why it didn't
    NewWindow(Result<(), String>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opened {
    /// a folder: start its first video
    Fresh,
    /// the folder around a video that's already opening
    Around,
    /// read again after saving into it
    Again,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Drag {
    Seek,
    Edge(Edge),
    Volume,
}

/// A frame key or button held down.
struct Hold {
    dir: i32,
    /// it steps by the game's ticks, each once the one before is there, instead of at `next`
    tick: bool,
    next: Instant,
}

/// A step to another of the game's ticks, with what happens in between shown on the way.
struct Glide {
    dir: i32,
    at: f64,
    to: f64,
    /// when it last moved
    moved: Instant,
}

/// The least time between two pictures on the way.
const GLIDE_PACE: Duration = Duration::from_millis(8);

/// Up next: the folder's videos, their order, the search and the thumbnails.
#[derive(Default)]
pub struct List {
    pub files: Vec<pl::VideoFile>,
    pub idx: Option<usize>,
    pub folder: String,
    pub sort: pl::Sort,
    /// places in `files` the list shows
    pub shown: Vec<usize>,
    /// the list scrolls to the open video, or to the top, at the next drawing
    pub show_cur: bool,
    pub to_top: bool,
    hist: Vec<String>,
    seen: HashSet<String>,
    /// with shuffle on, the next video is picked ahead, so its preview is the one that plays
    planned: Option<(String, String, Option<HashSet<String>>)>,
    pub thumbs: HashMap<String, Thumb>,
    pub visible: Vec<String>,
    pub thumb_jobs: usize,
    pub thumb_tick: u64,
    /// recordings that have all of the game's files they need, or can't be read
    pub got: HashSet<String>,
    /// the recording whose files are being downloaded ahead of time, until this is false
    pub getting: Option<(String, Arc<AtomicBool>)>,
    /// nothing is downloaded ahead of time until then, after that failed
    pub rest: Option<Instant>,
    pub search_on: bool,
    pub search: String,
    /// the search box takes the keyboard at the next drawing
    pub focus_search: bool,
}

/// The playback options, kept between runs.
pub struct Prefs {
    pub rate: f64,
    pub volume: f64,
    pub muted: bool,
    /// play the next video at the end
    pub auto: bool,
    pub loop_all: bool,
    pub loop_one: bool,
    /// the window stays above other windows
    pub on_top: bool,
    pub shuf: bool,
    /// subtitles are on, in videos that have them
    pub subs: bool,
    pub sub_look: ls::Look,
}

/// The open video's subtitles.
#[derive(Default)]
pub struct Subs {
    /// what's been read of each track in the video
    inside: Vec<Vec<ls::Cue>>,
    /// the files beside it
    files: Vec<(ls::Track, Vec<ls::Cue>)>,
    /// the track picked in this video, by its place in `App::sub_tracks`
    sel: Option<usize>,
    /// what's on screen now
    pub shown: Vec<String>,
    /// the fonts from Windows' folder asked for so far, by file; None until it's read, or if it can't be
    pub fonts: Vec<(&'static str, Option<&'static [u8]>)>,
}

/// What the Video info panel shows: ffprobe's facts and the frame times.
#[derive(Default)]
pub struct Info {
    pub probe: Option<Probe>,
    pub probe_err: bool,
    probing: bool,
    pub times: Option<Vec<f64>>,
    pub counting: bool,
}

/// The window's state, and what's shown over the video besides the controls.
pub struct Win {
    /// a right-click or other menu is open
    pub menu: bool,
    pub snack: Option<Snack>,
    pub osd: Option<(String, Instant)>,
    pub flash: Option<(bool, Instant)>,
    pub full: bool,
    pub maxed: bool,
    /// a file is being dragged over the window
    pub drop: bool,
    /// when the controls hide; None keeps them
    idle_at: Option<Instant>,
    pub idle: bool,
    pub size: (f32, f32),
    pub drag: Option<Drag>,
}

pub struct App {
    pub engine: Engine,
    pub set: Settings,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    wake: Arc<dyn Fn() + Send + Sync>,
    pub reqs: Vec<Req>,
    /// something changed: draw again
    pub dirty: bool,

    /// Up next: the folder, its order, search and thumbnails
    pub list: List,
    /// pictures that arrived and need putting on the graphics card
    pub fresh: Vec<(Fresh, Pixels)>,

    // playback
    pub media: Option<Media>,
    pub playing: bool,
    pub t: f64,
    pos: Option<f64>,
    pub scrub: Option<f64>,
    scrub_next: Option<f64>,
    stepped: bool,
    step_q: i32,
    hold: Option<Hold>,
    glide: Option<Glide>,
    resume: Option<Resume>,
    loaded: bool,
    pub error: bool,
    /// nothing has been shown yet, since this moment
    pub starting: Option<Instant>,
    /// the middle mouse button turning a recording's camera
    pub turn: e4d::Turn,
    /// the keys moving what it looks at
    pub roam: e4d::Roam,
    /// the playback options kept between runs
    pub prefs: Prefs,
    pub a_sel: Option<Vec<usize>>,
    pub a_n: usize,
    pub subs: Subs,
    /// the Video info panel's facts
    pub info: Info,
    pub sheet: Option<Sheet>,
    pub sheet_at: Option<Instant>,
    /// false once the file it was made for isn't open any more
    pub sheet_for: Arc<AtomicBool>,
    noted: Instant,

    // the window
    pub open: Open,
    pub page: Page,
    pub clip: ClipUi,
    pub enc: Option<Encoders>,
    enc_loading: bool,
    pub exporter: Arc<ClipState>,
    pub about: About,
    upd_at: Option<Instant>,
    pub build: BuildInfo,
    pub consent: Consent,
    /// the window's state and what's shown over the video
    pub win: Win,
    /// the max size box's text
    pub mb: String,
    save_at: Option<Instant>,
}

const NEVER: Duration = Duration::from_hours(1);
/// How long not to download anything ahead of time after that failed.
const REST: Duration = Duration::from_mins(5);

impl App {
    pub fn new(engine: Engine, wake: Arc<dyn Fn() + Send + Sync>) -> App {
        let set = Settings::load();
        let (tx, rx) = mpsc::channel();
        let now = Instant::now();
        let mb: f64 = set.get("clipMb", 20.0);
        let mut a = App {
            engine,
            tx,
            rx,
            wake,
            reqs: vec![],
            dirty: true,
            fresh: vec![],
            list: List { sort: pl::Sort::parse(&set.get("sort", String::new())), ..List::default() },
            media: None,
            playing: false,
            t: 0.0,
            pos: None,
            scrub: None,
            scrub_next: None,
            stepped: false,
            step_q: 0,
            hold: None,
            glide: None,
            resume: None,
            loaded: false,
            error: false,
            starting: None,
            prefs: Prefs {
                rate: set.get("rate", 1.0f64).clamp(0.25, 2.0),
                volume: set.get("vol", 1.0f64).clamp(0.0, 1.0),
                muted: set.get("muted", false),
                auto: set.get("auto", true),
                loop_all: set.get("loopAll", false),
                loop_one: set.get("loopOne", false),
                on_top: set.get("onTop", false),
                shuf: set.get("shuf", false),
                subs: set.get("subs", false),
                sub_look: ls::checked_look(set.get("subLook", ls::start_look())),
            },
            a_sel: None,
            a_n: 0,
            subs: Subs::default(),
            info: Info::default(),
            sheet: None,
            sheet_at: None,
            sheet_for: Arc::default(),
            noted: now,
            open: Open::None,
            page: Page::Main,
            clip: ClipUi::default(),
            enc: None,
            enc_loading: false,
            exporter: Arc::default(),
            about: About::default(),
            upd_at: None,
            build: BuildInfo::current(),
            consent: Consent::Ask,
            turn: e4d::Turn::default(),
            roam: e4d::Roam::default(),
            win: Win {
                menu: false,
                snack: None,
                osd: None,
                flash: None,
                full: false,
                maxed: false,
                drop: false,
                idle_at: None,
                idle: false,
                size: (1280.0, 800.0),
                drag: None,
            },
            mb: if mb > 0.0 { mb.to_string() } else { String::new() },
            save_at: None,
            set,
        };
        a.engine.audio().set_rate(a.prefs.rate);
        a.apply_volume();
        let show = e4d::Show {
            screen: a.set.get("gameInterface", true),
            clicks: a.set.get("gameClicks", true),
            roofs: a.set.get("gameRoofs", true),
            tile: a.set.get("gameTile", false),
        };
        a.engine.look(|v| v.show = show);
        let found: Option<UpdateInfo> = a.set.get("updFound", None);
        a.about.upd = found.filter(|u| lf::ver_newer(&u.version, a.build.version));
        let due = now_ms() - a.set.get("updChecked", 0.0) > 20.0 * 3600e3;
        // tests never ask GitHub
        if a.set.get("autoUpdate", true) && due && !cfg!(test) {
            a.upd_at = Some(now + Duration::from_secs(6));
        }
        a
    }

    /// Where a start begins: after a crash restart what was open, else the file it was given.
    pub fn start(&mut self, resume: Option<Resume>, cause: Option<Cause>, path: Option<String>) {
        self.starting = Some(Instant::now());
        self.resume.clone_from(&resume);
        match resume.map(|r| r.path).or(path) {
            Some(p) => self.open_path(&p),
            None => self.starting = None,
        }
        self.consent = report::consent();
        let Some(c) = cause else { return };
        let what = match c {
            Cause::Hang => "RadPlayer restarted after it stopped responding",
            Cause::Crash => "RadPlayer restarted after a crash",
        };
        // the first crash asks about crash reports; after that it only offers the log
        self.win.snack = Some(if self.consent == Consent::Ask {
            let buttons = vec![("Send", SnackDo::Send), ("Don't send", SnackDo::DontSend)];
            Snack { text: format!("{what}. Send crash reports?"), buttons, until: None }
        } else {
            Snack {
                text: what.into(),
                buttons: vec![("Open crash logs", SnackDo::Logs)],
                until: Some(Instant::now() + Duration::from_secs(10)),
            }
        });
    }

    /// Runs something slow off the main thread and gets its message back.
    pub fn spawn(&self, f: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            // SAFETY: COM for this thread's image decoding.
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            let _ = tx.send(f());
            wake();
        });
    }

    pub fn post(&self, m: Msg) {
        let _ = self.tx.send(m);
    }

    pub fn say(&mut self, s: impl Into<String>) {
        self.say_for(s, Duration::from_millis(700));
    }

    fn say_for(&mut self, s: impl Into<String>, long: Duration) {
        self.win.osd = Some((s.into(), Instant::now() + long));
        self.dirty = true;
    }

    fn save_soon(&mut self) {
        self.save_at = Some(Instant::now() + Duration::from_millis(500));
        self.dirty = true;
    }
    pub fn keep(&mut self, key: &str, v: impl serde::Serialize) {
        self.set.set(key, v);
        self.save_soon();
    }

    pub fn cur(&self) -> Option<&pl::VideoFile> {
        self.list.files.get(self.list.idx?)
    }
    pub fn dur(&self) -> f64 {
        self.media.as_ref().map_or(0.0, |m| m.duration)
    }
    pub fn ready(&self) -> bool {
        self.loaded && self.dur() > 0.0
    }
    /// The open file is audio: it has a still, no frames to step through or clip.
    pub fn audio_only(&self) -> bool {
        self.media.as_ref().is_some_and(|m| !m.video)
    }
    /// A typical frame's length.
    pub fn fd(&self) -> f64 {
        self.media.as_ref().filter(|m| m.fps > 0.0).map_or(1.0 / 30.0, |m| 1.0 / m.fps)
    }

    // ---------- opening ----------

    /// Opens a file or folder. A file starts right away; the folder around it is read meanwhile.
    pub fn open_path(&mut self, path: &str) {
        let p = std::path::PathBuf::from(path);
        let meta = match std::fs::metadata(&p) {
            Ok(m) => m,
            Err(e) => {
                self.starting = None;
                return self.say(format!("Can't open {path}: {e}"));
            }
        };
        if meta.is_dir() {
            return self.spawn(move || Msg::Target(read_folder(&p, None), Opened::Fresh));
        }
        self.list.files = vec![folder::item(&p, &meta)];
        self.list.folder.clear();
        self.reset_list();
        self.load(0, true);
        self.spawn(move || {
            let r = p.parent().ok_or_else(|| "That file has no folder".to_string()).and_then(|d| read_folder(d, Some(&p)));
            Msg::Target(r, Opened::Around)
        });
    }

    fn reset_list(&mut self) {
        self.list.idx = None;
        self.list.search.clear();
        self.list.hist.clear();
        self.list.seen.clear();
        self.list.planned = None;
        self.list.to_top = true;
        self.relist();
    }

    /// Works out which rows the list shows.
    pub fn relist(&mut self) {
        self.list.shown = pl::search(&self.list.files, &self.list.search);
        self.dirty = true;
    }

    pub fn sort_files(&mut self) {
        let keep = self.cur().map(|f| f.path.clone());
        pl::sort_files(&mut self.list.files, self.list.sort);
        self.list.idx = keep.and_then(|k| self.list.files.iter().position(|f| f.path == k));
        self.list.show_cur = true;
        self.relist();
    }

    fn opened(&mut self, r: Result<Target, String>, how: Opened) {
        let t = match r {
            Ok(t) => t,
            Err(e) => {
                if how == Opened::Fresh {
                    self.starting = None;
                    self.say(e);
                }
                return;
            }
        };
        match how {
            Opened::Fresh => {
                if t.files.is_empty() {
                    self.starting = None;
                    return self.say("No playable videos found there");
                }
                self.list.files = t.files;
                self.list.folder = t.folder;
                self.reset_list();
                self.sort_files();
                self.load(0, true);
            }
            Opened::Around | Opened::Again => {
                // only if that video is still the open one
                let Some(cur) = self.cur().cloned() else { return };
                if t.start.as_deref().map(str::to_lowercase) != Some(cur.path.to_lowercase()) {
                    return;
                }
                self.list.files = t.files;
                self.list.folder = t.folder;
                // keep the path as it was opened, whatever its case in the folder
                match self.list.files.iter_mut().find(|f| f.path.to_lowercase() == cur.path.to_lowercase()) {
                    Some(f) => f.path.clone_from(&cur.path),
                    None => self.list.files.push(cur.clone()),
                }
                self.list.idx = self.list.files.iter().position(|f| f.path == cur.path);
                self.sort_files();
            }
        }
    }

    fn refresh(&mut self) {
        let Some(p) = self.cur().map(|f| std::path::PathBuf::from(&f.path)) else { return };
        self.spawn(move || Msg::Target(p.parent().ok_or_else(String::new).and_then(|d| read_folder(d, Some(&p))), Opened::Again));
    }

    /// Whether what's open is a recording of a game, which is drawn here and can be looked around in.
    pub fn recording(&self) -> bool {
        self.cur().is_some_and(|f| e4d::is_recording(&f.path))
    }

    /// Whether the open recording is seen from a camera that can be moved, instead of the game's own:
    /// `None` if there's nothing to go back to from it.
    pub fn free_camera(&self) -> Option<bool> {
        let v = self.engine.view();
        self.recording().then(|| self.engine.orbit().map(|_| !v.recorded).or(v.loose.map(|_| true))).flatten()
    }

    /// Whether the open recording's camera has left the player.
    pub fn away(&self) -> bool {
        self.recording() && self.engine.view().loose.is_some()
    }

    /// Goes to the game's own camera, or to one that starts from where it is and can be moved, and says so.
    pub fn see_as_recorded(&mut self, yes: bool) {
        if !yes && self.recording() && self.free_camera() != Some(true) {
            // longer than others: the eyes are on what moves
            self.say_for("Free camera enabled", Duration::from_millis(1500));
        }
        let from = self.engine.orbit().filter(|_| !yes && self.engine.view().recorded);
        self.engine.look(|v| (v.camera, v.recorded, v.loose) = (from.unwrap_or(v.camera), yes, v.loose.filter(|_| !yes)));
        if yes {
            self.roam = e4d::Roam::default();
        }
    }

    /// What's shown of the game in the open recording, and what there is of it.
    pub fn game_shown(&self) -> Option<(e4d::Show, e4d::Show)> {
        self.engine.has().filter(|_| self.recording() && self.ready()).map(|has| (self.engine.view().show, has))
    }

    pub fn show_game(&mut self, show: e4d::Show) {
        self.engine.look(|v| v.show = show);
        self.keep("gameInterface", show.screen);
        self.keep("gameClicks", show.clicks);
        self.keep("gameRoofs", show.roofs);
        self.keep("gameTile", show.tile);
    }

    /// What a clip of the open recording needs to know.
    pub fn shot(&self) -> Option<e4d::Shot> {
        let v = self.engine.view();
        self.recording().then_some(e4d::Shot { camera: v.camera, recorded: v.recorded, loose: v.loose, show: v.show })
    }

    /// Tries again to download the game's files the open recording needs.
    pub fn game_files_again(&mut self) {
        if self.recording() {
            // it's the same recording, so the clip being made of it stays
            let clip = (self.open == Open::Clip).then(|| std::mem::take(&mut self.clip));
            self.reopen();
            if let Some(clip) = clip {
                self.clip = clip;
                self.show(Open::Clip);
            }
        }
        self.dirty = true;
    }

    pub fn load(&mut self, i: usize, play: bool) {
        let Some(f) = self.list.files.get(i).cloned() else { return };
        let recording = e4d::is_recording(&f.path);
        if recording && self.cur().is_none_or(|c| c.path != f.path) {
            self.engine.look(|v| (v.camera, v.recorded, v.loose) = (e4d::Camera::default(), true, None));
            (self.turn, self.roam) = (e4d::Turn::default(), e4d::Roam::default());
        }
        self.list.idx = Some(i);
        pl::visit(&mut self.list.hist, &f.path);
        self.list.seen.insert(f.path.clone());
        let r = self.resume.take().filter(|r| r.path == f.path);
        let at = r.as_ref().map_or(0.0, |r| r.at);
        self.playing = play && r.as_ref().is_none_or(|r| r.playing);
        self.engine.open(&f.path, at);
        self.engine.play(self.playing, None);
        (self.media, self.loaded, self.error, self.stepped, self.step_q) = (None, false, false, false, 0);
        self.glide = None;
        (self.scrub, self.scrub_next, self.pos, self.t) = (None, None, Some(at), at);
        (self.info.probe, self.info.probe_err, self.info.probing) = (None, false, false);
        (self.info.times, self.info.counting) = (None, true);
        (self.sheet, self.sheet_at) = (None, None);
        std::mem::replace(&mut self.sheet_for, Arc::new(AtomicBool::new(true))).store(false, Ordering::Relaxed);
        self.subs = Subs { fonts: std::mem::take(&mut self.subs.fonts), ..Default::default() };
        self.win.drag = None;
        report::note_video(&f.path);
        self.reqs.push(Req::Title(f.name.clone()));
        let p = f.path.clone();
        self.spawn(move || {
            // a recording has no frames of its own
            let t = if recording { None } else { frames::frame_times(&p).ok().filter(|t| t.len() > 1) };
            Msg::Times(p, t)
        });
        if self.open == Open::Info {
            self.load_probe();
        }
        // a clip is for one video: another one closes the panel, unless it's showing an export's progress
        if !self.clip.busy {
            self.clip.file.clear();
            if self.open == Open::Clip {
                self.show(Open::None);
            }
        }
        self.list.show_cur = true;
        self.idle_kick();
        self.dirty = true;
    }

    /// Runs `f` with the opening video counted as loaded, from what the engine knew when it made the
    /// early picture (its length). A video counts as loaded once its first frame is on the graphics
    /// card, and the interface drawn over the early picture (first.rs) comes before that: without this
    /// it would leave out the controls.
    pub fn as_loaded<R>(&mut self, f: impl FnOnce(&mut App) -> R) -> R {
        let early = self.engine.early_media();
        if self.loaded || early.is_none() {
            return f(self);
        }
        let kept = (self.starting.take(), std::mem::replace(&mut self.media, early));
        let r = f(self);
        (self.starting, self.media) = kept;
        r
    }

    /// The video's size and length are known and its first frame is up.
    fn on_loaded(&mut self) {
        self.loaded = true;
        self.starting = None;
        self.sheet_at = Some(Instant::now() + Duration::from_millis(400));
        if let Some(p) = self.cur().map(|f| f.path.clone()) {
            self.spawn(move || {
                let found = subs::beside(&p);
                Msg::Subs(p, found)
            });
        }
        self.audio_apply();
        // track names and default flags come from the file's details
        if self.n_tracks() > 1 && !self.recording() {
            self.load_probe();
        }
        if self.open == Open::Clip && !self.clip.busy {
            if self.audio_only() {
                self.show(Open::None);
            } else if self.clip.file != self.cur().map_or("", |f| &f.path) {
                self.clip_new_file();
            }
        }
    }

    pub fn load_probe(&mut self) {
        if self.info.probing || self.info.probe.is_some() || self.info.probe_err {
            return;
        }
        let Some(p) = self.cur().map(|f| f.path.clone()) else { return };
        self.info.probing = true;
        self.spawn(move || {
            let r = if e4d::is_recording(&p) { Ok(probe::Probe::default()) } else { probe::probe(&p) };
            Msg::Probe(p, r)
        });
    }

    // ---------- transport ----------

    pub fn toggle(&mut self) {
        if self.list.idx.is_none() || self.error {
            return;
        }
        self.set_playing(!self.playing);
    }

    pub fn set_playing(&mut self, on: bool) {
        self.glide = None;
        if on {
            let from = if self.clip_range().is_some_and(|(_, e)| self.t >= e - self.fd()) {
                Some(self.clip.s)
            } else if self.engine.at_last() && self.t >= self.dur() - self.fd() * 1.5 {
                Some(0.0)
            } else {
                std::mem::take(&mut self.stepped).then_some(self.t)
            };
            if from.is_some() {
                self.pos = from;
            }
            self.stepped = false;
            self.engine.play(true, from);
        } else {
            self.engine.play(false, None);
            self.win.idle = false;
        }
        if on != self.playing {
            self.win.flash = Some((on, Instant::now()));
        }
        self.playing = on;
        self.note(true);
        self.idle_kick();
        self.dirty = true;
    }

    /// The clip range while the clip panel is open.
    pub fn clip_range(&self) -> Option<(f64, f64)> {
        (self.open == Open::Clip && self.clip.e > 0.0).then_some((self.clip.s, self.clip.e))
    }

    pub fn seek_to(&mut self, t: f64) {
        if !self.ready() {
            return;
        }
        let free = matches!(self.win.drag, Some(Drag::Edge(_)));
        let t = lp::seek_limit(t, self.dur(), self.clip_range().filter(|_| !free));
        self.pos = Some(t);
        self.stepped = false;
        self.step_q = 0;
        self.glide = None;
        self.engine.seek(t);
        self.dirty = true;
    }

    /// While dragging: the bar follows the pointer, and only the newest position is fetched.
    pub fn scrub_to(&mut self, t: f64) {
        if !self.ready() {
            return;
        }
        let free = matches!(self.win.drag, Some(Drag::Edge(_)));
        let t = lp::seek_limit(t, self.dur(), self.clip_range().filter(|_| !free));
        self.scrub = Some(t);
        if self.engine.seeking() {
            self.scrub_next = Some(t);
        } else {
            self.seek_to(t);
        }
        self.dirty = true;
    }

    /// The time the seek bar and clock show.
    pub fn shown_t(&self) -> f64 {
        self.scrub.or(self.pos).unwrap_or(self.t)
    }

    pub fn step(&mut self, n: i32) {
        if !self.ready() {
            return;
        }
        if self.playing {
            self.set_playing(false);
            self.win.flash = None;
        }
        self.glide = None;
        self.step_q = (self.step_q + n).clamp(-3, 3);
        self.run_steps();
    }

    /// Whether steps can go to a time: with the clip panel open, they stay in the clip.
    fn kept(&self, t: f64) -> bool {
        self.clip_range().is_none_or(|(s, e)| t >= s - 0.0005 && t <= e + 0.0005)
    }

    /// Goes to the game's next tick in a recording, or the one before, and shows what happens in between at the
    /// playback speed. While it's still on the way, another step goes on from where that one goes.
    pub fn step_tick(&mut self, dir: i32) {
        if !self.ready() || !self.recording() {
            return;
        }
        if self.playing {
            self.set_playing(false);
            self.win.flash = None;
        }
        let from = self.glide.as_ref().filter(|g| g.dir == dir).map_or_else(|| self.shown_t(), |g| g.to);
        if let Some(to) = self.engine.game_tick(from, dir).filter(|t| self.kept(*t)) {
            self.step_q = 0;
            self.glide = Some(Glide { dir, at: from, to, moved: Instant::now() });
            self.dirty = true;
        }
    }

    /// Moves a step between ticks along.
    fn run_glide(&mut self, now: Instant) {
        if self.engine.seeking() {
            return;
        }
        let Some(g) = self.glide.as_mut().filter(|g| now.saturating_duration_since(g.moved) >= GLIDE_PACE) else { return };
        // it waits for a picture that takes long, instead of leaving out what came after it
        let by = now.saturating_duration_since(g.moved).as_secs_f64().min(0.1) * self.prefs.rate;
        g.moved = now;
        g.at = if g.dir > 0 { (g.at + by).min(g.to) } else { (g.at - by).max(g.to) };
        let (t, there, dir) = (g.at, g.at == g.to, g.dir);
        self.pos = Some(t);
        self.engine.seek(t);
        self.dirty = true;
        if there {
            self.glide = None;
            if self.hold.as_ref().is_some_and(|h| h.tick && h.dir == dir) {
                self.step_tick(dir);
            }
        }
    }

    /// Steps go to the next frame, or in a recording to the game's next cycle, every 20 ms.
    fn run_steps(&mut self) {
        while self.step_q != 0 && !self.engine.seeking() {
            let dir = self.step_q.signum();
            if self.recording() {
                let Some(t) = self.engine.stop(dir).filter(|t| self.kept(*t)) else {
                    self.step_q = 0;
                    return;
                };
                self.step_q -= dir;
                self.pos = Some(t);
                // the sound goes along, so playing goes on from here as it is
                self.engine.seek(t);
                self.dirty = true;
                return;
            }
            if let Some((s, e)) = self.clip_range()
                && ((dir < 0 && self.t <= s + 0.0005) || (dir > 0 && self.t + self.fd() > e + 0.0005))
            {
                self.step_q = 0;
                return;
            }
            if !self.engine.step(dir) {
                // at either end there's nowhere to go; otherwise the decoder needs a moment
                if dir < 0 || self.engine.at_last() {
                    self.step_q = 0;
                }
                return;
            }
            self.step_q -= dir;
            self.stepped = true;
            self.pos = None;
            self.t = self.engine.now().t;
            self.dirty = true;
        }
    }

    /// Steps, and goes on until `hold_end`: by frames, or by the game's ticks.
    pub fn hold_start(&mut self, dir: i32, tick: bool) {
        if self.hold.as_ref().is_none_or(|h| (h.dir, h.tick) != (dir, tick)) {
            self.hold = Some(Hold { dir, tick, next: Instant::now() + Duration::from_millis(300) });
            if tick { self.step_tick(dir) } else { self.step(dir) }
        }
    }
    pub fn hold_end(&mut self) {
        self.hold = None;
    }

    pub fn set_rate(&mut self, r: f64) {
        self.prefs.rate = r;
        self.engine.audio().set_rate(r);
        self.keep("rate", r);
        self.say(format!("{r}×"));
    }

    fn apply_volume(&self) {
        self.engine.audio().set_volume(if self.prefs.muted { 0.0 } else { self.prefs.volume as f32 });
    }
    pub fn set_volume(&mut self, v: f64, muted: bool) {
        self.prefs.volume = (v.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        self.prefs.muted = muted;
        self.apply_volume();
        self.keep("vol", self.prefs.volume);
        self.keep("muted", muted);
    }
    pub fn mute(&mut self) {
        let v = if self.prefs.muted && self.prefs.volume == 0.0 { 0.5 } else { self.prefs.volume };
        self.set_volume(v, !self.prefs.muted);
    }

    pub fn fullscreen(&mut self, on: bool) {
        self.win.full = on;
        self.reqs.push(Req::Fullscreen(on));
        self.dirty = true;
    }

    /// Keeps the window above other windows; saved between runs.
    pub fn set_on_top(&mut self, on: bool) {
        self.prefs.on_top = on;
        self.keep("onTop", on);
        self.reqs.push(Req::OnTop(on));
        self.say(if on { "Always on top" } else { "Always on top off" });
    }

    /// Shows the controls, and hides them again after 2.5 s of no movement while playing.
    pub fn idle_kick(&mut self) {
        self.dirty |= self.win.idle;
        self.win.idle = false;
        self.win.idle_at = Some(Instant::now() + Duration::from_millis(2500));
    }
    fn may_idle(&self) -> bool {
        self.playing
            && self.win.drag.is_none()
            && !matches!(self.open, Open::Settings | Open::Clip | Open::Info)
            && !self.win.menu
            && !self.about.open
    }

    // ---------- next and previous ----------

    pub fn shuffling(&self) -> bool {
        self.prefs.auto && self.prefs.shuf
    }
    fn next_opts(&self, manual: bool) -> pl::NextOpts {
        pl::NextOpts { shuffle: self.shuffling(), auto: self.prefs.auto, loop_all: self.prefs.loop_all, manual }
    }

    fn next_idx(&mut self, manual: bool) -> Option<usize> {
        let i = self.list.idx?;
        if let Some((from, path, fresh)) = self.list.planned.take()
            && self.shuffling()
            && from == self.list.files[i].path
            && (manual || fresh.is_none() || self.prefs.loop_all)
            && let Some(j) = self.list.files.iter().position(|f| f.path == path)
        {
            if let Some(s) = fresh {
                self.list.seen = s;
            }
            return Some(j);
        }
        let (n, fresh) = pl::next_index(&self.list.files, i, self.next_opts(manual), &self.list.seen, random);
        if let Some(s) = fresh {
            self.list.seen = s;
        }
        n
    }

    /// The video next would play, without moving on.
    pub fn peek_next(&mut self) -> Option<usize> {
        let i = self.list.idx?;
        if !self.shuffling() {
            return pl::next_index(&self.list.files, i, self.next_opts(true), &self.list.seen, random).0;
        }
        let here = self.list.files[i].path.clone();
        let find = |files: &[pl::VideoFile], p: &str| files.iter().position(|f| f.path == p);
        if let Some(j) = self.list.planned.as_ref().filter(|p| p.0 == here).and_then(|p| find(&self.list.files, &p.1)) {
            return Some(j);
        }
        let (n, fresh) = pl::next_index(&self.list.files, i, self.next_opts(true), &self.list.seen, random);
        self.list.planned = n.map(|n| (here, self.list.files[n].path.clone(), fresh));
        n
    }
    pub fn prev_idx(&self) -> Option<usize> {
        pl::prev_index(&self.list.files, self.list.idx, self.shuffling(), &self.list.hist)
    }
    pub fn next_off(&self) -> bool {
        lp::next_disabled(self.list.idx, self.list.files.len(), self.shuffling(), self.prefs.auto, self.prefs.loop_all)
    }
    pub fn go(&mut self, d: i32) {
        let j = if d > 0 { self.next_idx(true) } else { self.prev_idx() };
        if let Some(j) = j {
            self.load(j, true);
        }
    }

    pub fn looping_one(&self) -> bool {
        !self.prefs.auto && self.prefs.loop_one
    }
    pub fn modes(&mut self, auto: bool, loop_one: bool, loop_all: bool, shuf: bool) {
        if shuf != self.prefs.shuf {
            self.list.seen = self.cur().map(|f| f.path.clone()).into_iter().collect();
        }
        (self.prefs.auto, self.prefs.loop_one, self.prefs.loop_all, self.prefs.shuf) = (auto, loop_one, loop_all, shuf);
        self.list.planned = None;
        for (k, v) in [("auto", auto), ("loopOne", loop_one), ("loopAll", loop_all), ("shuf", shuf)] {
            self.keep(k, v);
        }
    }
    /// Autoplay and looping the one video turn each other off.
    pub fn set_auto(&mut self, on: bool) {
        self.modes(on, self.prefs.loop_one && !on, self.prefs.loop_all, self.prefs.shuf);
    }
    pub fn set_loop_one(&mut self, on: bool) {
        self.modes(self.prefs.auto && !on, on, self.prefs.loop_all, self.prefs.shuf);
    }

    // ---------- sound ----------

    pub fn n_tracks(&self) -> usize {
        self.media.as_ref().map_or(0, |m| m.audio_tracks)
    }
    /// The file's details of each audio track.
    pub fn track_info(&self) -> Vec<TrackInfo> {
        if self.recording() {
            let named = |n: &str| TrackInfo { kind: "Audio".into(), name: Some(n.into()), ..TrackInfo::default() };
            return e4d::TRACKS.iter().take(self.n_tracks()).map(|n| named(n)).collect();
        }
        let mut v: Vec<TrackInfo> = self.info.probe.iter().flat_map(|p| &p.tracks).filter(|t| t.kind == "Audio").cloned().collect();
        if v.len() != self.n_tracks() {
            v = (0..self.n_tracks()).map(|_| TrackInfo::default()).collect();
        }
        v
    }
    fn file_name(&self) -> &str {
        self.cur().map_or("", |f| &f.name)
    }
    /// The tracks you hear outside the clip panel; also where the clip panel's Auto audio starts.
    pub fn play_tracks(&self) -> Vec<usize> {
        let t = self.track_info();
        // all of a recording's belong together
        let first = if self.recording() { (0..t.len()).collect() } else { la::default_audio(&t, self.file_name()) };
        la::play_tracks(self.a_sel.as_deref(), self.a_n, t.len(), &first)
    }
    pub fn track_names(&self) -> Vec<String> {
        let t = self.track_info();
        let dvr = la::is_shadowplay_pair(&t, self.file_name());
        t.iter().enumerate().map(|(i, x)| la::track_text(x, i, dvr).0).collect()
    }
    pub fn shadowplay(&self) -> bool {
        la::is_shadowplay_pair(&self.track_info(), self.file_name())
    }
    /// The tracks ticked for the clip.
    pub fn clip_tracks(&self) -> Vec<usize> {
        if self.fmt() == Format::Gif { vec![] } else { self.clip.tracks.clone().unwrap_or_else(|| self.play_tracks()) }
    }
    /// The tracks that should be heard now: the clip's while its panel is open. A GIF has no sound,
    /// but the video keeps its own rather than going quiet.
    pub fn heard_tracks(&self) -> Vec<usize> {
        let clip = self.open == Open::Clip && self.fmt() != Format::Gif;
        if clip { self.clip_tracks() } else { self.play_tracks() }
    }
    pub fn audio_apply(&self) {
        self.engine.audio().set_tracks(&self.heard_tracks());
    }

    // ---------- subtitles ----------

    /// The video's own subtitle tracks, then the files beside it.
    pub fn sub_tracks(&self) -> Vec<ls::Track> {
        let inside = self.media.iter().flat_map(|m| m.subs.iter());
        inside.chain(self.subs.files.iter().map(|f| &f.0)).cloned().collect()
    }
    /// The track that's on.
    pub fn sub_on(&self) -> Option<usize> {
        if !self.prefs.subs {
            return None;
        }
        ls::pick(&self.sub_tracks(), self.subs.sel, &self.set.get("subLang", String::new()))
    }
    /// Turns subtitles off, or a track on. Both carry over to the next video: the track as its language.
    pub fn set_subs(&mut self, track: Option<usize>) {
        self.prefs.subs = track.is_some();
        self.keep("subs", track.is_some());
        if let Some(i) = track {
            self.subs.sel = Some(i);
            if let Some(t) = self.sub_tracks().get(i).filter(|t| !t.lang.is_empty()) {
                self.keep("subLang", &t.lang);
            }
        }
    }
    /// The CC button: off, or on with the track that suits.
    pub fn flip_subs(&mut self) {
        self.prefs.subs = !self.prefs.subs;
        self.keep("subs", self.prefs.subs);
    }
    pub fn set_sub_look(&mut self, look: ls::Look) {
        self.prefs.sub_look = look;
        self.keep("subLook", look);
    }

    /// Takes the subtitles read since the last time, and finds the ones to show now.
    fn tick_subs(&mut self) {
        for (i, c) in self.engine.take_cues() {
            if self.subs.inside.len() <= i {
                self.subs.inside.resize_with(i + 1, Vec::new);
            }
            ls::add(&mut self.subs.inside[i], c);
        }
        let n = self.media.as_ref().map_or(0, |m| m.subs.len());
        let on = self.sub_on();
        if on.is_some()
            && let Some(file) = ls::font_file(ls::value(&self.prefs.sub_look, ls::FAMILY))
            && !self.subs.fonts.iter().any(|f| f.0 == file)
        {
            self.subs.fonts.push((file, None));
            self.spawn(move || Msg::SubFont(file, subs::font(file)));
        }
        let cues = on.and_then(|i| if i < n { self.subs.inside.get(i) } else { self.subs.files.get(i - n).map(|f| &f.1) });
        let now = cues.map_or_else(Vec::new, |c| ls::at(c, self.t));
        if self.subs.shown != now {
            self.subs.shown = now.into_iter().map(str::to_owned).collect();
            self.dirty = true;
        }
    }

    // ---------- panels ----------

    pub fn show(&mut self, what: Open) {
        if self.clip.busy && what != Open::Clip {
            return;
        }
        if what == Open::Clip && (self.list.idx.is_none() || self.audio_only()) {
            return;
        }
        self.open = what;
        self.page = Page::Main;
        match what {
            Open::Info => self.load_probe(),
            Open::Clip => {
                if self.ready() && self.clip.file != self.cur().map_or("", |f| &f.path) {
                    self.clip_new_file();
                }
                self.load_probe();
                self.load_encoders();
            }
            Open::Side => self.list.show_cur = true,
            _ => {}
        }
        self.audio_apply();
        self.idle_kick();
        self.dirty = true;
    }
    pub fn flip(&mut self, what: Open) {
        self.show(if self.open == what { Open::None } else { what });
    }

    // ---------- the clip tool ----------

    pub fn fmt(&self) -> Format {
        match self.set.get("clipFormat", String::new()).as_str() {
            "h264" => Format::H264,
            "hevc" => Format::Hevc,
            "gif" => Format::Gif,
            _ => Format::Av1,
        }
    }

    /// A new file starts from the whole video with quality on Auto: a resolution or frame rate picked
    /// for one video rarely suits the next. Format and max size are kept.
    fn clip_new_file(&mut self) {
        let file = self.cur().map_or_else(String::new, |f| f.path.clone());
        let (still, still_px) = (self.clip.still.take(), self.clip.still_px.take());
        self.clip = ClipUi { e: self.dur(), file, still, still_px, ..ClipUi::default() };
        self.dirty = true;
    }

    pub fn back_to_form(&mut self) {
        self.clip.done = false;
        self.clip.err.clear();
        self.dirty = true;
    }

    pub fn source(&self) -> lc::Source {
        let v = self.info.probe.iter().flat_map(|p| &p.tracks).find(|t| t.kind == "Video");
        let m = self.media.as_ref();
        let (w, h) = m.map_or((0, 0), |m| m.size);
        let pick = |a: u32, b: Option<u64>, c| if a > 0 { a } else { b.filter(|x| *x > 0).map_or(c, |x| x as u32) };
        let fps = v.and_then(|v| v.fps).or(m.map(|m| m.fps)).filter(|f| *f > 0.0).unwrap_or(60.0);
        lc::Source {
            w: pick(w, v.and_then(|v| v.width), 1920),
            h: pick(h, v.and_then(|v| v.height), 1080),
            fps: lfr::src_rate(self.info.times.as_deref(), fps),
            codec: v.map_or_else(String::new, |v| v.codec.clone()),
        }
    }

    /// What an export with the current settings will produce.
    pub fn plan(&self) -> lc::Plan {
        lc::plan(&self.plan_in())
    }

    /// The current settings, for working out an export.
    pub fn plan_in(&self) -> lc::PlanIn {
        lc::PlanIn {
            fmt: self.fmt(),
            src: self.source(),
            len: self.clip.e - self.clip.s,
            mb: lc::parse_mb(&self.mb),
            res: self.clip.res,
            fps: self.clip.fps,
            audio: self.clip_tracks(),
            src_kbps: self.media.as_ref().and_then(|m| m.video_kbps),
            gif_bpp: self.clip.gif_bpp.as_ref().filter(|(at, _)| Some(at) == self.cur().map(|f| &f.path)).and_then(|x| x.1),
        }
    }

    /// Sets the clip's start or end to the frame on screen.
    pub fn clip_set(&mut self, which: Edge) {
        if !self.ready() || self.clip.busy || self.audio_only() {
            return;
        }
        let t = self.shown_t();
        if self.open != Open::Clip {
            self.show(Open::Clip);
        }
        (self.clip.s, self.clip.e) = lr::set_edge((self.clip.s, self.clip.e), which, t, self.dur());
        self.back_to_form();
        self.say(format!("{} {}", if which == Edge::Start { "Start" } else { "End" }, lf::fmt3(t)));
    }

    pub fn load_encoders(&mut self) {
        if self.enc.is_none() && !self.enc_loading {
            self.enc_loading = true;
            self.spawn(|| Msg::Encoders(Box::new(crate::encoders::detect())));
        }
    }
    pub fn no_ffmpeg(&self) -> bool {
        self.enc.as_ref().is_some_and(|e| !e.ffmpeg)
    }
    pub fn can_export(&self) -> bool {
        self.ready() && !self.no_ffmpeg() && self.clip.e - self.clip.s >= 0.05
    }

    /// Whether the test GIF has measured this video (or failed to).
    fn gif_measured(&self) -> bool {
        self.clip.gif_bpp.as_ref().map(|x| &x.0) == self.cur().map(|f| &f.path)
    }

    /// Whether a GIF's height still waits on the test GIF: a max size, and this video not measured yet.
    /// Until it's done the quality box says Measuring, and Export waits for it.
    pub fn gif_measuring(&self) -> bool {
        self.fmt() == Format::Gif && lc::parse_mb(&self.mb) > 0.0 && !self.no_ffmpeg() && !self.gif_measured()
    }

    /// Makes a test GIF of the video, off the main thread and at low priority, once the clip panel is
    /// open, whatever the format, so it's usually done before GIF is picked. It's made once a video,
    /// from across the whole of it, and every range uses what it measured.
    fn test_gif(&mut self) {
        if self.clip.gif_testing || self.open != Open::Clip || !self.ready() || self.enc.is_none() || self.no_ffmpeg() {
            return;
        }
        if self.gif_measured() {
            return;
        }
        let Some(at) = self.cur().map(|f| f.path.clone()) else { return };
        let (src, dur, shot) = (self.source(), self.dur(), self.shot());
        self.clip.gif_testing = true;
        self.spawn(move || {
            let r = clip::gif_probe(&at, (0.0, dur), (src.w, src.h), shot);
            Msg::GifTest(at, r)
        });
    }

    pub fn export(&mut self) {
        if self.clip.busy || !self.can_export() {
            return;
        }
        if self.gif_measuring() {
            // shows as exporting, and starts when the test GIF is done
            (self.clip.waiting, self.clip.busy, self.clip.pct, self.clip.meta) = (true, true, 0.0, None);
            self.clip.err.clear();
            self.dirty = true;
            return;
        }
        let Some(path) = self.cur().map(|f| f.path.clone()) else { return };
        let p = self.plan();
        let shot = self.shot();
        let opts = clip::ClipOpts { shot, ..lc::export_opts(&path, (self.clip.s, self.clip.e), &self.source(), &p) };
        if self.playing {
            self.set_playing(false);
        }
        self.reqs.push(Req::Still);
        self.clip.meta = Some((p.h, p.f, p.fmt, self.clip.e - self.clip.s, p.mb * 1e6));
        (self.clip.busy, self.clip.pct) = (true, 0.0);
        self.clip.err.clear();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        let on: clip::OnProgress = Arc::new(move |p| {
            let _ = tx.send(Msg::Progress(p));
            wake();
        });
        let ex = self.exporter.clone();
        self.spawn(move || Msg::Exported(ex.export(&on, opts)));
        self.dirty = true;
    }

    /// Cancels the export, or one still waiting on the test GIF.
    pub fn cancel_export(&mut self) {
        if self.clip.waiting {
            (self.clip.waiting, self.clip.busy) = (false, false);
            self.dirty = true;
        } else {
            self.exporter.cancel();
        }
    }

    fn exported(&mut self, r: Result<ClipDone, String>) {
        self.clip.busy = false;
        match r {
            Ok(d) => {
                (self.clip.last, self.clip.saved, self.clip.done, self.clip.copied) = (Some(d), None, true, None);
            }
            Err(e) => self.clip.err = lc::export_error(&e).unwrap_or_default(),
        }
        self.dirty = true;
    }

    /// The save dialog's answer for a clip: it's copied there off the main thread, as a big clip
    /// on a slow drive takes a while.
    pub fn clip_saved(&mut self, from: String, to: String) {
        self.clip.saving = true;
        self.dirty = true;
        self.spawn(move || {
            let r = clip::save_clip(&from, &to);
            Msg::Saved(from, to, r)
        });
    }

    fn saved(&mut self, from: &str, to: String, r: Result<(), String>) {
        self.clip.saving = false;
        if let Err(e) = r {
            return self.say(e);
        }
        let same = self.cur().is_some_and(|f| lf::dir_of(&f.path).eq_ignore_ascii_case(lf::dir_of(&to)));
        // only if it's still the clip on show
        if self.clip.last.as_ref().is_some_and(|c| c.path == from) {
            self.clip.saved = Some(to);
        }
        if same {
            self.refresh();
        }
    }

    // ---------- About ----------

    pub fn show_about(&mut self, on: bool) {
        if on {
            self.show(Open::None);
            self.consent = report::consent();
        }
        self.about.open = on;
        self.about.diag = false;
        if !self.about.busy {
            self.upd_stat();
        }
        self.dirty = true;
    }
    fn upd_stat(&mut self) {
        self.about.stat =
            self.about.upd.as_ref().map_or_else(Default::default, |u| (format!("Version {} is available", u.version), String::new()));
    }
    pub fn check_update(&mut self, manual: bool) {
        self.upd_at = None;
        if self.about.busy {
            return;
        }
        self.about.busy = true;
        if manual {
            self.about.stat = ("Checking…".into(), String::new());
        }
        self.spawn(move || Msg::Update(update::check(), manual));
    }
    fn updated(&mut self, r: Result<Option<UpdateInfo>, String>, manual: bool) {
        self.about.busy = false;
        match r {
            Ok(u) => {
                self.keep("updChecked", now_ms());
                self.about.upd = u.filter(|u| lf::ver_newer(&u.version, self.build.version));
                let found = self.about.upd.clone();
                self.keep("updFound", found);
                self.upd_stat();
                if manual && self.about.upd.is_none() {
                    self.about.stat.0 = "You have the latest version".into();
                }
            }
            Err(e) if manual => self.about.stat = ("Couldn't check for updates".into(), lf::first_line(&e, 120)),
            Err(_) => {}
        }
    }
    pub fn install_update(&mut self) {
        let Some(u) = self.about.upd.clone().filter(|_| !self.about.busy) else { return };
        (self.about.busy, self.about.installing) = (true, true);
        self.about.stat = ("Downloading…".into(), format!("Version {}", u.version));
        // the new version picks up where this one is
        self.note(true);
        let here = recover::state().last();
        self.spawn(move || {
            if let Some(r) = &here {
                recover::save_for_update(r);
            }
            let done = update::install(&u);
            if done.is_err() {
                recover::forget_update();
            }
            Msg::Installed(done)
        });
    }

    /// What About's Diagnostics shows.
    pub fn diag_lines(&self) -> Vec<lc::DiagLine> {
        let cache = self.about.cache.as_ref().map(|c| (c.videos, c.bytes));
        lc::diag_lines(self.enc.as_ref(), self.media.as_ref().map(|m| m.on_card), cache)
    }

    /// Diagnostics as text, for Copy details: its rows, then each encoder's test.
    pub fn diag_text(&self) -> String {
        let mut l = vec![format!("RadPlayer {}", self.build.label())];
        for line in self.diag_lines() {
            match line {
                lc::DiagLine::Row(r) => {
                    let note = if r.note.is_empty() { String::new() } else { format!(" ({})", r.note) };
                    l.push(if r.value.is_empty() { format!("{}{note}", r.name) } else { format!("{}: {}{note}", r.name, r.value) });
                }
                lc::DiagLine::Cache(n) if !n.is_empty() => l.push(format!("Thumbnail cache: {n}")),
                lc::DiagLine::Section(_) | lc::DiagLine::Cache(_) => {}
            }
        }
        for t in self.enc.iter().flat_map(|e| &e.tests) {
            let err = t.error.as_ref().map_or_else(String::new, |e| format!(" - {e}"));
            l.push(format!("  {}: {}{err}", t.name, format!("{:?}", t.status).to_lowercase()));
        }
        l.join("\r\n")
    }

    pub fn external(&mut self, part: &str) {
        let t: Option<std::ffi::OsString> = match part {
            "github" => Some(format!("https://github.com/{}", update::REPO).into()),
            "notices" => std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("THIRD-PARTY-NOTICES.txt").into())),
            p => self.build.link(p).map(Into::into),
        };
        let r = t.ok_or_else(|| "Not available".to_string()).and_then(|t| shell::open(&t));
        self.fail(r);
    }
    pub fn fail(&mut self, r: Result<(), String>) {
        if let Err(e) = r {
            self.say(e);
        }
    }

    /// The graphics device is gone, and every picture on it.
    pub fn lost_pictures(&mut self) {
        for t in self.list.thumbs.values_mut() {
            t.img = None;
        }
        (self.sheet, self.clip.still) = (None, None);
    }

    /// Opens the same video again where it was.
    pub fn reopen(&mut self) {
        if let Some((i, path)) = self.list.idx.zip(self.cur().map(|f| f.path.clone())) {
            let (at, playing) = (self.shown_t(), self.playing);
            self.resume = Some(Resume { path, at, playing });
            self.load(i, true);
        }
    }

    // ---------- time passing ----------

    /// Tells crash recovery where playback is.
    fn note(&mut self, now: bool) {
        if now || self.noted.elapsed() > Duration::from_secs(2) {
            self.noted = Instant::now();
            if let Some(p) = self.cur().filter(|_| self.loaded).map(|f| f.path.clone()) {
                recover::state().note(p, self.shown_t(), self.playing);
            }
        }
    }

    /// The open file can't be shown: the error is there instead.
    fn failed(&mut self) {
        self.engine.play(false, None);
        (self.error, self.loaded, self.media, self.playing) = (true, false, None, false);
        (self.pos, self.scrub, self.scrub_next, self.step_q, self.starting) = (None, None, None, 0, None);
        self.glide = None;
        self.dirty = true;
    }

    /// Handles everything that's due. Returns what to show and how long until there's more to do.
    pub fn tick(&mut self) -> (Now, Duration) {
        while let Ok(m) = self.rx.try_recv() {
            self.message(m);
        }
        self.test_gif();
        let now = Instant::now();
        let due = |t: Option<Instant>| t.is_some_and(|t| t <= now);
        if !self.loaded && self.list.idx.is_some() {
            if let Some(m) = self.engine.media().filter(|m| m.size.0 > 0) {
                self.media = Some(m);
                self.on_loaded();
                self.dirty = true;
            } else if !self.error && self.engine.error().is_some() {
                self.failed();
            }
        } else if self.loaded {
            let m = self.engine.media();
            if m.is_some() {
                self.media = m;
            } else if self.engine.error().is_some() {
                // a recording that can't be drawn any more
                self.failed();
            }
        }
        let mut n = self.engine.now();
        // the sound is quiet while the seek bar is dragged: each seek on the way would start it for a
        // moment (an audio file's are done at once, so every frame)
        self.engine.audio().quiet(matches!(self.win.drag, Some(Drag::Seek)));
        if !self.engine.seeking() {
            if let Some(t) = self.scrub_next.take() {
                self.seek_to(t);
            } else if self.loaded {
                self.pos = None;
                if !matches!(self.win.drag, Some(Drag::Seek | Drag::Edge(_))) {
                    self.scrub = None;
                }
            }
            self.run_steps();
            self.run_glide(now);
            n = self.engine.now();
        }
        if self.loaded && self.t != n.t {
            self.t = n.t;
        }
        self.tick_subs();
        if let Some(h) = self.hold.as_mut().filter(|h| !h.tick) {
            // an even pace, about 12 frames a second
            if h.next <= now && self.step_q == 0 {
                let d = h.dir;
                h.next = now.max(h.next + Duration::from_millis(83));
                self.step(d);
            }
        }
        if self.playing
            && !self.engine.seeking()
            && self.win.drag.is_none()
            && let Some((_, e)) = self.clip_range().filter(|r| n.t >= r.1 - 0.0005 && r.1 < self.dur() - 0.0005)
        {
            self.set_playing(false);
            self.seek_to(e);
        }
        if n.ended && self.playing {
            self.ended();
            n = self.engine.now();
        }
        if self.playing {
            self.note(false);
        }
        if due(self.win.idle_at) {
            self.win.idle_at = None;
            if self.may_idle() {
                self.win.idle = true;
                self.dirty = true;
            }
        }
        if self.win.osd.as_ref().is_some_and(|o| o.1 <= now) {
            self.win.osd = None;
            self.dirty = true;
        }
        if self.win.snack.as_ref().is_some_and(|s| due(s.until)) {
            self.win.snack = None;
            self.dirty = true;
        }
        for c in [&mut self.clip.copied, &mut self.about.copied] {
            if due(*c) {
                *c = None;
                self.dirty = true;
            }
        }
        if due(self.save_at) {
            self.save_at = None;
            self.set.save();
        }
        if due(self.sheet_at) {
            self.sheet_at = None;
            self.load_sheet();
        }
        if due(self.upd_at) {
            self.check_update(false);
        }
        self.run_thumbs();
        self.run_ahead();
        let soon = [
            self.win.idle_at,
            self.win.osd.as_ref().map(|o| o.1),
            self.win.snack.as_ref().and_then(|s| s.until),
            self.clip.copied,
            self.about.copied,
            self.save_at,
            self.sheet_at,
            self.upd_at,
            self.list.rest,
            self.hold.as_ref().filter(|h| !h.tick).map(|h| h.next),
            // the engine says when a seek is done
            self.glide.as_ref().filter(|_| !self.engine.seeking()).map(|g| g.moved + GLIDE_PACE),
            (self.step_q != 0 || self.scrub_next.is_some()).then(|| now + Duration::from_millis(5)),
            self.starting.map(|_| now + Duration::from_millis(50)),
            n.next.map(|s| now + Duration::from_secs_f64((s / self.prefs.rate).clamp(0.0005, 0.25))),
        ];
        let wait = soon.into_iter().flatten().map(|t| t.saturating_duration_since(now)).min().unwrap_or(NEVER);
        (n, wait)
    }

    fn ended(&mut self) {
        if self.looping_one() {
            let t = self.clip_range().map_or(0.0, |r| r.0);
            self.engine.play(true, Some(t));
            self.pos = Some(t);
            return;
        }
        let next = if self.prefs.auto && self.open != Open::Clip { self.next_idx(false) } else { None };
        if let Some(j) = next {
            return self.load(j, true);
        }
        self.playing = false;
        self.win.idle = false;
        self.note(true);
        self.dirty = true;
    }

    fn message(&mut self, m: Msg) {
        self.dirty = true;
        let here = |a: &App, p: &str| a.cur().is_some_and(|f| f.path == p);
        match m {
            Msg::Target(r, how) => self.opened(r, how),
            Msg::Times(p, t) if here(self, &p) => (self.info.times, self.info.counting) = (t, false),
            Msg::Probe(p, r) if here(self, &p) => {
                self.info.probing = false;
                match r {
                    Ok(x) => self.info.probe = Some(x),
                    Err(_) => self.info.probe_err = true,
                }
                self.audio_apply();
            }
            Msg::Subs(p, found) if here(self, &p) => self.subs.files = found,
            Msg::SubFont(file, font) => {
                if let Some(f) = self.subs.fonts.iter_mut().find(|f| f.0 == file) {
                    f.1 = font;
                }
            }
            Msg::Thumb(p, t, px) => {
                self.list.thumb_jobs -= 1;
                let x = self.list.thumbs.entry(p.clone()).or_default();
                (x.path, x.dur, x.loading, x.known, x.lacks) = (t.thumb, t.dur, false, true, t.lacks);
                if x.lacks && x.tries > 0 {
                    self.list.rest = Some(Instant::now() + REST);
                }
                // an image that couldn't be read isn't tried again
                x.bad = px.is_none() && x.wanted;
                if let Some(px) = px {
                    self.fresh.push((Fresh::Thumb(p), px));
                }
            }
            Msg::Fetched(p, r) => {
                let stopped = self.list.getting.take().is_some_and(|(_, go)| !go.load(Ordering::Relaxed));
                match r {
                    Err(_) if stopped => {}
                    Err(e) if e == "Download failed" => self.list.rest = Some(Instant::now() + REST),
                    // one that can't be read isn't tried again
                    _ => drop(self.list.got.insert(p)),
                }
            }
            Msg::Sheet(p, Some((t, px))) if here(self, &p) => {
                // the game's files a recording needs may have come since its picture was tried
                if e4d::is_recording(&p) && self.list.thumbs.get(&p).is_some_and(|x| x.known && !x.loading && x.path.is_none()) {
                    self.list.thumbs.remove(&p);
                }
                self.fresh.push((Fresh::Sheet(t), px));
            }
            Msg::Encoders(e) => (self.enc, self.enc_loading) = (Some(*e), false),
            Msg::Progress(p) => self.clip.pct = p,
            Msg::GifTest(at, r) => {
                self.clip.gif_testing = false;
                self.clip.gif_bpp = Some((at, r.ok()));
                self.drop_unfit_size();
                self.dirty = true;
                if self.clip.waiting {
                    (self.clip.waiting, self.clip.busy) = (false, false);
                    self.export();
                }
            }
            Msg::Exported(r) => self.exported(r),
            Msg::Saved(from, to, r) => self.saved(&from, to, r),
            Msg::Update(r, manual) => self.updated(r, manual),
            Msg::Installed(Ok(())) => {
                self.about.stat = ("Installing…".into(), "RadPlayer will restart".into());
                self.reqs.push(Req::Close);
            }
            Msg::Installed(Err(e)) => {
                (self.about.busy, self.about.installing) = (false, false);
                self.about.stat = ("Update failed".into(), lf::first_line(&e, 140));
            }
            Msg::Cache(c) => self.about.cache = Some(c),
            Msg::Path(p) if !p.is_empty() => self.open_path(&p),
            Msg::NewWindow(r) => self.fail(r),
            _ => {}
        }
    }
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

/// A number from 0 up to n.
fn random(n: usize) -> usize {
    use std::hash::{BuildHasher, Hasher};
    (std::collections::hash_map::RandomState::new().build_hasher().finish() % n.max(1) as u64) as usize
}

/// A folder's videos; `start` is added if its kind isn't one the list includes.
fn read_folder(dir: &std::path::Path, start: Option<&std::path::Path>) -> Result<Target, String> {
    let mut files = folder::videos(dir)?;
    let start = start.map(|s| s.to_string_lossy().into_owned());
    if let Some(s) = &start
        && folder::find(&files, s).is_none()
    {
        let p = std::path::Path::new(s);
        files.push(folder::item(p, &std::fs::metadata(p).map_err(|e| e.to_string())?));
    }
    let folder = dir.file_name().map_or_else(|| dir.to_string_lossy().into_owned(), |s| s.to_string_lossy().into_owned());
    Ok(Target { folder, files, start })
}
