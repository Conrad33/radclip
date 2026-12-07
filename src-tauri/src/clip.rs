//! Clip export: runs the bundled ffmpeg to cut, scale and re-encode a range
//! of a video so the result fits under a target size.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter};

#[derive(Default)]
pub struct ClipState {
    child: Mutex<Option<Child>>,
    cancelled: AtomicBool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipOpts {
    pub path: String,
    pub start: f64,
    pub end: f64,
    pub max_mb: f64,
    /// "h264" | "hevc" | "av1" | "gif"
    pub format: String,
    /// Output height; None keeps the source height.
    pub height: Option<u32>,
    /// Output frame rate; None keeps the source rate.
    pub fps: Option<f64>,
    /// Audio streams to keep, by position among the file's audio streams.
    pub audio: Vec<u32>,
    pub src_height: u32,
    /// Upper limit for the video bitrate, so short clips aren't encoded far above the source's quality.
    pub max_video_kbps: Option<f64>,
    /// The user picked the GIF frame rate, so fitting the size only lowers the resolution.
    #[serde(default)]
    pub fps_locked: bool,
    /// AAC bitrate for the (mixed) audio: 128, or 96 when the size limit is tight.
    #[serde(default = "default_audio_kbps")]
    pub audio_kbps: f64,
}
fn default_audio_kbps() -> f64 {
    128.0
}

#[derive(Serialize, Clone)]
pub struct ClipDone {
    pub path: String,
    pub size: u64,
}

/// One graphics-card encoder's startup test.
#[derive(Serialize, Clone)]
pub struct EncTest {
    pub name: String,
    pub vendor: String,
    /// "ok", "absent" (no card or driver of this make), "unsupported" (the card can't encode this
    /// format) or "failed" (the card is there but the encoder didn't work)
    pub status: String,
    /// ffmpeg's message when it didn't work
    pub error: Option<String>,
}

/// Where one format gets encoded.
#[derive(Serialize, Clone, Default)]
pub struct FormatEnc {
    /// the graphics-card encoder used, None for the CPU
    pub hw: Option<String>,
    /// "NVIDIA" or "AMD" when `hw` is set
    pub vendor: Option<String>,
    /// why it's on the CPU: "none" (no compatible card), "unsupported" or "failed"
    pub reason: Option<String>,
    /// the make of the card that failed, and its message
    pub failed_vendor: Option<String>,
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Default)]
pub struct Encoders {
    pub ffmpeg: bool,
    pub version: Option<String>,
    pub h264: FormatEnc,
    pub hevc: FormatEnc,
    pub av1: FormatEnc,
    pub tests: Vec<EncTest>,
}

#[derive(Serialize, Clone)]
struct Progress {
    pct: f64,
    attempt: u32,
}

fn ffmpeg_path() -> PathBuf {
    let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let local = dir.join(exe);
    if local.exists() {
        local
    } else {
        PathBuf::from(exe)
    }
}

fn command() -> Command {
    let mut c = Command::new(ffmpeg_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

/// ffmpeg processes are put in a job that Windows closes when the app exits, however it exits,
/// so a thumbnail or export run can never outlive the app and lock ffmpeg.exe during an update.
#[cfg(windows)]
fn track(child: &std::process::Child) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    static JOB: OnceLock<usize> = OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if h.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(h, JobObjectExtendedLimitInformation, (&raw const info).cast(), std::mem::size_of_val(&info) as u32);
        h as usize
    });
    if job != 0 {
        unsafe {
            AssignProcessToJobObject(job as _, child.as_raw_handle().cast());
        }
    }
}
#[cfg(not(windows))]
fn track(_: &std::process::Child) {}

/// Run ffmpeg to completion and report success.
fn run(c: &mut Command) -> bool {
    match c.spawn() {
        Ok(mut child) => {
            track(&child);
            child.wait().is_ok_and(|s| s.success())
        }
        Err(_) => false,
    }
}

static ENCODERS: OnceLock<Encoders> = OnceLock::new();

fn output(args: &[&str]) -> Option<std::process::Output> {
    let mut c = command();
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = c.spawn().ok()?;
    track(&child);
    child.wait_with_output().ok()
}

