//! A recording as frames, for the engine to play and for clips.

use super::camera::{Camera, Room};
use super::draw::Painter;
use super::early;
use super::film::Film;
use super::mix::{Mixer, TRACKS};
use super::needs::{Going, Needs};
use super::online::{Ready, Shared, Supply};
use super::scene::{Eye, Picture, Stage};
use super::screen::Show;
use crate::audio::RATE;
use crate::gpu::{Frame, Gpu, Uploader};
use crate::picture::Pixels;
use crate::stretch::Sample;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most pictures a second a clip has. Playing has as many as the screen shows.
pub const FPS: f64 = 60.;
/// How long what's on screen stays while something downloads, before that's shown instead.
const LONG: Duration = Duration::from_millis(600);
/// How long a frame can take to work out what the recording needs, before the engine looks at anything else.
const NEEDS: Duration = Duration::from_millis(50);
/// The size clips are made from.
pub const SIZE: (u32, u32) = (1920, 1080);

pub fn is_recording(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("e4d"))
}

/// How a recording is looked at, and the size of the picture in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub camera: Camera,
    /// from where it was seen in the game instead, if that's recorded
    pub recorded: bool,
    /// what the camera turns around instead of the player, in the game's units
    pub loose: Option<[f64; 3]>,
    /// what's shown of the game's interface, where it's recorded
    pub show: Show,
    pub size: (u32, u32),
    /// how many pictures a second the screen shows
    pub refresh: f64,
}

impl Default for View {
    fn default() -> Self {
        Self { camera: Camera::default(), recorded: true, loose: None, show: Show::default(), size: (1280, 720), refresh: 60. }
    }
}

/// Where a picture was seen from, as a camera that turns around a point, and where that can be.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub camera: Camera,
    pub at: [f64; 3],
    pub room: Room,
}

/// Everyone in a picture by name, and where the game's camera is in it.
#[cfg(test)]
pub type Who = (Vec<(String, super::recording::Sample)>, Option<[f64; 3]>);

pub struct Player {
    stage: Stage,
    painter: Option<Painter>,
    supply: Shared,
    /// the view the frames are drawn from
    pub view: View,
    /// when the next frame to draw is, and how much later each is than the one before
    pub next: f64,
    pub step: f64,
    /// how long the last two took to draw, in seconds: one that took long doesn't say the next will
    took: [f64; 2],
    /// who was in the last picture, and where its camera was
    #[cfg(test)]
    pub who: Who,
    /// the game's own camera in the last frame drawn, as one that turns around the player
    pub orbit: Option<Camera>,
    pub pose: Option<Pose>,
    /// how much had arrived when a frame was last drawn without something, if it still lacks that
    lacking: Option<u64>,
    /// whether the last picture lacked something far away, and whether `whole` waits for that too
    more: bool,
    far: bool,
    /// how things were when a frame last couldn't be drawn as something isn't here, if that's still so
    short: Option<u64>,
    /// since when it can't be, whether that's for a download, and how much was here (0 to 1)
    waiting: Option<(Instant, bool, Option<f32>)>,
    /// what the recording needs, until all of that is here, and where it's noted that it was
    needs: Option<Needs>,
    ready: Ready,
    /// where looking ahead for what to download is, and whether this time through found something
    ahead: Option<f64>,
    ahead_later: bool,
    mixer: Mixer,
    /// the number of the next sample to mix
    pub heard: i64,
}

/// How long a picture that isn't played can take to make things that are far away.
const WHOLE: Duration = Duration::from_millis(200);

