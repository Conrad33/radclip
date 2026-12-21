//! Clip export: runs the bundled ffmpeg to cut, scale and re-encode a range of a video so the
//! result fits under a target size, or to cut its sound alone (or an audio file's) to M4A or MP3.
//!
//! The ffmpeg arguments are built by the plain functions at the bottom, which the tests check.

use crate::{encoders, process};
use serde::Serialize;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Told how far an export is, 0 to 1.
pub type OnProgress = Arc<dyn Fn(f64) + Send + Sync>;

/// Kept in settings by its lowercase name.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    H264,
    Hevc,
    Av1,
    Gif,
    /// sound only: AAC in an M4A file
    M4a,
    /// sound only
    Mp3,
}

/// A video clip's file type. Kept in settings by its lowercase name.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Container {
    #[default]
    Mp4,
    Mkv,
}

impl Format {
    /// A video clip, in MP4 or MKV.
    pub fn is_video(self) -> bool {
        matches!(self, Format::H264 | Format::Hevc | Format::Av1)
    }

    /// A clip of the sound alone.
    pub fn is_audio(self) -> bool {
        matches!(self, Format::M4a | Format::Mp3)
    }

    /// The clip's file extension, in `file` for a video.
    pub fn ext(self, file: Container) -> &'static str {
        match (self, file) {
            (Format::Gif, _) => "gif",
            (Format::M4a, _) => "m4a",
            (Format::Mp3, _) => "mp3",
            (_, Container::Mp4) => "mp4",
            (_, Container::Mkv) => "mkv",
        }
    }
}

#[derive(Default)]
pub struct ClipState {
    child: Mutex<Option<Child>>,
    cancelled: AtomicBool,
    bar: Mutex<Bar>,
}

/// The progress bar over a whole export, which only moves forward: a smaller retry after a try came
/// out over the size limit carries on from where the bar is instead of starting again at 0.
#[derive(Default)]
struct Bar {
    shown: f64,
    /// where this try starts, and the share of the rest it fills
    from: f64,
    room: f64,
}

impl Bar {
    /// A new try. One that may be retried fills only 90% of what's left, so a retry still has room.
    fn next_try(&mut self, may_retry: bool) {
        self.from = self.shown;
        self.room = if may_retry { 0.9 } else { 1.0 };
    }

    /// The bar for `p` (0 to 1) through the current try, if it moved on enough to show.
    fn at(&mut self, p: f64) -> Option<f64> {
        let v = self.from + (1.0 - self.from) * self.room * p.clamp(0.0, 1.0);
        (v > self.shown + 0.004).then(|| {
            self.shown = v;
            v
        })
    }
}

#[derive(Clone, Debug)]
pub struct ClipOpts {
    pub path: String,
    pub start: f64,
    pub end: f64,
    pub max_mb: f64,
    pub format: Format,
    /// a video's file type
    pub container: Container,
    /// Output height; None keeps the source height.
    pub height: Option<u32>,
    /// Output frame rate; None keeps the source rate.
    pub fps: Option<f64>,
    /// Audio streams to keep, by position among the file's audio streams.
    pub audio: Vec<u32>,
    pub src_height: u32,
    /// Upper limit for the video bitrate, so short clips aren't encoded far above the source's quality.
    pub max_video_kbps: Option<f64>,
    /// Bitrate for the (mixed) audio: AAC beside a video, or the whole of a sound clip.
    pub audio_kbps: f64,
}

impl ClipOpts {
    fn out_height(&self) -> u32 {
        self.height.unwrap_or(self.src_height)
    }
}

#[derive(Clone)]
pub struct ClipDone {
    pub path: String,
    pub size: u64,
}

/// One ffmpeg run of an export, and where it sits on the progress bar.
#[derive(Clone, Copy)]
struct Pass<'a> {
    dur: f64,
    gif: bool,
    /// the part of the bar this pass fills (two-pass exports use 0-35% and 35-100%)
    span: (f64, f64),
    /// working folder, where two-pass encoders keep their stats file
    cwd: Option<&'a Path>,
}

impl Pass<'_> {
    /// A single pass that fills the whole bar.
    fn whole(dur: f64) -> Self {
        Pass { dur, gif: false, span: (0.0, 1.0), cwd: None }
    }
}

/// Where finished clips (and timeline previews) wait until the user saves them.
pub fn clip_dir() -> PathBuf {
    std::env::temp_dir().join("RadPlayer Clips")
}

/// Removes finished clips, and working folders left by a crash, older than a day from the temp folder.
fn clean_clip_dir() {
    let Ok(rd) = std::fs::read_dir(clip_dir()) else { return };
    let day = std::time::Duration::from_hours(24);
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > day);
        if old {
            let p = e.path();
            let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
        }
    }
}

/// This copy of the app's own folder for an export in progress: its file as it's written, and the
/// stats files of a two-pass encode, whose names are fixed. Every window is a copy of the app, so
/// two exports at once don't touch each other's.
fn work_dir() -> PathBuf {
    clip_dir().join(format!("export-{}", std::process::id()))
}

