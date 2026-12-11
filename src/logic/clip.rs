//! Clip export choices: resolution, frame rate and bitrate for a format and size limit.
//!
//! Frame rate and resolution are each Auto or one you pick. Auto decides before you export, and the
//! panel shows what it picked.
//!
//! With a max size, Auto works out the bitrate: size ÷ length × 0.97 − 128 kbps for audio. It keeps the
//! original's frame rate, at most 60 fps, unless the bitrate is under the threshold for 720p at that
//! rate (`KEEP_FPS_FROM`); then it drops to 30 fps. It uses the highest resolution, from the original's
//! down to 360p, whose threshold the bitrate reaches. The thresholds (`threshold`) are YouTube's
//! minimum live bitrates for now; `cargo xtask calibrate-auto` measures ones to replace them. When the
//! bitrate is under the threshold for the resolution used, the panel warns and says what max size
//! would be enough. Without a max size, Auto keeps the original resolution and frame rate (at most 60).
//!
//! GIFs start at 20 fps. With a max size, Auto uses the highest resolution that fits, up to the
//! original's, and a resolution that wouldn't fit can't be picked. Without one, Auto keeps the original
//! resolution. GIF frame rates are limited to ones that play evenly, because GIF stores frame times in
//! hundredths of a second.

use crate::clip::{ClipOpts, Format};
use crate::encoders::{CpuReason, Encoders, FormatEnc};
use crate::logic::format::{dir_of, fmt3, mb_str, stem, thousands};
use crate::logic::frames::STD_FPS;

pub fn name(f: Format) -> &'static str {
    match f {
        Format::H264 => "H.264",
        Format::Hevc => "HEVC",
        Format::Av1 => "AV1",
        Format::Gif => "GIF",
    }
}

/// The resolutions a clip can have: the source's own, then the standard ones below it.
pub fn res_choices(src_h: u32) -> Vec<u32> {
    std::iter::once(src_h).chain([2160, 1440, 1080, 720, 480, 360, 240].into_iter().filter(|h| *h < src_h)).collect()
}

/* GIF frame rates. GIF stores each frame's delay in hundredths of a second (GIF89a, "Delay Time":
https://www.w3.org/Graphics/GIF/spec-gif89a.txt), so only 100/n rates play evenly, and browsers slow
delays under 2 hundredths down to 10 (https://learn.microsoft.com/en-us/archive/blogs/ieinternals/trivia-animated-gif-timing,
https://bugzilla.mozilla.org/show_bug.cgi?id=125137), so 50 fps is the fastest. */
const GIF_RATES: [f64; 5] = [50., 25., 20., 12.5, 10.];

/// The GIF frame rates up to the source's own (or the source's own, rounded, when it's below all of them).
pub fn gif_rates(sf: f64) -> Vec<f64> {
    let l: Vec<f64> = GIF_RATES.into_iter().filter(|x| *x <= sf + 0.5).collect();
    if l.is_empty() { vec![sf.round()] } else { l }
}

/* YouTube's live stream bitrates (kbps) for each size at 30 and 60 fps, minimum and recommended, for
H.264 and for AV1/H.265. From "Choose live encoder settings, bitrates, and resolutions", read 2026-12-09:
https://support.google.com/youtube/answer/2853702. YouTube lists 480p and 360p at 30 fps only; where a
frame rate you pick needs a 60 fps figure there, the 30 fps one is used.

The minimums are Auto's thresholds until calibrated ones replace them: `threshold` is the one place
that reads them. */
pub type Live = [(f64, f64, f64); 6];
const MIN_H264: Live =
    [(2160., 11000., 14000.), (1440., 7000., 8000.), (1080., 5000., 6000.), (720., 3000., 3000.), (480., 400., 400.), (360., 400., 400.)];
const MIN_NEW: Live =
    [(2160., 8000., 10000.), (1440., 5000., 6000.), (1080., 4000., 4000.), (720., 2000., 2000.), (480., 300., 300.), (360., 300., 300.)];
const REC_H264: Live = [
    (2160., 42000., 50000.),
    (1440., 21000., 34000.),
    (1080., 14000., 17000.),
    (720., 8000., 8000.),
    (480., 4000., 4000.),
    (360., 4000., 4000.),
];
const REC_NEW: Live = [
    (2160., 30000., 35000.),
    (1440., 15000., 24000.),
    (1080., 10000., 12000.),
    (720., 6000., 6000.),
    (480., 3000., 3000.),
    (360., 3000., 3000.),
];

