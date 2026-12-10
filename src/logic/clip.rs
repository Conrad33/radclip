//! Clip export choices: resolution, frame rate and bitrate for a format and size limit.
//!
//! Auto sets the resolution and frame rate of an export.
//!
//! With a max size, Auto works out the max bitrate: size ÷ length × 0.97 − 128 kbps for audio. Each
//! resolution and frame rate needs a minimum bitrate to look clean. Below it, the picture turns blocky.
//! Auto picks the quality with the highest minimum that the max bitrate meets, using YouTube's table for
//! live streams. Like that table, it uses 60 fps only at 720p and above, and nothing smaller than 360p.
//!
//! Without a max size, Auto keeps the original resolution and frame rate.
//!
//! GIFs start at 480p and 20 fps. To fit a max size, Auto lowers the frame rate to 10 fps, then the
//! resolution. These values are RadClip's own, as no standard covers GIFs. GIF frame rates are limited to
//! ones that play evenly, because GIF stores frame times in hundredths of a second.

use crate::clip::{ClipOpts, Format};
use crate::encoders::{CpuReason, Encoders, FormatEnc};
use crate::logic::format::{dir_of, fmt3, stem};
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
frame rate you pick needs a 60 fps figure there, the 30 fps one is used. */
type Live = [(f64, f64, f64); 6];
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

/// What Auto can export with a max size, most demanding first: the sizes from the source's down to 360p
/// (YouTube's smallest), each at the source's frame rate and at 30 fps, with more than 30 fps only from
/// 720p up, as YouTube lists them. A size or frame rate you pick is the only one tried.
fn options(i: &PlanIn, min: &Live) -> Vec<(u32, f64)> {
    let (src_h, src_f) = (i.src.h, i.src.fps);
    let hs: Vec<u32> = match i.res {
        Some(r) => vec![r.min(src_h)],
        None => res_choices(src_h).into_iter().filter(|h| *h >= 360 || *h == src_h).collect(),
    };
    let rates = if let Some(f) = i.fps {
        vec![f.min(src_f)]
    } else {
        let fs = fps_choices(src_f, i.fmt);
        let at_most = |x: f64| fs.iter().copied().find(|f| *f <= x + 0.5).unwrap_or(src_f);
        let (hi, lo) = (at_most(60.0), at_most(30.0));
        if (hi - lo).abs() < 0.01 { vec![hi] } else { vec![hi, lo] }
    };
    let mut l: Vec<(u32, f64)> = hs
        .iter()
        .flat_map(|h| {
            let ok: Vec<f64> = rates.iter().copied().filter(|f| i.fps.is_some() || *h >= 720 || *f <= 30.5).collect();
            let ok = if ok.is_empty() { vec![rates[rates.len() - 1]] } else { ok };
            ok.into_iter().map(move |f| (*h, f))
        })
        .collect();
    let need = |(h, f): (u32, f64)| live(min, f64::from(h), f);
    // ties cost the same, so the higher frame rate, then the larger size
    l.sort_by(|a, b| need(*b).total_cmp(&need(*a)).then(b.1.total_cmp(&a.1)).then(b.0.cmp(&a.0)));
    l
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
    /// the size limit leaves noticeably low quality
    pub low: bool,
    pub audio: Vec<usize>,
    pub audio_kbps: f64,
    pub fps_locked: bool,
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
    let (min, rec) = tables(i.fmt == Format::H264);
    let src_rec = tables(!(i.src.codec.contains("HEVC") || i.src.codec == "AV1")).1;
    // the source's own video bitrate, scaled by YouTube's recommended bitrates for the export against
    // the source's size, frame rate and codec, with 15% for the quality a second encode loses
    let cap_at = |h: u32, f: f64| {
        let vk = i.src_kbps?;
        Some((vk * live(rec, f64::from(h), f) / live(src_rec, src_h, src_f) * 1.15).max(300.0))
    };
    let out =
        |h, f, est, low, cap| Plan { fmt: i.fmt, h, f, est, mb, low, audio: i.audio.clone(), audio_kbps: AUDIO_K, fps_locked: false, cap };
    if no_limit {
        // full resolution and frame rate (or your picks) at about the recording's own bitrate, or
        // YouTube's recommended one when the file doesn't say
        let h = i.res.map_or(i.src.h, |r| r.min(i.src.h));
        let f = i.fps.map_or(src_f, |f| f.min(src_f));
        let vk = cap_at(h, f).unwrap_or_else(|| live(rec, f64::from(h), f));
        return out(h, f, (vk + aud) * 1000.0 / 8.0 * dur, false, Some(vk));
    }
    let vk = (max_b * 8.0 / 1000.0 / dur * 0.97 - aud).max(30.0);
    // the most demanding option whose YouTube minimum the max bitrate meets, else the least demanding
    let opts = options(i, min);
    let need = |h: u32, f: f64| live(min, f64::from(h), f);
    let (h, f) = opts.iter().copied().find(|(h, f)| vk >= need(*h, *f)).unwrap_or(opts[opts.len() - 1]);
    let cap = cap_at(h, f);
    let used = cap.map_or(vk, |c| vk.min(c));
    // low quality: the size limit (not the source) leaves less than YouTube's minimum
    let low = cap.is_none_or(|c| vk < c) && vk < need(h, f);
    out(h, f, (used + aud) * 1000.0 / 8.0 * dur * 1.01, low, cap)
}