/// Moves a finished export to `<name>_clip.mp4` in `dir`, numbered if that name is taken. The name
/// is taken with a hard link, which fails if another window took it meanwhile.
fn publish(part: &Path, dir: &Path, src: &Path, ext: &str) -> Result<PathBuf, String> {
    let stem = src.file_stem().map_or_else(|| "clip".into(), |s| s.to_string_lossy().into_owned());
    for n in 1.. {
        let p = dir.join(if n == 1 { format!("{stem}_clip.{ext}") } else { format!("{stem}_clip ({n}).{ext}") });
        match std::fs::hard_link(part, &p) {
            Ok(()) => {
                let _ = std::fs::remove_file(part);
                return Ok(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            // a drive without hard links
            Err(_) if !p.exists() => return std::fs::rename(part, &p).map(|()| p).map_err(|e| e.to_string()),
            Err(_) => {}
        }
    }
    unreachable!()
}

/// Copies a finished clip from the temp folder to where the user chose.
pub fn save_clip(from: &str, to: &str) -> Result<(), String> {
    if Path::new(from).parent() != Some(clip_dir().as_path()) {
        return Err("Not a clip".into());
    }
    std::fs::copy(from, to).map(|_| ()).map_err(|e| format!("Couldn't save: {e}"))
}

impl ClipState {
    /// Run one ffmpeg pass, reporting progress. For a GIF, ffmpeg first reads the whole clip to build the
    /// palette and only then writes frames, so per-frame log lines from a `showinfo` branch report that
    /// first phase (0-60%) and the output time reports the writing phase (60-100%).
    fn run(&self, app: &OnProgress, mut args: Vec<String>, pass: &Pass) -> Result<(), String> {
        let Pass { dur, gif, span, cwd } = *pass;
        if self.cancelled.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        if gif {
            // showinfo writes its per-frame lines at the info level
            if let Some(i) = args.iter().position(|a| a == "error") {
                args[i] = "info".into();
            }
        }
        let report = |pct: f64| {
            let v = self.bar.lock().unwrap_or_else(std::sync::PoisonError::into_inner).at(span.0 + (span.1 - span.0) * pct);
            if let Some(v) = v {
                app(v);
            }
        };
        let mut cmd = process::ffmpeg();
        if let Some(d) = cwd {
            cmd.current_dir(d);
        }
        let mut child = cmd
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Couldn't start ffmpeg: {e}"))?;
        process::track(&child);
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        *self.lock_child() = Some(child);

        let report = &report;
        // stderr on its own thread, so neither pipe fills up and stalls ffmpeg
        let (status, errtext) = std::thread::scope(|sc| {
            let err_reader = sc.spawn(move || {
                let mut s = String::new();
                for line in stderr.into_iter().flat_map(|e| BufReader::new(e).lines().map_while(Result::ok)) {
                    if gif {
                        if let Some(t) = showinfo_time(&line) {
                            report(0.6 * (t / dur).clamp(0.0, 1.0));
                            continue;
                        }
                        if is_info_noise(&line) {
                            continue;
                        }
                    }
                    s.push_str(&line);
                    s.push('\n');
                }
                s
            });
            for line in stdout.into_iter().flat_map(|o| BufReader::new(o).lines().map_while(Result::ok)) {
                if let Some(secs) = progress_time(&line) {
                    let pct = (secs / dur).clamp(0.0, 1.0);
                    if !gif {
                        report(pct);
                    } else if pct > 0.0 {
                        report(0.6 + 0.4 * pct);
                    }
                }
            }
            let status = {
                let mut guard = self.lock_child();
                let r = guard.as_mut().map(Child::wait);
                *guard = None;
                r
            };
            (status, err_reader.join().unwrap_or_default())
        });
        if self.cancelled.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        match status {
            Some(Ok(s)) if s.success() => Ok(()),
            _ => Err(error_tail(&errtext)),
        }
    }

    fn next_try(&self, may_retry: bool) {
        self.bar.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next_try(may_retry);
    }

    fn lock_child(&self) -> std::sync::MutexGuard<'_, Option<Child>> {
        self.child.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(c) = self.lock_child().as_mut() {
            let _ = c.kill();
        }
    }

    pub fn export(&self, app: &OnProgress, o: ClipOpts) -> Result<ClipDone, String> {
        self.cancelled.store(false, Ordering::SeqCst);
        let dur = o.end - o.start;
        if dur <= 0.05 {
            return Err("The selection is too short".into());
        }
        // 0 means no size limit
        let target = if o.max_mb > 0.0 { (o.max_mb * 1_000_000.0) as u64 } else { 0 };
        clean_clip_dir();
        let work = work_dir();
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(|e| format!("Couldn't make the export folder: {e}"))?;
        *self.bar.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Bar::default();
        let ext = o.format.ext(o.container);
        let part = work.join(format!("clip.{ext}"));

        let result = if o.format == Format::Gif {
            self.export_gif(app, &o, dur, target, &part)
        } else if o.format.is_audio() {
            self.export_audio(app, &o, dur, &part)
        } else {
            self.export_video(app, &o, dur, target, &part, &work)
        };
        let done = result.and_then(|()| publish(&part, &clip_dir(), Path::new(&o.path), ext));
        let _ = std::fs::remove_dir_all(&work);
        let out = done?;
        let size = std::fs::metadata(&out).map_or(0, |m| m.len());
        Ok(ClipDone { path: out.to_string_lossy().into_owned(), size })
    }

    /// Video export. With a size limit the first try is made to fit: two-pass on the CPU encoders (the
    /// first pass measures the clip, so the second spends bits where they're needed and lands on the size),
    /// and on a graphics card a peak cap equal to the average. A smaller retry stays only as a safety net.
    /// With no limit, it encodes at about the recording's own bitrate (`max_video_kbps`).
    fn export_video(&self, app: &OnProgress, o: &ClipOpts, dur: f64, target: u64, part: &Path, dir: &Path) -> Result<(), String> {
        let hw = encoders::detect().hw(o.format).map(str::to_owned);
        let limited = target > 0;
        let mut kbps = start_video_kbps(o, dur, target);
        for attempt in 1..=3u32 {
            self.next_try(limited && attempt < 3);
            let b = kbps.round() as u64;
            if let Some(name) = hw.as_deref() {
                let a = [input_args(o, dur, true), hw_encoder_args(name, b, limited), output_args(o, part)].concat();
                self.run(app, a, &Pass::whole(dur))?;
            } else if limited && matches!(o.format, Format::H264 | Format::Hevc) {
                let p1 = [input_args(o, dur, false), two_pass_args(o.format, b, 1), sv(&["-f", "null", NULL_DEVICE])].concat();
                self.run(app, p1, &Pass { span: (0.0, 0.35), cwd: Some(dir), ..Pass::whole(dur) })?;
                let p2 = [input_args(o, dur, true), two_pass_args(o.format, b, 2), output_args(o, part)].concat();
                self.run(app, p2, &Pass { span: (0.35, 1.0), cwd: Some(dir), ..Pass::whole(dur) })?;
            } else {
                let a = [input_args(o, dur, true), cpu_encoder_args(o.format, b), output_args(o, part)].concat();
                self.run(app, a, &Pass::whole(dur))?;
            }
            let size = std::fs::metadata(part).map_or(0, |m| m.len());
            // over the limit after the last try: keep it (the app shows how much over)
            if !limited || size <= target || attempt == 3 || kbps <= MIN_KBPS {
                return Ok(());
            }
            kbps = retry_kbps(kbps, target, size);
        }
        Ok(())
    }

    /// The sound alone, at the bitrate the clip panel worked out to fit the max size: one pass, as
    /// audio at a set bitrate comes out the size it's expected to.
    fn export_audio(&self, app: &OnProgress, o: &ClipOpts, dur: f64, part: &Path) -> Result<(), String> {
        if o.audio.is_empty() {
            return Err("No audio track picked".into());
        }
        self.next_try(false);
        self.run(app, audio_args(o, dur, part), &Pass::whole(dur))
    }

    /// A GIF at `height` and `fps`. With a max size, a GIF that came out over is made again smaller, at
    /// the same frame rate.
    fn export_gif(&self, app: &OnProgress, o: &ClipOpts, dur: f64, target: u64, part: &Path) -> Result<(), String> {
        // a GIF's options always have both (`export_opts`)
        let (Some(h), Some(fps)) = (o.height, o.fps) else { return Err("No size or frame rate for the GIF".into()) };
        let (mut h, fps) = (h.max(64), fps.max(4.0));
        for attempt in 1..=6 {
            self.next_try(target > 0 && attempt < 6);
            self.run(app, gif_args(o, dur, h, fps, part), &Pass { gif: true, ..Pass::whole(dur) })?;
            let size = std::fs::metadata(part).map_or(0, |m| m.len());
            if target == 0 || size <= target {
                return Ok(());
            }
            match gif_next(h, size, target) {
                Some(next) => h = next,
                None => break,
            }
        }
        // still over at the smallest size: keep the last one (the app shows how much over)
        Ok(())
    }
}

// ---------- ffmpeg output ----------

/// Seconds written so far, from one of ffmpeg's `-progress` lines.
fn progress_time(line: &str) -> Option<f64> {
    let us = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms="))?;
    us.trim().parse::<f64>().ok().map(|us| us / 1e6)
}

/// The frame time from a `showinfo` line, which GIF exports use to report the palette pass.
fn showinfo_time(line: &str) -> Option<f64> {
    if !line.contains("Parsed_showinfo") {
        return None;
    }
    line.split("pts_time:").nth(1)?.split_whitespace().next()?.parse().ok()
}

/// Lines ffmpeg prints at the info level that say nothing about an error.
fn is_info_noise(line: &str) -> bool {
    line.starts_with(' ') || ["Input #", "Output #", "Stream mapping", "Press [q]"].iter().any(|p| line.starts_with(p))
}

/// The message for a failed run: ffmpeg's last three non-empty lines.
fn error_tail(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(3)..].join(" ");
    if tail.is_empty() { "ffmpeg failed".into() } else { tail }
}