/// What a failed test's ffmpeg output means. The "absent" messages are the ones ffmpeg prints when
/// the driver files of that make aren't installed; "unsupported" when the card is there but can't
/// encode the format (NVIDIA RTX 30 and AV1, AMD RX 6000 and AV1).
fn classify(stderr: &str) -> &'static str {
    const ABSENT: [&str; 4] =
        ["Cannot load nvcuda.dll", "Cannot load nvEncodeAPI", "No CUDA capable devices found", "amfrt64.dll failed to open"];
    const UNSUPPORTED: [&str; 2] = ["Codec not supported", "CreateComponent("];
    if ABSENT.iter().any(|m| stderr.contains(m)) {
        "absent"
    } else if UNSUPPORTED.iter().any(|m| stderr.contains(m)) {
        "unsupported"
    } else {
        "failed"
    }
}

/// The encoder's own first message (lines tagged "[name @ 0x...]"), else ffmpeg's last line.
fn encoder_message(name: &str, stderr: &str) -> Option<String> {
    let tag = format!("[{name} @");
    let own = stderr.lines().find_map(|l| {
        let i = l.find(&tag)?;
        let rest = &l[i..];
        rest.find("] ").map(|j| rest[j + 2..].trim().to_string())
    });
    own.or_else(|| stderr.lines().map(str::trim).rfind(|l| !l.is_empty()).map(String::from)).map(|m| m.chars().take(200).collect())
}

/// A one-frame test encode. The frame comes from a filter, not a lavfi input: an input would need
/// the `wrapped_avframe` decoder, which the trimmed ffmpeg doesn't include, and the test would always fail.
fn try_encoder(name: &str, vendor: &str) -> EncTest {
    let o = output(&[
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "warning",
        "-filter_complex",
        "color=c=black:s=256x144:d=0.1",
        "-frames:v",
        "1",
        "-c:v",
        name,
        "-f",
        "null",
        "-",
    ]);
    let ok = o.as_ref().is_some_and(|o| o.status.success());
    let stderr = o.map_or_default(|o| String::from_utf8_lossy(&o.stderr).into_owned());
    EncTest {
        name: name.into(),
        vendor: vendor.into(),
        status: if ok { "ok".into() } else { classify(&stderr).into() },
        error: if ok { None } else { encoder_message(name, &stderr) },
    }
}

/// NVIDIA first (the tested one), then AMD; the first that works is used. When none does, a card that
/// is there but failed says more than one that can't do the format, which says more than no card.
fn choose(tests: &[&EncTest]) -> FormatEnc {
    if let Some(t) = tests.iter().find(|t| t.status == "ok") {
        return FormatEnc { hw: Some(t.name.clone()), vendor: Some(t.vendor.clone()), ..Default::default() };
    }
    if let Some(t) = tests.iter().find(|t| t.status == "failed") {
        return FormatEnc {
            reason: Some("failed".into()),
            failed_vendor: Some(t.vendor.clone()),
            error: t.error.clone(),
            ..Default::default()
        };
    }
    let reason = if tests.iter().any(|t| t.status == "unsupported") { "unsupported" } else { "none" };
    FormatEnc { reason: Some(reason.into()), ..Default::default() }
}

/// Every graphics-card encoder tested at startup, in order of preference within each format.
const HW_ENCODERS: [(&str, &str); 6] = [
    ("h264_nvenc", "NVIDIA"),
    ("hevc_nvenc", "NVIDIA"),
    ("av1_nvenc", "NVIDIA"),
    ("h264_amf", "AMD"),
    ("hevc_amf", "AMD"),
    ("av1_amf", "AMD"),
];

pub fn encoders() -> Encoders {
    ENCODERS
        .get_or_init(|| {
            let version = output(&["-hide_banner", "-version"]).filter(|o| o.status.success()).map(|o| {
                let t = String::from_utf8_lossy(&o.stdout).to_string();
                t.split_whitespace().nth(2).map_or_default(|v| v.trim_start_matches('n').to_string())
            });
            if version.is_none() {
                return Encoders::default();
            }
            let tests: Vec<EncTest> = std::thread::scope(|s| {
                let hs: Vec<_> = HW_ENCODERS.iter().map(|(n, v)| s.spawn(move || try_encoder(n, v))).collect();
                hs.into_iter().map(|h| h.join().unwrap()).collect()
            });
            let pick = |f: &str| choose(&tests.iter().filter(|t| t.name.starts_with(f)).collect::<Vec<_>>());
            Encoders { ffmpeg: true, version, h264: pick("h264_"), hevc: pick("hevc_"), av1: pick("av1_"), tests: tests.clone() }
        })
        .clone()
}

fn clip_dir() -> PathBuf {
    std::env::temp_dir().join("RadClip Clips")
}

/// Removes finished clips older than a day from the temp folder.
fn clean_clip_dir() {
    let Ok(rd) = std::fs::read_dir(clip_dir()) else {
        return;
    };
    let day = std::time::Duration::from_hours(24);
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > day);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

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

