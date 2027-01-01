//! Plays one video at a time. A decoder thread keeps a short run of frames ready around the one on
//! screen, some ahead for playing and some behind for stepping back, and feeds the sound.
//!
//! Opening shows the first frame as soon as possible: it's decoded on the CPU while the graphics card
//! is still getting ready, and the card's decoder takes over from the next one.
//!
//! A recording of a game (`e4d`) has no video: its frames are drawn here instead of decoded, from
//! wherever the person watching looks.
//!
//! An audio file has one still frame instead, its cover or a dark one, and the sound's clock alone
//! moves playback on.

use crate::audio::{Audio, RATE};
use crate::av::{AvFrame, Decoder, Input, Mode, Packet, Resampler, Scaler};
use crate::e4d::{self, SharedSupply, Supply, View};
use crate::gpu::{Frame, Gpu, Uploader};
use crate::logic::subs::{self, Cue};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The first frame as a picture to paint before the graphics device is ready, and the size it shows at.
pub type Early = (crate::picture::Pixels, (u32, u32));

/// Frames kept ready ahead of the one on screen.
const AHEAD: usize = 5;
/// The same for a recording, in seconds and the most there are: its frames are large, and as many a second as the screen
/// shows.
const RECORDING_AHEAD: (f64, usize) = (0.05, 12);
/// Frames kept behind it while playing.
const BEHIND: usize = 4;
/// Graphics memory for the frames made ready when stepping back.
const BACK_BYTES: usize = 256 << 20;
/// How long a subtitle shows when the file doesn't say, in seconds.
const NO_LENGTH: f64 = 4.0;
/// Timestamps closer than this are the same moment.
const EPS: f64 = 0.0005;

#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    pub duration: f64,
    /// shown size
    pub size: (u32, u32),
    pub fps: f64,
    pub audio_tracks: usize,
    /// the text subtitles in the file
    pub subs: Arc<[subs::Track]>,
    /// the video's own bitrate, kbps (`Input::video_kbps`)
    pub video_kbps: Option<f64>,
    /// the first frame's time
    pub first: f64,
    pub on_card: bool,
    /// false for an audio file: its one frame is a still
    pub video: bool,
}

enum Cmd {
    Open {
        path: String,
        at: f64,
    },
    Seek(f64),
    /// the frame before this time
    Back(f64),
    /// a recording's picture on the way to somewhere
    Pass(f64),
    Quit,
}

#[derive(Default)]
struct State {
    cmd: Option<Cmd>,
    frames: VecDeque<Arc<Frame>>,
    /// the frame on screen, in `frames`
    cur: usize,
    media: Option<Media>,
    error: Option<String>,
    seeking: bool,
    /// every frame up to the end is in `frames`
    eof: bool,
    playing: bool,
    ended: bool,
    starved: bool,
    /// goes up with every Open
    opened: u32,
    /// an audio file: `frames` holds its still, and the sound's clock is the time
    still: bool,
    /// subtitles read since `take_cues`, each with its track's place in `Media::subs`
    cues: Vec<(usize, Cue)>,
}

impl State {
    fn ahead(&self) -> usize {
        self.frames.len().saturating_sub(self.cur + 1)
    }
}

