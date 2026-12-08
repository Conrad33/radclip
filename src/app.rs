//! The app's state and what everything does. ui.rs draws it; window.rs passes it input and carries out
//! what it asks of Windows.

use crate::about::BuildInfo;
use crate::clip::{ClipDone, ClipState, Format};
use crate::edit::Edit;
use crate::encoders::Encoders;
use crate::engine::{Engine, Media, Now};
use crate::gfx::{Image, Pixels, Rect};
use crate::logic::{audio as la, clip as lc, format as lf, frames as lfr, player as lp, playlist as pl, range as lr};
use crate::pl_file;
use crate::probe::{Probe, TrackInfo};
use crate::recover::{Cause, Resume};
use crate::report::Consent;
use crate::settings::Settings;
use crate::thumbs::{CacheInfo, Thumbs};
use crate::update::UpdateInfo;
use crate::{clip, folder, frames, probe, recover, report, shell, thumbs, update};
use std::collections::{HashMap, HashSet};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

pub use lr::Edge;

/// Everything that can be pointed at.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Id {
    Video,
    /// part of a panel that does nothing
    Panel,
    Title,
    Min,
    Max,
    Close,
    Update,
    Build,
    Play,
    Prev,
    Next,
    Mute,
    Volume,
    FrameBack,
    FrameNext,
    Auto,
    Gear,
    ClipB,
    InfoB,
    ListB,
    Full,
    Prog,
    Go(Page),
    Rate(usize),
    Track(usize),
    LoopOne,
    OpenFile,
    OpenFolder,
    Mb,
    MbClear,
    Fmt(Format),
    Mode,
    Res(u32),
    Fps(f64),
    ClipTrack(usize),
    Export,
    Cancel,
    CopyClip,
    SaveClip,
    ShowClip,
    NewClip,
    /// only there for its tooltip
    Hint(u8),
    InfoClose,
    SideClose,
    LoopAll,
    Shuffle,
    AutoSwitch,
    SearchB,
    SortB,
    Sort(pl::Sort),
    Search,
    Item(usize),
    Bar,
    Backdrop,
    AboutClose,
    AutoUpdate,
    Reports,
    Check,
    Github,
    Licences,
    Diag,
    DiagBack,
    DiagCopy,
    CacheFolder,
    BuildPart(&'static str),
    Ctx(usize),
    Snack(usize),
    SnackClose,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Main,
    Speed,
    Audio,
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
    Title(String),
    PickFile,
    PickFolder,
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
    PasteInto,
    /// a small still of the frame on screen, for the finished clip
    Still,
    Quit,
}

pub struct Hit {
    pub r: Rect,
    pub id: Id,
    pub tip: String,
    pub key: &'static str,
    /// reachable with Tab
    pub tab: bool,
}

pub enum Do {
    Play(usize),
    OpenFile,
    OpenFolder,
    About,
    Loop,
    CopyFrame,
    SaveFrame,
    Show(String),
    CopyFile(String),
    CopyPath(String),
    Cut,
    Copy,
    Paste,
    SelectAll,
    Line,
}
pub struct CtxItem {
    pub label: &'static str,
    pub key: &'static str,
    pub check: Option<bool>,
    pub off: bool,
    pub act: Do,
}
pub struct Ctx {
    pub at: (f32, f32),
    pub items: Vec<CtxItem>,
    pub sel: Option<usize>,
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
    /// height, rate, format, length and size limit of the last export
    pub meta: Option<(u32, f64, Format, f64, f64)>,
    pub still: Option<Image>,
    pub copied: Option<Instant>,
    /// resolution and rate picks; None for Auto
    pub res: Option<u32>,
    pub fps: Option<f64>,
    pub scroll: f32,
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
    pub scroll: f32,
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
    Thumb(String, thumbs::ListThumb, Option<Pixels>),
    Sheet(String, Thumbs, Pixels),
    Encoders(Box<Encoders>),
    Progress(f64),
    Exported(Result<ClipDone, String>),
    Update(Result<Option<UpdateInfo>, String>, bool),
    Installed(Result<(), String>),
    Cache(CacheInfo),
    /// another start of the app passed on its file (or nothing)
    Path(String),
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
    Bar(f32),
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Mb,
    Search,
}