/// AAC audio: 128 kbps, YouTube's recommendation for stereo (same page).
const AUDIO_K: f64 = 128.0;

/// A table's bitrate for a height: log-interpolated between rows, by pixel count beyond the ends.
fn at_height(t: &[(f64, f64)], h: f64) -> f64 {
    let (top, bottom) = (t[0], t[t.len() - 1]);
    if h >= top.0 {
        return top.1 * (h / top.0).powi(2);
    }
    if h <= bottom.0 {
        return bottom.1 * (h / bottom.0).powi(2);
    }
    for w in t.windows(2) {
        let ((h1, k1), (h2, k2)) = (w[0], w[1]);
        if h <= h1 && h >= h2 {
            return k2 * (k1 / k2).powf((h / h2).ln() / (h1 / h2).ln());
        }
    }
    bottom.1
}

/// A live table's bitrate for a size and frame rate: its row, or estimated between rows for sizes and
/// frame rates YouTube doesn't list. Up to 30 fps counts as 30.
fn live(t: &Live, h: f64, f: f64) -> f64 {
    let k30 = at_height(&t.map(|r| (r.0, r.1)), h);
    let k60 = at_height(&t.map(|r| (r.0, r.2)), h);
    k30 * (k60 / k30).powf((f.max(30.0) / 30.0).log2())
}

/// The minimum and recommended tables for a format; HEVC and AV1 share YouTube's AV1/H.265 figures.
fn tables(h264: bool) -> (&'static Live, &'static Live) {
    if h264 { (&MIN_H264, &REC_H264) } else { (&MIN_NEW, &REC_NEW) }
}

/// Auto's thresholds for a format: (height, kbps at 30 fps, kbps at 60 fps), largest first.
pub fn thresholds(fmt: Format) -> &'static Live {
    tables(fmt == Format::H264).0
}

/// The video bitrate (kbps) from which Auto uses a resolution at a frame rate.
pub fn threshold(fmt: Format, h: u32, f: f64) -> f64 {
    live(thresholds(fmt), f64::from(h), f)
}

/// With a max size, Auto keeps the original's frame rate only while the bitrate reaches the threshold
/// for this resolution (or the original's, when it's smaller) at that rate; below, it drops to 30 fps.
pub const KEEP_FPS_FROM: u32 = 720;

/// The frame rate Auto drops to when the bitrate is too low to keep the original's.
const LOW_FPS: f64 = 30.0;

/// The resolutions you can pick. Video: the original's and the standard ones down to 360p. GIF: the
/// standard ones from 480p down, or the original's when it's smaller.
pub fn res_options(src_h: u32, fmt: Format) -> Vec<u32> {
    let l = res_choices(src_h);
    if fmt == Format::Gif {
        let small: Vec<u32> = l.iter().copied().filter(|h| *h <= 480).collect();
        return if small.is_empty() { vec![src_h] } else { small };
    }
    l.into_iter().filter(|h| *h >= 360 || *h == src_h).collect()
}

/// The frame rate before you pick one. Video: the original's, or at most 60 fps, the most YouTube
/// streams (support.google.com/youtube/answer/2853702), keeping every 2nd, 3rd… frame. GIF: 20 fps,
/// RadClip's own choice, as no standard says what a GIF needs.
pub fn default_fps(src_fps: f64, fmt: Format) -> f64 {
    let l = fps_choices(src_fps, fmt);
    let most = if fmt == Format::Gif { 20.0 } else { 60.0 };
    l.iter().copied().find(|f| *f <= most + 0.5).unwrap_or(l[l.len() - 1])
}

/// Auto's frame rate for a video at `vk` kbps (None without a max size): the original's, at most 60,
/// or the highest rate at or under 30 that keeps every 2nd, 3rd… frame when `vk` is under the
/// threshold for `KEEP_FPS_FROM` at the original's rate.
pub fn auto_fps(src: &Source, fmt: Format, vk: Option<f64>) -> f64 {
    let f = default_fps(src.fps, fmt);
    let short = vk.is_some_and(|vk| vk < threshold(fmt, KEEP_FPS_FROM.min(src.h), f));
    if !short || fmt == Format::Gif {
        return f;
    }
    fps_choices(src.fps, fmt).into_iter().find(|x| *x <= LOW_FPS + 0.5).unwrap_or(f)
}