// ---------- ffmpeg arguments ----------

/// The lowest video bitrate ever used (kbps).
const MIN_KBPS: f64 = 30.0;

const NULL_DEVICE: &str = "NUL";

fn sv(x: &[&str]) -> Vec<String> {
    x.iter().map(std::string::ToString::to_string).collect()
}

fn fmt_t(t: f64) -> String {
    format!("{:.3}", t.max(0.0))
}

/// Video bitrate for the first try (kbps). With a size limit: what fits once the audio is paid for,
/// with 3% to spare for the container, but no higher than about the recording's own bitrate. With no
/// limit: about the recording's own bitrate, else an estimate from the output size and frame rate.
fn start_video_kbps(o: &ClipOpts, dur: f64, target: u64) -> f64 {
    let audio_kbps = if o.audio.is_empty() { 0.0 } else { o.audio_kbps };
    let cap = o.max_video_kbps.filter(|c| *c > 0.0);
    let kbps = if target > 0 {
        let fit = target as f64 * 8.0 / 1000.0 / dur * 0.97 - audio_kbps;
        cap.map_or(fit, |c| fit.min(c.max(300.0)))
    } else {
        cap.unwrap_or_else(|| {
            let h = f64::from(o.out_height());
            h * 16.0 / 9.0 * h * o.fps.unwrap_or(60.0) * 0.1 / 1000.0
        })
    };
    kbps.max(MIN_KBPS)
}

/// Video bitrate for the next try after one came out at `size` bytes against `target`: scaled down by
/// how far over it was, with 5% to spare.
fn retry_kbps(kbps: f64, target: u64, size: u64) -> f64 {
    (kbps * target as f64 / size as f64 * 0.95).max(MIN_KBPS)
}

/// Quiet output with progress on stdout, then the clip's range of the input.
fn base_args(o: &ClipOpts, dur: f64) -> Vec<String> {
    let mut a = sv(&["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-progress", "pipe:1", "-stats_period", "0.25", "-nostats"]);
    // -t before -i limits reading, so nothing past the clip is decoded (the GIF palette pass would otherwise read to the end of the file)
    a.extend(["-ss".into(), fmt_t(o.start), "-t".into(), fmt_t(dur), "-i".into(), o.path.clone()]);
    a
}

/// The audio tracks picked: one mapped as it is, several mixed into one, or none.
fn audio_map_args(tracks: &[u32]) -> Vec<String> {
    match tracks {
        [] => sv(&["-an"]),
        [one] => vec!["-map".into(), format!("0:a:{one}")],
        many => {
            let ins = many.iter().fold(String::new(), |mut s, i| {
                let _ = write!(s, "[0:a:{i}]");
                s
            });
            vec![
                "-filter_complex".into(),
                format!("{ins}amix=inputs={}:normalize=0:dropout_transition=0[aout]", many.len()),
                "-map".into(),
                "[aout]".into(),
            ]
        }
    }
}

/// Everything before the video encoder: input, stream selection, the audio mix and video filters.
fn input_args(o: &ClipOpts, dur: f64, with_audio: bool) -> Vec<String> {
    let mut a = base_args(o, dur);
    a.extend(sv(&["-map", "0:v:0"]));
    a.extend(audio_map_args(if with_audio { &o.audio } else { &[] }));
    let mut vf = vec![];
    if let Some(f) = o.fps {
        vf.push(format!("fps={f}"));
    }
    let h = o.out_height();
    if h < o.src_height {
        vf.push(format!("scale=-2:{h}:flags=lanczos"));
    }
    vf.push("format=yuv420p".into());
    a.extend(["-vf".into(), vf.join(",")]);
    a
}