/// One ffmpeg run of an export, and where it sits on the progress bar.
#[derive(Clone, Copy)]
struct Pass<'a> {
    dur: f64,
    attempt: u32,
    gif: bool,
    /// the part of the bar this pass fills (two-pass exports use 0-35% and 35-100%)
    span: (f64, f64),
    /// working folder, where two-pass encoders keep their stats file
    cwd: Option<&'a Path>,
}

impl Pass<'_> {
    /// A single pass that fills the whole bar.
    fn whole(dur: f64, attempt: u32) -> Self {
        Pass { dur, attempt, gif: false, span: (0.0, 1.0), cwd: None }
    }
}

fn fmt_t(t: f64) -> String {
    format!("{:.3}", t.max(0.0))
}

impl ClipState {
    /// Run one ffmpeg pass, reporting progress. For a GIF, ffmpeg first reads the whole clip to build the
    /// palette and only then writes frames, so per-frame log lines from a `showinfo` branch report that
    /// first phase (0-60%) and the output time reports the writing phase (60-100%).
    fn run(&self, app: &AppHandle, mut args: Vec<String>, pass: &Pass) -> Result<(), String> {
        let Pass { dur, attempt, gif, span, cwd } = *pass;
        if self.cancelled.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        // start every pass from the beginning of its part of the bar
        let _ = app.emit("clip-progress", Progress { pct: span.0, attempt });
        if gif {
            if let Some(i) = args.iter().position(|a| a == "error") {
                args[i] = "info".into();
            }
        }
        let best = std::sync::Arc::new(Mutex::new(0.0f64));
        let report = {
            let app = app.clone();
            let best = best.clone();
            move |pct: f64| {
                let pct = span.0 + (span.1 - span.0) * pct;
                let mut b = best.lock().unwrap();
                if pct > *b + 0.004 {
                    *b = pct;
                    let _ = app.emit("clip-progress", Progress { pct, attempt });
                }
            }
        };
        let mut cmd = command();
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
        track(&child);
        let stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        *self.child.lock().unwrap() = Some(child);

        let err_report = report.clone();
        let err_reader = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(e) = stderr.take() {
                for line in BufReader::new(e).lines().map_while(Result::ok) {
                    if gif {
                        if line.contains("Parsed_showinfo") {
                            if let Some(t) =
                                line.split("pts_time:").nth(1).and_then(|x| x.split_whitespace().next()).and_then(|x| x.parse::<f64>().ok())
                            {
                                err_report(0.6 * (t / dur).clamp(0.0, 1.0));
                            }
                            continue;
                        }
                        if line.starts_with(' ')
                            || line.starts_with("Input #")
                            || line.starts_with("Output #")
                            || line.starts_with("Stream mapping")
                            || line.starts_with("Press [q]")
                        {
                            continue;
                        }
                    }
                    s.push_str(&line);
                    s.push('\n');
                }
            }
            s
        });
        if let Some(out) = stdout {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(v) = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms=")) {
                    if let Ok(us) = v.trim().parse::<f64>() {
                        let pct = (us / 1e6 / dur).clamp(0.0, 1.0);
                        if !gif {
                            report(pct);
                        } else if pct > 0.0 {
                            report(0.6 + 0.4 * pct);
                        }
                    }
                }
            }
        }
        let status = {
            let mut guard = self.child.lock().unwrap();
            let r = guard.as_mut().map(std::process::Child::wait);
            *guard = None;
            r
        };
        let errtext = err_reader.join().unwrap_or_default();
        if self.cancelled.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        match status {
            Some(Ok(s)) if s.success() => Ok(()),
            _ => {
                let last: Vec<&str> = errtext.lines().filter(|l| !l.trim().is_empty()).collect();
                let tail = last.iter().rev().take(3).rev().copied().collect::<Vec<_>>().join(" ");
                Err(if tail.is_empty() { "ffmpeg failed".into() } else { tail })
            }
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(c) = self.child.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }

    pub fn export(&self, app: &AppHandle, o: ClipOpts) -> Result<ClipDone, String> {
        self.cancelled.store(false, Ordering::SeqCst);
        let src = PathBuf::from(&o.path);
        let dur = o.end - o.start;
        if dur <= 0.05 {
            return Err("The selection is too short".into());
        }
        // 0 means no size limit
        let target = if o.max_mb > 0.0 { (o.max_mb * 1_000_000.0) as u64 } else { 0 };
        clean_clip_dir();
        let gif = o.format == "gif";
        let out = output_path(&src, if gif { "gif" } else { "mp4" });
        let part = out.with_extension(if gif { "gif.part" } else { "mp4.part" });

        let result = if gif { self.export_gif(app, &o, dur, target, &part) } else { self.export_video(app, &o, dur, target, &part) };
        match result {
            Ok(()) => {
                std::fs::rename(&part, &out).map_err(|e| e.to_string())?;
                let size = std::fs::metadata(&out).map_or(0, |m| m.len());
                Ok(ClipDone { path: out.to_string_lossy().into_owned(), size })
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                Err(e)
            }
        }
    }

    fn base_args(o: &ClipOpts, dur: f64) -> Vec<String> {
        let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-progress", "pipe:1", "-nostats"]
            .iter()
            .map(std::string::ToString::to_string)
            .collect();
        // -t before -i limits reading, so nothing past the clip is decoded (the GIF palette pass would otherwise read to the end of the file)
        a.extend(["-ss".into(), fmt_t(o.start), "-t".into(), fmt_t(dur), "-i".into(), o.path.clone()]);
        a
    }

    /// Video export. With a size limit the first try is made to fit: two-pass on the CPU encoders (the
    /// first pass measures the clip, so the second spends bits where they're needed and lands on the size),
    /// and on NVIDIA a peak cap equal to the average. A smaller retry stays only as a safety net. With no
    /// limit, it encodes at about the recording's own bitrate (`max_video_kbps`).
    fn export_video(&self, app: &AppHandle, o: &ClipOpts, dur: f64, target: u64, part: &Path) -> Result<(), String> {
        let enc = encoders();
        let audio_kbps = if o.audio.is_empty() { 0.0 } else { o.audio_kbps };
        let height = o.height.unwrap_or(o.src_height);
        let limited = target > 0;
        let mut video_kbps = if limited {
            let v = target as f64 * 8.0 / 1000.0 / dur * 0.97 - audio_kbps;
            match o.max_video_kbps.filter(|c| *c > 0.0) {
                Some(cap) => v.min(cap.max(300.0)),
                None => v,
            }
        } else {
            o.max_video_kbps.filter(|c| *c > 0.0).unwrap_or_else(|| {
                let w = f64::from(height) * 16.0 / 9.0;
                w * f64::from(height) * o.fps.unwrap_or(60.0) * 0.1 / 1000.0
            })
        }
        .max(30.0);
        let dir = clip_dir();
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        for attempt in 1..=3u32 {
            let b = video_kbps.round() as u64;
            let k = |f: f64| format!("{}k", (b as f64 * f).round().max(1.0) as u64);
            // everything before the encoder: input, stream selection, filters
            let head = |with_audio: bool| {
                let mut a = Self::base_args(o, dur);
                a.extend(["-map".into(), "0:v:0".into()]);
                match (with_audio, o.audio.len()) {
                    (false, _) | (_, 0) => a.push("-an".into()),
                    (true, 1) => a.extend(["-map".into(), format!("0:a:{}", o.audio[0])]),
                    (true, n) => {
                        let ins = o.audio.iter().fold(String::new(), |mut s, i| {
                            let _ = write!(s, "[0:a:{i}]");
                            s
                        });
                        a.extend([
                            "-filter_complex".into(),
                            format!("{ins}amix=inputs={n}:normalize=0:dropout_transition=0[aout]"),
                            "-map".into(),
                            "[aout]".into(),
                        ]);
                    }
                }
                let mut vf = vec![];
                if let Some(f) = o.fps {
                    vf.push(format!("fps={f}"));
                }
                if o.height.is_some() && height < o.src_height {
                    vf.push(format!("scale=-2:{height}:flags=lanczos"));
                }
                vf.push("format=yuv420p".into());
                a.extend(["-vf".into(), vf.join(",")]);
                a
            };
            let tail = |a: &mut Vec<String>| {
                if o.format == "hevc" {
                    a.extend(sv(&["-tag:v", "hvc1"]));
                }
                if !o.audio.is_empty() {
                    a.extend(sv(&["-c:a", "aac", "-b:a", &format!("{}k", o.audio_kbps.round() as u64)]));
                }
                a.extend(sv(&["-movflags", "+faststart", "-f", "mp4"]));
                a.push(part.to_string_lossy().into_owned());
            };
            let hw = match o.format.as_str() {
                "hevc" => enc.hevc.hw.clone(),
                "av1" => enc.av1.hw.clone(),
                "h264" => enc.h264.hw.clone(),
                _ => None,
            };
            if let Some(name) = hw.as_deref() {
                let mut a = head(true);
                if name.ends_with("_amf") {
                    a.extend(amf(name, b, limited));
                } else {
                    a.extend(nvenc(name, b, limited));
                }
                if name.starts_with("h264_") {
                    a.extend(sv(&["-profile:v", "high"]));
                }
                tail(&mut a);
                self.run(app, a, &Pass::whole(dur, attempt))?;
            } else if limited && (o.format == "h264" || o.format == "hevc") {
                // two passes; the stats file sits in the clip folder (a relative name, since x265's
                // option string can't hold a Windows drive colon)
                let enc_args = |pass: u32| -> Vec<String> {
                    if o.format == "hevc" {
                        sv(&[
                            "-c:v",
                            "libx265",
                            "-preset",
                            "medium",
                            "-b:v",
                            &format!("{b}k"),
                            "-x265-params",
                            &format!("log-level=error:pass={pass}:stats=fp2pass.log"),
                        ])
                    } else {
                        sv(&[
                            "-c:v",
                            "libx264",
                            "-preset",
                            "medium",
                            "-b:v",
                            &format!("{b}k"),
                            "-pass",
                            &pass.to_string(),
                            "-passlogfile",
                            "fp2pass",
                        ])
                    }
                };
                let mut p1 = head(false);
                p1.extend(enc_args(1));
                p1.extend(sv(&["-f", "null", null]));
                let res = self.run(app, p1, &Pass { span: (0.0, 0.35), cwd: Some(&dir), ..Pass::whole(dur, attempt) }).and_then(|()| {
                    let mut p2 = head(true);
                    p2.extend(enc_args(2));
                    tail(&mut p2);
                    self.run(app, p2, &Pass { span: (0.35, 1.0), cwd: Some(&dir), ..Pass::whole(dur, attempt) })
                });
                // the stats files go whether it finished, failed or was cancelled
                for f in
                    ["fp2pass-0.log", "fp2pass-0.log.mbtree", "fp2pass-0.log.temp", "fp2pass.log", "fp2pass.log.cutree", "fp2pass.log.temp"]
                {
                    let _ = std::fs::remove_file(dir.join(f));
                }
                res?;
            } else {
                let mut a = head(true);
                match o.format.as_str() {
                    "hevc" => a.extend(sv(&[
                        "-c:v",
                        "libx265",
                        "-preset",
                        "medium",
                        "-x265-params",
                        "log-level=error",
                        "-b:v",
                        &format!("{b}k"),
                        "-maxrate",
                        &k(1.5),
                        "-bufsize",
                        &k(2.0),
                    ])),
                    "av1" => a.extend(sv(&["-c:v", "libsvtav1", "-preset", "8", "-b:v", &format!("{b}k")])),
                    _ => a.extend(sv(&[
                        "-c:v",
                        "libx264",
                        "-preset",
                        "medium",
                        "-b:v",
                        &format!("{b}k"),
                        "-maxrate",
                        &k(1.5),
                        "-bufsize",
                        &k(2.0),
                    ])),
                }
                tail(&mut a);
                self.run(app, a, &Pass::whole(dur, attempt))?;
            }
            let size = std::fs::metadata(part).map_or(0, |m| m.len());
            // over the limit after the last try: keep it (the app shows how much over)
            if !limited || size <= target || attempt == 3 || video_kbps <= 30.0 {
                return Ok(());
            }
            video_kbps = (video_kbps * target as f64 / size as f64 * 0.95).max(30.0);
        }
        Ok(())
    }

    fn export_gif(&self, app: &AppHandle, o: &ClipOpts, dur: f64, target: u64, part: &Path) -> Result<(), String> {
        let mut h = o.height.unwrap_or(o.src_height.min(480)).max(64);
        let mut fps = o.fps.unwrap_or(15.0).max(4.0);
        for attempt in 1..=6u32 {
            let mut a = Self::base_args(o, dur);
            a.extend([
                "-filter_complex".into(),
                format!(
                    "[0:v:0]fps={fps},scale=-2:{h}:flags=lanczos,split=3[a][b][c];[a]palettegen=max_colors=256:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle[out];[c]showinfo,nullsink"
                ),
                "-map".into(),
                "[out]".into(),
                "-an".into(),
                "-loop".into(),
                "0".into(),
                "-f".into(),
                "gif".into(),
                part.to_string_lossy().into_owned(),
            ]);
            self.run(app, a, &Pass { gif: true, ..Pass::whole(dur, attempt) })?;
            let size = std::fs::metadata(part).map_or(0, |m| m.len());
            if target == 0 || size <= target {
                return Ok(());
            }
            // GIF size scales roughly with pixel count and frame count.
            let ratio = target as f64 / size as f64 * 0.92;
            let s = ratio.sqrt();
            // Auto starts at 20 fps and steps straight to 10: both are whole hundredths of a second per
            // frame (GIF's timing unit) and divide 60 fps evenly, so motion stays smooth
            let lower = [10.0].into_iter().find(|&x| x < fps - 0.5);
            if let Some(next) = lower.filter(|_| s < 0.8 && !o.fps_locked) {
                h = (f64::from(h) * (ratio * fps / next).sqrt().min(1.0)) as u32;
                fps = next;
            } else {
                h = (f64::from(h) * s) as u32;
            }
            h = (h / 2 * 2).max(64);
            if h <= 64 && (fps <= 10.5 || o.fps_locked) {
                break;
            }
        }
        // still over at the smallest size: keep the last one (the app shows how much over)
        Ok(())
    }
}