impl Player {
    /// Opens a recording. `go_on` is asked now and then while it's read.
    pub fn open(path: &str, supply: Shared, go_on: impl FnMut() -> bool) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("The recording couldn't be opened: {e}"))?;
        let stage = early::open(Path::new(path), file, &supply, go_on).map_err(|e| format!("The recording can't be read: {}.", e.0))?;
        let rec = stage.rec.clone();
        let mixer = Mixer::new(&rec);
        let ready = Ready::new(path);
        let needs = (!ready.is()).then(|| Needs::new(rec, mixer.all()));
        Ok(Self {
            stage,
            painter: None,
            supply,
            view: View::default(),
            next: 0.,
            step: 1. / FPS,
            took: [0.; 2],
            #[cfg(test)]
            who: Who::default(),
            orbit: None,
            pose: None,
            lacking: None,
            more: false,
            far: true,
            short: None,
            waiting: None,
            needs,
            ready,
            ahead: Some(0.),
            ahead_later: false,
            mixer,
            heard: 0,
        })
    }

    pub fn duration(&self) -> f64 {
        self.stage.rec.duration
    }

    /// How many of the audio tracks there are: a recording with a microphone has both.
    pub fn tracks(&self) -> usize {
        let rec = &self.stage.rec;
        if rec.voice.is_empty() { usize::from(!rec.sounds.is_empty()) } else { TRACKS.len() }
    }

    /// What there is to show or hide.
    pub fn has(&self) -> Show {
        let rec = &self.stage.rec;
        let (screen, clicks) = rec.screen.has();
        let tile = rec.scenes.iter().any(|s| s.actor("player").is_some_and(|p| !p.ticks.is_empty()));
        Show { screen, clicks, roofs: rec.has_roofs(), tile }
    }

    /// The times steps go to.
    pub fn ticks(&self) -> Vec<f64> {
        self.stage.rec.ticks()
    }

    /// The number of the sample after the last.
    pub fn heard_end(&self) -> i64 {
        (self.duration() * f64::from(RATE)) as i64
    }

    /// The next `n` samples of each track. What hasn't arrived isn't waited for.
    pub fn sound(&mut self, n: usize) -> Vec<Vec<Sample>> {
        (self.stage.assets.cache.wait, self.stage.assets.cache.ahead) = (Instant::now(), true);
        let mut out = vec![self.mixer.mix(&mut self.stage.assets, self.heard, n).0];
        if self.tracks() > 1 {
            out.push(self.stage.rec.voice.mix(self.heard, n));
        }
        self.heard += n as i64;
        self.mixer.ask(&mut self.stage.assets, self.heard);
        out
    }

    /// Leaves out frames that would come too late, at `now` and with so many seconds played in one.
    pub fn keep_up(&mut self, now: f64, rate: f64) {
        self.next = in_time(self.next, now, self.took[0].min(self.took[1]) * rate);
    }

    fn supply(&self) -> std::sync::MutexGuard<'_, Supply> {
        self.supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether the last frame couldn't be drawn, and nothing has come since that could change it.
    pub fn stuck(&self) -> bool {
        self.short.is_some_and(|s| s == self.stage.assets.cache.arrived())
    }

    /// Whether the last frame was drawn without something, and more has come since.
    pub fn more(&self) -> bool {
        self.lacking.is_some_and(|a| a != self.stage.assets.cache.arrived())
    }

    /// Says how waiting for a frame goes. True once it's no use to go on showing what was there before:
    /// it's a download that takes a while.
    pub fn wait(&mut self) -> bool {
        let cache = &self.stage.assets.cache;
        let (since, download, part) = self.waiting.get_or_insert((Instant::now(), false, None));
        *download |= cache.downloading();
        // more turns out to be needed as things come, but it never goes back
        let now = cache.progress(self.needs.as_ref().map(Needs::left)).map(|(here, all)| here as f32 / all as f32);
        *part = now.map(|n| part.map_or(n, |p| p.max(n)));
        let (bar, part) = (*download && since.elapsed() > LONG, *part);
        let mut s = self.supply();
        (s.loading, s.bar, s.part) = (true, bar, part);
        drop(s);
        bar
    }

    /// Nothing on screen has to wait.
    pub fn waited(&mut self) {
        if self.waiting.take().is_some() {
            let mut s = self.supply();
            (s.loading, s.bar, s.part) = (false, false, None);
        }
    }

    /// While game files are being downloaded, asks for those needed later on too. True if there's more
    /// to do at once.
    pub fn look_ahead(&mut self) -> bool {
        let mut s = self.supply();
        let ahead = self.ahead.filter(|_| s.missing);
        s.ahead = ahead.is_some();
        drop(s);
        let Some(t) = ahead else {
            self.stage.settle();
            return false;
        };
        let later;
        self.stage.assets.cache.ahead = true;
        (self.ahead, later) = self.stage.look_ahead(t);
        self.ahead_later |= later || self.stage.more;
        if self.ahead.is_none() && self.ahead_later {
            // models ask for more once they're here
            (self.ahead, self.ahead_later) = (Some(0.), false);
            return false;
        }
        self.ahead.is_some()
    }

    /// It's going to be shown from another time: what's needed from there on comes first.
    pub fn go(&mut self, t: f64) {
        self.heard = (t * f64::from(RATE)).round() as i64;
        if self.ahead.is_some() {
            // and then from the start
            (self.ahead, self.ahead_later) = (Some(t), true);
        }
        self.waited();
        self.short = None;
        self.stage.assets.cache.settled();
    }

    /// Gets all the recording needs, a little at a time, so nothing has to be downloaded while it plays. True
    /// once it's here, or can't be had.
    fn prepared(&mut self) -> bool {
        let Some(needs) = &mut self.needs else { return true };
        let assets = &mut self.stage.assets;
        (assets.cache.wait, assets.cache.ahead) = (Instant::now(), false);
        let arrived = assets.cache.arrived();
        let going = needs.get(assets, Instant::now() + NEEDS);
        // more arriving while it's gone through counts as new
        self.short = Some(if going == Going::More { u64::MAX } else { arrived });
        if going != Going::Done {
            return false;
        }
        self.needs = None;
        if !self.supply().failed {
            self.ready.note();
            self.tell();
        }
        true
    }

    /// Writes down what the recording needs that isn't in the game's files or can't be read, for whoever
    /// works on this: it's drawn without, and nothing else says so.
    fn tell(&self) {
        let unread = self.stage.assets.unread();
        if unread.is_empty() || cfg!(test) {
            return;
        }
        let line =
            format!("{}, build {} of the game: {}", crate::about::BuildInfo::current().label(), self.stage.rec.revision, unread.join(", "));
        std::thread::spawn(move || add(&crate::settings::dir().join("not-read.txt"), &line));
    }

    /// Draws the picture at a time, waiting up to `wait` for things that aren't here yet. None if some still aren't: a
    /// scene without them isn't shown. While the camera is away from the player, it's shown without them.
    /// The first comes once everything the recording needs is here.
    pub fn draw(&mut self, up: &Uploader, t: f64, wait: Duration) -> Result<Option<Frame>, String> {
        #[cfg(test)]
        if self.supply().broken {
            return Err("broken".into());
        }
        if !self.prepared() {
            return Ok(None);
        }
        let start = Instant::now();
        let until = start + wait;
        let loose = self.view.loose.is_some();
        let (arrived, (frame, whole)) = loop {
            let arrived = self.stage.assets.cache.arrived();
            // everything is asked for before any of it is waited for, so it's all fetched and unpacked together
            (self.stage.assets.cache.wait, self.stage.assets.cache.ahead) = (Instant::now(), false);
            let drawn = self.frame(up, t, self.step, self.view.size, loose)?;
            if drawn.1 || !self.stage.assets.cache.more(arrived, until) {
                break (arrived, drawn);
            }
        };
        // sound can come a little later than the picture
        self.stage.assets.cache.ahead = true;
        self.mixer.ask(&mut self.stage.assets, self.heard);
        self.stage.assets.cache.ahead = false;
        // what there was no time for doesn't wait for anything
        let since = if self.stage.unfinished { u64::MAX } else { arrived };
        self.lacking = ((loose && !whole) || self.more).then_some(since);
        let frame = (whole || loose).then_some(frame);
        self.short = frame.is_none().then_some(arrived);
        if frame.is_some() {
            self.stage.assets.cache.settled();
            self.took = [self.took[1], start.elapsed().as_secs_f64()];
        }
        Ok(frame)
    }

    /// A black frame.
    pub fn blank(&mut self, up: &Uploader, t: f64) -> Result<Frame, String> {
        let size = self.view.size;
        let eye = Eye::new(0., 0., 1., 1.);
        let painter = painter(&mut self.painter, up).map_err(gone)?;
        let assets = &mut self.stage.assets;
        let draw = |to: &_| painter.draw(&Picture::default(), &eye, assets, to, size).map(|_| ());
        up.drawn(size, t, self.step, draw).map_err(gone)
    }

    /// Draws a frame with everything in it, however long it takes, while `go_on` says to.
    fn whole(&mut self, up: &Uploader, t: f64, size: (u32, u32), go_on: &dyn Fn() -> bool) -> Result<Frame, String> {
        while go_on() {
            self.stage.assets.cache.wait = Instant::now() + Duration::from_millis(200);
            if let (frame, true) = self.frame(up, t, 0., size, false)? {
                if !(self.far && self.more) {
                    return Ok(frame);
                }
                if !self.stage.unfinished {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        Err("cancelled".into())
    }

    /// A picture, and whether everything in it is here. It's only drawn if so, or `anyway`.
    fn frame(&mut self, up: &Uploader, t: f64, dur: f64, size: (u32, u32), anyway: bool) -> Result<(Frame, bool), String> {
        let painter = painter(&mut self.painter, up).map_err(gone)?;
        (self.stage.show, self.stage.size) = (self.view.show, size);
        let keep = |at: [f64; 3]| self.stage.room(t, [at[0], at[1]])?.keep(at);
        self.stage.loose = self.view.loose.and_then(keep);
        self.stage.own = self.view.recorded && self.view.loose.is_none();
        let mut picture = self.stage.at(t);
        picture.anyway = anyway;
        self.orbit = picture.orbit();
        #[cfg(test)]
        {
            self.who = (picture.who.clone(), picture.seen.map(|s| s.at));
        }
        let eye = self.stage.eye(&mut picture, t, &self.view.camera, self.view.recorded);
        let camera = match self.orbit.filter(|_| self.stage.own) {
            Some(c) => c,
            None => Camera { pitch: eye.pitch(), ..self.view.camera },
        };
        self.more = picture.more;
        let at = picture.around(&eye, camera, self.stage.rec.screen.view_height());
        self.pose = self.stage.room(t, [at[0], at[1]]).map(|room| Pose { camera, at, room });
        let mut whole = false;
        let frame = up.drawn(size, t, dur, |to| {
            whole = painter.draw(&picture, &eye, &mut self.stage.assets, to, size)?;
            Ok(())
        });
        Ok((frame.map_err(gone)?, whole))
    }
}

/// When the next frame should be: as planned, or if it couldn't be drawn by then, when it can. Otherwise the picture would
/// fall behind and jump, again and again.
fn in_time(next: f64, now: f64, took: f64) -> f64 {
    next.max(now + took)
}

fn gone(e: windows::core::Error) -> String {
    format!("The graphics card couldn't draw the recording: {e}")
}

/// What draws on the device `up` is on.
fn painter<'a>(has: &'a mut Option<Painter>, up: &Uploader) -> windows::core::Result<&'a mut Painter> {
    let old = has.take().filter(|p| p.is_on(&up.gpu));
    Ok(has.insert(old.map_or_else(|| Painter::new(up.gpu.clone()), Ok)?))
}