/// Everything after the video encoder: the HEVC tag Apple's players need in an MP4, the audio and the
/// MP4 or MKV file.
fn output_args(o: &ClipOpts, part: &Path) -> Vec<String> {
    let mut a = vec![];
    let mp4 = o.container == Container::Mp4;
    if o.format == Format::Hevc && mp4 {
        a.extend(sv(&["-tag:v", "hvc1"]));
    }
    if !o.audio.is_empty() {
        a.extend(sv(&["-c:a", "aac", "-b:a", &format!("{}k", o.audio_kbps.round() as u64)]));
    }
    a.extend(if mp4 { sv(&["-movflags", "+faststart", "-f", "mp4"]) } else { sv(&["-f", "matroska"]) });
    a.push(part.to_string_lossy().into_owned());
    a
}

/// A clip of the sound alone: the tracks picked, mixed into one, encoded on its own. The file's
/// details (title, artist) come along; a cover doesn't.
fn audio_args(o: &ClipOpts, dur: f64, part: &Path) -> Vec<String> {
    let mut a = base_args(o, dur);
    a.extend(audio_map_args(&o.audio));
    let b = format!("{}k", o.audio_kbps.round() as u64);
    a.extend(match o.format {
        Format::Mp3 => sv(&["-c:a", "libmp3lame", "-b:a", &b, "-f", "mp3"]),
        // `ipod` is the MP4 muxer that marks the file as M4A
        _ => sv(&["-c:a", "aac", "-b:a", &b, "-movflags", "+faststart", "-f", "ipod"]),
    });
    a.push(part.to_string_lossy().into_owned());
    a
}

/// Graphics-card encoder settings. With a size limit the peak is capped at the average (1 s buffer), so
/// the file can't come out bigger than the bitrate allows. NVIDIA: the encoder's own multipass still
/// places the bits. AMD: the quality preset for offline encoding; untested on real hardware, so the
/// size retry still applies.
fn hw_encoder_args(name: &str, kbps: u64, limited: bool) -> Vec<String> {
    let (max, buf) = if limited { (kbps, kbps) } else { (kbps * 3 / 2, kbps * 2) };
    let mut a = if name.ends_with("_amf") {
        sv(&["-c:v", name, "-usage", "transcoding", "-quality", "quality", "-rc", "vbr_peak"])
    } else {
        sv(&["-c:v", name, "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-multipass", "fullres", "-spatial-aq", "1"])
    };
    a.extend(["-b:v".into(), format!("{kbps}k"), "-maxrate".into(), format!("{max}k"), "-bufsize".into(), format!("{buf}k")]);
    if name.starts_with("h264_") {
        a.extend(sv(&["-profile:v", "high"]));
    }
    a
}

/// CPU encoder settings for a single pass.
fn cpu_encoder_args(format: Format, kbps: u64) -> Vec<String> {
    let k = |f: f64| format!("{}k", (kbps as f64 * f).round().max(1.0) as u64);
    let b = format!("{kbps}k");
    match format {
        Format::Hevc => sv(&[
            "-c:v",
            "libx265",
            "-preset",
            "medium",
            "-x265-params",
            "log-level=error",
            "-b:v",
            &b,
            "-maxrate",
            &k(1.5),
            "-bufsize",
            &k(2.0),
        ]),
        Format::Av1 => sv(&["-c:v", "libsvtav1", "-preset", "8", "-b:v", &b]),
        Format::H264 | Format::Gif | Format::M4a | Format::Mp3 => {
            sv(&["-c:v", "libx264", "-preset", "medium", "-b:v", &b, "-maxrate", &k(1.5), "-bufsize", &k(2.0)])
        }
    }
}

/// CPU encoder settings for one pass of a two-pass H.264 or HEVC encode. The stats file is a relative
/// name in the working folder, since x265's option string can't hold a Windows drive colon.
fn two_pass_args(format: Format, kbps: u64, pass: u32) -> Vec<String> {
    let b = format!("{kbps}k");
    if format == Format::Hevc {
        sv(&["-c:v", "libx265", "-preset", "medium", "-b:v", &b, "-x265-params", &format!("log-level=error:pass={pass}:stats=fp2pass.log")])
    } else {
        sv(&["-c:v", "libx264", "-preset", "medium", "-b:v", &b, "-pass", &pass.to_string(), "-passlogfile", "fp2pass"])
    }
}

/// A GIF with its own 256-colour palette, built from the clip itself. The third branch (`showinfo`)
/// only reports progress through the palette pass.
fn gif_args(o: &ClipOpts, dur: f64, h: u32, fps: f64, part: &Path) -> Vec<String> {
    let mut a = base_args(o, dur);
    a.extend([
        "-filter_complex".into(),
        format!("[0:v:0]fps={fps},scale=-2:{h}:flags=lanczos,split=3[a][b][c];{PALETTE};[c]showinfo,nullsink"),
    ]);
    a.extend(sv(&["-map", "[out]", "-an", "-loop", "0", "-f", "gif"]));
    a.push(part.to_string_lossy().into_owned());
    a
}

/// A GIF's palette, made from the frames in [a], and the frames in [b] drawn with it, to [out].
const PALETTE: &str =
    "[a]palettegen=max_colors=256:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle[out]";

// ---------- the test GIF ----------

/// The test GIF: up to four half-second pieces, at 360p and 20 fps.
const PROBE_PIECE: f64 = 0.5;
const PROBE_PIECES: usize = 4;
const PROBE_H: u32 = 360;
const PROBE_FPS: f64 = 20.0;

/// Where the test GIF's pieces are in a range, and how long each is: four half seconds spread evenly
/// across it, as one second alone was off by up to 40% on game footage, or the whole range when it's
/// under 2 s.
fn probe_spans((s, e): (f64, f64)) -> Vec<(f64, f64)> {
    let len = e - s;
    let n = PROBE_PIECES as f64;
    if len <= PROBE_PIECE * n {
        return vec![(s, len)];
    }
    (0..PROBE_PIECES).map(|k| (s + (k as f64 + 0.5) * len / n - PROBE_PIECE / 2.0, PROBE_PIECE)).collect()
}