fn sv(x: &[&str]) -> Vec<String> {
    x.iter().map(std::string::ToString::to_string).collect()
}

/// NVIDIA encoder settings. With a size limit the peak is capped at the average (1 s buffer), so the file
/// can't come out bigger than the bitrate allows; the encoder's own multipass still places the bits.
fn nvenc(name: &str, kbps: u64, limited: bool) -> Vec<String> {
    let (max, buf) = if limited { (kbps, kbps) } else { (kbps * 3 / 2, kbps * 2) };
    vec![
        "-c:v".into(),
        name.into(),
        "-preset".into(),
        "p5".into(),
        "-tune".into(),
        "hq".into(),
        "-rc".into(),
        "vbr".into(),
        "-multipass".into(),
        "fullres".into(),
        "-spatial-aq".into(),
        "1".into(),
        "-b:v".into(),
        format!("{kbps}k"),
        "-maxrate".into(),
        format!("{max}k"),
        "-bufsize".into(),
        format!("{buf}k"),
    ]
}

/// AMD encoder settings, matching the NVIDIA ones: the quality preset for offline encoding, and with a
/// size limit the peak capped at the average. Untested on real hardware; the size retry still applies.
fn amf(name: &str, kbps: u64, limited: bool) -> Vec<String> {
    let (max, buf) = if limited { (kbps, kbps) } else { (kbps * 3 / 2, kbps * 2) };
    vec![
        "-c:v".into(),
        name.into(),
        "-usage".into(),
        "transcoding".into(),
        "-quality".into(),
        "quality".into(),
        "-rc".into(),
        "vbr_peak".into(),
        "-b:v".into(),
        format!("{kbps}k"),
        "-maxrate".into(),
        format!("{max}k"),
        "-bufsize".into(),
        format!("{buf}k"),
    ]
}