struct Shared {
    st: Mutex<State>,
    cv: Condvar,
    audio: Audio,
    wake: Box<dyn Fn() + Send + Sync>,
    gpu: Mutex<Option<Gpu>>,
    /// the first video's first frame, for the window to paint while the graphics card gets ready
    early: Mutex<Option<Early>>,
    /// what's known of that video by then (its length), for the interface drawn over the early picture
    early_media: Mutex<Option<Media>>,
    /// only the first video makes one
    want_early: std::sync::atomic::AtomicBool,
    /// how a recording is looked at
    view: Mutex<View>,
    /// the recorded camera at the frame drawn last
    orbit: Mutex<Option<e4d::Camera>>,
    /// where that frame was seen from
    pose: Mutex<Option<e4d::Pose>>,
    /// what the open recording has of the game's interface
    has: Mutex<Option<e4d::Show>>,
    /// the times steps go to in the open recording: the game's ticks
    ticks: Mutex<Vec<f64>>,
    #[cfg(test)]
    who: Mutex<e4d::Who>,
    supply: SharedSupply,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn view(&self) -> View {
        *self.view.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub struct Engine {
    sh: Arc<Shared>,
}

/// What to show now.
pub struct Now {
    pub frame: Option<Arc<Frame>>,
    /// where playback is, seconds
    pub t: f64,
    pub ended: bool,
    /// seconds until the next frame is due, when playing
    pub next: Option<f64>,
}

impl Engine {
    /// `wake` is called from the decoder thread when there's something new to show.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Engine {
        let sh = Arc::new(Shared {
            st: Mutex::default(),
            cv: Condvar::new(),
            audio: Audio::start(),
            wake: Box::new(wake),
            gpu: Mutex::default(),
            early: Mutex::default(),
            early_media: Mutex::default(),
            want_early: std::sync::atomic::AtomicBool::new(true),
            view: Mutex::default(),
            orbit: Mutex::default(),
            pose: Mutex::default(),
            has: Mutex::default(),
            ticks: Mutex::default(),
            #[cfg(test)]
            who: Mutex::default(),
            supply: SharedSupply::default(),
        });
        let s2 = sh.clone();
        let _ = std::thread::Builder::new().name("decode".into()).spawn(move || Worker::new(s2).run());
        Engine { sh }
    }

    /// The first video's first frame as a picture, if it made one, and the size it shows at.
    pub fn take_early(&self) -> Option<Early> {
        self.sh.early.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }

    /// What was known of the first video when its early picture was made.
    pub fn early_media(&self) -> Option<Media> {
        self.sh.early_media.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The graphics device is ready, or a new one replaces one that was lost.
    pub fn set_gpu(&self, gpu: Gpu) {
        *self.sh.gpu.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(gpu);
        // notify under the state lock, so a worker about to wait doesn't miss it
        let _st = self.sh.lock();
        self.sh.cv.notify_all();
    }

    /// Changes how a recording is looked at.
    pub fn look(&self, change: impl FnOnce(&mut View)) {
        let mut v = self.sh.view.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let was = *v;
        change(&mut v);
        let changed = *v != was;
        drop(v);
        if changed {
            // under the state lock, so a worker about to wait doesn't miss it
            let _st = self.sh.lock();
            self.sh.cv.notify_all();
        }
    }

    /// The game's own camera in the open recording, as one that turns around the player, or none if it
    /// isn't recorded.
    pub fn orbit(&self) -> Option<e4d::Camera> {
        *self.sh.orbit.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Where the open recording is seen from.
    pub fn pose(&self) -> Option<e4d::Pose> {
        *self.sh.pose.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What the open recording has of the game's interface.
    pub fn has(&self) -> Option<e4d::Show> {
        *self.sh.has.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn view(&self) -> View {
        self.sh.view()
    }

    /// Whether what the open recording needs of the game's data is there.
    pub fn supply(&self) -> Supply {
        self.sh.supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Who is in a recording's picture on screen, if a seek or step made it.
    #[cfg(test)]
    pub fn who(&self) -> e4d::Who {
        self.sh.who.lock().unwrap().clone()
    }

    /// The times of the frame on screen and those ready after it.
    #[cfg(test)]
    pub fn ready(&self) -> Vec<f64> {
        let st = self.sh.lock();
        st.frames.iter().skip(st.cur).map(|f| f.pts).collect()
    }

    /// How many frames are ready after the one on screen.
    #[cfg(test)]
    pub fn ready_ahead(&self) -> usize {
        self.sh.lock().ahead()
    }

    #[cfg(test)]
    pub fn set_supply(&self, change: impl FnOnce(&mut Supply)) {
        change(&mut self.sh.supply.lock().unwrap());
    }

    fn send(&self, cmd: Cmd) {
        let mut st = self.sh.lock();
        st.cmd = Some(cmd);
        st.seeking = true;
        st.ended = false;
        self.sh.audio.hold(true);
        self.sh.cv.notify_all();
    }

    /// Opens a video at a time in it. The last one stays on screen until the new one's frame is ready.
    pub fn open(&self, path: &str, at: f64) {
        {
            let mut st = self.sh.lock();
            st.media = None;
            st.error = None;
            st.still = false;
            st.cues.clear();
            st.opened = st.opened.wrapping_add(1);
        }
        self.send(Cmd::Open { path: path.into(), at });
    }

    pub fn seek(&self, t: f64) {
        self.go(t, Cmd::Seek(t));
    }

    /// Shows a recording at a time it's only passing, while paused: the sound stays where it was, and no frames are made ready
    /// to play from there, which would be as much work again several times over. A seek has to follow.
    pub fn pass(&self, t: f64) {
        // until the picture is there, this is the time
        self.sh.audio.pass(t);
        self.go(t, Cmd::Pass(t));
    }

    fn go(&self, t: f64, cmd: Cmd) {
        // an open still waiting its turn starts at t instead
        {
            let mut st = self.sh.lock();
            if let Some(Cmd::Open { at, .. }) = &mut st.cmd {
                *at = t;
                return;
            }
            if st.media.is_none() {
                return;
            }
        }
        self.send(cmd);
    }

    /// The time of the game tick before or after a time in the open recording, if there's one.
    pub fn game_tick(&self, at: f64, dir: i32) -> Option<f64> {
        let all = self.sh.ticks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if dir > 0 {
            all.get(all.partition_point(|t| *t <= at + EPS)).copied()
        } else {
            all[..all.partition_point(|t| *t < at - EPS)].last().copied()
        }
    }

    /// Moves one frame. False when it has to wait for the decoder, or there's nowhere to go.
    pub fn step(&self, dir: i32) -> bool {
        let mut st = self.sh.lock();
        if st.media.is_none() || st.seeking || st.frames.is_empty() {
            return false;
        }
        st.ended = false;
        if dir > 0 {
            if st.ahead() == 0 {
                return false;
            }
            st.cur += 1;
            let (_, _, w, h) = st.frames[st.cur].crop;
            let keep = back_keep((w, h));
            while st.cur > keep {
                st.frames.pop_front();
                st.cur -= 1;
            }
            self.sh.cv.notify_all();
        } else if st.cur > 0 {
            st.cur -= 1;
        } else {
            let t = st.frames[0].pts;
            if t <= st.media.as_ref().map_or(0.0, |m| m.first) + EPS {
                return false;
            }
            st.cmd = Some(Cmd::Back(t));
            st.seeking = true;
            self.sh.audio.hold(true);
            self.sh.cv.notify_all();
        }
        true
    }

    /// Whether there's a later frame to step to, or may be.
    pub fn at_last(&self) -> bool {
        let st = self.sh.lock();
        st.eof && st.ahead() == 0
    }

    /// Plays or pauses. Playing after stepping starts from the frame on screen.
    pub fn play(&self, on: bool, from: Option<f64>) {
        if let Some(t) = from {
            self.seek(t);
        }
        self.sh.lock().playing = on;
        self.sh.audio.set_playing(on);
        self.sh.cv.notify_all();
    }

    pub fn audio(&self) -> &Audio {
        &self.sh.audio
    }
    pub fn media(&self) -> Option<Media> {
        self.sh.lock().media.clone()
    }
    /// The subtitles read since the last call, each with its track's place in `Media::subs`. They come
    /// as the file is read, so ahead of when they show; again after a seek back.
    pub fn take_cues(&self) -> Vec<(usize, Cue)> {
        std::mem::take(&mut self.sh.lock().cues)
    }
    pub fn error(&self) -> Option<String> {
        self.sh.lock().error.clone()
    }
    pub fn seeking(&self) -> bool {
        self.sh.lock().seeking
    }
    /// Drops every frame (they belong to a lost graphics device).
    pub fn drop_frames(&self) {
        let mut st = self.sh.lock();
        st.frames.clear();
        st.cur = 0;
    }

    /// Moves on to the frame due now.
    pub fn now(&self) -> Now {
        let mut st = self.sh.lock();
        let (t, _) = self.sh.audio.now();
        let frame_now = |st: &State| st.frames.get(st.cur).cloned();
        if st.still {
            return self.still_now(&mut st, t);
        }
        if !st.playing || st.seeking || st.frames.is_empty() {
            let frame = frame_now(&st);
            let t = if st.seeking { t } else { frame.as_ref().map_or(t, |f| f.pts) };
            return Now { frame, t, ended: st.ended, next: None };
        }
        let mut moved = false;
        // a little early is right, but not by a whole frame
        let early = |st: &State| Some(st.frames[st.cur].dur / 2.0).filter(|d| *d > 0.0).map_or(0.002, |d| d.min(0.002));
        while st.ahead() > 0 && st.frames[st.cur + 1].pts <= t + early(&st) {
            st.cur += 1;
            moved = true;
        }
        while st.cur > BEHIND {
            st.frames.pop_front();
            st.cur -= 1;
        }
        if moved {
            self.sh.cv.notify_all();
        }
        let cur = st.frames[st.cur].clone();
        let dry = st.ahead() == 0 && !st.eof;
        // the decoder fell well behind: wait for it instead of leaving the picture behind the sound
        if dry && !st.starved && t > cur.pts + cur.dur + 0.5 {
            st.starved = true;
            self.sh.audio.hold(true);
        } else if st.starved && (st.ahead() >= 3 || st.eof) {
            st.starved = false;
            self.sh.audio.hold(false);
        }
        let end = st.media.as_ref().map_or(0.0, |m| m.duration).max(cur.pts + cur.dur);
        if st.eof && st.ahead() == 0 && t >= end - 0.01 {
            st.ended = true;
            st.playing = false;
            self.sh.audio.set_playing(false);
        }
        let next = st.frames.get(st.cur + 1).map_or(0.01, |f| (f.pts - t).max(0.0));
        Now { t: t.min(end), ended: st.ended, next: Some(next), frame: Some(cur) }
    }
}

impl Engine {
    /// `now` for an audio file: the sound's clock, until all of it has been heard.
    fn still_now(&self, st: &mut State, t: f64) -> Now {
        let frame = st.frames.front().cloned();
        let end = st.media.as_ref().map_or(0.0, |m| m.duration);
        let running = st.playing && !st.seeking;
        // the length in the header can be a guess (an MP3 without an index): the end of the sound decides
        if running && st.eof && self.sh.audio.sound_end().is_some_and(|e| t >= e - 0.005) {
            st.ended = true;
            st.playing = false;
            self.sh.audio.set_playing(false);
        }
        let t = if end > 0.0 { t.min(end) } else { t };
        // the seek bar and the time move on about as often as a video's frames would
        Now { frame, t, ended: st.ended, next: (running && !st.ended).then_some(1.0 / 30.0) }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.send(Cmd::Quit);
        self.sh.audio.quit();
    }
}

/// How many frames to keep for stepping back, by their size in pixels.
fn back_keep((w, h): (u32, u32)) -> usize {
    (BACK_BYTES / (w as usize * h as usize * 3 / 2).max(1)).clamp(4, 24)
}

/// What a seek is heading for.
#[derive(Clone, Copy, PartialEq)]
enum Goal {
    /// the frame showing at t
    At(f64),
    /// the last frame before t
    Before(f64),
}

struct Track {
    stream: usize,
    base: f64,
    dec: Option<Decoder>,
    swr: Resampler,
    /// the sample number after the last one decoded
    next: Option<i64>,
}

struct File {
    path: String,
    input: Input,
    /// None in an audio file
    video: Option<Decoder>,
    /// an audio file's picture, kept to put on a new graphics device
    still: Option<AvFrame>,
    base: f64,
    tracks: Vec<Track>,
    /// video packets read but not decoded
    queue: VecDeque<Packet>,
    queued: usize,
    read_all: bool,
    sent_end: bool,
    decoded_all: bool,
    goal: Option<Goal>,
    /// the latest frame before the goal
    held: Option<(AvFrame, f64, f64)>,
    /// converts frames in formats the shader doesn't read
    scaler: Scaler,
    /// frames made ready on the way to a step back
    ring: VecDeque<Arc<Frame>>,
    /// frames up to here are already shown (the CPU's first frame)
    done_to: f64,
    /// how far back the last seek went, when the one before landed too late
    reach: f64,
    late: u32,
    turns: u32,
    sar: f64,
    /// a typical frame's length
    fd: f64,
}

struct Worker {
    sh: Arc<Shared>,
    up: Option<Uploader>,
    f: Option<File>,
    recording: Option<e4d::Player>,
    /// its frame on screen isn't the one that should be, as something in that isn't here yet
    redo: bool,
    /// it's on its way to somewhere else (`Engine::pass`)
    passing: bool,
    /// when a recording's camera last moved
    looked: Option<Instant>,
}

impl Worker {
    fn new(sh: Arc<Shared>) -> Self {
        Worker { sh, up: None, f: None, recording: None, redo: false, passing: false, looked: None }
    }

    fn run(mut self) {
        loop {
            let cmd = self.sh.lock().cmd.take();
            match cmd {
                Some(Cmd::Quit) => return,
                Some(Cmd::Open { path, at }) => {
                    (self.f, self.recording) = (None, None);
                    if let Err(e) = self.open(&path, at) {
                        (self.f, self.recording) = (None, None);
                        let mut st = self.sh.lock();
                        // a newer video may have been asked for meanwhile
                        if st.cmd.is_none() {
                            st.frames.clear();
                            st.cur = 0;
                            st.seeking = false;
                            st.error = Some(e);
                        }
                        drop(st);
                        (self.sh.wake)();
                    }
                }
                Some(Cmd::Seek(t)) => self.seek(Goal::At(t), t),
                Some(Cmd::Pass(t)) => self.seek_recording(t, true),
                Some(Cmd::Back(t)) => self.seek(Goal::Before(t), t - EPS),
                None => {
                    if !self.work() {
                        let st = self.sh.lock();
                        if st.cmd.is_none() {
                            drop(self.sh.cv.wait_timeout(st, Duration::from_millis(50)));
                        }
                    }
                }
            }
        }
    }

    /// The graphics device, waiting for it at startup. Frames go on the newest one.
    fn uploader(&mut self) -> Option<Uploader> {
        loop {
            let gpu = self.sh.gpu.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(g) = gpu {
                if self.up.as_ref().is_none_or(|u| u.gpu.dev != g.dev) {
                    self.up = Some(Uploader::new(g));
                }
                return self.up.clone();
            }
            let st = self.sh.lock();
            if matches!(st.cmd, Some(Cmd::Quit)) {
                return None;
            }
            drop(self.sh.cv.wait_timeout(st, Duration::from_millis(20)));
        }
    }

    fn open(&mut self, path: &str, at: f64) -> Result<(), String> {
        if e4d::is_recording(path) {
            return self.open_recording(path, at);
        }
        let mut input = Input::open(path)?;
        crate::timing::mark("file open");
        let Some(vs) = input.video else { return self.open_still(path, input, at) };
        let base = input.base(vs);
        let (turns, sar) = input.look();
        let par = input.params(vs);
        let subs: Arc<[subs::Track]> = input.sub_tracks().into();
        let mut queue = VecDeque::new();
        let mut others = vec![];
        // the first video packet; sound read on the way is kept for later
        while let Some(p) = input.read() {
            if p.stream() == vs {
                queue.push_back(p);
                break;
            }
            others.push(p);
            if others.len() > 2000 {
                break;
            }
        }
        // the CPU decodes the first frame while the card gets ready
        let early = queue.front().filter(|p| at <= 0.0 && p.key()).and_then(|p| {
            let mut d = Decoder::open(par, base, Mode::One, None).ok()?;
            d.send(Some(p));
            d.send(None);
            d.receive()
        });
        crate::timing::mark("first frame decoded");
        // only worth making while the graphics device isn't ready: once it is, Direct3D shows the frame
        let no_gpu = self.sh.gpu.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none();
        if self.sh.want_early.swap(false, std::sync::atomic::Ordering::Relaxed)
            && no_gpu
            && let Some(p) = early.as_ref().and_then(|f| f.early_picture(turns, sar))
        {
            let fps = input.fps();
            *self.sh.early_media.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Media {
                duration: input.duration,
                size: p.1,
                fps,
                audio_tracks: input.audio.len(),
                subs: subs.clone(),
                video_kbps: input.video_kbps(),
                first: 0.0,
                on_card: false,
                video: true,
            });
            *self.sh.early.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(p);
            crate::timing::mark("early picture");
            (self.sh.wake)();
        }
        let up = self.uploader().ok_or("closing")?;
        let fps = input.fps();
        let fd = if fps > 0.0 { 1.0 / fps } else { 1.0 / 30.0 };
        let mut done_to = f64::MIN;
        if let Some(ts) = queue.front().and_then(Packet::ts) {
            // some files count from a time of their own (a recording cut from a stream)
            let t = ts as f64 * base;
            if input.origin == 0.0 && !(-1.0..=1.0).contains(&t) {
                input.origin = t;
            }
        }
        let origin = input.origin;
        let time = |f: &AvFrame| f.pts().map_or(0.0, |p| p as f64 * base - origin);
        let n = input.audio.len();
        self.sh.audio.seek(at, n);
        let mut first = None;
        let mut scaler = Scaler::new();
        if let Some(f) = &early {
            let t = time(f);
            let frame = Arc::new(f.upload(&up, &mut scaler, t, fd, turns, sar)?);
            done_to = t;
            first = Some(t);
            let media = Media {
                duration: input.duration,
                size: frame.shown,
                fps,
                audio_tracks: n,
                subs: subs.clone(),
                video_kbps: input.video_kbps(),
                first: t,
                on_card: false,
                video: true,
            };
            let mut st = self.sh.lock();
            if st.cmd.is_some() {
                return Ok(());
            }
            st.frames = VecDeque::from([frame]);
            (st.cur, st.eof, st.seeking, st.starved, st.media) = (0, false, false, false, Some(media));
            drop(st);
            (self.sh.wake)();
            crate::timing::mark("first frame ready");
        }
        let video = Decoder::open(par, base, Mode::Card, Some(&up.gpu)).or_else(|_| Decoder::open(par, base, Mode::Cpu, None))?;
        let tracks = sound_tracks(&input);
        let duration = input.duration;
        let video_kbps = input.video_kbps();
        let queued = queue.iter().map(Packet::size).sum();
        self.f = Some(File {
            path: path.into(),
            input,
            video: Some(video),
            still: None,
            base,
            tracks,
            queue,
            queued,
            read_all: false,
            sent_end: false,
            decoded_all: false,
            goal: if early.is_some() { None } else { Some(Goal::At(at)) },
            held: None,
            scaler,
            ring: VecDeque::new(),
            done_to,
            reach: 0.0,
            late: 0,
            turns,
            sar,
            fd,
        });
        for p in others {
            self.other(&p);
        }
        if first.is_some() {
            self.sh.audio.hold(false);
        } else {
            // the size and first frame's time are filled in when a frame comes out
            let mut st = self.sh.lock();
            if st.cmd.is_none() {
                st.media =
                    Some(Media { duration, size: (0, 0), fps, audio_tracks: n, subs, video_kbps, first: 0.0, on_card: false, video: true });
                (st.eof, st.starved) = (false, false);
            }
            drop(st);
            if at > 0.0 {
                self.seek(Goal::At(at), at);
            }
        }
        Ok(())
    }

    /// Opens an audio file: its still goes up at once, and the sound plays from `at`.
    fn open_still(&mut self, path: &str, mut input: Input, at: f64) -> Result<(), String> {
        self.sh.want_early.store(false, std::sync::atomic::Ordering::Relaxed);
        let picture = still_picture(&input)?;
        let up = self.uploader().ok_or("closing")?;
        let n = input.audio.len();
        let duration = input.duration;
        let frame = Arc::new(picture.upload(&up, &mut Scaler::new(), 0.0, duration.max(1.0), 0, 1.0)?);
        let media = Media {
            duration,
            size: frame.shown,
            fps: 0.0,
            audio_tracks: n,
            subs: input.sub_tracks().into(),
            video_kbps: None,
            first: 0.0,
            on_card: false,
            video: false,
        };
        if at > 0.0 {
            input.seek(at);
        }
        self.sh.audio.seek(at.max(0.0), n);
        let tracks = sound_tracks(&input);
        self.f = Some(File {
            path: path.into(),
            input,
            video: None,
            still: Some(picture),
            base: 1.0,
            tracks,
            queue: VecDeque::new(),
            queued: 0,
            read_all: false,
            sent_end: false,
            decoded_all: true,
            goal: None,
            held: None,
            scaler: Scaler::new(),
            ring: VecDeque::new(),
            done_to: f64::MIN,
            reach: 0.0,
            late: 0,
            turns: 0,
            sar: 1.0,
            fd: 1.0 / 30.0,
        });
        let mut st = self.sh.lock();
        if st.cmd.is_some() {
            return Ok(());
        }
        st.frames = VecDeque::from([frame]);
        (st.cur, st.eof, st.seeking, st.starved, st.still, st.media) = (0, false, false, false, true, Some(media));
        drop(st);
        self.sh.audio.hold(false);
        (self.sh.wake)();
        Ok(())
    }

    fn seek(&mut self, goal: Goal, t: f64) {
        if self.recording.is_some() {
            return self.seek_recording(t, false);
        }
        let Some(f) = &mut self.f else {
            self.sh.lock().seeking = false;
            return;
        };
        f.input.seek(t.max(0.0));
        f.reach = 0.0;
        f.restart(goal);
        let still = f.video.is_none();
        if still {
            // there are no frames to wait for: the sound goes on from there
            (f.goal, f.decoded_all) = (None, true);
        }
        let mut st = self.sh.lock();
        st.eof = false;
        st.starved = false;
        if still && st.cmd.is_none() {
            st.seeking = false;
        }
        drop(st);
        self.sh.audio.seek(t.max(0.0), f.tracks.len());
        if still {
            self.sh.audio.hold(false);
            (self.sh.wake)();
        }
    }

    /// Does one piece of work; false when there's nothing to do for now.
    fn work(&mut self) -> bool {
        if self.recording.is_some() {
            return self.draw_recording();
        }
        let Some(f) = &mut self.f else { return false };
        if f.still.is_some() && self.sh.lock().frames.is_empty() {
            // the graphics device was lost: the still goes on the new one
            self.restill();
            return true;
        }
        let Some(f) = &mut self.f else { return false };
        let ahead = self.sh.lock().ahead();
        let want_video = !f.decoded_all && (f.goal.is_some() || ahead < AHEAD);
        // while stepping back the sound isn't needed, but it's only a little work
        let want_sound = !f.read_all && !f.tracks.is_empty() && f.queued < 64 << 20 && self.sh.audio.buffered() < 0.5;
        if want_video && let Some(video) = &mut f.video {
            if let Some(frame) = video.receive() {
                self.frame(frame);
                return true;
            }
            if let Some(p) = f.queue.pop_front() {
                f.queued -= p.size();
                // frames nothing else needs can be skipped until the goal is near
                let far = match (f.goal, p.ts()) {
                    (Some(Goal::At(t)), Some(ts)) => (ts as f64 * f.base - f.input.origin) < t - 0.5,
                    _ => false,
                };
                video.skip_nonref(far || f.late > 2);
                // the card refused it: FFmpeg's AV1 decoder only drives cards, so it fails where the
                // others go on in memory
                if !video.send(Some(&p)) && video.mode == Mode::Card {
                    let t = f.done_to.max(0.0);
                    self.go_to_cpu(t);
                }
                return true;
            }
            if f.read_all {
                if !f.sent_end {
                    f.sent_end = true;
                    video.send(None);
                    return true;
                }
                self.finish();
                return true;
            }
        } else if !want_sound {
            return false;
        }
        self.read();
        true
    }

    fn read(&mut self) {
        let Some(f) = &mut self.f else { return };
        let Some(p) = f.input.read() else {
            f.read_all = true;
            for i in 0..f.tracks.len() {
                if let Some(d) = &mut f.tracks[i].dec {
                    d.send(None);
                }
                f.drain_sound(i, &self.sh.audio);
            }
            self.sh.audio.set_eof();
            if f.video.is_none() {
                self.sh.lock().eof = true;
            }
            return;
        };
        if Some(p.stream()) == f.input.video {
            // a track with nothing for over a second by now has a gap there: don't wait for it
            if let Some(ts) = p.ts() {
                let t = ts as f64 * f.base - f.input.origin - 1.0;
                for i in 0..f.tracks.len() {
                    self.sh.audio.silence_to(i, t);
                }
            }
            f.queued += p.size();
            f.queue.push_back(p);
        } else {
            self.other(&p);
        }
    }

    /// Takes a packet that isn't the video's: sound or subtitles.
    fn other(&mut self, p: &Packet) {
        let Some(f) = &mut self.f else { return };
        if let Some(i) = f.input.subs.iter().position(|s| s.0 == p.stream()) {
            let (base, kind) = (f.input.base(p.stream()), f.input.subs[i].1);
            if let (Some(ts), Some(text)) = (p.ts(), subs::packet(kind, p.data())) {
                let s = ts as f64 * base - f.input.origin;
                let len = if p.duration() > 0 { p.duration() as f64 * base } else { NO_LENGTH };
                let mut st = self.sh.lock();
                // not once another video was asked for: they'd be taken for its own
                if !matches!(st.cmd, Some(Cmd::Open { .. })) {
                    st.cues.push((i, Cue { s, e: s + len, text }));
                }
                drop(st);
                (self.sh.wake)();
            }
            return;
        }
        let Some(i) = f.tracks.iter().position(|t| t.stream == p.stream()) else { return };
        if let Some(d) = &mut f.tracks[i].dec {
            d.send(Some(p));
        }
        f.drain_sound(i, &self.sh.audio);
    }

    /// Decodes on the CPU from t on, when the card can't decode the video after all; false if the CPU
    /// decoder can't be opened either.
    fn go_to_cpu(&mut self, t: f64) -> bool {
        let Some(f) = &mut self.f else { return false };
        let Some(vs) = f.input.video else { return false };
        let Ok(d) = Decoder::open(f.input.params(vs), f.base, Mode::Cpu, None) else { return false };
        f.video = Some(d);
        let (goal, done) = (f.goal.unwrap_or(Goal::At(t)), f.done_to);
        let aim = match goal {
            Goal::At(x) => x,
            Goal::Before(x) => x - EPS,
        };
        f.input.seek(aim.max(0.0));
        let had_goal = f.goal.is_some();
        f.restart(goal);
        if !had_goal {
            f.goal = None;
            f.done_to = done;
        }
        self.sh.audio.seek(aim.max(0.0), f.tracks.len());
        if !had_goal {
            self.sh.audio.hold(false);
        }
        true
    }

    /// Takes a decoded frame.
    fn frame(&mut self, av: AvFrame) {
        let Some(up) = self.uploader() else { return };
        if let Some(f) = &self.f
            && f.video.as_ref().is_some_and(|v| v.mode == Mode::Card)
            && !av.on_card()
        {
            // the card can't decode this after all, and FFmpeg fell back to one CPU thread: use them all
            let t = av.pts().map_or(0.0, |p| p as f64 * f.base - f.input.origin);
            if self.go_to_cpu(t) {
                return;
            }
        }
        let Some(f) = &mut self.f else { return };
        let t = av.pts().map_or(f.done_to.max(0.0) + f.fd, |p| p as f64 * f.base - f.input.origin);
        let dur = if av.duration() > 0 { av.duration() as f64 * f.base } else { f.fd };
        if t <= f.done_to + EPS {
            return;
        }
        let (turns, sar) = (f.turns, f.sar);
        let mut put = |av: &AvFrame, t, dur| av.upload(&up, &mut f.scaler, t, dur, turns, sar).ok().map(Arc::new);
        match f.goal {
            None => {
                // too late to be seen: skip it, but show one now and then
                let (now, running) = self.sh.audio.now();
                if running && t + dur < now - 0.05 && f.late < 10 {
                    f.late += 1;
                    f.done_to = t;
                    return;
                }
                f.late = 0;
                let Some(x) = put(&av, t, dur) else { return };
                f.done_to = t;
                let mut st = self.sh.lock();
                if matches!(st.cmd, Some(Cmd::Open { .. })) {
                    return;
                }
                st.frames.push_back(x);
                if let Some(m) = &mut st.media {
                    m.on_card = av.on_card();
                }
                let first = st.ahead() == 1;
                drop(st);
                if first {
                    (self.sh.wake)();
                }
            }
            Some(goal) => {
                let (aim, reached) = match goal {
                    Goal::At(x) => (x, t > x + EPS),
                    Goal::Before(x) => (x, t >= x - EPS),
                };
                if !reached {
                    if let Goal::Before(_) = goal {
                        let keep = back_keep(av.size());
                        // only the frames that will be kept are worth copying
                        if t >= aim - (keep as f64 + 2.0) * f.fd * 1.5
                            && let Some(x) = put(&av, t, dur)
                        {
                            f.ring.push_back(x);
                            if f.ring.len() > keep {
                                f.ring.pop_front();
                            }
                        }
                    }
                    f.held = Some((av, t, dur));
                    return;
                }
                // past the goal with nothing before it: the seek landed too late, so reach further back
                if f.held.is_none() && t > aim + EPS && aim > 0.0 && f.reach < aim.max(1.0) {
                    f.reach = (f.reach * 3.0).max(2.0);
                    f.input.seek((aim - f.reach).max(0.0));
                    f.restart(goal);
                    self.sh.audio.seek(aim, f.tracks.len());
                    return;
                }
                let mut frames = std::mem::take(&mut f.ring);
                if frames.is_empty()
                    && let Some((h, ht, hd)) = f.held.take()
                {
                    frames.extend(put(&h, ht, hd));
                }
                let cur = frames.len().saturating_sub(1);
                frames.extend(put(&av, t, dur));
                f.done_to = t;
                self.reached(frames, cur, av.on_card());
            }
        }
    }

    /// A seek's frames are ready.
    fn reached(&mut self, frames: VecDeque<Arc<Frame>>, cur: usize, on_card: bool) {
        let Some(f) = &mut self.f else { return };
        f.goal = None;
        f.held = None;
        f.late = 0;
        let mut st = self.sh.lock();
        // a video or seek asked for meanwhile: show this one only if it's the same video's
        if matches!(st.cmd, Some(Cmd::Open { .. })) {
            return;
        }
        if let (Some(m), Some(x)) = (&mut st.media, frames.get(cur)) {
            if m.size == (0, 0) {
                m.first = x.pts.min(m.first);
            }
            m.size = x.shown;
            m.on_card = on_card;
        }
        st.frames = frames;
        st.cur = cur;
        if st.cmd.is_none() {
            st.seeking = false;
            self.sh.audio.hold(false);
        }
        drop(st);
        (self.sh.wake)();
    }

    /// The last frame came out.
    fn finish(&mut self) {
        let Some(up) = self.uploader() else { return };
        let Some(f) = &mut self.f else { return };
        f.decoded_all = true;
        if let Some(goal) = f.goal {
            let mut frames = std::mem::take(&mut f.ring);
            if frames.is_empty()
                && let Some((h, t, d)) = f.held.take()
            {
                frames.extend(h.upload(&up, &mut f.scaler, t, d, f.turns, f.sar).ok().map(Arc::new));
            }
            if frames.is_empty() {
                // nothing at all came out from there: go back further, or give up on the file
                let aim = match goal {
                    Goal::At(x) | Goal::Before(x) => x,
                };
                if aim > 0.0 && f.reach < aim.max(1.0) {
                    f.reach = (f.reach * 3.0).max(2.0);
                    f.input.seek((aim - f.reach).max(0.0));
                    f.restart(goal);
                    self.sh.audio.seek(aim, f.tracks.len());
                    return;
                }
                f.goal = None;
                let mut st = self.sh.lock();
                st.seeking = false;
                if st.media.as_ref().is_some_and(|m| m.size == (0, 0)) {
                    st.error = Some(format!("No frames in {}", f.path));
                    st.media = None;
                    st.frames.clear();
                    st.cur = 0;
                }
                st.eof = true;
                drop(st);
                (self.sh.wake)();
                return;
            }
            let cur = frames.len() - 1;
            let card = f.video.as_ref().is_some_and(|v| v.mode == Mode::Card);
            self.reached(frames, cur, card);
        }
        let mut st = self.sh.lock();
        st.eof = true;
        if let Some(x) = st.frames.back().map(|x| x.pts + x.dur)
            && let Some(m) = st.media.as_mut().filter(|m| m.duration <= 0.0)
        {
            m.duration = x;
        }
        drop(st);
        (self.sh.wake)();
    }
}

/// How long to wait for a recording's things when it opens or seeks, and for each frame after.
const ARRIVE: Duration = Duration::from_millis(250);
const ARRIVE_NEXT: Duration = Duration::from_millis(2);
/// How many seconds of a recording's sound are mixed ahead.
const SOUND_AHEAD: f64 = 0.5;

impl Worker {
    fn open_recording(&mut self, path: &str, at: f64) -> Result<(), String> {
        self.sh.want_early.store(false, std::sync::atomic::Ordering::Relaxed);
        let sh = self.sh.clone();
        let p = e4d::Player::open(path, sh.supply.clone(), || sh.lock().cmd.is_none())?;
        let media = Media {
            duration: p.duration(),
            size: e4d::SIZE,
            fps: e4d::FPS,
            audio_tracks: p.tracks(),
            video_kbps: None,
            first: 0.0,
            on_card: true,
            video: true,
            subs: Arc::default(),
        };
        *self.sh.has.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(p.has());
        *self.sh.ticks.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = p.ticks();
        self.recording = Some(p);
        {
            let mut st = self.sh.lock();
            if st.cmd.is_none() {
                st.media = Some(media);
            }
        }
        self.seek_recording(at, false);
        Ok(())
    }

    /// Shows a recording at exactly `t`, which can be between two of its frames.
    fn seek_recording(&mut self, t: f64, passing: bool) {
        self.passing = passing;
        let Some(p) = &mut self.recording else {
            // it couldn't be drawn
            self.sh.lock().seeking = false;
            return;
        };
        let t = t.clamp(0.0, p.duration());
        if !passing {
            self.sh.audio.seek(t, p.tracks());
            p.go(t);
            if p.heard >= p.heard_end() {
                // there's no sound left to wait for
                self.sh.audio.set_eof();
            }
        }
        self.redo = true;
        let mut there = self.redraw(t, ARRIVE);
        // what was on screen stays there for a while
        while self.redo && !there {
            let Some(p) = &mut self.recording else { break };
            if p.wait() {
                self.blank(t);
                break;
            }
            let stuck = p.stuck();
            let st = self.sh.lock();
            if st.cmd.is_some() {
                return;
            }
            if stuck {
                drop(self.sh.cv.wait_timeout(st, Duration::from_millis(10)));
            } else {
                drop(st);
                there = self.redraw(t, ARRIVE_NEXT);
            }
        }
        if there && !passing {
            self.sound_ahead();
        }
        let mut st = self.sh.lock();
        if st.cmd.is_none() {
            st.seeking = false;
            // it doesn't play until there's something to see
            self.sh.audio.hold(self.redo);
        }
        drop(st);
        (self.sh.wake)();
    }

    /// Shows black in place of what isn't here yet.
    fn blank(&mut self, t: f64) {
        let Some(up) = self.uploader() else { return };
        let Some(p) = &mut self.recording else { return };
        let drawn = p.blank(&up, t);
        self.show(&up, t, drawn);
    }

    /// Puts a frame in place of all there are.
    fn show(&mut self, up: &Uploader, t: f64, drawn: Result<Frame, String>) {
        if let Some(p) = &mut self.recording {
            p.next = t + p.step;
        }
        let mut st = self.sh.lock();
        if matches!(st.cmd, Some(Cmd::Open { .. })) {
            return;
        }
        match drawn {
            Ok(f) => (st.frames, st.cur, st.eof, st.starved) = (VecDeque::from([Arc::new(f)]), 0, false, false),
            // a lost device is replaced; anything else won't get better
            Err(e) if !up.gpu.lost() => {
                (st.error, st.media) = (Some(e), None);
                self.recording = None;
            }
            Err(_) => {}
        }
    }

    /// Mixes a recording's sound a little ahead of what's heard.
    fn sound_ahead(&mut self) {
        let Some(p) = self.recording.as_mut().filter(|p| p.tracks() > 0) else { return };
        while p.heard < p.heard_end() && self.sh.audio.buffered() < SOUND_AHEAD {
            let n = (p.heard_end() - p.heard).min(i64::from(RATE) / 10) as usize;
            let at = p.heard;
            for (i, track) in p.sound(n).iter().enumerate() {
                self.sh.audio.push(i, at, track);
            }
            if p.heard >= p.heard_end() {
                self.sh.audio.set_eof();
            }
        }
    }

    /// Draws the picture at `t` in place of all there are, if everything in it is here.
    fn redraw(&mut self, t: f64, wait: Duration) -> bool {
        let Some(up) = self.uploader() else { return false };
        let view = self.sh.view();
        let Some(p) = &mut self.recording else { return false };
        (p.view, p.step) = (view, self.sh.audio.rate() / view.refresh);
        let drawn = p.draw(&up, t, wait).transpose();
        *self.sh.orbit.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = p.orbit;
        *self.sh.pose.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = p.pose;
        self.redo = drawn.is_none();
        let Some(drawn) = drawn else { return false };
        #[cfg(test)]
        {
            *self.sh.who.lock().unwrap() = p.who.clone();
        }
        p.waited();
        self.show(&up, t, drawn);
        true
    }

    /// Draws a recording's next frame, or the one on screen again if it should look different.
    fn draw_recording(&mut self) -> bool {
        if !self.redo {
            self.sound_ahead();
        }
        let Some(p) = &mut self.recording else { return false };
        let (view, rate) = (self.sh.view(), self.sh.audio.rate());
        p.step = rate / view.refresh;
        let (now, running) = self.sh.audio.now();
        let (shown, ahead, playing) = {
            let st = self.sh.lock();
            if st.cmd.is_some() {
                return true;
            }
            (st.frames.get(st.cur).map(|f| f.pts), st.ahead(), st.playing)
        };
        if shown.is_none() || view != p.view || self.redo || !running && p.more() {
            if shown.is_some() && view == p.view && p.stuck() {
                return self.waiting();
            }
            if self.sh.gpu.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().is_some_and(Gpu::lost) {
                return false;
            }
            let at = shown.filter(|_| !running).unwrap_or_else(|| now.clamp(0.0, p.duration()));
            if shown.is_some() && view != p.view {
                self.looked = Some(Instant::now());
            }
            if !self.redraw(at, if shown.is_some() { ARRIVE_NEXT } else { ARRIVE }) {
                return self.waiting();
            }
            self.sound_ahead();
            if self.sh.lock().cmd.is_none() {
                self.sh.audio.hold(false);
            }
            (self.sh.wake)();
            return true;
        }
        // while the camera moves, the next frame is from somewhere else again: one made ready from here would only hold
        // that up
        let still = Duration::from_secs_f64(1.5 / view.refresh);
        if let Some(left) = self.looked.and_then(|l| still.checked_sub(l.elapsed())) {
            let st = self.sh.lock();
            if st.cmd.is_none() && self.sh.view() == view {
                drop(self.sh.cv.wait_timeout(st, left));
            }
            return true;
        }
        let (long, most) = RECORDING_AHEAD;
        if ahead >= ((long * view.refresh).ceil() as usize).clamp(AHEAD, most) || self.passing {
            return p.look_ahead();
        }
        if running {
            p.keep_up(now, rate);
        }
        if p.next >= p.duration() {
            let more = p.look_ahead();
            let mut st = self.sh.lock();
            let news = !std::mem::replace(&mut st.eof, true);
            drop(st);
            if news {
                (self.sh.wake)();
            }
            return more;
        }
        // waiting for the next frame only shows once there's none left to play
        let dry = playing && ahead == 0;
        if p.stuck() {
            return if dry { self.waiting() } else { p.look_ahead() };
        }
        let Some(up) = self.uploader() else { return false };
        let Some(p) = &mut self.recording else { return false };
        let t = p.next;
        let f = match p.draw(&up, t, ARRIVE_NEXT) {
            Ok(f) => f,
            Err(e) => {
                self.show(&up, t, Err(e));
                (self.sh.wake)();
                return false;
            }
        };
        let Some(f) = f else { return dry && self.waiting() };
        p.waited();
        p.next = t + p.step;
        *self.sh.orbit.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = p.orbit;
        *self.sh.pose.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = p.pose;
        let mut st = self.sh.lock();
        // a new device or a new video has no use for it
        if st.frames.is_empty() || matches!(st.cmd, Some(Cmd::Open { .. })) {
            return true;
        }
        st.frames.push_back(Arc::new(f));
        let first = st.ahead() == 1;
        drop(st);
        if first {
            (self.sh.wake)();
        }
        true
    }
}

impl Worker {
    /// Something to show isn't here yet. False if there's nothing to do until it is.
    fn waiting(&mut self) -> bool {
        let bar = |s: &Mutex<Supply>| {
            let s = s.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (s.bar, s.part)
        };
        let had = bar(&self.sh.supply);
        if let Some(p) = &mut self.recording {
            p.wait();
        }
        if bar(&self.sh.supply) != had {
            (self.sh.wake)();
        }
        self.recording.as_ref().is_some_and(|p| !p.stuck())
    }

    /// Puts an audio file's still on the graphics device again.
    fn restill(&mut self) {
        let Some(up) = self.uploader() else { return };
        let Some(f) = &mut self.f else { return };
        let Some(p) = &f.still else { return };
        let Ok(x) = p.upload(&up, &mut f.scaler, 0.0, f.input.duration.max(1.0), 0, 1.0) else {
            f.still = None;
            return;
        };
        let mut st = self.sh.lock();
        if st.cmd.is_none() && st.frames.is_empty() {
            st.frames.push_back(Arc::new(x));
            st.cur = 0;
        }
        drop(st);
        (self.sh.wake)();
    }
}

/// A decoder for each of the file's audio tracks.
fn sound_tracks(input: &Input) -> Vec<Track> {
    let track = |s: usize| {
        let b = input.base(s);
        Track { stream: s, base: b, dec: Decoder::open(input.params(s), b, Mode::One, None).ok(), swr: Resampler::new(), next: None }
    };
    input.audio.iter().map(|s| track(*s)).collect()
}

/// The largest an audio file's cover is shown from, across or down.
const COVER_MOST: u32 = 2048;
/// The still for an audio file without a cover.
const NO_COVER: (u32, u32) = (1280, 720);
/// Its colour: the window's own, so it looks empty (premultiplied BGRA).
const NO_COVER_BGRA: [u8; 4] = [0x0b, 0x0b, 0x0b, 0xff];

/// An audio file's still: its cover, or a dark frame when it has none or it can't be read.
fn still_picture(input: &Input) -> Result<AvFrame, String> {
    let cover = input.cover().and_then(|b| {
        // SAFETY: COM is started on this thread for the imaging component; starting it again is harmless.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        crate::picture::decode(&b, COVER_MOST).ok()
    });
    let p = cover.unwrap_or_else(|| {
        let (w, h) = NO_COVER;
        crate::picture::Pixels { w, h, data: NO_COVER_BGRA.repeat((w * h) as usize) }
    });
    AvFrame::from_pixels(&p)
}

impl File {
    /// Clears everything read so far, after the input moved.
    fn restart(&mut self, goal: Goal) {
        if let Some(v) = &mut self.video {
            v.flush();
        }
        for t in &mut self.tracks {
            if let Some(d) = &mut t.dec {
                d.flush();
            }
            t.swr = Resampler::new();
            t.next = None;
        }
        self.queue.clear();
        (self.queued, self.late) = (0, 0);
        (self.read_all, self.sent_end, self.decoded_all) = (false, false, false);
        self.held = None;
        self.ring.clear();
        self.goal = Some(goal);
        self.done_to = f64::MIN;
    }

    fn drain_sound(&mut self, i: usize, audio: &Audio) {
        let t = &mut self.tracks[i];
        let Some(d) = &mut t.dec else { return };
        while let Some(fr) = d.receive() {
            let mut s = vec![];
            t.swr.convert(&fr, &mut s);
            let at = fr.pts().map(|p| ((p as f64 * t.base - self.input.origin) * f64::from(RATE)).round() as i64);
            // follow the sample count unless the timestamp says something clearly different
            let at = match (t.next, at) {
                (Some(n), Some(a)) if (n - a).abs() < i64::from(RATE) / 20 => n,
                (_, Some(a)) => a,
                (n, None) => n.unwrap_or(0),
            };
            t.next = Some(at + s.len() as i64);
            audio.push(i, at, &s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens a test video: 4 s at 30 fps, frame n at n/30 s.
    fn open(name: &str) -> Engine {
        let e = Engine::new(|| {});
        e.set_gpu(Gpu::new().unwrap());
        e.open(&format!("{}/test/media/{name}", env!("CARGO_MANIFEST_DIR")), 0.0);
        e
    }

    fn until(what: &str, f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed().as_secs() < 20, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn settle(e: &Engine) -> f64 {
        until("a frame", || !e.seeking() && e.now().frame.is_some());
        e.now().frame.map_or(-1.0, |f| f.pts)
    }
    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 0.002, "{a} is not {b}");
    }

    /// A card that can't decode an AV1 video (this one is too small for any) makes FFmpeg's AV1
    /// decoder fail rather than hand back frames in memory, so playback has to notice and go to dav1d.
    /// On a PC without a graphics card it plays on the CPU from the start.
    #[test]
    fn av1_the_card_refuses_plays_on_the_cpu() {
        let e = open("formats/av1.mkv");
        near(settle(&e), 0.0);
        for t in [1.0, 0.5, 1.9] {
            e.seek(t);
            near(settle(&e), (t * 30.0 + 0.01).floor() / 30.0);
        }
    }

    #[test]
    fn seeks_and_steps_land_on_exact_frames() {
        // TS and VOB have no index of keyframes: a seek has to look back for one
        for (name, tracks) in [("steps.mp4", 1), ("steps.mkv", 2), ("steps.webm", 0), ("steps.ts", 1), ("steps.m2ts", 1), ("steps.vob", 1)]
        {
            let e = open(name);
            near(settle(&e), 0.0);
            let m = e.media().unwrap();
            assert_eq!((m.size, m.audio_tracks), ((320, 180), tracks));
            assert!((m.duration - 4.0).abs() < 0.1, "{}", m.duration);
            for t in [2.5, 0.51, 3.99, 0.0, 1.0] {
                e.seek(t);
                near(settle(&e), (t * 30.0 + 0.01).floor() / 30.0);
            }
            // 40 frames back, past several refills, then forward again
            e.seek(3.0);
            settle(&e);
            for n in 1..=40 {
                until("step back", || e.step(-1));
                near(settle(&e), (90 - n) as f64 / 30.0);
            }
            for n in 1..=10 {
                until("step forward", || e.step(1));
                near(settle(&e), (50 + n) as f64 / 30.0);
            }
            // the first frame has none before it, the last none after
            e.seek(0.0);
            settle(&e);
            assert!(!e.step(-1));
            e.seek(4.0);
            near(settle(&e), 119.0 / 30.0);
            until("the end", || e.at_last());
            assert!(!e.step(1));
        }
    }

    /// The subtitles in an MKV (one track packed with zlib, one in ASS) and an MP4 come as they're read.
    #[test]
    fn subtitles_come_with_their_times() {
        for name in ["subs/inside.mkv", "subs/inside.mp4"] {
            let e = open(name);
            settle(&e);
            let m = e.media().unwrap();
            assert_eq!(subs::labels(&m.subs), [if name.ends_with("mkv") { "English - SDH" } else { "English" }, "French"], "{name}");
            assert!(m.subs[0].default && !m.subs[1].default, "{name}");
            e.seek(3.9);
            settle(&e);
            let mut got = e.take_cues();
            // the ones before the seek's keyframe
            e.seek(0.0);
            settle(&e);
            e.audio().set_volume(0.0);
            e.play(true, None);
            until("the end", || e.now().ended);
            got.extend(e.take_cues());
            let mut tracks = [vec![], vec![]];
            for (i, c) in got {
                subs::add(&mut tracks[i], c);
            }
            let show =
                |i: usize| tracks[i].iter().map(|c| ((c.s * 1000.0).round(), (c.e * 1000.0).round(), c.text.as_str())).collect::<Vec<_>>();
            assert_eq!(show(0), [(500.0, 1500.0, "First line\nSecond line"), (2000.0, 3500.0, "Fish & chips")], "{name}");
            assert_eq!(show(1), [(500.0, 1500.0, "Première ligne"), (2000.0, 3500.0, "Deuxième ligne")], "{name}");
        }
    }

    /// An audio file shows its cover, or a dark still without one, and has no frames to step to.
    #[test]
    fn audio_files_open_on_a_still() {
        for (name, cover) in [
            ("aac.m4a", false),
            ("vorbis.ogg", false),
            ("opus.opus", false),
            ("mp3.mp3", true),
            ("flac.flac", true),
            ("pcm.wav", false),
            ("pcm.aiff", false),
            ("wma.wma", false),
            ("wavpack.wv", false),
            ("dts.dts", false),
            ("ape.ape", false),
        ] {
            let e = open(&format!("formats/{name}"));
            until(name, || e.media().is_some() || e.error().is_some());
            assert_eq!(e.error(), None, "{name}");
            near(settle(&e), 0.0);
            let m = e.media().unwrap();
            assert!(!m.video, "{name}");
            assert_eq!(m.size, if cover { (64, 64) } else { NO_COVER }, "{name}");
            assert!((m.duration - 2.0).abs() < 0.15, "{name}: {}", m.duration);
            assert!(!e.step(1) && !e.step(-1), "{name}");
        }
    }

    /// Playback follows the sound: a seek goes straight there, and it ends when the sound does.
    #[test]
    fn an_audio_file_seeks_and_plays_to_the_end() {
        let e = open("formats/mp3.mp3");
        settle(&e);
        e.audio().set_volume(0.0);
        e.seek(1.0);
        settle(&e);
        assert!((e.now().t - 1.0).abs() < 0.05, "{}", e.now().t);
        let t = Instant::now();
        e.play(true, None);
        let mut last = 0.0;
        while !e.now().ended {
            let now = e.now();
            assert!(now.t >= last - 0.001, "{} went back from {last}", now.t);
            last = now.t;
            assert!(t.elapsed().as_secs() < 10, "it didn't end");
            std::thread::sleep(Duration::from_millis(3));
        }
        let took = t.elapsed().as_secs_f64();
        assert!((0.8..2.0).contains(&took), "1 s of sound took {took}");
        assert!(e.now().t > 1.9, "ended at {}", e.now().t);
    }

    #[test]
    fn plays_to_the_end_in_time() {
        let e = open("steps.mp4");
        settle(&e);
        e.audio().set_volume(0.0);
        e.seek(2.0);
        settle(&e);
        let t = Instant::now();
        e.play(true, None);
        let mut shown = 0;
        let mut last = -1.0;
        while !e.now().ended {
            let pts = e.now().frame.unwrap().pts;
            if pts != last {
                assert!(pts > last);
                last = pts;
                shown += 1;
            }
            assert!(t.elapsed().as_secs() < 15);
            std::thread::sleep(Duration::from_millis(3));
        }
        let took = t.elapsed().as_secs_f64();
        assert!((1.8..3.0).contains(&took), "2 s of video took {took}");
        assert!(shown >= 30, "{shown} of 60 frames shown");
    }

    #[test]
    fn a_file_that_is_not_a_video_is_an_error() {
        let p = std::env::temp_dir().join("radplayer-test-bad.mp4");
        std::fs::write(&p, b"not a video").unwrap();
        let e = Engine::new(|| {});
        e.set_gpu(Gpu::new().unwrap());
        e.open(&p.to_string_lossy(), 0.0);
        until("the error", || e.error().is_some());
        assert!(!e.seeking());
    }
}