/// Auto's resolution for a video at `vk` kbps and `f` fps: the highest you can pick whose threshold
/// `vk` reaches, else the smallest.
pub fn auto_res(src_h: u32, fmt: Format, vk: f64, f: f64) -> u32 {
    let hs = res_options(src_h, fmt);
    hs.iter().copied().find(|h| vk >= threshold(fmt, *h, f)).unwrap_or(hs[hs.len() - 1])
}

/// The max size (MB) whose bitrate reaches the threshold for `h` at `f`: what a clip of `len` seconds
/// needs not to be low quality there. Rounded up, to tenths under 10 MB.
pub fn mb_for(fmt: Format, h: u32, f: f64, len: f64, audio_kbps: f64) -> f64 {
    let mb = (threshold(fmt, h, f) + audio_kbps) * len.max(0.05) / 8000.0 / 0.97;
    if mb < 10.0 { (mb * 10.0).ceil() / 10.0 } else { mb.ceil() }
}

/// Frame rates you can pick: the source's own rate and the ones that keep every 2nd, 3rd… frame, so
/// motion stays even (60: 60, 30, 20, 15).
pub fn fps_choices(src_fps: f64, fmt: Format) -> Vec<f64> {
    if fmt == Format::Gif {
        return gif_rates(src_fps);
    }
    let round3 = |x: f64| (x * 1000.0).round() / 1000.0;
    let r = round3(src_fps);
    let mut l = vec![r];
    // an unusual rate (a recorder that captured as fast as it could): standard rates below it
    if !STD_FPS.iter().any(|x| (r - x).abs() / x < 0.002 || (r * 1.001 - x).abs() / x < 0.002) {
        l.extend([60., 30., 15., 10.].into_iter().filter(|x| *x < r * 0.97));
        l.truncate(4);
        return l;
    }
    for n in 2..=8 {
        let x = r / f64::from(n);
        if x < 10.0 || l.len() >= 4 {
            break;
        }
        if (x - x.round()).abs() < 0.01 * f64::from(n) || n == 2 {
            l.push(round3(x));
        }
    }
    l
}

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub codec: String,
}

#[derive(Clone, Debug)]
pub struct PlanIn {
    pub fmt: Format,
    pub src: Source,
    /// clip length, seconds
    pub len: f64,
    /// size limit in MB; 0 for none
    pub mb: f64,
    /// None for Auto
    pub res: Option<u32>,
    pub fps: Option<f64>,
    pub audio: Vec<usize>,
    /// the source video's own bitrate, kbps
    pub src_kbps: Option<f64>,
}

/// What an export will produce.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub fmt: Format,
    pub h: u32,
    pub f: f64,
    /// estimated size, bytes
    pub est: f64,
    pub mb: f64,
    /// The size limit leaves the bitrate under the threshold for this resolution: the max size (MB)
    /// that would reach it.
    pub low: Option<f64>,
    pub audio: Vec<usize>,
    pub audio_kbps: f64,
    /// a GIF made smaller until it fits the max size (Auto), not one at a size you picked
    pub shrink: bool,
    /// upper limit for the video bitrate, kbps
    pub cap: Option<f64>,
}