#[derive(Serialize)]
pub struct Thumbs {
    pub sheet: String,
    pub cols: u32,
    pub rows: u32,
    pub count: u32,
    pub interval: f64,
    pub w: u32,
    pub h: u32,
}

/// Makes (or reuses) a sprite sheet of preview frames for the timeline.
/// Only keyframes are decoded, so even long files take a few seconds.
pub fn thumbs(path: &str, duration: f64, src_w: u32, src_h: u32) -> Result<Thumbs, String> {
    use std::hash::{Hash, Hasher};
    if duration.is_nan() || duration <= 0.0 || src_w == 0 || src_h == 0 {
        return Err("no video".into());
    }
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hs);
    meta.len().hash(&mut hs);
    meta.modified().ok().hash(&mut hs);
    let w = 240u32;
    let h = ((f64::from(w) * f64::from(src_h) / f64::from(src_w) / 2.0).round() as u32 * 2).max(2);
    let interval = (duration / 100.0).max(1.0);
    let count = ((duration / interval).ceil() as u32).clamp(1, 100);
    let cols = 10u32.min(count);
    let rows = count.div_ceil(cols);
    let dir = clip_dir();
    let _ = std::fs::create_dir_all(&dir);
    let sheet = dir.join(format!("thumbs_{:016x}.jpg", hs.finish()));
    let out = Thumbs { sheet: sheet.to_string_lossy().into_owned(), cols, rows, count, interval, w, h };
    if sheet.exists() {
        return Ok(out);
    }
    let part = sheet.with_extension("jpg.part");
    let mut cmd = command();
    #[cfg(windows)]
    {
        // below-normal priority so making previews never competes with playback
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_4000);
    }
    let ok = run(cmd
        .args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-skip_frame", "nokey", "-i", path, "-an", "-sn", "-vf"])
        .arg(format!("fps=1/{interval},scale={w}:{h},tile={cols}x{rows}"))
        .args(["-frames:v", "1", "-q:v", "4", "-f", "image2"])
        .arg(&part)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null()));
    if !ok {
        let _ = std::fs::remove_file(&part);
        return Err("couldn't make previews".into());
    }
    std::fs::rename(&part, &sheet).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Copies a finished clip from the temp folder to where the user chose.
