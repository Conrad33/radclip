//! A recording as frames, for the engine to play and for clips.

use super::assets::Assets;
use super::cache::Cache;
use super::camera::Camera;
use super::draw::Painter;
use super::film::Film;
use super::mix::{Mixer, TRACKS};
use super::online::{Files, Shared, Supply};
use super::read;
use super::scene::Stage;
use super::screen::Show;
use crate::audio::RATE;
use crate::gpu::{Frame, Gpu, Uploader};
use crate::picture::Pixels;
use crate::stretch::Sample;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What an export says when it needs game files nobody has said yes to downloading.
pub const NEEDS_FILES: &str = "Export needs the game files.";
pub const FPS: f64 = 60.;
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
    /// what's shown of the game's interface, where it's recorded
    pub show: Show,
    pub size: (u32, u32),
}

impl Default for View {
    fn default() -> Self {
        Self { camera: Camera::default(), recorded: true, show: Show::default(), size: (1280, 720) }
    }
}

pub struct Player {
    stage: Stage,
    painter: Option<Painter>,
    supply: Shared,
    /// the view the frames are drawn from
    pub view: View,
    /// the number of the next frame to draw
    pub next: i64,
    /// the game's own camera in the last frame drawn, as one that turns around the player
    pub orbit: Option<Camera>,
    /// something was left out since the frame on screen was last drawn again
    partial: bool,
    /// how much of the game's data had arrived then
    arrived: u64,
    /// where looking ahead for what to download is, and whether this time through found something
    ahead: Option<f64>,
    ahead_later: bool,
    mixer: Mixer,
    /// the number of the next sample to mix
    pub heard: i64,
}