pub fn plan(i: &PlanIn) -> Plan {
    let dur = i.len.max(0.05);
    let mb = if i.mb > 0.0 { i.mb } else { 0.0 };
    let max_b = mb * 1e6;
    let no_limit = max_b <= 0.0;
    let (src_h, src_f) = (f64::from(i.src.h), i.src.fps);
    if i.fmt == Format::Gif {
        return plan_gif(i, dur, mb);
    }
    let aud = if i.audio.is_empty() { 0.0 } else { AUDIO_K };
    let rec = tables(i.fmt == Format::H264).1;
    let src_rec = tables(!(i.src.codec.contains("HEVC") || i.src.codec == "AV1")).1;
    // the source's own video bitrate, scaled by YouTube's recommended bitrates for the export against
    // the source's size, frame rate and codec, with 15% for the quality a second encode loses
    let cap_at = |h: u32, f: f64| {
        let vk = i.src_kbps?;
        Some((vk * live(rec, f64::from(h), f) / live(src_rec, src_h, src_f) * 1.15).max(300.0))
    };
    let out =
        |h, f, est, low, cap| Plan { fmt: i.fmt, h, f, est, mb, low, audio: i.audio.clone(), audio_kbps: AUDIO_K, shrink: false, cap };
    if no_limit {
        // full resolution and frame rate (or your picks) at about the recording's own bitrate, or
        // YouTube's recommended one when the file doesn't say
        let f = i.fps.map_or_else(|| auto_fps(&i.src, i.fmt, None), |f| f.min(src_f));
        let h = i.res.map_or(i.src.h, |r| r.min(i.src.h));
        let vk = cap_at(h, f).unwrap_or_else(|| live(rec, f64::from(h), f));
        return out(h, f, (vk + aud) * 1000.0 / 8.0 * dur, None, Some(vk));
    }
    let vk = (max_b * 8.0 / 1000.0 / dur * 0.97 - aud).max(30.0);
    let f = i.fps.map_or_else(|| auto_fps(&i.src, i.fmt, Some(vk)), |f| f.min(src_f));
    let h = i.res.map_or_else(|| auto_res(i.src.h, i.fmt, vk, f), |r| r.min(i.src.h));
    let cap = cap_at(h, f);
    let used = cap.map_or(vk, |c| vk.min(c));
    // low quality: the size limit (not the source) leaves the bitrate under the threshold for the size
    let low = (cap.is_none_or(|c| vk < c) && vk < threshold(i.fmt, h, f)).then(|| mb_for(i.fmt, h, f, dur, aud));
    out(h, f, (used + aud) * 1000.0 / 8.0 * dur * 1.01, low, cap)
}

/// A GIF's estimated size in bytes: about 0.1 bytes a pixel a frame, RadClip's own measure. The export
/// checks the real size and makes the GIF smaller if it's over.
fn gif_bytes(i: &PlanIn, h: u32, f: f64, dur: f64) -> f64 {
    let ar = f64::from(i.src.w) / f64::from(i.src.h.max(1));
    f64::from(h) * f64::from(h) * ar * f * dur * 0.1
}

/// The GIF frame rate for a pick: the nearest one that plays evenly at or under it.
fn gif_fps(i: &PlanIn) -> f64 {
    let rates = gif_rates(i.src.fps);
    let want = i.fps.unwrap_or_else(|| default_fps(i.src.fps, Format::Gif));
    rates.iter().copied().find(|x| *x <= want + 0.01).unwrap_or(rates[rates.len() - 1])
}

/// Whether a GIF at height `h` is expected to fit the max size, with 8% to spare.
pub fn gif_fits(i: &PlanIn, h: u32) -> bool {
    i.mb <= 0.0 || gif_bytes(i, h.min(i.src.h), gif_fps(i), i.len.max(0.05)) <= i.mb * 1e6 * 0.92
}

fn plan_gif(i: &PlanIn, dur: f64, mb: f64) -> Plan {
    let f = gif_fps(i);
    let picked = i.res.map(|r| r.min(i.src.h)).filter(|h| gif_fits(i, *h));
    let h = picked.unwrap_or_else(|| {
        if mb <= 0.0 {
            return i.src.h;
        }
        // size grows with the square of the height: the height whose estimate fits
        let fit = (mb * 1e6 * 0.92 / gif_bytes(i, 1, f, dur)).sqrt();
        ((fit.min(f64::from(i.src.h)) / 2.0).floor() as u32 * 2).max(64)
    });
    let est = gif_bytes(i, h, f, dur);
    Plan {
        fmt: i.fmt,
        h,
        f,
        est: if mb > 0.0 { est.min(mb * 1e6) } else { est },
        mb,
        low: None,
        audio: vec![],
        audio_kbps: AUDIO_K,
        shrink: picked.is_none(),
        cap: None,
    }
}