pub fn save_clip(from: &str, to: &str) -> Result<(), String> {
    if Path::new(from).parent() != Some(clip_dir().as_path()) {
        return Err("Not a clip".into());
    }
    std::fs::copy(from, to).map(|_| ()).map_err(|e| format!("Couldn't save: {e}"))
}

pub fn show_in_folder(path: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // explorer needs /select,"path" as one raw argument
        Command::new("explorer").raw_arg(format!("/select,\"{path}\"")).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Only on Windows".into())
    }
}

pub fn copy_file(path: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let ps = format!("Set-Clipboard -LiteralPath '{}'", path.replace('\'', "''"));
        let ok = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .creation_flags(0x0800_0000)
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            Ok(())
        } else {
            Err("Couldn't copy the file".into())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Only on Windows".into())
    }
}

/// Start time of every video frame, in seconds from the first one, read from the file's packet
/// timestamps without decoding. Lets the app count real frames in variable-frame-rate recordings.
// only one count runs at a time: starting a new one (the user switched videos) stops the last
static COUNTING: std::sync::Mutex<Option<Child>> = std::sync::Mutex::new(None);
static COUNT_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Stops the running count, if any, and puts `next` in its place; returns this count's number.
fn take_count_slot(next: Option<Child>) -> u64 {
    let (gen, old) = {
        let mut g = COUNTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = std::mem::replace(&mut *g, next);
        (COUNT_GEN.fetch_add(1, Ordering::SeqCst) + 1, old)
    };
    if let Some(mut old) = old {
        let _ = old.kill();
        let _ = old.wait();
    }
    gen
}