/// A frame key or button held down.
struct Hold {
    dir: i32,
    next: Instant,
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

    // the list
    pub files: Vec<pl::VideoFile>,
    pub idx: Option<usize>,
    pub folder: String,
    pub sort: pl::Sort,
    /// places in `files` the list shows
    pub shown: Vec<usize>,
    pub list_scroll: f32,
    pub list_h: f32,
    pub show_cur: bool,
    hist: Vec<String>,
    seen: HashSet<String>,
    /// with shuffle on, the next video is picked ahead, so its preview is the one that plays
    planned: Option<(String, String, Option<HashSet<String>>)>,
    pub thumbs: HashMap<String, Thumb>,
    pub visible: Vec<String>,
    pub fresh: Vec<(Fresh, Pixels)>,
    pub thumb_jobs: usize,
    pub thumb_tick: u64,
    pub search_on: bool,
    pub sort_open: bool,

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
    resume: Option<Resume>,
    loaded: bool,
    pub error: bool,
    /// nothing has been shown yet, since this moment
    pub starting: Option<Instant>,
    pub rate: f64,
    pub volume: f64,
    pub muted: bool,
    pub auto: bool,
    pub loop_all: bool,
    pub loop_one: bool,
    pub shuf: bool,
    pub a_sel: Option<Vec<usize>>,
    pub a_n: usize,
    pub probe: Option<Probe>,
    pub probe_err: bool,
    probing: bool,
    pub times: Option<Vec<f64>>,
    pub counting: bool,
    pub sheet: Option<Sheet>,
    sheet_at: Option<Instant>,
    noted: Instant,

    // the window
    pub open: Open,
    pub page: Page,
    pub clip: ClipUi,
    pub enc: Option<Encoders>,
    enc_at: Option<Instant>,
    enc_loading: bool,
    pub exporter: Arc<ClipState>,
    pub about: About,
    upd_at: Option<Instant>,
    pub build: BuildInfo,
    pub consent: Consent,
    pub ctx: Option<Ctx>,
    pub snack: Option<Snack>,
    pub osd: Option<(String, Instant)>,
    pub flash: Option<(bool, Instant)>,
    pub full: bool,
    pub maxed: bool,
    pub drop: bool,
    /// when the controls hide; None keeps them
    idle_at: Option<Instant>,
    pub idle: bool,
    pub size: (f32, f32),
    pub mouse: Option<(f32, f32)>,
    pub hits: Vec<Hit>,
    pub hot: Option<Id>,
    pub press: Option<Id>,
    pub drag: Option<Drag>,
    pub prog: Rect,
    pub row: Rect,
    pub list_r: Rect,
    pub vol_r: Rect,
    pub vol_open: bool,
    pub step_open: bool,
    pub tab: Option<Id>,
    pub field: Option<Field>,
    pub mb: Edit,
    pub search: Edit,
    pub text_x: f32,
    pub blink: Instant,
    pub stops: Vec<f32>,
    save_at: Option<Instant>,
    pub anim: HashMap<&'static str, f32>,
    pub last_draw: Instant,
    pub moving: bool,
}

