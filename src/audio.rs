//! Sound, and the playback clock that follows it. The decoder fills one buffer per audio track; this
//! thread mixes the chosen ones into Windows' shared audio device and works out from the device what
//! is being heard right now. With no working device the clock runs on its own.

use crate::stretch::{Sample, Stretch};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::core::{GUID, Result};

pub const RATE: u32 = 48_000;
/// Sound needed before playback starts after a seek.
const START: i64 = RATE as i64 / 20;

#[derive(Default)]
struct Track {
    buf: VecDeque<Sample>,
    /// the sample number after the last one in `buf`, counted from the video's start
    end: i64,
}

#[derive(Clone, Copy)]
struct Clock {
    t: f64,
    at: Instant,
    running: bool,
}

struct Mix {
    tracks: Vec<Track>,
    on: Vec<bool>,
    /// the next sample number to play
    pos: i64,
    /// goes up with every seek, so the device's old sound is dropped
    epoch: u32,
    eof: bool,
    /// the sample number after the file's last sound, once all of it is decoded
    sound_end: Option<i64>,
    playing: bool,
    /// waiting for the first frame after a seek, or for a slow decoder
    hold: bool,
    /// quiet while the seek bar is dragged, whatever the seeks along the way do
    quiet: bool,
    rate: f64,
    volume: f32,
    clock: Clock,
    quit: bool,
}

impl Mix {
    fn ready(&self) -> i64 {
        self.tracks.iter().map(|t| t.end - self.pos).min().unwrap_or(i64::MAX)
    }

    fn now(&self) -> f64 {
        let c = self.clock;
        c.t + if c.running { c.at.elapsed().as_secs_f64() * self.rate } else { 0.0 }
    }

    fn set_clock(&mut self, t: f64, running: bool) {
        self.clock = Clock { t, at: Instant::now(), running };
    }

    /// Appends up to n mixed samples (fewer only when the decoder is behind).
    fn pull(&mut self, n: usize, out: &mut Vec<Sample>) {
        let n = if self.eof { n } else { (n as i64).min(self.ready().max(0)) as usize };
        let start = out.len();
        out.resize(start + n, [0.0; 2]);
        let next = self.pos + n as i64;
        for (i, t) in self.tracks.iter_mut().enumerate() {
            let first = t.end - t.buf.len() as i64;
            let skip = (first - self.pos).clamp(0, n as i64) as usize;
            let stale = (self.pos - first).clamp(0, t.buf.len() as i64) as usize;
            t.buf.drain(..stale);
            let k = (n - skip).min(t.buf.len());
            let on = self.on.get(i).copied().unwrap_or(false);
            for (o, s) in out[start + skip..].iter_mut().zip(t.buf.drain(..k)) {
                if on {
                    o[0] += s[0];
                    o[1] += s[1];
                }
            }
            t.end = t.end.max(next);
        }
        self.pos = next;
    }
}

/// The mix, and a signal for the audio thread when something changes while it isn't playing.
struct Shared {
    mix: Mutex<Mix>,
    changed: Condvar,
}

#[derive(Clone)]
pub struct Audio(Arc<Shared>);

impl Audio {
    pub fn start() -> Audio {
        let clock = Clock { t: 0.0, at: Instant::now(), running: false };
        let a = Audio::new(Mix {
            tracks: vec![],
            on: vec![],
            pos: 0,
            epoch: 0,
            eof: false,
            sound_end: None,
            playing: false,
            hold: true,
            quiet: false,
            rate: 1.0,
            volume: 1.0,
            clock,
            quit: false,
        });
        let b = a.clone();
        let _ = std::thread::Builder::new().name("audio".into()).spawn(move || b.run());
        a
    }

    fn new(mix: Mix) -> Audio {
        Audio(Arc::new(Shared { mix: Mutex::new(mix), changed: Condvar::new() }))
    }

    fn lock(&self) -> MutexGuard<'_, Mix> {
        self.0.mix.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Wakes the audio thread, which may be waiting for something to play.
    fn changed(&self) {
        self.0.changed.notify_all();
    }

    /// Empties the buffers for playing from t, held until `release`.
    pub fn seek(&self, t: f64, tracks: usize) {
        let mut m = self.lock();
        m.pos = (t * f64::from(RATE)).round() as i64;
        let end = m.pos;
        m.tracks = (0..tracks).map(|_| Track { buf: VecDeque::new(), end }).collect();
        m.epoch = m.epoch.wrapping_add(1);
        (m.eof, m.sound_end) = (false, None);
        m.hold = true;
        m.set_clock(t, false);
        drop(m);
        self.changed();
    }

    /// Decoded sound for a track starting at sample number `at`. Gaps become silence; anything before
    /// the seek point is dropped.
    pub fn push(&self, track: usize, at: i64, s: &[Sample]) {
        let mut m = self.lock();
        let Some(t) = m.tracks.get_mut(track) else { return };
        let gap = at - t.end;
        // timestamps rounded to the millisecond wander by a few samples: only real gaps count
        let slack = i64::from(RATE) / 50;
        if gap > slack && gap < i64::from(RATE) * 3600 {
            t.buf.extend(std::iter::repeat_n([0.0; 2], gap as usize));
            t.end = at;
        }
        let skip = if gap < -slack { (-gap).min(s.len() as i64) as usize } else { 0 };
        t.buf.extend(&s[skip..]);
        t.end += (s.len() - skip) as i64;
        drop(m);
        self.changed();
    }