pub fn frame_times(path: &str) -> Result<Vec<f64>, String> {
    // MP4/MOV: read the sample index (milliseconds); anything else: ffmpeg reads the whole file
    if let Some(t) = crate::probe::mp4_frame_times(path) {
        take_count_slot(None);
        return Ok(t);
    }
    let mut cmd = command();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_4000);
    }
    let mut child = cmd
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-i", path, "-map", "0:v:0", "-c", "copy", "-f", "framecrc", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    track(&child);
    let mut stdout = child.stdout.take().ok_or("no output")?;
    // numbering and hand-over happen under one lock, so the newest count always has the highest number
    let gen = take_count_slot(Some(child));
    let mut raw = Vec::new();
    let _ = std::io::Read::read_to_end(&mut stdout, &mut raw);
    // reap our process if it is still the current one (a newer count may have replaced and killed it)
    if let Ok(mut g) = COUNTING.lock() {
        if let Some(c) = g.as_mut() {
            if matches!(c.try_wait(), Ok(Some(_))) {
                *g = None;
            }
        }
    }
    if COUNT_GEN.load(Ordering::SeqCst) != gen {
        return Err("cancelled".into()); // a newer count stopped this one partway
    }
    let text = String::from_utf8_lossy(&raw);
    let (mut num, mut den) = (1.0f64, 1000.0f64);
    let mut pts = Vec::new();
    for line in text.lines() {
        if let Some(tb) = line.strip_prefix("#tb 0:") {
            if let Some((a, b)) = tb.trim().split_once('/') {
                num = a.trim().parse().unwrap_or(1.0);
                den = b.trim().parse().unwrap_or(1000.0);
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let mut f = line.split(',').map(str::trim);
        if f.next() != Some("0") {
            continue;
        }
        f.next(); // dts
        if let Some(Ok(p)) = f.next().map(str::parse::<i64>) {
            pts.push(p);
        }
    }
    if pts.len() < 2 {
        return Err("no frames".into());
    }
    pts.sort_unstable();
    pts.dedup();
    let p0 = pts[0];
    Ok(pts.into_iter().map(|p| (p - p0) as f64 * num / den).collect())
}

// ---------- Up next thumbnails ----------

#[derive(Serialize)]
pub struct ListThumb {
    /// Path of the cached JPG, if a frame could be read.
    pub thumb: Option<String>,
    /// Length in seconds, if ffmpeg could read it.
    pub dur: Option<f64>,
}

/// Where Up next thumbnails are kept between runs.
pub fn list_thumb_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("RadClip").join("thumbs")
}

const THUMB_KEEP: usize = 20_000;