impl Player {
    /// Opens a recording. `go_on` is asked now and then while it's read.
    pub fn open(path: &str, supply: Shared, go_on: impl FnMut() -> bool) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("The recording couldn't be opened: {e}"))?;
        let rec = read::recording(file, go_on).map_err(|e| format!("The recording can't be read: {}.", e.0))?;
        {
            let mut s = supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            *s = Supply { allowed: s.allowed, offline: s.offline, ..Supply::default() };
        }
        let cache = Cache::new(Files::new(rec.revision, rec.made, supply.clone()));
        let mixer = Mixer::new(&rec);
        let stage = Stage::new(Arc::new(rec), Assets::new(cache));
        Ok(Self {
            stage,
            painter: None,
            supply,
            view: View::default(),
            next: 0,
            orbit: None,
            partial: false,
            arrived: 0,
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
        Show { screen, clicks, roofs: rec.has_roofs() }
    }

    /// The frames the game's ticks are first seen in, with the first and last frame.
    pub fn ticks(&self) -> Vec<i64> {
        let own = self.stage.rec.ticks();
        let ticks = own.iter().map(|t| ((t * FPS - 1e-3).ceil() as i64).clamp(0, self.last()));
        let mut all: Vec<i64> = ticks.chain([0, self.last()]).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The number of the sample after the last.
    pub fn heard_end(&self) -> i64 {
        (self.duration() * f64::from(RATE)) as i64
    }

    /// The next `n` samples of each track. What hasn't arrived isn't waited for.
    pub fn sound(&mut self, n: usize) -> Vec<Vec<Sample>> {
        self.stage.assets.cache.wait = Instant::now();
        let mut out = vec![self.mixer.mix(&mut self.stage.assets, self.heard, n).0];
        if self.tracks() > 1 {
            out.push(self.stage.rec.voice.mix(self.heard, n));
        }
        self.heard += n as i64;
        self.mixer.ask(&mut self.stage.assets, self.heard);
        out
    }

    /// The number of the frame at a time.
    pub fn index(&self, t: f64) -> i64 {
        ((t * FPS + 1e-3).floor() as i64).clamp(0, self.last())
    }

    pub fn last(&self) -> i64 {
        ((self.duration() * FPS).ceil() as i64 - 1).max(0)
    }

    /// Whether what's on screen would look better drawn again, as more has arrived.
    pub fn better(&self) -> bool {
        self.partial && self.stage.assets.cache.arrived() != self.arrived
    }

    /// While game files are being downloaded, asks for those needed later on too. True if there's more
    /// to do at once.
    pub fn look_ahead(&mut self) -> bool {
        let mut s = self.supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let ahead = self.ahead.filter(|_| s.missing && s.allowed == Some(true));
        s.ahead = ahead.is_some();
        drop(s);
        let Some(t) = ahead else { return false };
        let later;
        (self.ahead, later) = self.stage.look_ahead(t);
        self.ahead_later |= later;
        if self.ahead.is_none() && self.ahead_later {
            // models ask for more once they're here
            (self.ahead, self.ahead_later) = (Some(0.), false);
            return false;
        }
        self.ahead.is_some()
    }

    /// The frame on screen is about to be drawn again.
    pub fn again(&mut self) {
        (self.partial, self.arrived) = (false, self.stage.assets.cache.arrived());
    }

    /// Draws a frame, waiting up to `wait` for things that aren't here yet.
    pub fn draw(&mut self, up: &Uploader, i: i64, wait: Duration) -> Result<Frame, String> {
        self.stage.assets.cache.wait = Instant::now() + wait;
        let (frame, partial) = self.frame(up, i as f64 / FPS, 1. / FPS, self.view.size)?;
        self.partial |= partial;
        self.supply.lock().unwrap_or_else(std::sync::PoisonError::into_inner).loading = partial;
        Ok(frame)
    }

    /// Draws a frame with everything in it, however long it takes, while `go_on` says to.
    fn whole(&mut self, up: &Uploader, t: f64, size: (u32, u32), go_on: &dyn Fn() -> bool) -> Result<Frame, String> {
        while go_on() {
            self.stage.assets.cache.wait = Instant::now() + Duration::from_millis(200);
            let (frame, partial) = self.frame(up, t, 0., size)?;
            if !partial {
                return Ok(frame);
            }
        }
        Err("cancelled".into())
    }

    fn frame(&mut self, up: &Uploader, t: f64, dur: f64, size: (u32, u32)) -> Result<(Frame, bool), String> {
        let gone = |e: windows::core::Error| format!("The graphics card couldn't draw the recording: {e}");
        if self.painter.as_ref().is_none_or(|p| !p.is_on(&up.gpu)) {
            self.painter = Some(Painter::new(up.gpu.clone()).map_err(gone)?);
        }
        let Some(painter) = &mut self.painter else { return Err(String::new()) };
        (self.stage.show, self.stage.size) = (self.view.show, size);
        let mut picture = self.stage.at(t);
        self.orbit = picture.orbit();
        let eye = self.stage.eye(&mut picture, t, &self.view.camera, self.view.recorded);
        let mut partial = false;
        let frame = up.drawn(size, t, dur, |to| {
            partial = painter.draw(&picture, &eye, &mut self.stage.assets, to, size)?;
            Ok(())
        });
        Ok((frame.map_err(gone)?, partial))
    }
}

/// What a clip of a recording needs to know that a clip of a video doesn't.
#[derive(Clone, Copy, Debug)]
pub struct Shot {
    pub camera: Camera,
    pub recorded: bool,
    pub show: Show,
    /// whether game files may be downloaded
    pub allowed: Option<bool>,
}

/// Draws a recording's frames off screen, for a clip.
pub struct Filmed {
    player: Player,
    up: Uploader,
    supply: Shared,
}

impl Filmed {
    pub fn new(path: &str, shot: Shot, go_on: impl FnMut() -> bool) -> Result<Self, String> {
        let supply = Arc::new(Mutex::new(Supply { allowed: shot.allowed, ..Supply::default() }));
        Self::with(supply, path, shot, go_on)
    }

    /// For small pictures of a recording, as the game's own camera saw it. Nothing is downloaded for them.
    pub fn small(path: &str, go_on: impl FnMut() -> bool) -> Result<Self, String> {
        let allowed = Some(true);
        let supply = Arc::new(Mutex::new(Supply { allowed, offline: true, ..Supply::default() }));
        Self::with(supply, path, Shot { camera: Camera::default(), recorded: true, show: View::default().show, allowed }, go_on)
    }

    fn with(supply: Shared, path: &str, shot: Shot, go_on: impl FnMut() -> bool) -> Result<Self, String> {
        let mut player = Player::open(path, supply.clone(), go_on)?;
        player.view = View { camera: shot.camera, recorded: shot.recorded, show: shot.show, ..View::default() };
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
        if s.missing && s.allowed != Some(true) {
            return Err(NEEDS_FILES.into());
        }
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
    use super::*;
    use crate::clip::{ClipOpts, ClipState, Format};
    use crate::engine::Engine;

    #[test]
    fn small_pictures_are_put_side_by_side() {
        let p = |c: u8| vec![c; 2 * 2 * 4];
        let s = tiled(&[p(1), p(2), p(3)], (2, 2), 2);
        assert_eq!((s.w, s.h), (4, 4));
        let at = |x: usize, y: usize| s.data[(y * 4 + x) * 4];
        assert_eq!([at(1, 1), at(2, 0), at(0, 2), at(1, 3), at(3, 3)], [1, 2, 3, 3, 0]);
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
        e.allow_download(Some(true));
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
            seen.extend(e.now().frame.map(|f| (f.pts * FPS).round() as i64));
            std::thread::sleep(Duration::from_millis(2));
        }
        println!("{} frames in 4 s", seen.len());
        let tracks = e.media().map_or(0, |m| m.audio_tracks as u32);
        drop(e);
        let shot = Some(Shot { camera: Camera::default(), recorded: true, show: View::default().show, allowed: Some(true) });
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
            // FFmpeg's libraries here don't read GIFs: each of its pictures starts with its delay
            let got = if format == Format::Gif {
                std::fs::read(&done.path).unwrap().windows(3).filter(|w| *w == [0x21, 0xf9, 4]).count()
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