    /// Puts the clock at t while nothing plays, and leaves the sound where it is: a seek has to come before playing.
    pub fn pass(&self, t: f64) {
        self.lock().set_clock(t, false);
    }

    /// Fills a track with silence up to t: the file has no sound for it there.
    pub fn silence_to(&self, track: usize, t: f64) {
        self.push(track, (t * f64::from(RATE)) as i64, &[]);
    }

    /// Seconds buffered in the emptiest track.
    pub fn buffered(&self) -> f64 {
        self.lock().ready() as f64 / f64::from(RATE)
    }

    pub fn set_eof(&self) {
        let mut m = self.lock();
        m.eof = true;
        m.sound_end = m.tracks.iter().map(|t| t.end).max();
        drop(m);
        self.changed();
    }

    /// Where the file's sound ends, seconds, once all of it is decoded.
    pub fn sound_end(&self) -> Option<f64> {
        self.lock().sound_end.map(|e| e as f64 / f64::from(RATE))
    }

    /// Pauses the clock and sound while there's no frame to show, or lets them go on.
    pub fn hold(&self, on: bool) {
        let mut m = self.lock();
        if m.hold != on {
            m.hold = on;
            let t = m.now();
            m.set_clock(t, false);
        }
        drop(m);
        self.changed();
    }

    /// Keeps the clock and sound still while the seek bar is dragged, so each seek on the way doesn't
    /// start the sound for a moment; it goes on from where the drag ends.
    pub fn quiet(&self, on: bool) {
        let mut m = self.lock();
        if m.quiet == on {
            return;
        }
        m.quiet = on;
        let t = m.now();
        m.set_clock(t, false);
        drop(m);
        self.changed();
    }

    pub fn set_playing(&self, on: bool) {
        let mut m = self.lock();
        m.playing = on;
        if !on {
            let t = m.now();
            m.set_clock(t, false);
        }
        drop(m);
        self.changed();
    }

    /// How many seconds are played in one.
    pub fn rate(&self) -> f64 {
        self.lock().rate
    }

    pub fn set_rate(&self, r: f64) {
        let mut m = self.lock();
        let (t, run) = (m.now(), m.clock.running);
        m.set_clock(t, run);
        m.rate = r;
    }

    pub fn set_volume(&self, v: f32) {
        self.lock().volume = v;
    }

    pub fn set_tracks(&self, sel: &[usize]) {
        let n = sel.iter().max().map_or(0, |m| m + 1);
        self.lock().on = (0..n).map(|i| sel.contains(&i)).collect();
    }

    /// The time in the video being heard now, and whether it's moving.
    pub fn now(&self) -> (f64, bool) {
        let m = self.lock();
        (m.now(), m.clock.running)
    }

    pub fn quit(&self) {
        self.lock().quit = true;
        self.changed();
    }