fn plan_gif(i: &PlanIn, dur: f64, mb: f64) -> Plan {
    let rates = gif_rates(i.src.fps);
    let last = rates[rates.len() - 1];
    let max_b = mb * 1e6;
    let ar = f64::from(i.src.w) / f64::from(i.src.h);
    // 480p and 20 fps to start, and to fit, 10 fps before a smaller picture: RadClip's own choices,
    // as no standard says what a GIF needs
    let h0 = i.res.unwrap_or(480).min(i.src.h);
    let want = i.fps.unwrap_or(20.0);
    let f0 = rates.iter().copied().find(|x| *x <= want).unwrap_or(last);
    let est = |h: u32, f: f64| f64::from(h) * f64::from(h) * ar * f * dur * 0.1;
    let (mut h, mut f) = (h0, f0);
    // to fit: Auto drops the frame rate from 20 straight to 10 and then the resolution; a picked rate stays
    if max_b > 0.0 {
        for _ in 0..20 {
            if est(h, f) <= max_b * 0.92 {
                break;
            }
            if i.fps.is_none() && f > 10.0 && rates.contains(&10.0) && h <= 360 {
                f = 10.0;
            } else if h > 64 {
                h = (((f64::from(h) * 0.85 / 2.0).round() * 2.0) as u32).max(64);
            } else {
                break;
            }
        }
    }
    let low = max_b > 0.0 && (f64::from(h) < f64::from(h0) * 0.75 || f < f0 * 0.6);
    let e = est(h, f);
    let e = if max_b > 0.0 { e.min(max_b.max(e * 0.5)) } else { e };
    Plan { fmt: i.fmt, h, f, est: e, mb, low, audio: vec![], audio_kbps: 128.0, fps_locked: i.fps.is_some(), cap: None }
}