/// Deletes the oldest cached thumbnails once there are more than `THUMB_KEEP` videos' worth.
fn prune_list_thumbs() {
    let Ok(rd) = std::fs::read_dir(list_thumb_dir()) else {
        return;
    };
    let mut entries: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "dur"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if entries.len() <= THUMB_KEEP {
        return;
    }
    entries.sort();
    let extra = entries.len() - (THUMB_KEEP * 9 / 10);
    for (_, p) in entries.into_iter().take(extra) {
        let _ = std::fs::remove_file(p.with_extension("jpg"));
        let _ = std::fs::remove_file(&p);
    }
}

fn parse_duration(stderr: &str) -> Option<f64> {
    let i = stderr.find("Duration: ")? + 10;
    let s = stderr.get(i..i + 11)?;
    let mut p = s.split(':');
    let h: f64 = p.next()?.trim().parse().ok()?;
    let m: f64 = p.next()?.trim().parse().ok()?;
    let sec: f64 = p.next()?.trim().parse().ok()?;
    let d = h * 3600.0 + m * 60.0 + sec;
    (d > 0.0).then_some(d)
}

/// Thumbnail and length for one file in the Up next list, cached on disk by path, size and date.
/// Only one keyframe is decoded, so this takes a fraction of a second even for long files.
pub fn list_thumb(path: &str) -> Result<ListThumb, String> {
    use std::hash::{Hash, Hasher};
    static PRUNED: OnceLock<()> = OnceLock::new();
    PRUNED.get_or_init(|| {
        std::thread::spawn(prune_list_thumbs);
    });
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hs);
    meta.len().hash(&mut hs);
    meta.modified().ok().hash(&mut hs);
    let dir = list_thumb_dir();
    let _ = std::fs::create_dir_all(&dir);
    let base = dir.join(format!("{:016x}", hs.finish()));
    let jpg = base.with_extension("jpg");
    let durf = base.with_extension("dur");
    let found = |dur: Option<f64>| ListThumb { thumb: jpg.exists().then(|| jpg.to_string_lossy().into_owned()), dur };
    if let Ok(s) = std::fs::read_to_string(&durf) {
        return Ok(found(s.trim().parse().ok().filter(|d: &f64| *d > 0.0)));
    }
    let low_priority = |c: &mut Command| {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000 | 0x0000_4000);
        }
        #[cfg(not(windows))]
        let _ = c;
    };
    // 1. read the header for the length (ffmpeg stops at once: no output given)
    let mut c = command();
    low_priority(&mut c);
    c.args(["-hide_banner", "-nostdin", "-i", path]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let dur = match c.spawn() {
        Ok(child) => {
            track(&child);
            child.wait_with_output().ok().and_then(|o| parse_duration(&String::from_utf8_lossy(&o.stderr)))
        }
        Err(_) => None,
    };
    // 2. one keyframe about 10% in (at most 30 s), scaled to 240 px wide
    let at = dur.map_or(0.0, |d| (d * 0.1).min(30.0));
    let part = base.with_extension("jpg.part");
    let mut c = command();
    low_priority(&mut c);
    let ok = run(c
        .args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-skip_frame", "nokey", "-noaccurate_seek", "-ss"])
        .arg(format!("{at:.3}"))
        .args(["-i", path, "-an", "-sn", "-dn", "-frames:v", "1", "-vf", "scale=240:-2", "-q:v", "5", "-f", "image2"])
        .arg(&part)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null()));
    if ok && part.exists() {
        let _ = std::fs::rename(&part, &jpg);
    } else {
        let _ = std::fs::remove_file(&part);
    }
    let _ = std::fs::write(&durf, dur.map_or_default(|d| format!("{d:.3}")));
    Ok(found(dur))
}

// ---------- Diagnostics (About) ----------

/// The thumbnail cache's size, for About's Diagnostics. The encoder results come from `encoders()`.
#[derive(Serialize, Default)]
pub struct CacheInfo {
    pub videos: u64,
    pub bytes: u64,
}

pub fn cache_info() -> CacheInfo {
    let mut c = CacheInfo::default();
    if let Ok(rd) = std::fs::read_dir(list_thumb_dir()) {
        for e in rd.flatten() {
            if let Ok(m) = e.metadata() {
                c.bytes += m.len();
                if e.path().extension().is_some_and(|x| x == "dur") {
                    c.videos += 1;
                }
            }
        }
    }
    c
}

pub fn open_cache_folder() -> Result<(), String> {
    let dir = list_thumb_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let prog = if cfg!(windows) { "explorer" } else { "xdg-open" };
    Command::new(prog).arg(&dir).spawn().map(|_| ()).map_err(|e| e.to_string())
}