/// The export's options. Height and frame rate are only set when they change from the source (GIF
/// always sets both). A GIF at a size you picked keeps it, so it has no size to shrink to.
pub fn export_opts(path: &str, (s, e): (f64, f64), src: &Source, p: &Plan) -> ClipOpts {
    let gif = p.fmt == Format::Gif;
    ClipOpts {
        path: path.into(),
        start: s,
        end: e,
        max_mb: if gif && !p.shrink { 0.0 } else { p.mb },
        format: p.fmt,
        height: (gif || p.h < src.h).then_some(p.h),
        fps: (gif || (p.f - src.fps).abs() > 0.01).then_some(p.f),
        audio: p.audio.iter().map(|i| *i as u32).collect(),
        src_height: src.h,
        max_video_kbps: p.cap,
        audio_kbps: p.audio_kbps,
    }
}

/// The max size box's number, accepting a comma as the decimal mark; 0 when it isn't a number.
pub fn parse_mb(s: &str) -> f64 {
    let s = s.trim().replace(',', ".");
    let mut dot = false;
    let end = s.find(|c: char| !(c.is_ascii_digit() || (c == '.' && !std::mem::replace(&mut dot, true)))).unwrap_or(s.len());
    s[..end].parse().unwrap_or(0.0)
}

/// The option nearest a value: a GIF made to fit can land between sizes.
pub fn nearest(opts: &[f64], val: f64) -> usize {
    (0..opts.len()).min_by(|a, b| (opts[*a] - val).abs().total_cmp(&(opts[*b] - val).abs())).unwrap_or(0)
}

/// A clip's length: tenths of a second under a minute (9.6 s), else 1:05.3.
pub fn len_text(len: f64) -> String {
    if len < 60.0 { format!("{len:.1} s") } else { fmt3(len) }
}

/// A clip's length and the size an export is expected to come out at: "9.6 s · 8.2 MB", or
/// "9.6 s · About 31.0 MB" for a GIF or with no max size, where it depends on the video.
pub fn len_size_text(len: f64, p: &Plan) -> String {
    let about = if p.mb > 0.0 && p.fmt != Format::Gif { "" } else { "About " };
    format!("{} · {about}{}", len_text(len), mb_str(p.est))
}

/// The low quality warning, with the max size that would be enough: "Low quality at this size. 18 MB
/// keeps 720p."
pub fn low_text(mb: f64, h: u32) -> String {
    let mb = if mb.fract() == 0.0 { format!("{mb:.0}") } else { format!("{mb:.1}") };
    format!("Low quality at this size. {mb} MB keeps {h}p.")
}

/// ffmpeg's last line for a failed export, kept short. None when it was cancelled.
pub fn export_error(msg: &str) -> Option<String> {
    if msg == "cancelled" {
        return None;
    }
    let mut t = msg.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or(msg);
    if t.starts_with('[') {
        t = t.find(']').map_or(t, |i| t[i + 1..].trim_start());
    }
    Some(if t.chars().count() > 90 { t.chars().take(88).chain(['…']).collect() } else { t.into() })
}

/// Where the save dialog starts: next to the video, named after it.
pub fn save_path(file_path: &str, file_name: &str, suffix: &str) -> String {
    format!(r"{}\{}{suffix}", dir_of(file_path), stem(file_name))
}

fn fmt_enc(e: &Encoders, f: Format) -> &FormatEnc {
    match f {
        Format::H264 => &e.h264,
        Format::Hevc => &e.hevc,
        _ => &e.av1,
    }
}

