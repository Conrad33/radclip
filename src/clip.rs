//! Clip export: runs the bundled ffmpeg to cut, scale and re-encode a range of a video so the
//! result fits under a target size.
//!
//! The ffmpeg arguments are built by the plain functions at the bottom, which the tests check.

use crate::logic::clip as lc;
use crate::{encoders, process};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Told how far an export is.
pub type OnProgress = Arc<dyn Fn(Progress) + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Progress {
    /// how far along the whole export is, 0 to 1
    Bar(f64),
    /// Auto picked this resolution and is now exporting the clip at it
    Picked(u32),
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    H264,
    Hevc,
    Av1,
    Gif,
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

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ClipOpts {
    pub path: String,
    pub start: f64,
    pub end: f64,
    pub max_mb: f64,
    pub format: Format,
    /// Output height; None keeps the source height.
    pub height: Option<u32>,
    /// Output frame rate; None keeps the source rate.
    pub fps: Option<f64>,
    /// Audio streams to keep, by position among the file's audio streams.
    pub audio: Vec<u32>,
    pub src_height: u32,
    /// Upper limit for the video bitrate, so short clips aren't encoded far above the source's quality.
    pub max_video_kbps: Option<f64>,
    /// AAC bitrate for the (mixed) audio: 128, or 96 when the size limit is tight.
    #[serde(default = "default_audio_kbps")]
    pub audio_kbps: f64,
    /// Sizes and frame rates to sample and score with VMAF before exporting at the best, each with its
    /// bitrate cap; empty to export once with `height` and `fps`.
    #[serde(default)]
    pub picks: Vec<(u32, f64, Option<f64>)>,
    /// the source's frame rate, which an export is brought back to for scoring
    #[serde(default)]
    pub src_fps: f64,
}
fn default_audio_kbps() -> f64 {
    128.0
}

impl ClipOpts {
    fn out_height(&self) -> u32 {
        self.height.unwrap_or(self.src_height)
    }
}

#[derive(Serialize, Clone)]
pub struct ClipDone {
    pub path: String,
    pub size: u64,
    /// the size and frame rate Auto picked by VMAF, and its samples' score
    pub picked: Option<(u32, f64, f64)>,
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
    std::env::temp_dir().join("RadClip Clips")
}

/// Removes finished clips older than a day from the temp folder.
fn clean_clip_dir() {
    let Ok(rd) = std::fs::read_dir(clip_dir()) else { return };
    let day = std::time::Duration::from_hours(24);
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > day);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// `<name>_clip.mp4` in the clip folder, numbered if that name is taken.
fn output_path(src: &Path, ext: &str) -> PathBuf {
    let dir = clip_dir();
    let _ = std::fs::create_dir_all(&dir);
    let stem = src.file_stem().map_or_else(|| "clip".into(), |s| s.to_string_lossy().into_owned());
    let mut p = dir.join(format!("{stem}_clip.{ext}"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{stem}_clip ({n}).{ext}"));
        n += 1;
    }
    p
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
                app(Progress::Bar(v));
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
        *self.bar.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Bar::default();
        let ext = if o.format == Format::Gif { "gif" } else { "mp4" };
        let out = output_path(Path::new(&o.path), ext);
        let part = out.with_extension(format!("{ext}.part"));

        let result = if o.format == Format::Gif {
            self.export_gif(app, &o, dur, target, &part).map(|()| None)
        } else if o.picks.is_empty() {
            self.export_video(app, &o, dur, target, &part, 3).map(|()| None)
        } else {
            self.export_auto(app, &o, dur, target, &part).map(Some)
        };
        match result {
            Ok(picked) => {
                std::fs::rename(&part, &out).map_err(|e| e.to_string())?;
                let size = std::fs::metadata(&out).map_or(0, |m| m.len());
                Ok(ClipDone { path: out.to_string_lossy().into_owned(), size, picked })
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                Err(e)
            }
        }
    }

    /// Video export. With a size limit the first try is made to fit: two-pass on the CPU encoders (the
    /// first pass measures the clip, so the second spends bits where they're needed and lands on the size),
    /// and on a graphics card a peak cap equal to the average. A smaller retry stays only as a safety net.
    /// With no limit, it encodes at about the recording's own bitrate (`max_video_kbps`). `tries` is how
    /// many tries it may make.
    fn export_video(&self, app: &OnProgress, o: &ClipOpts, dur: f64, target: u64, part: &Path, tries: u32) -> Result<(), String> {
        let hw = encoders::detect().hw(o.format).map(str::to_owned);
        let limited = target > 0;
        let mut kbps = start_video_kbps(o, dur, target);
        let dir = clip_dir();
        for attempt in 1..=tries {
            self.next_try(limited && attempt < tries);
            let b = kbps.round() as u64;
            if let Some(name) = hw.as_deref() {
                let a = [input_args(o, dur, true), hw_encoder_args(name, b, limited), output_args(o, part)].concat();
                self.run(app, a, &Pass::whole(dur))?;
            } else if limited && matches!(o.format, Format::H264 | Format::Hevc) {
                let p1 = [input_args(o, dur, false), two_pass_args(o.format, b, 1), sv(&["-f", "null", NULL_DEVICE])].concat();
                let res = self.run(app, p1, &Pass { span: (0.0, 0.35), cwd: Some(&dir), ..Pass::whole(dur) }).and_then(|()| {
                    let p2 = [input_args(o, dur, true), two_pass_args(o.format, b, 2), output_args(o, part)].concat();
                    self.run(app, p2, &Pass { span: (0.35, 1.0), cwd: Some(&dir), ..Pass::whole(dur) })
                });
                // the stats files go whether it finished, failed or was cancelled
                for f in TWO_PASS_FILES {
                    let _ = std::fs::remove_file(dir.join(f));
                }
                res?;
            } else {
                let a = [input_args(o, dur, true), cpu_encoder_args(o.format, b), output_args(o, part)].concat();
                self.run(app, a, &Pass::whole(dur))?;
            }
            let size = std::fs::metadata(part).map_or(0, |m| m.len());
            // over the limit after the last try: keep it (the app shows how much over)
            if !limited || size <= target || attempt == tries || kbps <= MIN_KBPS {
                return Ok(());
            }
            kbps = retry_kbps(kbps, target, size);
        }
        Ok(())
    }

    /// Auto with a max size: encodes samples of the clip at each size and frame rate in `picks`, largest
    /// first, with the export's own settings and bitrate, and scores them against the original with VMAF.
    /// It stops once a size scores lower than the one before, as smaller ones only score lower from there,
    /// then exports the whole clip once at the size that scored highest. Returns that size, its frame rate
    /// and its samples' score.
    fn export_auto(&self, app: &OnProgress, o: &ClipOpts, dur: f64, target: u64, part: &Path) -> Result<(u32, f64, f64), String> {
        let spans = lc::sample_spans(dur, sample_bytes(o, dur).as_deref());
        let total: f64 = spans.iter().map(|s| s.1).sum();
        let at = |&(h, f, cap): &(u32, f64, Option<f64>)| ClipOpts {
            height: (h < o.src_height).then_some(h),
            fps: ((f - o.src_fps).abs() > 0.01).then_some(f),
            max_video_kbps: cap,
            picks: vec![],
            ..o.clone()
        };
        // how long testing takes can't be known ahead, so it reports no progress: the app shows a bar
        // that moves without a percentage, then the export's own
        let quiet: OnProgress = Arc::new(|_| {});
        let mut best: Option<(f64, usize)> = None;
        for (k, pick) in o.picks.iter().enumerate() {
            let mut sum = 0.0;
            for (j, &(s, d)) in spans.iter().enumerate() {
                // a sample at the same bitrate as the whole clip
                let c = ClipOpts { start: o.start + s, end: o.start + s + d, max_mb: o.max_mb * d / dur, ..at(pick) };
                let file = part.with_extension(format!("sample{j}.part"));
                let r = self
                    .export_video(&quiet, &c, d, (target as f64 * d / dur) as u64, &file, 1)
                    .and_then(|()| self.vmaf(&quiet, &c, d, &file));
                let _ = std::fs::remove_file(&file);
                sum += r? * d;
            }
            let score = sum / total;
            match best {
                Some((b, _)) if score < b => break,
                _ => best = Some((score, k)),
            }
        }
        let (score, k) = best.ok_or("Nothing to export")?;
        let (h, f, _) = o.picks[k];
        app(Progress::Picked(h));
        self.set_bar(Bar::default());
        self.export_video(app, &at(&o.picks[k]), dur, target, part, 3)?;
        Ok((h, f, score))
    }

    /// VMAF's score (0 to 100) for an export of the clip, against the original.
    fn vmaf(&self, app: &OnProgress, o: &ClipOpts, dur: f64, export: &Path) -> Result<f64, String> {
        let dir = clip_dir();
        let log = format!("vmaf-{}.json", std::process::id());
        let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
        let r = self.run(app, vmaf_args(o, dur, export, &log, threads), &Pass { cwd: Some(&dir), ..Pass::whole(dur) });
        let text = std::fs::read_to_string(dir.join(&log));
        let _ = std::fs::remove_file(dir.join(&log));
        r?;
        text.ok().as_deref().and_then(vmaf_mean).ok_or_else(|| "Couldn't read the quality score".into())
    }

    fn set_bar(&self, b: Bar) {
        *self.bar.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = b;
    }

    /// A GIF at `height` and `fps`. With a max size, a GIF that came out over is made again smaller, at
    /// the same frame rate.
    fn export_gif(&self, app: &OnProgress, o: &ClipOpts, dur: f64, target: u64, part: &Path) -> Result<(), String> {
        let mut h = o.height.unwrap_or(o.src_height).max(64);
        let fps = o.fps.unwrap_or(20.0).max(4.0);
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

#[cfg(windows)]
const NULL_DEVICE: &str = "NUL";
#[cfg(not(windows))]
const NULL_DEVICE: &str = "/dev/null";

/// The stats files x264 and x265 leave in the working folder during a two-pass encode.
const TWO_PASS_FILES: [&str; 6] =
    ["fp2pass-0.log", "fp2pass-0.log.mbtree", "fp2pass-0.log.temp", "fp2pass.log", "fp2pass.log.cutree", "fp2pass.log.temp"];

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

/// Everything before the video encoder: input, stream selection, the audio mix and video filters.
fn input_args(o: &ClipOpts, dur: f64, with_audio: bool) -> Vec<String> {
    let mut a = base_args(o, dur);
    a.extend(sv(&["-map", "0:v:0"]));
    match (with_audio, o.audio.as_slice()) {
        (false, _) | (_, []) => a.push("-an".into()),
        (true, [one]) => a.extend(["-map".into(), format!("0:a:{one}")]),
        (true, many) => {
            let ins = many.iter().fold(String::new(), |mut s, i| {
                let _ = write!(s, "[0:a:{i}]");
                s
            });
            a.extend([
                "-filter_complex".into(),
                format!("{ins}amix=inputs={}:normalize=0:dropout_transition=0[aout]", many.len()),
                "-map".into(),
                "[aout]".into(),
            ]);
        }
    }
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

/// Scores an export against the same stretch of the original with VMAF's default model (vmaf_v0.6.1,
/// made for a 1080p TV at three times its height). As Netflix does to compare sizes, both are scaled to
/// the original's height (bicubic) first, at most 1080p, the size the model was made for, and the export
/// is brought back to the original's frame rate by repeating frames, so a smaller size or lower frame
/// rate counts against it as it would on screen.
fn vmaf_args(o: &ClipOpts, dur: f64, export: &Path, log: &str, threads: usize) -> Vec<String> {
    let mut a = sv(&["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-progress", "pipe:1", "-stats_period", "0.25", "-nostats"]);
    a.extend(["-i".into(), export.to_string_lossy().into_owned()]);
    a.extend(["-ss".into(), fmt_t(o.start), "-t".into(), fmt_t(dur), "-i".into(), o.path.clone()]);
    let h = o.src_height.min(1080);
    let fps = if o.src_fps > 0.0 { format!(",fps={}", o.src_fps) } else { String::new() };
    // the export is scaled to the original's exact size: from 854×480, -2 would give 1922 wide, not 1920
    let graph = [
        format!("[1:v]setpts=PTS-STARTPTS,scale=-2:{h}:flags=bicubic,format=yuv420p,split[r0][r]"),
        format!("[0:v]setpts=PTS-STARTPTS{fps}[d0]"),
        "[d0][r0]scale=rw:rh:flags=bicubic,format=yuv420p[d]".into(),
        format!("[d][r]libvmaf=log_fmt=json:log_path={log}:n_threads={threads}"),
    ];
    a.extend(["-lavfi".into(), graph.join(";"), "-an".into()]);
    a.extend(sv(&["-f", "null", NULL_DEVICE]));
    a
}

/// The mean VMAF score from libvmaf's JSON log.
fn vmaf_mean(json: &str) -> Option<f64> {
    serde_json::from_str::<serde_json::Value>(json).ok()?["pooled_metrics"]["vmaf"]["mean"].as_f64()
}

/// Everything after the video encoder: the HEVC tag Apple's players need, the audio and the MP4 file.
fn output_args(o: &ClipOpts, part: &Path) -> Vec<String> {
    let mut a = vec![];
    if o.format == Format::Hevc {
        a.extend(sv(&["-tag:v", "hvc1"]));
    }
    if !o.audio.is_empty() {
        a.extend(sv(&["-c:a", "aac", "-b:a", &format!("{}k", o.audio_kbps.round() as u64)]));
    }
    a.extend(sv(&["-movflags", "+faststart", "-f", "mp4"]));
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
        Format::H264 | Format::Gif => sv(&["-c:v", "libx264", "-preset", "medium", "-b:v", &b, "-maxrate", &k(1.5), "-bufsize", &k(2.0)]),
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
        format!(
            "[0:v:0]fps={fps},scale=-2:{h}:flags=lanczos,split=3[a][b][c];[a]palettegen=max_colors=256:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle[out];[c]showinfo,nullsink"
        ),
    ]);
    a.extend(sv(&["-map", "[out]", "-an", "-loop", "0", "-f", "gif"]));
    a.push(part.to_string_lossy().into_owned());
    a
}

/// GIF height for the next try after one came out at `size` bytes against `target`, or None when it's
/// already the smallest. GIF size grows with the square of the height.
fn gif_next(h: u32, size: u64, target: u64) -> Option<u32> {
    let next = ((f64::from(h) * (target as f64 / size as f64 * 0.92).sqrt()) as u32 / 2 * 2).max(64);
    (h > 64).then_some(next)
}

/// Bytes of video the original spends on each 2 seconds of the clip, read from its packets without
/// decoding them. None when the file can't be read.
fn sample_bytes(o: &ClipOpts, dur: f64) -> Option<Vec<u64>> {
    let mut input = crate::av::Input::open(&o.path).ok()?;
    let (v, base, origin) = (input.video, input.base(input.video), input.origin);
    let mut bytes = vec![0u64; (dur / lc::SAMPLE_S).ceil() as usize];
    input.seek(o.start);
    while let Some(p) = input.read() {
        if p.stream() != v {
            continue;
        }
        let Some(ts) = p.ts() else { continue };
        let t = ts as f64 * base - origin - o.start;
        if t >= dur {
            break;
        }
        if t >= 0.0 {
            let k = ((t / lc::SAMPLE_S) as usize).min(bytes.len() - 1);
            bytes[k] += p.size() as u64;
        }
    }
    Some(bytes)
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
            height: None,
            fps: None,
            audio: vec![0],
            src_height: 1080,
            max_video_kbps: None,
            audio_kbps: 128.0,
            picks: vec![],
            src_fps: 60.0,
        }
    }

    fn joined(a: &[String]) -> String {
        a.join(" ")
    }

    #[test]
    fn vmaf_scores_the_export_against_the_same_stretch_of_the_original() {
        let a = joined(&vmaf_args(&opts(), 20.0, Path::new(r"C:\T\c.mp4.1.part"), "vmaf-1.json", 8));
        assert!(a.starts_with(r"-hide_banner") && a.contains(r"-i C:\T\c.mp4.1.part -ss 10.000 -t 20.000 -i D:\Videos\match.mkv"), "{a}");
        assert!(a.contains("[1:v]setpts=PTS-STARTPTS,scale=-2:1080:flags=bicubic,format=yuv420p,split[r0][r]"), "{a}");
        assert!(a.contains("[0:v]setpts=PTS-STARTPTS,fps=60[d0];[d0][r0]scale=rw:rh:flags=bicubic,format=yuv420p[d]"), "{a}");
        assert!(a.contains("[d][r]libvmaf=log_fmt=json:log_path=vmaf-1.json:n_threads=8 -an -f null"), "{a}");
        let log = r#"{"version": "3.2.1", "pooled_metrics": {"vmaf": {"min": 80.1, "max": 99.0, "mean": 93.25}}}"#;
        assert_eq!(vmaf_mean(log), Some(93.25));
        assert_eq!(vmaf_mean("{}"), None);
        // scored at 1080p at most, the size VMAF's model was made for
        let a = joined(&vmaf_args(&ClipOpts { src_height: 2160, ..opts() }, 20.0, Path::new("c"), "v.json", 8));
        assert!(a.contains("scale=-2:1080:flags=bicubic") && !a.contains("2160"), "{a}");
    }

    #[test]
    fn options_parse_from_the_pages_json() {
        let o: ClipOpts = serde_json::from_value(serde_json::json!({
            "path": "a.mp4", "start": 1.5, "end": 4.0, "maxMb": 8, "format": "hevc", "height": 720, "fps": null,
            "audio": [0, 1], "srcHeight": 1080, "maxVideoKbps": 9000
        }))
        .unwrap();
        assert_eq!(o.format, Format::Hevc);
        assert_eq!(o.height, Some(720));
        assert!((o.audio_kbps - 128.0).abs() < f64::EPSILON);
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
mod exports {
    use super::*;
    use crate::probe;

    /// exports share the clip folder's names and two-pass stats files, so they take turns
    static ONE: Mutex<()> = Mutex::new(());

    fn media(name: &str) -> String {
        format!("{}/test/media/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    /// Two seconds of `name` in `format` at 240 px high, under `max_mb` (0 for no limit).
    fn export(name: &str, format: Format, audio: Vec<u32>, max_mb: f64) -> (ClipDone, f64) {
        let _turn = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let o = ClipOpts {
            path: media(name),
            start: 0.5,
            end: 2.5,
            max_mb,
            format,
            height: Some(240),
            fps: Some(15.0),
            audio,
            src_height: 360,
            max_video_kbps: Some(400.0),
            audio_kbps: 96.0,
            picks: vec![],
            src_fps: 30.0,
        };
        let last = Arc::new(Mutex::new(0.0f64));
        let seen = last.clone();
        let progress: OnProgress = Arc::new(move |p| {
            if let Progress::Bar(p) = p {
                *seen.lock().unwrap() = p;
            }
        });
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

    /// Auto with a max size: options for a clip of the test video at its own size and half of it.
    fn auto_opts(path: String, start: f64, end: f64, max_mb: f64) -> ClipOpts {
        let p = probe::probe(&path).expect("the clip reads");
        let v = p.tracks.iter().find(|t| t.kind == "Video").expect("a video track");
        let (h, fps) = (u32::try_from(v.height.expect("a height")).expect("a sane height"), v.fps.expect("a frame rate"));
        ClipOpts {
            path,
            start,
            end,
            max_mb,
            format: Format::H264,
            height: None,
            fps: None,
            audio: vec![],
            src_height: h,
            max_video_kbps: None,
            audio_kbps: 128.0,
            picks: vec![(h, fps, None), (h / 2 / 2 * 2, fps, None)],
            src_fps: fps,
        }
    }

    /// Runs an export, with what it reported.
    fn run_export(o: ClipOpts) -> (ClipDone, Vec<Progress>) {
        let seen = Arc::new(Mutex::new(vec![]));
        let s2 = seen.clone();
        let progress: OnProgress = Arc::new(move |p| s2.lock().unwrap().push(p));
        let done = ClipState::default().export(&progress, o).unwrap_or_else(|e| panic!("{e}"));
        let seen = seen.lock().unwrap().clone();
        (done, seen)
    }

    /// Auto with a max size: samples at each size are scored, the clip is exported once at the best,
    /// and no sample files are left.
    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_auto_exports_at_the_size_its_samples_score_highest() {
        let _turn = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let o = auto_opts(media("alpha.mp4"), 0.5, 2.5, 0.2);
        let (done, seen) = run_export(o.clone());
        let (ph, pf, score) = done.picked.expect("a size was picked");
        assert!(o.picks.iter().any(|(h, f, _)| (*h, *f) == (ph, pf)), "{ph}p {pf}");
        assert!((0.0..=100.0).contains(&score) && score > 20.0, "VMAF {score}");
        // no progress while testing, then the size it picked, then the export's own bar
        assert_eq!(seen.first(), Some(&Progress::Picked(ph)), "{seen:?}");
        assert!(seen.iter().any(|p| matches!(p, Progress::Bar(b) if *b > 0.5)), "{seen:?}");
        let out = probe::probe(&done.path).expect("the clip reads back");
        assert_eq!(out.tracks.iter().find(|t| t.kind == "Video").and_then(|t| t.height), Some(u64::from(ph)));
        let d = out.duration.unwrap_or(0.0);
        assert!((d - 2.0).abs() < 0.2, "{d} s long");
        assert!(done.size <= 200_000, "{} bytes", done.size);
        let left: Vec<_> = std::fs::read_dir(clip_dir())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| Path::new(n).extension().is_some_and(|e| e.eq_ignore_ascii_case("part")) || n.starts_with("vmaf-"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_file(&done.path);
    }

    /// A size whose width doesn't scale back exactly is still scored: 1080p at 480 is 854 wide, which
    /// scales back to 1922, not 1920.
    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn export_vmaf_scores_a_size_whose_width_rounds() {
        let _turn = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let o = auto_opts(media("magenta.mp4"), 0.0, 1.0, 0.2);
        assert_eq!(o.src_height, 1080, "the test needs a 1920×1080 clip");
        let c = ClipOpts { height: Some(480), picks: vec![], ..o };
        let _ = std::fs::create_dir_all(clip_dir());
        let file = clip_dir().join("rounds.mp4.part");
        let (st, quiet): (ClipState, OnProgress) = (ClipState::default(), Arc::new(|_| {}));
        st.export_video(&quiet, &c, 1.0, 0, &file, 1).expect("exports");
        let score = st.vmaf(&quiet, &c, 1.0, &file);
        let _ = std::fs::remove_file(&file);
        let score = score.expect("scores");
        assert!((0.0..=100.0).contains(&score), "VMAF {score}");
    }

    /// Checks Auto's samples against exporting and scoring the whole clip at every size: the size the
    /// samples pick scores within 2 VMAF points of the best one on the whole clip. Run by hand, on a
    /// 12-second test pattern so there are three samples.
    #[test]
    #[ignore = "runs ffmpeg.exe for a few minutes"]
    fn auto_samples_pick_about_what_scoring_the_whole_clip_would() {
        let _turn = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = std::fs::create_dir_all(clip_dir());
        let src = clip_dir().join("pattern.mp4");
        let made = process::ffmpeg()
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=30:duration=12"])
            .args(["-c:v", "libx264", "-crf", "16"])
            .arg(&src)
            .status()
            .expect("ffmpeg runs");
        assert!(made.success());
        let o = auto_opts(src.to_string_lossy().into_owned(), 0.0, 12.0, 0.3);
        let picks = vec![(720, 30.0, None), (480, 30.0, None), (360, 30.0, None)];
        let o = ClipOpts { picks: picks.clone(), ..o };
        let (done, _) = run_export(o.clone());
        let (ph, ..) = done.picked.expect("a size was picked");
        let _ = std::fs::remove_file(&done.path);
        // the whole clip at each size
        let st = ClipState::default();
        let quiet: OnProgress = Arc::new(|_| {});
        let full: Vec<(u32, f64)> = picks
            .iter()
            .map(|&(h, _, cap)| {
                let c = ClipOpts { height: (h < 720).then_some(h), fps: None, max_video_kbps: cap, picks: vec![], ..o.clone() };
                let file = clip_dir().join(format!("whole{h}.mp4.part"));
                st.export_video(&quiet, &c, 12.0, 300_000, &file, 3).expect("exports");
                let v = st.vmaf(&quiet, &c, 12.0, &file).expect("scores");
                let _ = std::fs::remove_file(&file);
                (h, v)
            })
            .collect();
        let _ = std::fs::remove_file(&src);
        let best = full.iter().map(|x| x.1).fold(0.0, f64::max);
        let got = full.iter().find(|x| x.0 == ph).expect("a picked size").1;
        println!("samples picked {ph}p; whole clip scores {full:?}");
        assert!(got >= best - 2.0, "samples picked {ph}p at {got}, best {best}: {full:?}");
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
}