const NEVER: Duration = Duration::from_hours(1);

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
            files: vec![],
            idx: None,
            folder: String::new(),
            sort: pl::Sort::parse(&set.get("sort", String::new())),
            shown: vec![],
            list_scroll: 0.0,
            list_h: 0.0,
            show_cur: false,
            hist: vec![],
            seen: HashSet::new(),
            planned: None,
            thumbs: HashMap::new(),
            visible: vec![],
            fresh: vec![],
            thumb_jobs: 0,
            thumb_tick: 0,
            search_on: false,
            sort_open: false,
            media: None,
            playing: false,
            t: 0.0,
            pos: None,
            scrub: None,
            scrub_next: None,
            stepped: false,
            step_q: 0,
            hold: None,
            resume: None,
            loaded: false,
            error: false,
            starting: None,
            rate: set.get("rate", 1.0f64).clamp(0.25, 2.0),
            volume: set.get("vol", 1.0f64).clamp(0.0, 1.0),
            muted: set.get("muted", false),
            auto: set.get("auto", true),
            loop_all: set.get("loopAll", false),
            loop_one: set.get("loopOne", false),
            shuf: set.get("shuf", false),
            a_sel: None,
            a_n: 0,
            probe: None,
            probe_err: false,
            probing: false,
            times: None,
            counting: false,
            sheet: None,
            sheet_at: None,
            noted: now,
            open: Open::None,
            page: Page::Main,
            clip: ClipUi::default(),
            enc: None,
            enc_at: Some(now + Duration::from_secs(3)),
            enc_loading: false,
            exporter: Arc::default(),
            about: About::default(),
            upd_at: None,
            build: BuildInfo::current(),
            consent: Consent::Ask,
            ctx: None,
            snack: None,
            osd: None,
            flash: None,
            full: false,
            maxed: false,
            drop: false,
            idle_at: None,
            idle: false,
            size: (1280.0, 800.0),
            mouse: None,
            hits: vec![],
            hot: None,
            press: None,
            drag: None,
            prog: Rect::default(),
            row: Rect::default(),
            list_r: Rect::default(),
            vol_r: Rect::default(),
            vol_open: false,
            step_open: false,
            tab: None,
            field: None,
            mb: Edit::default(),
            search: Edit::default(),
            text_x: 0.0,
            blink: now,
            stops: vec![],
            save_at: None,
            anim: HashMap::new(),
            last_draw: now,
            moving: false,
            set,
        };
        if mb > 0.0 {
            a.mb.set(&mb.to_string());
        }
        a.engine.audio().set_rate(a.rate);
        a.apply_volume();
        let found: Option<UpdateInfo> = a.set.get("updFound", None);
        a.about.upd = found.filter(|u| lf::ver_newer(&u.version, a.build.version));
        let due = now_ms() - a.set.get("updChecked", 0.0) > 20.0 * 3600e3;
        if a.set.get("autoUpdate", true) && due {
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
            Cause::Hang => "RadClip restarted after it stopped responding",
            Cause::Crash => "RadClip restarted after a crash",
        };
        // the first crash asks about crash reports; after that it only offers the log
        self.snack = Some(if self.consent == Consent::Ask {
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
        self.osd = Some((s.into(), Instant::now() + Duration::from_millis(700)));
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
        self.files.get(self.idx?)
    }
    pub fn dur(&self) -> f64 {
        self.media.as_ref().map_or(0.0, |m| m.duration)
    }
    pub fn ready(&self) -> bool {
        self.loaded && self.dur() > 0.0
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
        self.files = vec![pl_file(folder::item(&p, &meta))];
        self.folder.clear();
        self.reset_list();
        self.load(0, true);
        self.spawn(move || {
            let r = p.parent().ok_or_else(|| "That file has no folder".to_string()).and_then(|d| read_folder(d, Some(&p)));
            Msg::Target(r, Opened::Around)
        });
    }

    fn reset_list(&mut self) {
        self.idx = None;
        self.search.set("");
        self.hist.clear();
        self.seen.clear();
        self.planned = None;
        self.list_scroll = 0.0;
        self.relist();
    }

    /// Works out which rows the list shows.
    pub fn relist(&mut self) {
        self.shown = pl::search(&self.files, &self.search.text());
        self.dirty = true;
    }

    pub fn sort_files(&mut self) {
        let keep = self.cur().map(|f| f.path.clone());
        pl::sort_files(&mut self.files, self.sort);
        self.idx = keep.and_then(|k| self.files.iter().position(|f| f.path == k));
        self.show_cur = true;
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
                self.files = t.files;
                self.folder = t.folder;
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
                self.files = t.files;
                self.folder = t.folder;
                // keep the path as it was opened, whatever its case in the folder
                match self.files.iter_mut().find(|f| f.path.to_lowercase() == cur.path.to_lowercase()) {
                    Some(f) => f.path.clone_from(&cur.path),
                    None => self.files.push(cur.clone()),
                }
                self.idx = self.files.iter().position(|f| f.path == cur.path);
                self.sort_files();
            }
        }
    }

    fn refresh(&mut self) {
        let Some(p) = self.cur().map(|f| std::path::PathBuf::from(&f.path)) else { return };
        self.spawn(move || Msg::Target(p.parent().ok_or_else(String::new).and_then(|d| read_folder(d, Some(&p))), Opened::Again));
    }

    pub fn load(&mut self, i: usize, play: bool) {
        let Some(f) = self.files.get(i).cloned() else { return };
        self.idx = Some(i);
        pl::visit(&mut self.hist, &f.path);
        self.seen.insert(f.path.clone());
        let r = self.resume.take().filter(|r| r.path == f.path);
        let at = r.as_ref().map_or(0.0, |r| r.at);
        self.playing = play && r.as_ref().is_none_or(|r| r.playing);
        self.engine.open(&f.path, at);
        self.engine.play(self.playing, None);
        (self.media, self.loaded, self.error, self.stepped, self.step_q) = (None, false, false, false, 0);
        (self.scrub, self.scrub_next, self.pos, self.t) = (None, None, Some(at), at);
        (self.probe, self.probe_err, self.probing) = (None, false, false);
        (self.times, self.counting) = (None, true);
        (self.sheet, self.sheet_at) = (None, None);
        self.drag = None;
        report::note_video(&f.path);
        self.reqs.push(Req::Title(f.name.clone()));
        let p = f.path.clone();
        self.spawn(move || {
            let t = frames::frame_times(&p).ok().filter(|t| t.len() > 1);
            Msg::Times(p, t)
        });
        if self.open == Open::Info {
            self.load_probe();
        }
        if !self.clip.busy {
            self.clip.file.clear();
        }
        self.show_cur = true;
        self.idle_kick();
        self.dirty = true;
    }

    /// The video's size and length are known and its first frame is up.
    fn on_loaded(&mut self) {
        self.loaded = true;
        self.starting = None;
        self.sheet_at = Some(Instant::now() + Duration::from_millis(400));
        self.audio_apply();
        // track names and default flags come from the file's details
        if self.n_tracks() > 1 {
            self.load_probe();
        }
        if self.open == Open::Clip && !self.clip.busy {
            self.clip_new_file();
        }
    }

    pub fn load_probe(&mut self) {
        if self.probing || self.probe.is_some() || self.probe_err {
            return;
        }
        let Some(p) = self.cur().map(|f| f.path.clone()) else { return };
        self.probing = true;
        self.spawn(move || {
            let r = probe::probe(&p);
            Msg::Probe(p, r)
        });
    }

    // ---------- transport ----------

    pub fn toggle(&mut self) {
        if self.idx.is_none() || self.error {
            return;
        }
        self.set_playing(!self.playing);
    }

    pub fn set_playing(&mut self, on: bool) {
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
            self.idle = false;
        }
        if on != self.playing {
            self.flash = Some((on, Instant::now()));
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
        let free = matches!(self.drag, Some(Drag::Edge(_)));
        let t = lp::seek_limit(t, self.dur(), self.clip_range().filter(|_| !free));
        self.pos = Some(t);
        self.stepped = false;
        self.step_q = 0;
        self.engine.seek(t);
        self.dirty = true;
    }

    /// While dragging: the bar follows the pointer, and only the newest position is fetched.
    pub fn scrub_to(&mut self, t: f64) {
        if !self.ready() {
            return;
        }
        let free = matches!(self.drag, Some(Drag::Edge(_)));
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
            self.flash = None;
        }
        self.step_q = (self.step_q + n).clamp(-3, 3);
        self.run_steps();
    }

    fn run_steps(&mut self) {
        while self.step_q != 0 && !self.engine.seeking() {
            let dir = self.step_q.signum();
            if let Some((s, e)) = self.clip_range() {
                if (dir < 0 && self.t <= s + 0.0005) || (dir > 0 && self.t + self.fd() > e + 0.0005) {
                    self.step_q = 0;
                    return;
                }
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

    pub fn hold_start(&mut self, dir: i32) {
        if self.hold.as_ref().is_none_or(|h| h.dir != dir) {
            self.hold = Some(Hold { dir, next: Instant::now() + Duration::from_millis(300) });
            self.step(dir);
        }
    }
    pub fn hold_end(&mut self) {
        self.hold = None;
    }

    pub fn set_rate(&mut self, r: f64) {
        self.rate = r;
        self.engine.audio().set_rate(r);
        self.keep("rate", r);
        self.say(format!("{r}×"));
    }

    fn apply_volume(&self) {
        self.engine.audio().set_volume(if self.muted { 0.0 } else { self.volume as f32 });
    }
    pub fn set_volume(&mut self, v: f64, muted: bool) {
        self.volume = (v.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        self.muted = muted;
        self.apply_volume();
        self.keep("vol", self.volume);
        self.keep("muted", muted);
    }
    pub fn mute(&mut self) {
        let v = if self.muted && self.volume == 0.0 { 0.5 } else { self.volume };
        self.set_volume(v, !self.muted);
    }

    pub fn fullscreen(&mut self, on: bool) {
        self.full = on;
        self.reqs.push(Req::Fullscreen(on));
        self.dirty = true;
    }

    /// Shows the controls, and hides them again after 2.5 s of no movement while playing.
    pub fn idle_kick(&mut self) {
        self.dirty |= self.idle;
        self.idle = false;
        self.idle_at = Some(Instant::now() + Duration::from_millis(2500));
    }
    fn may_idle(&self) -> bool {
        self.playing
            && self.drag.is_none()
            && !matches!(self.open, Open::Settings | Open::Clip | Open::Info)
            && self.ctx.is_none()
            && !self.about.open
    }

    // ---------- next and previous ----------

    pub fn shuffling(&self) -> bool {
        self.auto && self.shuf
    }
    fn next_opts(&self, manual: bool) -> pl::NextOpts {
        pl::NextOpts { shuffle: self.shuffling(), auto: self.auto, loop_all: self.loop_all, manual }
    }

    fn next_idx(&mut self, manual: bool) -> Option<usize> {
        let i = self.idx?;
        if let Some((from, path, fresh)) = self.planned.take() {
            if self.shuffling() && from == self.files[i].path && (manual || fresh.is_none() || self.loop_all) {
                if let Some(j) = self.files.iter().position(|f| f.path == path) {
                    if let Some(s) = fresh {
                        self.seen = s;
                    }
                    return Some(j);
                }
            }
        }
        let (n, fresh) = pl::next_index(&self.files, i, self.next_opts(manual), &self.seen, random);
        if let Some(s) = fresh {
            self.seen = s;
        }
        n
    }

    /// The video next would play, without moving on.
    pub fn peek_next(&mut self) -> Option<usize> {
        let i = self.idx?;
        if !self.shuffling() {
            return pl::next_index(&self.files, i, self.next_opts(true), &self.seen, random).0;
        }
        let here = self.files[i].path.clone();
        let find = |files: &[pl::VideoFile], p: &str| files.iter().position(|f| f.path == p);
        if let Some(j) = self.planned.as_ref().filter(|p| p.0 == here).and_then(|p| find(&self.files, &p.1)) {
            return Some(j);
        }
        let (n, fresh) = pl::next_index(&self.files, i, self.next_opts(true), &self.seen, random);
        self.planned = n.map(|n| (here, self.files[n].path.clone(), fresh));
        n
    }
    pub fn prev_idx(&self) -> Option<usize> {
        pl::prev_index(&self.files, self.idx, self.shuffling(), &self.hist)
    }
    pub fn next_off(&self) -> bool {
        lp::next_disabled(self.idx, self.files.len(), self.shuffling(), self.auto, self.loop_all)
    }
    pub fn go(&mut self, d: i32) {
        let j = if d > 0 { self.next_idx(true) } else { self.prev_idx() };
        if let Some(j) = j {
            self.load(j, true);
        }
    }

    pub fn looping_one(&self) -> bool {
        !self.auto && self.loop_one
    }
    pub fn modes(&mut self, auto: bool, loop_one: bool, loop_all: bool, shuf: bool) {
        if shuf != self.shuf {
            self.seen = self.cur().map(|f| f.path.clone()).into_iter().collect();
        }
        (self.auto, self.loop_one, self.loop_all, self.shuf) = (auto, loop_one, loop_all, shuf);
        self.planned = None;
        for (k, v) in [("auto", auto), ("loopOne", loop_one), ("loopAll", loop_all), ("shuf", shuf)] {
            self.keep(k, v);
        }
    }
    /// Autoplay and looping the one video turn each other off.
    pub fn set_auto(&mut self, on: bool) {
        self.modes(on, self.loop_one && !on, self.loop_all, self.shuf);
    }
    pub fn set_loop_one(&mut self, on: bool) {
        self.modes(self.auto && !on, on, self.loop_all, self.shuf);
    }

    // ---------- sound ----------

    pub fn n_tracks(&self) -> usize {
        self.media.as_ref().map_or(0, |m| m.audio_tracks)
    }
    /// The file's details of each audio track.
    pub fn track_info(&self) -> Vec<TrackInfo> {
        let mut v: Vec<TrackInfo> = self.probe.iter().flat_map(|p| &p.tracks).filter(|t| t.kind == "Audio").cloned().collect();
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
        la::play_tracks(self.a_sel.as_deref(), self.a_n, t.len(), &la::default_audio(&t, self.file_name()))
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
        if self.fmt() == Format::Gif {
            vec![]
        } else {
            self.clip.tracks.clone().unwrap_or_else(|| self.play_tracks())
        }
    }
    /// Plays the tracks that should be heard now: the clip's while its panel is open.
    pub fn audio_apply(&self) {
        let t = if self.open == Open::Clip { self.clip_tracks() } else { self.play_tracks() };
        self.engine.audio().set_tracks(&t);
    }

    // ---------- panels ----------

    pub fn show(&mut self, what: Open) {
        if self.clip.busy && what != Open::Clip {
            return;
        }
        if what == Open::Clip && self.idx.is_none() {
            return;
        }
        self.open = what;
        self.sort_open = false;
        self.field = None;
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
            Open::Side => self.show_cur = true,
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
        let still = self.clip.still.take();
        self.clip = ClipUi { e: self.dur(), file, still, ..ClipUi::default() };
        self.dirty = true;
    }

    pub fn back_to_form(&mut self) {
        self.clip.done = false;
        self.clip.err.clear();
        self.dirty = true;
    }

    pub fn source(&self) -> lc::Source {
        let v = self.probe.iter().flat_map(|p| &p.tracks).find(|t| t.kind == "Video");
        let m = self.media.as_ref();
        let (w, h) = m.map_or((0, 0), |m| m.size);
        let pick = |a: u32, b: Option<u64>, c| if a > 0 { a } else { b.filter(|x| *x > 0).map_or(c, |x| x as u32) };
        let fps = v.and_then(|v| v.fps).or(m.map(|m| m.fps)).filter(|f| *f > 0.0).unwrap_or(60.0);
        lc::Source {
            w: pick(w, v.and_then(|v| v.width), 1920),
            h: pick(h, v.and_then(|v| v.height), 1080),
            fps: lfr::src_rate(self.times.as_deref(), fps),
            codec: v.map_or_else(String::new, |v| v.codec.clone()),
        }
    }

    /// Whether any quality setting isn't Auto.
    pub fn custom(&self) -> bool {
        let audio = self.fmt() != Format::Gif && self.clip.tracks.as_ref().is_some_and(|t| *t != self.play_tracks());
        self.clip.res.is_some() || self.clip.fps.is_some() || audio
    }

    /// What an export with the current settings will produce.
    pub fn plan(&self) -> lc::Plan {
        lc::plan(&lc::PlanIn {
            fmt: self.fmt(),
            src: self.source(),
            len: self.clip.e - self.clip.s,
            mb: lc::parse_mb(&self.mb.text()),
            res: self.clip.res,
            fps: self.clip.fps,
            audio: self.clip_tracks(),
            n_audio: self.n_tracks(),
            file: self.cur().map(|f| (f.size, self.dur())),
        })
    }

    /// Sets the clip's start or end to the frame on screen.
    pub fn clip_set(&mut self, which: Edge) {
        if !self.ready() || self.clip.busy {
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
        self.enc_at = None;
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

    pub fn export(&mut self) {
        if self.clip.busy || !self.can_export() {
            return;
        }
        let Some(path) = self.cur().map(|f| f.path.clone()) else { return };
        let p = self.plan();
        let opts = lc::export_opts(&path, (self.clip.s, self.clip.e), &self.source(), &p);
        if self.playing {
            self.set_playing(false);
        }
        self.field = None;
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

    fn exported(&mut self, r: Result<ClipDone, String>) {
        self.clip.busy = false;
        match r {
            Ok(d) => {
                (self.clip.last, self.clip.saved, self.clip.done, self.clip.copied) = (Some(d), None, true, None);
            }
            Err(e) => self.clip.err = lc::export_error(&e).unwrap_or_default(),
        }
        // another video was opened meanwhile: this panel is still about the finished clip
        self.dirty = true;
    }

    /// The save dialog's answer for a clip.
    pub fn clip_saved(&mut self, from: &str, to: String) {
        match clip::save_clip(from, &to) {
            Ok(()) => {
                let same = self.cur().is_some_and(|f| lf::dir_of(&f.path).eq_ignore_ascii_case(lf::dir_of(&to)));
                self.clip.saved = Some(to);
                if same {
                    self.refresh();
                }
                self.dirty = true;
            }
            Err(e) => self.say(e),
        }
    }

    // ---------- About ----------

    pub fn show_about(&mut self, on: bool) {
        if on {
            self.show(Open::None);
            self.consent = report::consent();
        }
        self.about.open = on;
        (self.about.diag, self.about.scroll) = (false, 0.0);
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

    pub fn diag_text(&self) -> String {
        let mut l = vec![format!("RadClip {}", self.build.label())];
        match self.enc.as_ref().filter(|e| e.ffmpeg) {
            Some(e) => {
                l.push(format!("ffmpeg: {}", e.version.as_deref().unwrap_or("")));
                for r in lc::diag_rows(e) {
                    l.push(format!("{}: {}{}", r.name, r.value, if r.note.is_empty() { String::new() } else { format!(" ({})", r.note) }));
                }
                for t in &e.tests {
                    let err = t.error.as_ref().map_or_else(String::new, |e| format!(" - {e}"));
                    l.push(format!("  {}: {}{err}", t.name, format!("{:?}", t.status).to_lowercase()));
                }
            }
            None => l.push("ffmpeg: missing".into()),
        }
        if let Some(m) = &self.media {
            l.push(format!("Playing on: {}", if m.on_card { "graphics card" } else { "CPU" }));
        }
        if let Some((last, mid, n)) = crate::timing::recent() {
            l.push(format!("First frame: {last} ms (median {mid} ms over {n} starts)"));
        }
        if let Some(c) = &self.about.cache {
            l.push(format!("Thumbnail cache: {} videos, {}", c.videos, lf::mb_str(c.bytes as f64)));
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
        for t in self.thumbs.values_mut() {
            t.img = None;
        }
        (self.sheet, self.clip.still) = (None, None);
    }

    /// Opens the same video again where it was.
    pub fn reopen(&mut self) {
        if let Some((i, path)) = self.idx.zip(self.cur().map(|f| f.path.clone())) {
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

    /// Handles everything that's due. Returns what to show and how long until there's more to do.
    pub fn tick(&mut self) -> (Now, Duration) {
        while let Ok(m) = self.rx.try_recv() {
            self.message(m);
        }
        let now = Instant::now();
        let due = |t: Option<Instant>| t.is_some_and(|t| t <= now);
        if !self.loaded && self.idx.is_some() {
            if let Some(m) = self.engine.media().filter(|m| m.size.0 > 0) {
                self.media = Some(m);
                self.on_loaded();
                self.dirty = true;
            } else if !self.error && self.engine.error().is_some() {
                self.error = true;
                self.playing = false;
                self.pos = None;
                self.starting = None;
                self.dirty = true;
            }
        } else if self.loaded {
            let m = self.engine.media();
            if m.is_some() {
                self.media = m;
            }
        }
        let mut n = self.engine.now();
        if !self.engine.seeking() {
            if let Some(t) = self.scrub_next.take() {
                self.seek_to(t);
            } else if self.loaded {
                self.pos = None;
                if !matches!(self.drag, Some(Drag::Seek | Drag::Edge(_))) {
                    self.scrub = None;
                }
            }
            self.run_steps();
            n = self.engine.now();
        }
        if self.loaded && self.t != n.t {
            self.t = n.t;
        }
        if let Some(h) = &mut self.hold {
            // an even pace, about 12 frames a second
            if h.next <= now && self.step_q == 0 {
                let d = h.dir;
                h.next = now.max(h.next + Duration::from_millis(83));
                self.step(d);
            }
        }
        if self.playing && !self.engine.seeking() && self.drag.is_none() {
            if let Some((_, e)) = self.clip_range().filter(|r| n.t >= r.1 - 0.0005 && r.1 < self.dur() - 0.0005) {
                self.set_playing(false);
                self.seek_to(e);
            }
        }
        if n.ended && self.playing {
            self.ended();
            n = self.engine.now();
        }
        if self.playing {
            self.note(false);
        }
        if due(self.idle_at) {
            self.idle_at = None;
            if self.may_idle() {
                self.idle = true;
                self.dirty = true;
            }
        }
        if self.osd.as_ref().is_some_and(|o| o.1 <= now) {
            self.osd = None;
            self.dirty = true;
        }
        if self.snack.as_ref().is_some_and(|s| due(s.until)) {
            self.snack = None;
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
        if due(self.enc_at) {
            self.load_encoders();
        }
        if due(self.upd_at) {
            self.check_update(false);
        }
        self.run_thumbs();
        let soon = [
            self.idle_at,
            self.osd.as_ref().map(|o| o.1),
            self.snack.as_ref().and_then(|s| s.until),
            self.clip.copied,
            self.about.copied,
            self.save_at,
            self.sheet_at,
            self.enc_at,
            self.upd_at,
            self.hold.as_ref().map(|h| h.next),
            (self.step_q != 0 || self.scrub_next.is_some()).then(|| now + Duration::from_millis(5)),
            self.field.map(|_| now + Duration::from_millis(250)),
            self.starting.map(|_| now + Duration::from_millis(50)),
            n.next.map(|s| now + Duration::from_secs_f64((s / self.rate).clamp(0.0005, 0.25))),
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
        let next = if self.auto && self.open != Open::Clip { self.next_idx(false) } else { None };
        if let Some(j) = next {
            return self.load(j, true);
        }
        self.playing = false;
        self.idle = false;
        self.note(true);
        self.dirty = true;
    }

    fn message(&mut self, m: Msg) {
        self.dirty = true;
        let here = |a: &App, p: &str| a.cur().is_some_and(|f| f.path == p);
        match m {
            Msg::Target(r, how) => self.opened(r, how),
            Msg::Times(p, t) if here(self, &p) => (self.times, self.counting) = (t, false),
            Msg::Probe(p, r) if here(self, &p) => {
                self.probing = false;
                match r {
                    Ok(x) => self.probe = Some(x),
                    Err(_) => self.probe_err = true,
                }
                self.audio_apply();
            }
            Msg::Thumb(p, t, px) => {
                self.thumb_jobs -= 1;
                let x = self.thumbs.entry(p.clone()).or_default();
                (x.path, x.dur, x.loading, x.known) = (t.thumb, t.dur, false, true);
                // an image that couldn't be read isn't tried again
                x.bad = px.is_none() && x.wanted;
                if let Some(px) = px {
                    self.fresh.push((Fresh::Thumb(p), px));
                }
            }
            Msg::Sheet(p, t, px) if here(self, &p) => self.fresh.push((Fresh::Sheet(t), px)),
            Msg::Encoders(e) => (self.enc, self.enc_loading) = (Some(*e), false),
            Msg::Progress(p) => self.clip.pct = p,
            Msg::Exported(r) => self.exported(r),
            Msg::Update(r, manual) => self.updated(r, manual),
            Msg::Installed(Ok(())) => {
                self.about.stat = ("Installing…".into(), "RadClip will restart".into());
                self.reqs.push(Req::Quit);
            }
            Msg::Installed(Err(e)) => {
                (self.about.busy, self.about.installing) = (false, false);
                self.about.stat = ("Update failed".into(), lf::first_line(&e, 140));
            }
            Msg::Cache(c) => self.about.cache = Some(c),
            Msg::Path(p) if !p.is_empty() => self.open_path(&p),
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
    if let Some(s) = &start {
        if folder::find(&files, s).is_none() {
            let p = std::path::Path::new(s);
            files.push(folder::item(p, &std::fs::metadata(p).map_err(|e| e.to_string())?));
        }
    }
    let folder = dir.file_name().map_or_else(|| dir.to_string_lossy().into_owned(), |s| s.to_string_lossy().into_owned());
    Ok(Target { folder, files: files.into_iter().map(pl_file).collect(), start })
}