/// The export's options. Height and frame rate are only set when they change from the source (GIF
/// always sets both).
pub fn export_opts(path: &str, (s, e): (f64, f64), src: &Source, p: &Plan) -> ClipOpts {
    let gif = p.fmt == Format::Gif;
    ClipOpts {
        path: path.into(),
        start: s,
        end: e,
        max_mb: p.mb,
        format: p.fmt,
        height: (gif || p.h < src.h).then_some(p.h),
        fps: (gif || (p.f - src.fps).abs() > 0.01).then_some(p.f),
        audio: p.audio.iter().map(|i| *i as u32).collect(),
        src_height: src.h,
        max_video_kbps: p.cap,
        fps_locked: p.fps_locked,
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

/// The resolution setting after switching format: a picked size doesn't carry over between GIF and
/// video. None keeps the setting.
pub fn res_after_format(was: Format, now: Format, res: Option<u32>, src_h: u32, auto_h: u32) -> Option<u32> {
    if (was == Format::Gif) == (now == Format::Gif) || res.is_none() {
        return None;
    }
    Some(if now == Format::Gif { src_h.min(480) } else { auto_h })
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

/// Diagnostics rows, one per video format.
pub fn diag_rows(e: &Encoders) -> Vec<DiagRow> {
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
    !e.ffmpeg || diag_rows(e).iter().any(|r| r.light == Light::Warn)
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
        assert_eq!((p.h, p.f, p.low), (1080, 60., false));
        near(p.cap.unwrap(), 7840. * 1.15);
        near(p.est, (p.cap.unwrap() + 128.) * 1000. / 8. * 30.);
        // no bitrate from the file: YouTube's recommended bitrate for the size and frame rate
        near(plan(&base()).cap.unwrap(), 17000.);
    }

    #[test]
    fn fits_the_limit() {
        let p = plan(&PlanIn { fmt: Format::Av1, mb: 10., ..base() });
        assert_eq!((p.h, p.f, p.audio_kbps, p.low), (720, 60., 128., false));
        for fmt in [Format::H264, Format::Hevc, Format::Av1] {
            for mb in [1., 4., 8., 25., 100.] {
                for len in [5., 30., 300.] {
                    if mb * 8000. / len >= 130. {
                        assert!(plan(&PlanIn { fmt, len, mb, ..base() }).est <= mb * 1e6);
                    }
                }
            }
        }
        let p = plan(&PlanIn { mb: 1., len: 300., ..base() });
        assert_eq!((p.h, p.f, p.audio_kbps), (360, 30., 128.));
        let p = plan(&PlanIn { mb: 1., len: 60., ..base() });
        assert_eq!((p.h, p.f, p.low), (360, 30., true));
        let p = plan(&PlanIn { mb: 1., len: 60., res: Some(2160), fps: Some(120.), ..base() });
        assert_eq!((p.h, p.f), (1080, 60.));
        let fit = |audio| {
            let p = plan(&PlanIn { mb: 3.95, len: 10., audio, ..base() });
            (p.h, p.f)
        };
        assert_eq!((fit(vec![0]), fit(vec![])), ((480, 30.), (720, 60.)));
    }

    #[test]
    fn the_most_demanding_row_that_fits() {
        // 30 s of 1080p60 in H.264; the max bitrate is the MB × 8000 ÷ 30 × 0.97 − 128
        let at = |mb| {
            let p = plan(&PlanIn { mb, ..base() });
            (p.h, p.f)
        };
        assert_eq!(at(25.), (1080, 60.)); // 6339 kbps: 1080p60 needs 6000
        assert_eq!(at(21.8), (1080, 30.)); // 5685: 1080p30 needs 5000, before 720p60's 3000
        assert_eq!(at(15.), (720, 60.)); // 3752
        assert_eq!(at(8.2), (480, 30.)); // 1993: 480p is 30 fps only
        // a picked frame rate stays
        let p = plan(&PlanIn { mb: 8.2, fps: Some(60.), ..base() });
        assert_eq!((p.h, p.f), (480, 60.));
    }

    #[test]
    fn hevc_and_av1_fit_more_than_h264_and_the_same_as_each_other() {
        // 30 s of 1080p60 in 18 MB: 4.5 Mbps for the video, under H.264's 6 for 1080p60 but over HEVC's 4
        let at = |fmt| {
            let p = plan(&PlanIn { fmt, mb: 18., ..base() });
            (p.h, p.f)
        };
        assert_eq!([at(Format::H264), at(Format::Hevc), at(Format::Av1)], [(720, 60.), (1080, 60.), (1080, 60.)]);
    }

    #[test]
    fn gifs() {
        let g = |mb, fps| plan(&PlanIn { fmt: Format::Gif, len: 5., mb, fps, ..base() });
        let p = g(5., None);
        assert_eq!((p.h, p.f, p.low, p.fps_locked), (480, 20., false, false));
        let p = g(2., None);
        assert_eq!((p.h, p.f, p.low), (346, 10., true));
        let p = g(2., Some(20.));
        assert!(p.f == 20. && p.fps_locked && p.h < 346);
        let o = export_opts("a", (0., 5.), &base().src, &p);
        assert_eq!((o.height, o.fps, o.max_video_kbps), (Some(p.h), Some(20.), None));
    }

    #[test]
    fn export_options() {
        let o = export_opts("a", (1., 11.), &base().src, &plan(&base()));
        assert_eq!((o.height, o.fps, o.max_mb, o.audio_kbps), (None, None, 0., 128.));
        assert_eq!(res_after_format(Format::H264, Format::Gif, Some(1080), 1440, 1080), Some(480));
        assert_eq!(res_after_format(Format::Gif, Format::Av1, Some(480), 1440, 1080), Some(1080));
        assert_eq!(res_after_format(Format::H264, Format::Av1, Some(720), 1440, 1080), None);
    }

    #[test]
    fn text() {
        assert_eq!(["20", "20,5", "8.25 MB", "", "abc"].map(parse_mb), [20., 20.5, 8.25, 0., 0.]);
        assert_eq!([len_text(9.64), len_text(65.3)], ["9.6 s", "1:05.3"]);
        assert_eq!(export_error("cancelled"), None);
        assert_eq!(export_error("ffmpeg failed\n[h264_nvenc @ 0x1] No capable devices found\n").unwrap(), "No capable devices found");
        assert_eq!(export_error(&"x".repeat(200)).unwrap().chars().count(), 89);
        assert_eq!(save_path(r"C:\V\Game - Replay.mp4", "Game - Replay.mp4", "_clip.mp4"), r"C:\V\Game - Replay_clip.mp4");
    }
}