/// ffmpeg's arguments for the test GIF: each piece read on its own, so only they are decoded, joined
/// with concat, and made the way the export makes a GIF.
fn probe_args(path: &str, spans: &[(f64, f64)], h: u32, out: &Path) -> Vec<String> {
    let mut a = sv(&["-hide_banner", "-nostdin", "-y", "-loglevel", "error"]);
    for (t, d) in spans {
        a.extend(["-ss".into(), fmt_t(*t), "-t".into(), fmt_t(*d), "-i".into(), path.into()]);
    }
    let mut graph = String::new();
    for k in 0..spans.len() {
        let _ = write!(graph, "[{k}:v:0]fps={PROBE_FPS},scale=-2:{h}:flags=lanczos,setpts=PTS-STARTPTS[v{k}];");
    }
    for k in 0..spans.len() {
        let _ = write!(graph, "[v{k}]");
    }
    let _ = write!(graph, "concat=n={}:v=1:a=0,split=2[a][b];{PALETTE}", spans.len());
    a.extend(["-filter_complex".into(), graph]);
    a.extend(sv(&["-map", "[out]", "-an", "-f", "gif"]));
    a.push(out.to_string_lossy().into_owned());
    a
}

/// Makes the test GIF of a range of a video `w`×`h`, and returns its bytes per pixel per frame, which
/// Auto uses to work out what fits.
pub fn gif_probe(path: &str, range: (f64, f64), (w, h): (u32, u32)) -> Result<f64, String> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let ph = PROBE_H.min(h).max(2) / 2 * 2;
    let spans = probe_spans(range);
    let dir = clip_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let out = dir.join(format!("test-{}-{n}.gif", std::process::id()));
    let r = process::ffmpeg_background().args(probe_args(path, &spans, ph, &out)).stdin(Stdio::null()).output();
    let size = std::fs::metadata(&out).map_or(0, |m| m.len());
    let _ = std::fs::remove_file(&out);
    let r = r.map_err(|e| format!("ffmpeg didn't start: {e}"))?;
    if !r.status.success() || size == 0 {
        return Err(error_tail(&String::from_utf8_lossy(&r.stderr)));
    }
    let pw = (f64::from(w) * f64::from(ph) / f64::from(h.max(1)) / 2.0).round() * 2.0;
    let frames = (spans.iter().map(|x| x.1).sum::<f64>() * PROBE_FPS).max(1.0);
    Ok(size as f64 / (pw * f64::from(ph) * frames))
}