/// What a clip of a recording needs to know that a clip of a video doesn't.
#[derive(Clone, Copy, Debug)]
pub struct Shot {
    pub camera: Camera,
    pub recorded: bool,
    pub loose: Option<[f64; 3]>,
    pub show: Show,
}

/// Puts a line at the top of a log, unless it's there already, and keeps the last 50.
fn add(path: &Path, line: &str) {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    if old.lines().any(|l| l == line) {
        return;
    }
    let _ = path.parent().map(std::fs::create_dir_all);
    let all: Vec<&str> = std::iter::once(line).chain(old.lines()).take(50).collect();
    let _ = std::fs::write(path, all.join("\n") + "\n");
}

/// Gets everything a recording needs onto this computer, for when it's opened, until `go_on` says to stop.
/// It works half the time, so what's playing isn't slowed down, and not at all if it's known to be there.
pub fn fetch(path: &str, go_on: &dyn Fn() -> bool) -> Result<(), String> {
    if Ready::new(path).is() {
        return Ok(());
    }
    let supply = Arc::new(Mutex::new(Supply { quiet: true, ..Supply::default() }));
    let mut p = Player::open(path, supply, go_on)?;
    (p.stage.show, p.stage.size, p.stage.slice, p.stage.bare) = (View::default().show, SIZE, WHOLE, true);
    let mut own = p.needs.take();
    while let Some(needs) = &mut own {
        if !go_on() {
            return Err("cancelled".into());
        }
        if p.supply().failed {
            return Err("Download failed".into());
        }
        let since = Instant::now();
        p.stage.assets.cache.wait = since;
        match needs.get(&mut p.stage.assets, since + NEEDS) {
            Going::Done => own = None,
            Going::More => std::thread::sleep(since.elapsed()),
            Going::Waits => std::thread::sleep(NEEDS),
        }
    }
    loop {
        p.stage.assets.cache.wait = Instant::now();
        let (mut at, mut later) = (Some(0.), false);
        while let Some(t) = at {
            if !go_on() {
                return Err("cancelled".into());
            }
            if p.supply().failed {
                return Err("Download failed".into());
            }
            let (since, l) = (Instant::now(), &mut later);
            let missing;
            (at, missing) = p.stage.look_ahead(t);
            *l |= missing || p.stage.more;
            std::thread::sleep(since.elapsed());
        }
        if !later {
            if p.supply().failed {
                return Err("Download failed".into());
            }
            p.ready.note();
            p.tell();
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Draws a recording's frames off screen, for a clip.
pub struct Filmed {
    player: Player,
    up: Uploader,
    supply: Shared,
}

impl Filmed {
    pub fn new(path: &str, shot: Shot, go_on: impl FnMut() -> bool) -> Result<Self, String> {
        Self::with(Shared::default(), path, shot, go_on)
    }

    /// For small pictures of a recording, as the game's own camera saw it. What's missing is only
    /// downloaded for them if `download` says so.
    pub fn small(path: &str, download: bool, go_on: impl FnMut() -> bool) -> Result<Self, String> {
        let supply = Arc::new(Mutex::new(Supply { offline: !download, quiet: true, ..Supply::default() }));
        let shot = Shot { camera: Camera::default(), recorded: true, loose: None, show: View::default().show };
        let mut film = Self::with(supply, path, shot, go_on)?;
        film.player.far = false;
        Ok(film)
    }

    fn with(supply: Shared, path: &str, shot: Shot, go_on: impl FnMut() -> bool) -> Result<Self, String> {
        let mut player = Player::open(path, supply.clone(), go_on)?;
        player.view = View { camera: shot.camera, recorded: shot.recorded, loose: shot.loose, show: shot.show, ..View::default() };
        player.stage.slice = WHOLE;
        let gpu = Gpu::new().map_err(|e| format!("The graphics card couldn't draw the recording: {e}"))?;
        Ok(Self { player, up: Uploader::new(gpu), supply })
    }

    pub fn duration(&self) -> f64 {
        self.player.duration()
    }

    /// A picture at each time, `cols` to a row, and whether they have everything in them. Fails if none
    /// of the game's files are here.
    pub fn sheet(&mut self, at: &[f64], size: (u32, u32), cols: u32, go_on: &dyn Fn() -> bool) -> Result<(Pixels, bool), String> {
        let mut all = vec![];
        for t in at {
            let frame = self.player.whole(&self.up, t.min(self.duration()), size, go_on)?;
            if !self.supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner).found {
                return Err("the game's files aren't on this computer".into());
            }
            all.push(self.up.gpu.read(frame.texture().ok_or("no picture")?, size.0, size.1).map_err(|e| e.to_string())?);
        }
        Ok((tiled(&all, size, cols), self.complete().is_ok()))
    }

    /// Sends `n` pictures to a video, the time of each given by `at`.
    pub fn send(
        &mut self,
        to: impl Write,
        size: (u32, u32),
        fps: f64,
        n: usize,
        at: impl Fn(usize) -> f64,
        go_on: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        // ffmpeg stopping early closes the pipe, and says why itself
        let Ok(mut film) = Film::new(to, size, fps) else { return Ok(()) };
        for i in 0..n {
            if film.frame(&self.at(at(i), size, go_on)?).is_err() {
                break;
            }
        }
        Ok(())
    }

    /// A track of a part of the recording, with everything in it.
    pub fn sound(&mut self, track: u32, start: f64, seconds: f64, go_on: &dyn Fn() -> bool) -> Result<Vec<Sample>, String> {
        let (from, n) = ((start * f64::from(RATE)).round() as i64, (seconds * f64::from(RATE)).round() as usize);
        if track > 0 {
            return Ok(self.player.stage.rec.voice.mix(from, n));
        }
        while go_on() {
            let assets = &mut self.player.stage.assets;
            assets.cache.wait = Instant::now() + Duration::from_millis(200);
            let (out, later) = self.player.mixer.mix(assets, from, n);
            if !later {
                return self.complete().map(|()| out);
            }
        }
        Err("cancelled".into())
    }

    /// Fails if some of the game's files couldn't be had.
    fn complete(&self) -> Result<(), String> {
        let s = self.supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if s.failed {
            return Err("Download failed".into());
        }
        Ok(())
    }

    /// The picture at a time, as BGRA. Fails if something in it couldn't be had, so a clip is never
    /// missing something without anyone knowing.
    pub fn at(&mut self, t: f64, size: (u32, u32), go_on: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
        let frame = self.player.whole(&self.up, t.min(self.player.duration()), size, go_on)?;
        self.complete()?;
        self.up.gpu.read(frame.texture().ok_or("no picture")?, size.0, size.1).map_err(|e| e.to_string())
    }
}

/// Puts pictures of one size next to each other, `cols` to a row.
fn tiled(all: &[Vec<u8>], (w, h): (u32, u32), cols: u32) -> Pixels {
    let (row, cols) = (w as usize * 4, cols as usize);
    let rows = all.len().div_ceil(cols);
    let mut data = vec![0; row * cols * h as usize * rows];
    for (i, p) in all.iter().enumerate() {
        for (y, line) in p.chunks_exact(row).enumerate() {
            let to = ((i / cols * h as usize + y) * cols + i % cols) * row;
            data[to..to + row].copy_from_slice(line);
        }
    }
    Pixels { w: w * cols as u32, h: h * rows as u32, data }
}

#[cfg(test)]
mod tests {
    use super::super::{assets::Assets, cache::Cache, read};
    use super::*;
    use crate::clip::{ClipOpts, ClipState, Format};
    use crate::engine::Engine;

    #[test]
    fn whats_not_read_is_logged_once() {
        let folder = std::env::temp_dir().join(format!("radplayer-play-log-{}", std::process::id()));
        let file = folder.join("not-read.txt");
        for line in ["model 1", "model 2", "model 1"] {
            add(&file, line);
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "model 2\nmodel 1\n");
        (0..60).for_each(|i| add(&file, &format!("sound {i}")));
        let all = std::fs::read_to_string(&file).unwrap();
        assert!(all.starts_with("sound 59\n") && all.lines().count() == 50);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn frames_that_cant_be_in_time_are_left_out() {
        assert_eq!([in_time(2., 1.99, 0.005), in_time(2., 1.999, 0.005)], [2., 2.004]);
        // how far apart frames are that take so long to draw, on a screen with 240 a second, and how late they come
        let plays = |took: f64| {
            let (mut next, mut now, mut all) = (0., 0., vec![]);
            while now < 1. {
                next = in_time(next, now, took);
                all.push(next);
                now += took;
                assert!(now <= next + 1e-9, "{next} at {now}");
                next += 1. / 240.;
            }
            let apart = all.windows(2).map(|w| w[1] - w[0]);
            (apart.clone().fold(f64::MAX, f64::min), apart.fold(0., f64::max))
        };
        for (took, right) in [(0.002, 1. / 240.), (0.006, 0.006), (0.03, 0.03)] {
            let (least, most) = plays(took);
            assert!((least - right).abs() < 1e-9 && (most - right).abs() < 1e-9, "{took}: {least} to {most}");
        }
    }

    /// The game's files, one at a time, each when it's let through.
    struct Slow(super::super::cache::tests::Fake, std::sync::mpsc::Receiver<()>);

    impl super::super::cache::Groups for Slow {
        fn fetch(&mut self, wants: &[super::super::cache::Want]) -> Vec<super::super::bytes::Res<Vec<u8>>> {
            let _ = self.1.recv();
            self.0.fetch(wants)
        }
    }

    #[test]
    fn nothing_shows_until_all_the_recording_needs_is_here() {
        use super::super::cache::{SOUNDS, tests::Fake};
        let sound = serde_json::json!({"type": "osrs.sound", "elapsed_s": 3.9, "payload": {"sound": 0}});
        let file = std::env::temp_dir().join(format!("radplayer-needs-{}.e4d", std::process::id()));
        std::fs::write(&file, read::tests::file(4, &[sound])).unwrap();
        let mut p = Player::open(&file.to_string_lossy(), Shared::default(), || true).unwrap();
        let mut fake = Fake::default();
        fake.add(SOUNDS, &[(0, &[&[0]])]);
        let (go, wait) = std::sync::mpsc::channel();
        p.stage.assets = Assets::new(Cache::new(Slow(fake, wait)));
        // opening it asked for the game's own files, which aren't there in tests
        *p.supply() = Supply::default();
        assert!(!p.prepared() && p.stuck(), "the sound at the end isn't here");
        std::thread::sleep(Duration::from_millis(50));
        assert!(!p.prepared() && p.stuck());
        drop(go);
        let since = Instant::now();
        while !p.prepared() {
            assert!(since.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(p.needs.is_none() && p.ready.is(), "it's not gone through again");
        std::fs::remove_file(p.ready.0.as_ref().unwrap()).unwrap();
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn the_start_shows_who_is_there_first() {
        let pose = serde_json::json!(["npc:cat", 3201, 3205, 0, 0, 512, -1, 808, -1, null, -1]);
        let o = serde_json::json!({"world_x": 3200, "world_y": 3200, "orientation": 0});
        let mut rows = vec![serde_json::json!({"type": "mccr.header", "game": "osrs", "format": "mccr/0.1", "osrs": {}})];
        for t in [0.0046, 0.6] {
            rows.push(serde_json::json!({"type": "osrs.poses", "elapsed_s": t, "payload": {"poses": [pose]}}));
            rows.push(serde_json::json!({"type": "player.position", "elapsed_s": t, "payload": {"plane": 0, "osrs": o}}));
        }
        let text: Vec<String> = rows.iter().map(ToString::to_string).collect();
        let rec = read::recording(text.join("\n").as_bytes(), || true).unwrap();
        let scene = &rec.scenes[0];
        assert!(scene.actor("npc:cat").unwrap().sample(0.).is_none());
        assert!((scene.opening() - 0.0046).abs() < 1e-9);
        assert!(scene.actor("npc:cat").unwrap().sample(scene.opening()).is_some());
    }

    #[test]
    fn small_pictures_are_put_side_by_side() {
        let p = |c: u8| vec![c; 2 * 2 * 4];
        let s = tiled(&[p(1), p(2), p(3)], (2, 2), 2);
        assert_eq!((s.w, s.h), (4, 4));
        let at = |x: usize, y: usize| s.data[(y * 4 + x) * 4];
        assert_eq!([at(1, 1), at(2, 0), at(0, 2), at(1, 3), at(3, 3)], [1, 2, 3, 3, 0]);
    }

    /// The first time a recording is opened: nothing of it shows until all of what's needed is there.
    /// `RADCLIP_GAME` is a new folder for the game's files.
    #[test]
    #[ignore = "needs a recording and an empty folder, and downloads from the archive"]
    fn a_first_download_shows_how_far_it_is() {
        let path = std::env::var("RADCLIP_E4D").unwrap();
        let gpu = Gpu::new().unwrap();
        let e = Engine::new(|| {});
        e.set_gpu(gpu.clone());
        let start = Instant::now();
        e.open(&path, 0.);
        e.play(true, None);
        let (mut last, mut shown) = (Supply::default(), false);
        let mut busy = Instant::now();
        while !shown || busy.elapsed() < Duration::from_secs(1) {
            assert!(start.elapsed() < Duration::from_secs(120), "{:?}", e.supply());
            std::thread::sleep(Duration::from_millis(5));
            let (n, s) = (e.now(), e.supply());
            assert!(!last.bar || !s.bar || s.part >= last.part, "{:?} then {:?}", last.part, s.part);
            if s.bar != last.bar || s.part != last.part {
                println!("{:?} at {:.2}: {} {:?}", start.elapsed(), n.t, s.bar, s.part);
            }
            if let Some(f) = n.frame.filter(|_| !shown) {
                let black = gpu.read(f.texture().unwrap(), 1280, 720).unwrap().chunks(4).all(|p| p[..3] == [0; 3]);
                shown = !black;
                // it plays at once, so this can come a few frames late
                assert!(black || !s.bar && f.pts < 0.1, "the first is the first frame, whole");
                if shown {
                    println!("shown after {:?}", start.elapsed());
                }
            }
            if s.ahead || s.loading {
                busy = Instant::now();
            }
            last = s;
        }
        println!("everything after {:?}, playing at {:.2}", start.elapsed(), e.now().t);
    }

    /// How long the first picture of each of `RADCLIP_E4D`'s recordings takes, a few times over, as the first
    /// time also puts the game's files in Windows' cache: reading the recording, then the picture once
    /// everything is ready, and all of it through the engine.
    #[test]
    #[ignore = "needs recordings, and downloads from the archive"]
    fn the_first_picture_is_measured() {
        let gpu = Gpu::new().unwrap();
        let up = Uploader::new(gpu.clone());
        for (n, path) in std::env::var("RADCLIP_E4D").unwrap().split(';').enumerate() {
            let size = std::fs::metadata(path).unwrap().len() as f64 / 1e6;
            for _ in 0..5 {
                let start = Instant::now();
                let mut p = Player::open(path, Shared::default(), || true).unwrap();
                let read = start.elapsed();
                while !p.prepared() {
                    assert!(start.elapsed() < Duration::from_secs(120));
                    std::thread::sleep(Duration::from_millis(1));
                }
                let known = start.elapsed();
                let f = loop {
                    if let Some(f) = p.draw(&up, 0., Duration::from_millis(250)).unwrap() {
                        break f;
                    }
                };
                let drawn = start.elapsed();
                // the card is done with it too
                gpu.read(f.texture().unwrap(), p.view.size.0, p.view.size.1).unwrap();
                let (long, done) = (p.duration(), start.elapsed());
                drop(p);

                let e = Engine::new(|| {});
                e.set_gpu(gpu.clone());
                let start = Instant::now();
                e.open(path, 0.);
                while e.now().frame.is_none() {
                    assert!(start.elapsed() < Duration::from_secs(120), "{:?}", e.supply());
                    std::thread::sleep(Duration::from_millis(1));
                }
                println!(
                    "{n}: {long:.0} s, {size:.1} MB: read after {read:.0?}, known to have everything {known:.0?}, drawn {drawn:.0?}, \
                     done on the card {done:.0?}; in the engine {:.0?}",
                    start.elapsed()
                );
            }
        }
    }

    /// How many pictures a GIF has, going from block to block.
    fn gif_frames(gif: &[u8]) -> usize {
        let colours = |flags: u8| if flags & 0x80 > 0 { 6 << (flags & 7) } else { 0 };
        let (mut at, mut n) = (13 + colours(gif[10]), 0);
        while gif[at] != 0x3b {
            at += if gif[at] == 0x2c {
                n += 1;
                11 + colours(gif[at + 9])
            } else {
                assert_eq!(gif[at], 0x21, "not a block");
                2
            };
            while gif[at] > 0 {
                at += 1 + usize::from(gif[at]);
            }
            at += 1;
        }
        n
    }

    /// Moves the camera away from the player in `RADCLIP_E4D`'s recordings, as the keys do: how long
    /// frames take on the way there, and with everything arrived. The first frame has to be the one from
    /// before. Pictures go into `RADCLIP_SHOTS`.
    #[test]
    #[ignore = "needs recordings, and downloads from the archive"]
    fn the_camera_leaves_the_player() {
        use super::super::camera::{Held, Roam};
        // SAFETY: COM is only started, for this thread's image writing.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let gpu = Gpu::new().unwrap();
        let up = Uploader::new(gpu.clone());
        let size = (1280, 720);
        let other = |a: &[u8], b: &[u8]| {
            let far = |(a, b): &(&[u8], &[u8])| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 8);
            a.chunks(4).zip(b.chunks(4)).filter(far).count()
        };
        for (n, path) in std::env::var("RADCLIP_E4D").unwrap().split(';').enumerate() {
            let mut p = Player::open(path, Shared::default(), || true).unwrap();
            p.view.size = size;
            let read = |f: &Frame| gpu.read(f.texture().unwrap(), size.0, size.1).unwrap();
            let save = |name: &str, data: Vec<u8>| {
                let to = format!(r"{}\{n}-{name}.png", std::env::var("RADCLIP_SHOTS").unwrap());
                std::fs::write(to, crate::picture::png(&Pixels { w: size.0, h: size.1, data }).unwrap()).unwrap();
            };
            let t = p.duration() / 2.;
            let before = read(&p.whole(&up, t, size, &|| true).unwrap());
            let pose = p.pose.unwrap();
            (p.view.camera, p.view.recorded, p.view.loose) = (pose.camera, false, Some(pose.at));
            let after = read(&p.whole(&up, t, size, &|| true).unwrap());
            let other_dots = other(&before, &after);
            println!("{n}: {:?} in {:?}, {other_dots} of {} dots are different", pose.at, pose.room, before.len() / 4);
            save("before", before);
            save("after", after);
            // what's shown, and how long staging and all of it took
            let still = |p: &mut Player| {
                let start = Instant::now();
                for i in 0..60 {
                    let t = t + f64::from(i) / FPS;
                    let mut picture = p.stage.at(t);
                    p.stage.eye(&mut picture, t, &p.view.camera, false);
                }
                let staged = start.elapsed() / 60;
                let all = Instant::now();
                for i in 0..60 {
                    p.draw(&up, t + f64::from(i) / FPS, Duration::ZERO).unwrap().map(|f| read(&f)).unwrap();
                }
                println!("  still: {:?} on average, {staged:?} of it staging", all.elapsed() / 60);
            };
            still(&mut p);
            let mut roam = Roam::default();
            let (mut took, mut lacked, mut at) = (vec![], 0, pose.at);
            for i in 0..240 {
                let by = roam.go(1. / 60., pose.camera.yaw, Held { to: [0, 1, 0], slow: false });
                at = p.pose.unwrap().room.keep(std::array::from_fn(|i| at[i] + by[i])).unwrap();
                p.view.loose = Some(at);
                let start = Instant::now();
                let f = p.draw(&up, t + f64::from(i) / FPS, Duration::ZERO).unwrap().expect("it's never waited for");
                read(&f);
                took.push(start.elapsed());
                lacked += usize::from(p.lacking.is_some());
                std::thread::sleep(Duration::from_millis(16).saturating_sub(start.elapsed()));
            }
            let slowest = took.iter().max().unwrap();
            println!(
                "  going: {:?} on average, {slowest:?} at most, {lacked} of 240 lacked something",
                took.iter().sum::<Duration>() / 240
            );
            let start = Instant::now();
            let there = read(&p.whole(&up, t, size, &|| true).unwrap());
            save("there", there.clone());
            println!("  all there after {:?}, {:.1} tiles on", start.elapsed(), (at[0] - pose.at[0]).hypot(at[1] - pose.at[1]) / 128.);
            still(&mut p);
            // a clip is made from there too
            let shot = Shot { camera: p.view.camera, recorded: false, loose: Some(at), show: p.view.show };
            let clip = Filmed::new(path, shot, || true).unwrap().at(t, size, &|| true).unwrap();
            save("clip", clip.clone());
            let other = other(&clip, &there);
            println!("  clip: {other} dots are different");
            assert!(other < 1000);
        }
    }

    /// Plays a real recording as the app does, then makes clips of it: how long things take, and
    /// that ffmpeg reads back as many frames as there should be.
    #[test]
    #[ignore = "needs a recording and ffmpeg.exe, and downloads from the archive"]
    fn a_real_recording_plays_and_clips() {
        let env = std::env::var("RADCLIP_E4D").unwrap();
        let path = env.split(';').next().unwrap();
        let e = Engine::new(|| {});
        e.set_gpu(Gpu::new().unwrap());
        let t = Instant::now();
        e.open(path, 0.);
        e.play(true, None);
        while e.now().frame.is_none() {
            assert!(t.elapsed() < Duration::from_secs(20), "{:?}", e.error());
            std::thread::sleep(Duration::from_millis(1));
        }
        println!("first frame after {:?}", t.elapsed());
        while e.supply().loading {
            std::thread::sleep(Duration::from_millis(5));
            e.now();
        }
        println!("all there after {:?}, {:?}", t.elapsed(), e.supply());
        let (t, mut seen) = (Instant::now(), std::collections::BTreeSet::new());
        while t.elapsed() < Duration::from_secs(4) {
            seen.extend(e.now().frame.map(|f| (f.pts * 1e6).round() as i64));
            std::thread::sleep(Duration::from_millis(2));
        }
        println!("{} frames in 4 s", seen.len());
        let tracks = e.media().map_or(0, |m| m.audio_tracks as u32);
        drop(e);
        let shot = Some(Shot { camera: Camera::default(), recorded: true, loose: None, show: View::default().show });
        for (format, height, fps, frames) in
            [(Format::H264, None, None, 120), (Format::Av1, Some(720), Some(30.), 60), (Format::Gif, Some(240), Some(15.), 30)]
        {
            let o = ClipOpts {
                path: path.into(),
                start: 3.,
                end: 5.,
                max_mb: 0.,
                format,
                height,
                fps,
                audio: if format == Format::Gif { vec![] } else { (0..tracks).collect() },
                src_height: SIZE.1,
                max_video_kbps: None,
                audio_kbps: 128.,
                sounds: vec![],
                shot,
            };
            let t = Instant::now();
            let done = ClipState::default().export(&(Arc::new(|_| ()) as crate::clip::OnProgress), o).unwrap();
            let took = t.elapsed();
            // FFmpeg's libraries here don't read GIFs
            let got = if format == Format::Gif {
                gif_frames(&std::fs::read(&done.path).unwrap())
            } else {
                crate::frames::frame_times(&done.path).unwrap().len()
            };
            println!("{format:?} {height:?}: {} bytes in {took:?}, {got} frames, {}", done.size, done.path);
            assert_eq!(got, frames);
            if format != Format::Gif {
                let p = crate::probe::probe(&done.path).unwrap();
                assert_eq!(p.tracks.iter().filter(|t| t.kind == "Audio").count(), usize::from(tracks > 0));
            }
        }
    }
}