/// Where a format will be encoded: (graphics card?, warn?, hover text).
pub fn enc_info(enc: Option<&Encoders>, f: Format) -> Option<(bool, bool, String)> {
    let e = enc.filter(|e| e.ffmpeg && f != Format::Gif)?;
    let x = fmt_enc(e, f);
    if x.hw.is_some() {
        return Some((true, false, "Using your graphics card".into()));
    }
    Some(match x.reason {
        // a card that's there but failed is the one case the user can fix, so it's marked
        Some(CpuReason::Failed) => (false, true, "Your graphics card didn't respond. See Diagnostics in About.".into()),
        Some(CpuReason::Unsupported) => (false, false, format!("Your graphics card doesn't support {}", name(f))),
        _ => (false, false, "No compatible graphics card".into()),
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Light {
    Ok,
    Warn,
    Grey,
}
pub struct DiagRow {
    pub name: String,
    pub value: String,
    pub light: Light,
    pub note: String,
    pub error: String,
}

/// One line of Diagnostics.
pub enum DiagLine {
    Section(&'static str),
    Row(DiagRow),
    /// the thumbnail cache, with its Open folder button
    Cache(String),
}

fn row(name: &str, value: &str, light: Light, note: String, error: String) -> DiagLine {
    DiagLine::Row(DiagRow { name: name.into(), value: value.into(), light, note, error })
}

/// What Diagnostics shows, top to bottom: `enc` is None until the encoders are checked, `on_card`
/// says how the open video decodes, and `cache` is the thumbnail cache's videos and bytes.
pub fn diag_lines(enc: Option<&Encoders>, on_card: Option<bool>, cache: Option<(u64, u64)>) -> Vec<DiagLine> {
    let mut l = vec![];
    match enc {
        Some(e) if e.ffmpeg => {
            l.push(row("ffmpeg", e.version.as_deref().unwrap_or(""), Light::Ok, String::new(), String::new()));
            l.push(DiagLine::Section("Encoding"));
            l.extend(format_rows(e).into_iter().map(DiagLine::Row));
        }
        Some(_) => l.push(row("ffmpeg", "Missing", Light::Warn, "ffmpeg.exe isn't in the RadClip folder.".into(), String::new())),
        None => l.push(row("Checking…", "", Light::Grey, String::new(), String::new())),
    }
    l.push(DiagLine::Section("Playback"));
    if let Some(c) = on_card {
        let (v, light) = if c { ("Graphics card", Light::Ok) } else { ("CPU", Light::Grey) };
        l.push(row("Decoding", v, light, String::new(), String::new()));
    }
    l.push(DiagLine::Section("Storage"));
    l.push(DiagLine::Cache(cache.map_or_else(String::new, |(n, bytes)| {
        format!("{} video{} · {}", thousands(n as usize), if n == 1 { "" } else { "s" }, mb_str(bytes as f64))
    })));
    l
}

/// One row per video format.
fn format_rows(e: &Encoders) -> Vec<DiagRow> {
    [Format::H264, Format::Hevc, Format::Av1]
        .into_iter()
        .map(|f| {
            let x = fmt_enc(e, f);
            let row =
                |value: &str, light, note: String, error: String| DiagRow { name: name(f).into(), value: value.into(), light, note, error };
            match (&x.hw, x.reason) {
                (Some(_), _) => row(x.vendor.as_deref().unwrap_or(""), Light::Ok, String::new(), String::new()),
                (_, Some(CpuReason::Failed)) => {
                    let v = x.failed_vendor.as_deref().unwrap_or("");
                    row("CPU", Light::Warn, format!("Your {v} graphics card didn't respond."), x.error.clone().unwrap_or_default())
                }
                (_, Some(CpuReason::Unsupported)) => {
                    row("CPU", Light::Grey, format!("Your graphics card doesn't support {} encoding.", name(f)), String::new())
                }
                _ => row("CPU", Light::Grey, "No compatible graphics card found.".into(), String::new()),
            }
        })
        .collect()
}

/// Whether Diagnostics should warn: ffmpeg missing, or a graphics card that failed its test.
pub fn diag_warn(e: &Encoders) -> bool {
    !e.ffmpeg || format_rows(e).iter().any(|r| r.light == Light::Warn)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> PlanIn {
        PlanIn {
            fmt: Format::H264,
            src: Source { w: 1920, h: 1080, fps: 60.0, codec: "H.264 (AVC)".into() },
            len: 30.0,
            mb: 0.0,
            res: None,
            fps: None,
            audio: vec![0],
            src_kbps: None,
        }
    }
    fn near(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-6 * b.abs().max(1.0), "{a} vs {b}");
    }

    #[test]
    fn youtubes_rows() {
        // as published, and estimated between and beyond them
        near(live(&MIN_H264, 1080., 60.), 6000.);
        near(live(&MIN_H264, 1080., 30.), 5000.);
        near(live(&MIN_H264, 1080., 24.), 5000.);
        near(live(&MIN_NEW, 720., 30.), 2000.);
        near(live(&REC_H264, 1080., 60.), 17000.);
        near(live(&MIN_H264, 4320., 30.), 11000. * 4.);
        let mid = live(&MIN_H264, 900., 30.);
        assert!(mid > 3000. && mid < 5000., "{mid}");
    }

    #[test]
    fn choices() {
        assert_eq!(gif_rates(60.), [50., 25., 20., 12.5, 10.]);
        assert_eq!(gif_rates(8.), [8.]);
        assert_eq!(fps_choices(60., Format::H264), [60., 30., 20., 15.]);
        assert_eq!(fps_choices(59.94, Format::Av1), [59.94, 29.97, 19.98, 14.985]);
        assert_eq!(fps_choices(24., Format::H264), [24., 12.]);
        assert_eq!(fps_choices(35.218, Format::H264), [35.218, 30., 15., 10.]);
        assert_eq!(res_choices(1080), [1080, 720, 480, 360, 240]);
        assert_eq!(res_choices(200), [200]);
        assert_eq!(nearest(&[1080., 720., 480.], 650.), 1);
    }

    #[test]
    fn no_limit_keeps_the_source() {
        let p = plan(&PlanIn { src_kbps: Some(7840.), ..base() });
        assert_eq!((p.h, p.f, p.low), (1080, 60., None));
        near(p.cap.unwrap(), 7840. * 1.15);
        near(p.est, (p.cap.unwrap() + 128.) * 1000. / 8. * 30.);
        // no bitrate from the file: YouTube's recommended bitrate for the size and frame rate
        near(plan(&base()).cap.unwrap(), 17000.);
        // above 60 fps: the highest rate at 60 or under that keeps every 2nd, 3rd… frame
        let src = Source { fps: 144., ..base().src };
        assert_eq!(plan(&PlanIn { src, ..base() }).f, 48.);
    }

    #[test]
    fn fits_the_limit() {
        for fmt in [Format::H264, Format::Hevc, Format::Av1] {
            for mb in [1., 4., 8., 25., 100.] {
                for len in [5., 30., 300.] {
                    if mb * 8000. / len >= 130. {
                        assert!(plan(&PlanIn { fmt, len, mb, ..base() }).est <= mb * 1e6);
                    }
                }
            }
        }
        let p = plan(&PlanIn { mb: 10., ..base() });
        assert_eq!((p.audio_kbps, p.low), (128., None));
        // 1 MB for a minute leaves 5 kbps, under the 400 that 360p needs: it says what would reach it
        let p = plan(&PlanIn { mb: 1., len: 60., ..base() });
        assert_eq!((p.h, p.f, p.low), (360, 30., Some(4.1)));
        near(mb_for(Format::H264, 360, 30., 60., 128.), 4.1);
        assert_eq!(plan(&PlanIn { mb: 1., len: 10., ..base() }).low, None);
        // a size you picked: what keeps it
        let p = plan(&PlanIn { mb: 1., len: 60., res: Some(1080), fps: Some(60.), ..base() });
        assert_eq!((p.h, p.low), (1080, Some(48.)));
    }

    #[test]
    fn auto_picks_by_the_thresholds() {
        let pick = |i: PlanIn| {
            let p = plan(&i);
            (p.h, p.f)
        };
        // 25 MB for 30 s leaves about 6340 kbps: 1080p at 60 fps needs 6000
        assert_eq!(pick(PlanIn { mb: 25., ..base() }), (1080, 60.));
        // about 3750: enough for 720p at 60 (3000)
        assert_eq!(pick(PlanIn { mb: 15., ..base() }), (720, 60.));
        // about 2460: under 720p at 60, so 30 fps, and then the largest size that reaches its threshold
        assert_eq!(pick(PlanIn { mb: 10., ..base() }), (480, 30.));
        assert_eq!(auto_fps(&base().src, Format::H264, Some(2460.)), 30.);
        // HEVC needs less: 720p at 60 is 2000
        assert_eq!(pick(PlanIn { mb: 10., fmt: Format::Hevc, ..base() }), (720, 60.));
        // a frame rate you pick stays, and the size follows it
        assert_eq!(pick(PlanIn { mb: 10., fps: Some(60.), ..base() }), (480, 60.));
        // 59.94 drops to 29.97, keeping every 2nd frame
        let src = Source { fps: 59.94, ..base().src };
        assert_eq!(auto_fps(&src, Format::H264, Some(100.)), 29.97);
        // no rate at 30 or under that keeps frames evenly: it stays
        let src = Source { fps: 144., ..base().src };
        assert_eq!(auto_fps(&src, Format::H264, Some(100.)), 48.);
        // a source under 720p is judged at its own size
        let src = Source { w: 854, h: 480, ..base().src };
        assert_eq!(auto_fps(&src, Format::H264, Some(500.)), 60.);
        // a size you pick stays; one above the original's is the original's
        assert_eq!(pick(PlanIn { mb: 10., res: Some(1080), ..base() }), (1080, 30.));
        assert_eq!(pick(PlanIn { mb: 1., len: 60., res: Some(2160), fps: Some(120.), ..base() }), (1080, 60.));
        assert_eq!(auto_res(1080, Format::H264, 10., 30.), 360);
        assert_eq!(res_options(1080, Format::H264), [1080, 720, 480, 360]);
        assert_eq!(res_options(1080, Format::Gif), [480, 360, 240]);
        assert_eq!(res_options(200, Format::Gif), [200]);
        assert_eq!(default_fps(60., Format::Gif), 20.);
        assert_eq!(default_fps(8., Format::Gif), 8.);
        assert_eq!(default_fps(120., Format::Av1), 60.);
    }

    #[test]
    fn gifs() {
        let g = |mb, res| PlanIn { fmt: Format::Gif, len: 5., mb, res, ..base() };
        // no max size: the original's size at 20 fps
        let p = plan(&g(0., None));
        assert_eq!((p.h, p.f, p.shrink), (1080, 20., true));
        // a max size: the highest that fits
        let p = plan(&g(5., None));
        assert!(p.h > 360 && p.h < 1080 && p.h.is_multiple_of(2) && p.est <= 5e6, "{}p", p.h);
        assert!(gif_fits(&g(5., None), p.h) && !gif_fits(&g(5., None), p.h + 20));
        // a picked size that fits is kept; one that doesn't falls back to Auto
        let p = plan(&g(5., Some(240)));
        assert_eq!((p.h, p.shrink), (240, false));
        assert_eq!(plan(&g(0.5, Some(480))), plan(&g(0.5, None)));
        // your frame rate stays; a smaller picture makes up for it
        let fast = plan(&PlanIn { fps: Some(50.), ..g(5., None) });
        assert!(fast.f == 50. && fast.h < plan(&g(5., None)).h);
        let o = export_opts("a", (0., 5.), &base().src, &fast);
        assert_eq!((o.height, o.fps, o.max_mb, o.max_video_kbps), (Some(fast.h), Some(50.), 5., None));
        // a picked size isn't shrunk to fit
        assert_eq!(export_opts("a", (0., 5.), &base().src, &plan(&g(5., Some(240)))).max_mb, 0.);
    }

    #[test]
    fn export_options() {
        let o = export_opts("a", (1., 11.), &base().src, &plan(&base()));
        assert_eq!((o.height, o.fps, o.max_mb, o.audio_kbps), (None, None, 0., 128.));
    }

    #[test]
    fn text() {
        assert_eq!(["20", "20,5", "8.25 MB", "", "abc"].map(parse_mb), [20., 20.5, 8.25, 0., 0.]);
        assert_eq!([len_text(9.64), len_text(65.3)], ["9.6 s", "1:05.3"]);
        assert_eq!(low_text(18., 720), "Low quality at this size. 18 MB keeps 720p.");
        assert_eq!(low_text(4.1, 360), "Low quality at this size. 4.1 MB keeps 360p.");
        let p = plan(&PlanIn { mb: 8., len: 9.6, ..base() });
        assert_eq!(len_size_text(9.6, &p), format!("9.6 s · {}", mb_str(p.est)));
        assert!(len_size_text(9.6, &plan(&base())).starts_with("9.6 s · About "));
        assert_eq!(export_error("cancelled"), None);
        assert_eq!(export_error("ffmpeg failed\n[h264_nvenc @ 0x1] No capable devices found\n").unwrap(), "No capable devices found");
        assert_eq!(export_error(&"x".repeat(200)).unwrap().chars().count(), 89);
        assert_eq!(save_path(r"C:\V\Game - Replay.mp4", "Game - Replay.mp4", "_clip.mp4"), r"C:\V\Game - Replay_clip.mp4");
    }
}