/// GIF height for the next try after one came out at `size` bytes against `target`, or None when it's
/// already the smallest. GIF size grows with the square of the height.
fn gif_next(h: u32, size: u64, target: u64) -> Option<u32> {
    let next = ((f64::from(h) * (target as f64 / size as f64 * 0.92).sqrt()) as u32 / 2 * 2).max(64);
    (h > 64).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> ClipOpts {
        ClipOpts {
            path: r"D:\Videos\match.mkv".into(),
            start: 10.0,
            end: 30.0,
            max_mb: 10.0,
            format: Format::H264,
            container: Container::Mp4,
            height: None,
            fps: None,
            audio: vec![0],
            src_height: 1080,
            max_video_kbps: None,
            audio_kbps: 128.0,
        }
    }

    fn joined(a: &[String]) -> String {
        a.join(" ")
    }

    #[test]
    fn start_bitrate_fits_the_size_after_audio() {
        // 10 MB over 20 s = 4000 kbps, 97% = 3880, minus 128 for audio
        assert!((start_video_kbps(&opts(), 20.0, 10_000_000) - 3752.0).abs() < 1e-6);
        let silent = ClipOpts { audio: vec![], ..opts() };
        assert!((start_video_kbps(&silent, 20.0, 10_000_000) - 3880.0).abs() < 1e-6);
    }

    #[test]
    fn start_bitrate_stays_under_the_recordings_own() {
        let o = ClipOpts { max_video_kbps: Some(2000.0), ..opts() };
        assert!((start_video_kbps(&o, 20.0, 10_000_000) - 2000.0).abs() < 1e-6);
        // the cap never goes below 300
        let o = ClipOpts { max_video_kbps: Some(100.0), ..opts() };
        assert!((start_video_kbps(&o, 20.0, 10_000_000) - 300.0).abs() < 1e-6);
    }

    #[test]
    fn start_bitrate_with_no_limit() {
        let o = ClipOpts { max_video_kbps: Some(12_000.0), ..opts() };
        assert!((start_video_kbps(&o, 20.0, 0) - 12_000.0).abs() < 1e-6);
        // no source bitrate: 0.1 bits per pixel per frame at 16:9
        let o = ClipOpts { height: Some(720), fps: Some(30.0), ..opts() };
        assert!((start_video_kbps(&o, 20.0, 0) - 1280.0 * 720.0 * 30.0 * 0.1 / 1000.0).abs() < 1e-6);
    }

    #[test]
    fn start_bitrate_never_drops_below_the_minimum() {
        assert!((start_video_kbps(&opts(), 600.0, 100_000) - MIN_KBPS).abs() < 1e-6);
    }

    #[test]
    fn retry_scales_down_by_the_overshoot() {
        assert!((retry_kbps(4000.0, 10_000_000, 12_500_000) - 4000.0 * 0.8 * 0.95).abs() < 1e-6);
        assert!((retry_kbps(40.0, 1_000, 1_000_000) - MIN_KBPS).abs() < 1e-6);
    }

    #[test]
    fn base_args_seek_and_limit_before_the_input() {
        let a = joined(&base_args(&opts(), 20.0));
        assert!(a.ends_with(r"-ss 10.000 -t 20.000 -i D:\Videos\match.mkv"), "{a}");
        assert!(a.contains("-progress pipe:1"));
    }

    #[test]
    fn input_args_map_one_audio_track() {
        let a = joined(&input_args(&ClipOpts { audio: vec![2], ..opts() }, 20.0, true));
        assert!(a.contains("-map 0:v:0 -map 0:a:2 -vf format=yuv420p"), "{a}");
    }

    #[test]
    fn input_args_mix_several_audio_tracks() {
        let a = joined(&input_args(&ClipOpts { audio: vec![0, 1], ..opts() }, 20.0, true));
        assert!(a.contains("-filter_complex [0:a:0][0:a:1]amix=inputs=2:normalize=0:dropout_transition=0[aout] -map [aout]"), "{a}");
    }

    #[test]
    fn input_args_drop_audio_when_asked_or_none_picked() {
        assert!(joined(&input_args(&opts(), 20.0, false)).contains("-an"));
        assert!(joined(&input_args(&ClipOpts { audio: vec![], ..opts() }, 20.0, true)).contains("-an"));
    }

    #[test]
    fn input_args_scale_only_down_and_set_the_frame_rate() {
        let a = joined(&input_args(&ClipOpts { height: Some(720), fps: Some(30.0), ..opts() }, 20.0, true));
        assert!(a.ends_with("-vf fps=30,scale=-2:720:flags=lanczos,format=yuv420p"), "{a}");
        let a = joined(&input_args(&ClipOpts { height: Some(1080), ..opts() }, 20.0, true));
        assert!(a.ends_with("-vf format=yuv420p"), "{a}");
    }

    #[test]
    fn output_args_tag_hevc_and_encode_audio() {
        let part = Path::new("out.mp4.part");
        let a = joined(&output_args(&ClipOpts { format: Format::Hevc, audio_kbps: 96.4, ..opts() }, part));
        assert_eq!(a, "-tag:v hvc1 -c:a aac -b:a 96k -movflags +faststart -f mp4 out.mp4.part");
        let a = joined(&output_args(&ClipOpts { audio: vec![], ..opts() }, part));
        assert_eq!(a, "-movflags +faststart -f mp4 out.mp4.part");
        let a = joined(&output_args(&ClipOpts { format: Format::Hevc, container: Container::Mkv, ..opts() }, part));
        assert_eq!(a, "-c:a aac -b:a 128k -f matroska out.mp4.part");
    }

    #[test]
    fn audio_args_keep_only_the_sound() {
        let part = Path::new("c.m4a");
        let a = joined(&audio_args(&ClipOpts { format: Format::M4a, audio_kbps: 192.0, ..opts() }, 20.0, part));
        assert!(a.ends_with(r"-i D:\Videos\match.mkv -map 0:a:0 -c:a aac -b:a 192k -movflags +faststart -f ipod c.m4a"), "{a}");
        let a = joined(&audio_args(&ClipOpts { format: Format::Mp3, audio: vec![0, 1], audio_kbps: 128.0, ..opts() }, 20.0, part));
        assert!(a.contains("amix=inputs=2:normalize=0:dropout_transition=0[aout] -map [aout] -c:a libmp3lame -b:a 128k -f mp3"), "{a}");
        assert!(!a.contains("0:v"), "{a}");
        let ext = |f: Format, c| f.ext(c);
        assert_eq!(
            [
                ext(Format::M4a, Container::Mkv),
                ext(Format::Mp3, Container::Mp4),
                ext(Format::Hevc, Container::Mp4),
                ext(Format::Av1, Container::Mkv)
            ],
            ["m4a", "mp3", "mp4", "mkv"]
        );
    }

    #[test]
    fn hw_args_cap_the_peak_only_with_a_limit() {
        let a = joined(&hw_encoder_args("hevc_nvenc", 4000, true));
        assert!(a.starts_with("-c:v hevc_nvenc -preset p5"), "{a}");
        assert!(a.ends_with("-b:v 4000k -maxrate 4000k -bufsize 4000k"), "{a}");
        let a = joined(&hw_encoder_args("hevc_nvenc", 4000, false));
        assert!(a.ends_with("-b:v 4000k -maxrate 6000k -bufsize 8000k"), "{a}");
    }

    #[test]
    fn hw_args_for_amd_and_h264_profile() {
        let a = joined(&hw_encoder_args("h264_amf", 3000, true));
        assert!(a.starts_with("-c:v h264_amf -usage transcoding -quality quality -rc vbr_peak"), "{a}");
        assert!(a.ends_with("-profile:v high"), "{a}");
        assert!(!joined(&hw_encoder_args("av1_amf", 3000, true)).contains("-profile"));
    }

    #[test]
    fn cpu_args_per_format() {
        assert_eq!(joined(&cpu_encoder_args(Format::Av1, 2000)), "-c:v libsvtav1 -preset 8 -b:v 2000k");
        assert_eq!(joined(&cpu_encoder_args(Format::H264, 2000)), "-c:v libx264 -preset medium -b:v 2000k -maxrate 3000k -bufsize 4000k");
        assert!(joined(&cpu_encoder_args(Format::Hevc, 2000)).starts_with("-c:v libx265"));
    }

    #[test]
    fn two_pass_args_name_a_relative_stats_file() {
        assert_eq!(joined(&two_pass_args(Format::H264, 2500, 1)), "-c:v libx264 -preset medium -b:v 2500k -pass 1 -passlogfile fp2pass");
        assert!(joined(&two_pass_args(Format::Hevc, 2500, 2)).ends_with("-x265-params log-level=error:pass=2:stats=fp2pass.log"));
    }

    #[test]
    fn gif_args_build_a_palette_and_loop() {
        let a = joined(&gif_args(&opts(), 20.0, 360, 20.0, Path::new("c.gif.part")));
        assert!(a.contains("[0:v:0]fps=20,scale=-2:360:flags=lanczos,split=3"), "{a}");
        assert!(a.ends_with("-map [out] -an -loop 0 -f gif c.gif.part"), "{a}");
    }

    #[test]
    fn the_test_gif_takes_four_pieces_spread_across_the_range() {
        assert_eq!(probe_spans((10.0, 30.0)), [(12.25, 0.5), (17.25, 0.5), (22.25, 0.5), (27.25, 0.5)]);
        assert_eq!(probe_spans((3.0, 4.5)), [(3.0, 1.5)]);
        let a = joined(&probe_args(r"D:\Videos\match.mkv", &probe_spans((10.0, 30.0)), 360, Path::new("t.gif")));
        assert!(a.contains(r"-ss 12.250 -t 0.500 -i D:\Videos\match.mkv -ss 17.250"), "{a}");
        assert!(a.contains("[3:v:0]fps=20,scale=-2:360:flags=lanczos,setpts=PTS-STARTPTS[v3];[v0][v1][v2][v3]concat=n=4:v=1:a=0,split=2[a][b];[a]palettegen"), "{a}");
        assert!(a.ends_with("-map [out] -an -f gif t.gif"), "{a}");
    }

    #[test]
    fn gif_next_shrinks_by_how_far_over_it_was() {
        // 4× over: half the height, with 8% to spare
        assert_eq!(gif_next(480, 4_000_000, 1_000_000), Some((480.0 * (0.25f64 * 0.92).sqrt()) as u32 / 2 * 2));
        let h = gif_next(480, 1_100_000, 1_000_000).unwrap();
        assert!(h < 480 && h.is_multiple_of(2));
        // the smallest it goes
        assert_eq!(gif_next(70, 10_000_000, 1_000_000), Some(64));
        assert_eq!(gif_next(64, 10_000_000, 1_000_000), None);
    }

    #[test]
    fn the_bar_only_moves_forward() {
        let mut bar = Bar::default();
        bar.next_try(false);
        assert_eq!(bar.at(0.5), Some(0.5));
        // ffmpeg's times can step back a little; the bar doesn't
        assert_eq!(bar.at(0.4), None);
        assert_eq!(bar.at(1.0), Some(1.0));
    }

    #[test]
    fn a_retry_carries_on_from_where_the_bar_is() {
        let mut bar = Bar::default();
        bar.next_try(true);
        let first = bar.at(1.0).unwrap();
        assert!((first - 0.9).abs() < 1e-9, "{first}");
        // the smaller retry starts where the first try ended, and the last try ends full
        bar.next_try(false);
        assert_eq!(bar.at(0.0), None);
        let half = bar.at(0.5).unwrap();
        assert!(half > first && half < 1.0, "{half}");
        assert_eq!(bar.at(1.0), Some(1.0));
    }

    #[test]
    fn progress_lines() {
        assert_eq!(progress_time("out_time_us=2500000"), Some(2.5));
        assert_eq!(progress_time("out_time_ms=1000000"), Some(1.0));
        assert_eq!(progress_time("out_time_us=N/A"), None);
        assert_eq!(progress_time("frame=12"), None);
    }

    #[test]
    fn showinfo_lines() {
        let l = "[Parsed_showinfo_6 @ 0x1] n:  42 pts:  42 pts_time:1.4    duration:1 fmt:yuv420p";
        assert_eq!(showinfo_time(l), Some(1.4));
        assert_eq!(showinfo_time("pts_time:1.4"), None);
    }

    #[test]
    fn info_noise_is_dropped() {
        assert!(is_info_noise("  Stream #0:0: Video: h264"));
        assert!(is_info_noise("Input #0, matroska,webm, from 'a.mkv':"));
        assert!(!is_info_noise("Error opening output file"));
    }

    #[test]
    fn error_tail_keeps_the_last_three_lines() {
        assert_eq!(error_tail("a\n\nb\nc\n  \nd\n"), "b c d");
        assert_eq!(error_tail("only\n"), "only");
        assert_eq!(error_tail("\n \n"), "ffmpeg failed");
    }

    /// Two windows finishing a clip of the same video each keep their own.
    #[test]
    fn a_finished_clip_never_replaces_another() {
        let dir = std::env::temp_dir().join(format!("radplayer-publish-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("work")).unwrap();
        let mut got = vec![];
        for n in 0..3 {
            let part = dir.join("work").join("clip.mp4");
            std::fs::write(&part, [n]).unwrap();
            let p = publish(&part, &dir, Path::new(r"D:\Videos\match.mkv"), "mp4").unwrap();
            assert!(!part.exists());
            got.push((p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()));
        }
        std::fs::remove_dir_all(&dir).unwrap();
        let names = ["match_clip.mp4", "match_clip (2).mp4", "match_clip (3).mp4"];
        assert_eq!(got, (0..3).map(|n| (names[n].to_string(), vec![n as u8])).collect::<Vec<_>>());
    }

    #[test]
    fn save_clip_refuses_files_outside_the_clip_folder() {
        assert_eq!(save_clip(r"C:\Windows\win.ini", "x"), Err("Not a clip".into()));
    }
}

/// Real exports: the bundled ffmpeg run on the test videos through `export`, the same path the app
/// takes, and the result read back. They need ffmpeg.exe (next to the test exe or on PATH), so plain
/// `cargo test` skips them; CI's Build workflow runs them against the ffmpeg it built, with
/// `cargo test -- --ignored export_`. On a PC with a graphics card they test its encoder instead.
#[cfg(test)]
mod calibrate;

#[cfg(test)]
mod exports {
    use super::*;
    use crate::probe;

    fn media(name: &str) -> String {
        format!("{}/test/media/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    /// One export at a time, as in the app: a copy of the app has one export folder.
    static ONE: Mutex<()> = Mutex::new(());

    /// Two seconds of `name` in `format` at 240 px high, under `max_mb` (0 for no limit).
    fn export(name: &str, format: Format, audio: Vec<u32>, max_mb: f64) -> (ClipDone, f64) {
        export_to(name, format, Container::Mp4, audio, max_mb)
    }

    /// The same, in `container`.
    fn export_to(name: &str, format: Format, container: Container, audio: Vec<u32>, max_mb: f64) -> (ClipDone, f64) {
        let _turn = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let o = ClipOpts {
            path: media(name),
            start: 0.5,
            end: 2.5,
            max_mb,
            format,
            container,
            height: Some(240),
            fps: Some(15.0),
            audio,
            src_height: 360,
            max_video_kbps: Some(400.0),
            audio_kbps: 96.0,
        };
        let last = Arc::new(Mutex::new(0.0f64));
        let seen = last.clone();
        let progress: OnProgress = Arc::new(move |p| *seen.lock().unwrap() = p);
        let done = ClipState::default().export(&progress, o).unwrap_or_else(|e| panic!("{name} {format:?}: {e}"));
        let p = *last.lock().unwrap();
        (done, p)
    }

    /// Checks a video export: its size, codec, height, length and audio, then deletes it.
    fn check(done: &ClipDone, progress: f64, codec: &str, audio_tracks: usize, max_mb: f64) {
        let meta = std::fs::metadata(&done.path).expect("the clip is there");
        assert_eq!(meta.len(), done.size);
        if max_mb > 0.0 {
            assert!(done.size <= (max_mb * 1e6) as u64, "{} bytes, over {max_mb} MB", done.size);
        }
        assert!(progress > 0.5, "progress reached {progress}");
        let p = probe::probe(&done.path).expect("the clip reads back");
        let tracks: Vec<_> = p.tracks.iter().map(|t| format!("{} {}", t.kind, t.codec)).collect();
        let video: Vec<_> = p.tracks.iter().filter(|t| t.kind == "Video").collect();
        assert_eq!(video.len(), 1, "{tracks:?}");
        assert_eq!(video[0].codec, codec);
        assert_eq!(video[0].height, Some(240));
        let d = p.duration.unwrap_or(0.0);
        assert!((d - 2.0).abs() < 0.2, "{d} s long");
        let audio: Vec<_> = p.tracks.iter().filter(|t| t.kind == "Audio").collect();
        assert_eq!(audio.len(), audio_tracks, "{tracks:?}");
        assert!(audio.iter().all(|a| a.codec == "AAC"));
        let _ = std::fs::remove_file(&done.path);
    }

    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_h264_fits_the_size_and_mixes_two_tracks() {
        let (d, p) = export("charlie.mp4", Format::H264, vec![0, 1], 0.2);
        check(&d, p, "H.264 (AVC)", 1, 0.2);
    }

    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_h264_with_no_limit_and_no_sound() {
        let (d, p) = export("alpha.mp4", Format::H264, vec![], 0.0);
        check(&d, p, "H.264 (AVC)", 0, 0.0);
    }

    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_hevc_keeps_the_second_track() {
        let (d, p) = export("charlie.mp4", Format::Hevc, vec![1], 0.2);
        check(&d, p, "H.265 (HEVC)", 1, 0.2);
    }

    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_hevc_to_mkv() {
        let (d, p) = export_to("charlie.mp4", Format::Hevc, Container::Mkv, vec![0], 0.2);
        assert!(d.path.ends_with("_clip.mkv"), "{}", d.path);
        check(&d, p, "H.265 (HEVC)", 1, 0.2);
    }

    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_av1_from_matroska() {
        let (d, p) = export("steps.mkv", Format::Av1, vec![0], 0.2);
        check(&d, p, "AV1", 1, 0.2);
    }

    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_h264_from_webm() {
        let (d, p) = export("steps.webm", Format::H264, vec![], 0.2);
        check(&d, p, "H.264 (AVC)", 0, 0.2);
    }

    /// The test GIF the clip panel makes for GIF Auto: four pieces of a range joined, and one piece for a
    /// short range.
    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn ffmpeg_makes_the_test_gif() {
        for range in [(0.2, 4.0), (0.5, 1.5)] {
            let bpp = gif_probe(&media("alpha.mp4"), range, (640, 360)).expect("the test GIF");
            assert!(bpp > 0.0 && bpp < 3.0, "{bpp} bytes per pixel per frame");
        }
    }

    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_gif_fits_the_size() {
        let (d, p) = export("alpha.mp4", Format::Gif, vec![], 0.5);
        let bytes = std::fs::read(&d.path).expect("the GIF is there");
        assert!(bytes.starts_with(b"GIF89a"));
        assert!(d.size <= 500_000, "{} bytes", d.size);
        assert!(p > 0.5, "progress reached {p}");
        // the logical screen height, after the 6-byte signature and the width
        let h = u16::from_le_bytes([bytes[8], bytes[9]]);
        assert!(h > 0 && h <= 240, "{h} px high");
        let _ = std::fs::remove_file(&d.path);
    }

    /// The audio files RadPlayer plays, in test/media/formats (each 2 s, silent).
    const AUDIO_FILES: [&str; 8] = ["mp3.mp3", "aac.m4a", "flac.flac", "pcm.wav", "pcm.aiff", "vorbis.ogg", "opus.opus", "wma.wma"];

    /// A sound clip of `path` from 0.2 to 1.7 s, then checked: one audio track in `codec`, no picture,
    /// 1.5 s long, under `max_mb` (0 for no limit). Deleted after.
    fn sound(path: &str, format: Format, audio: Vec<u32>, max_mb: f64, kbps: f64, codec: &str) {
        let _turn = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let o = ClipOpts {
            path: path.into(),
            start: 0.2,
            end: 1.7,
            max_mb,
            format,
            container: Container::Mp4,
            height: None,
            fps: None,
            audio,
            src_height: 0,
            max_video_kbps: None,
            audio_kbps: kbps,
        };
        let progress: OnProgress = Arc::new(|_| {});
        let done = ClipState::default().export(&progress, o).unwrap_or_else(|e| panic!("{path} {format:?}: {e}"));
        assert!(done.path.ends_with(&format!("_clip.{}", format.ext(Container::Mp4))), "{}", done.path);
        if max_mb > 0.0 {
            assert!(done.size <= (max_mb * 1e6) as u64, "{path}: {} bytes, over {max_mb} MB", done.size);
        }
        let p = probe::probe(&done.path).unwrap_or_else(|e| panic!("{path}: the clip reads back: {e}"));
        let tracks: Vec<_> = p.tracks.iter().map(|t| format!("{} {}", t.kind, t.codec)).collect();
        assert_eq!(tracks, [format!("Audio {codec}")], "{path}");
        let d = p.duration.unwrap_or(0.0);
        assert!((d - 1.5).abs() < 0.2, "{path}: {d} s long");
        let _ = std::fs::remove_file(&done.path);
    }

    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_m4a_from_each_audio_format() {
        for f in AUDIO_FILES {
            sound(&media(&format!("formats/{f}")), Format::M4a, vec![0], 0.0, 192.0, "AAC");
        }
    }

    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_mp3_from_each_audio_format() {
        for f in AUDIO_FILES {
            sound(&media(&format!("formats/{f}")), Format::Mp3, vec![0], 0.0, 192.0, "MP3");
        }
    }

    /// A video's sound alone: its two tracks mixed into one, and one track at a bitrate that fits a
    /// max size.
    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_a_videos_sound_alone() {
        sound(&media("charlie.mp4"), Format::M4a, vec![0, 1], 0.0, 192.0, "AAC");
        sound(&media("charlie.mp4"), Format::Mp3, vec![1], 0.05, 128.0, "MP3");
        sound(&media("formats/opus.mkv"), Format::Mp3, vec![0], 0.0, 192.0, "MP3");
    }
}