    fn run(&self) {
        // SAFETY: COM is started once for this thread, which makes all the calls on the device.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        while !self.lock().quit {
            if self.device().is_err() {
                self.without_device();
            }
        }
    }

    /// No device: the clock runs on its own for a while, then the device is tried again.
    fn without_device(&self) {
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            {
                let mut m = self.lock();
                if m.quit {
                    return;
                }
                let run = m.playing && !m.hold && !m.quiet && (m.eof || m.ready() >= START);
                let t = m.now();
                if run != m.clock.running {
                    m.set_clock(t, run);
                }
                // keep the buffers moving with the clock
                let n = (t * f64::from(RATE)) as i64 - m.pos;
                if run && n > 0 {
                    m.pull(n as usize, &mut vec![]);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn device(&self) -> Result<()> {
        // SAFETY: COM and WASAPI calls on objects made here, on this thread.
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let id = |d: &IMMDevice| {
                d.GetId().map(|p| {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0.cast()));
                    s
                })
            };
            let dev = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let dev_id = id(&dev)?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let f = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
                nChannels: 2,
                nSamplesPerSec: RATE,
                nAvgBytesPerSec: RATE * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 1_000_000, 0, &raw const f, None::<*const GUID>)?;
            let event = Event(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(event.0)?;
            let size = client.GetBufferSize()?;
            let out: IAudioRenderClient = client.GetService()?;
            let clock: IAudioClock = client.GetService()?;
            let freq = clock.GetFrequency()?.max(1) as f64;
            let mut task = 0;
            let _ = AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &raw mut task);

            let (mut epoch, mut started, mut written) = (self.lock().epoch, false, 0u64);
            let mut stretch = Stretch::default();
            let mut stretching = false;
            let mut spare: Vec<Sample> = vec![];
            let mut gain = 0.0f32;
            let mut checked = Instant::now();
            loop {
                // playing, the device asks for more; otherwise a change does (or the time to check the
                // device again)
                if started {
                    WaitForSingleObject(event.0, 100);
                }
                if checked.elapsed() > Duration::from_secs(1) {
                    checked = Instant::now();
                    // the default device changed: start over on the new one
                    if id(&devices.GetDefaultAudioEndpoint(eRender, eConsole)?)? != dev_id {
                        let mut m = self.lock();
                        let t = m.now();
                        m.set_clock(t, false);
                        drop(m);
                        let _ = client.Stop();
                        return Ok(());
                    }
                }
                let mut m = self.lock();
                if m.quit {
                    let _ = client.Stop();
                    return Ok(());
                }
                if m.epoch != epoch {
                    epoch = m.epoch;
                    if started {
                        client.Stop()?;
                        started = false;
                    }
                    client.Reset()?;
                    written = 0;
                    stretch.reset();
                    spare.clear();
                    gain = 0.0;
                }
                let run = m.playing && !m.hold && !m.quiet && (started || m.eof || written > 0 || m.ready() >= START);
                if !run {
                    if started {
                        client.Stop()?;
                        started = false;
                        let t = m.now();
                        m.set_clock(t, false);
                    } else {
                        drop(self.0.changed.wait_timeout(m, Duration::from_millis(250)));
                    }
                    continue;
                }
                let room = size - client.GetCurrentPadding()?;
                if room > 0 {
                    let rate = m.rate;
                    if (rate != 1.0) != stretching {
                        stretching = rate != 1.0;
                        stretch.reset();
                    }
                    while spare.len() < room as usize {
                        if stretching {
                            let before = spare.len();
                            if !m.eof && m.ready() < 4800 {
                                break;
                            }
                            stretch.hop(rate, &mut spare, |n, v| m.pull(n, v));
                            if spare.len() == before {
                                break;
                            }
                        } else {
                            let (n, before) = (room as usize - spare.len(), spare.len());
                            m.pull(n, &mut spare);
                            if spare.len() - before < n {
                                break;
                            }
                        }
                    }
                    let n = spare.len().min(room as usize);
                    if n > 0 {
                        let p = out.GetBuffer(n as u32)?.cast::<Sample>();
                        // volume changes fade over a few milliseconds, so they never click
                        for (i, s) in spare.drain(..n).enumerate() {
                            gain += (m.volume - gain) * 0.005;
                            *p.add(i) = s.map(|x| (x * gain).clamp(-1.0, 1.0));
                        }
                        out.ReleaseBuffer(n as u32, 0)?;
                        written += n as u64;
                    }
                }
                if !started {
                    client.Start()?;
                    started = true;
                    let t = m.now();
                    m.set_clock(t, true);
                    continue;
                }
                // what's being heard: everything taken so far, less what's still on its way out
                let mut played = 0u64;
                clock.GetPosition(&raw mut played, None)?;
                let waiting = (written as f64 - played as f64 / freq * f64::from(RATE)).max(0.0) + spare.len() as f64;
                let held = if stretching { stretch.held() } else { 0.0 };
                let heard = (m.pos as f64 - held - waiting * m.rate) / f64::from(RATE);
                let t = m.now();
                let err = heard - t;
                m.set_clock(if err.abs() > 0.08 { heard } else { t + err * 0.08 }, true);
            }
        }
    }
}

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle is this struct's own.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mix(n: usize) -> Audio {
        let clock = Clock { t: 0.0, at: Instant::now(), running: false };
        let a = Audio::new(Mix {
            tracks: vec![],
            on: vec![],
            pos: 0,
            epoch: 0,
            eof: false,
            sound_end: None,
            playing: true,
            hold: false,
            quiet: false,
            rate: 1.0,
            volume: 1.0,
            clock,
            quit: false,
        });
        a.seek(1.0, n);
        a
    }

    #[test]
    fn mixes_the_chosen_tracks_from_the_seek_point() {
        let a = mix(2);
        a.set_tracks(&[0, 1]);
        // track 0 starts before the seek point, track 1 after it
        a.push(0, 46_000, &vec![[0.5, 0.5]; 6000]);
        a.push(1, 50_000, &vec![[0.25, 0.25]; 2000]);
        let mut out = vec![];
        a.lock().pull(9999, &mut out);
        assert_eq!(out.len(), 4000, "up to the emptier track");
        assert_eq!((out[0][0], out[1999][0], out[2000][0]), (0.5, 0.5, 0.75));
        a.set_tracks(&[1]);
        a.push(0, 52_000, &[[0.5, 0.5]; 10]);
        a.push(1, 52_000, &[[0.25, 0.25]; 10]);
        out.clear();
        a.lock().pull(10, &mut out);
        assert_eq!(out, vec![[0.25, 0.25]; 10]);
    }

    #[test]
    fn after_the_end_it_goes_on_silently() {
        let a = mix(1);
        a.set_tracks(&[0]);
        a.set_eof();
        let mut out = vec![];
        a.lock().pull(100, &mut out);
        assert_eq!(out, vec![[0.0, 0.0]; 100]);
    }
}
