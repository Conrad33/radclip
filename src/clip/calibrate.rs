//! Measures Auto's thresholds: `cargo xtask calibrate-auto <clips folder> --ffmpeg <ffmpeg with libvmaf>`
//! runs `calibrate_auto` below. For each clip, format, frame rate (the original's, at most 60, and 30)
//! and resolution Auto can pick, it exports the whole clip through the app's own export at a sweep of
//! bitrates, scores each export against the original with VMAF, and prints where each resolution
//! starts looking better than the next one down, and how many points the current thresholds lose
//! against the best pick at each bitrate.
//!
//! The exports use the encoder the app would use on this PC (a graphics card's, if it has one), and
//! no audio, so the bitrate is all video.

use super::*;
use crate::logic::clip as lc;
use crate::logic::format::fps_str;
use crate::logic::frames::median;
use crate::probe;
use std::collections::BTreeMap;

/// Video bitrates tried, kbps: about 1.5× apart, from under every threshold to over 1080p at 60 fps.
const SWEEP: [f64; 12] = [250., 400., 600., 900., 1300., 2000., 3000., 4500., 6500., 9500., 14000., 20000.];

/// One export and its score.
#[derive(Clone, Debug)]
struct Score {
    clip: String,
    fmt: Format,
    f: f64,
    h: u32,
    /// the bitrate asked for, and the one the file came out at
    kbps: f64,
    real: f64,
    vmaf: f64,
}

/// Scores an export against the same stretch of the original with VMAF's default model (vmaf_v0.6.1,
/// made for a 1080p TV at three times its height). As Netflix does to compare sizes, both are scaled to
/// the original's height (bicubic) first, at most 1080p, the size the model was made for, and the export
/// is brought back to the original's frame rate by repeating frames, so a smaller size or lower frame
/// rate counts against it as it would on screen.
fn vmaf_args(o: &ClipOpts, dur: f64, (src_w, src_fps): (u32, f64), export: &Path, log: &str, threads: usize) -> Vec<String> {
    let mut a = sv(&["-hide_banner", "-nostdin", "-y", "-loglevel", "error"]);
    a.extend(["-i".into(), export.to_string_lossy().into_owned()]);
    a.extend(["-ss".into(), fmt_t(o.start), "-t".into(), fmt_t(dur), "-i".into(), o.path.clone()]);
    let h = o.src_height.min(1080);
    // both to the same size, worked out here: scaling the export with -2 can land 2 pixels off (854×480
    // to 1080 high is 1922 wide, not 1920)
    let w = (f64::from(src_w) * f64::from(h) / f64::from(o.src_height.max(1)) / 2.0).round() as u32 * 2;
    let to = format!("scale={w}:{h}:flags=bicubic,format=yuv420p");
    let graph = [
        format!("[1:v]setpts=PTS-STARTPTS,{to}[r]"),
        format!("[0:v]setpts=PTS-STARTPTS,fps={src_fps},{to}[d]"),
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

/// VMAF's score (0 to 100) for an export, run in `dir`, where it leaves its log.
fn vmaf(o: &ClipOpts, dur: f64, src: (u32, f64), export: &Path, dir: &Path) -> Result<f64, String> {
    let log = "vmaf.json";
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let out = process::ffmpeg()
        .args(vmaf_args(o, dur, src, export, log, threads))
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg didn't start: {e}"))?;
    if !out.status.success() {
        return Err(error_tail(&String::from_utf8_lossy(&out.stderr)));
    }
    let text = std::fs::read_to_string(dir.join(log)).map_err(|e| e.to_string())?;
    vmaf_mean(&text).ok_or_else(|| "Couldn't read the VMAF score".into())
}

/// The clips in a folder: the video files RadPlayer reads, by name.
fn clips(dir: &Path) -> Vec<PathBuf> {
    let video = |p: &Path| {
        p.extension().is_some_and(|e| ["mp4", "mkv", "mov", "webm", "avi", "ts"].contains(&e.to_string_lossy().to_lowercase().as_str()))
    };
    let mut l: Vec<PathBuf> =
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && video(p)).collect();
    l.sort();
    l
}

/// Numbers from an environment variable, comma separated, or `all` when it isn't set.
fn list(name: &str, all: &[f64]) -> Vec<f64> {
    std::env::var(name).ok().filter(|s| !s.trim().is_empty()).map_or_else(
        || all.to_vec(),
        |s| s.split(',').map(|x| x.trim().parse().unwrap_or_else(|_| panic!("{name}: {x:?} isn't a number"))).collect(),
    )
}

/// The formats asked for: H.264, HEVC and AV1 when none are, and GIF only when asked for.
fn formats() -> Vec<Format> {
    let s = std::env::var("RADPLAYER_CALIBRATE_FORMATS").unwrap_or_default();
    if s.trim().is_empty() {
        return vec![Format::H264, Format::Hevc, Format::Av1];
    }
    [Format::H264, Format::Hevc, Format::Av1, Format::Gif]
        .into_iter()
        .filter(|f| s.split(',').any(|x| x.trim().eq_ignore_ascii_case(lc::name(*f).replace('.', "").as_str())))
        .collect()
}

/// Exports and scores every clip in `RADPLAYER_CALIBRATE_CLIPS` at every format, frame rate, resolution
/// and bitrate. `RADPLAYER_CALIBRATE_FORMATS` (h264,hevc,av1), `RADPLAYER_CALIBRATE_KBPS` and
/// `RADPLAYER_CALIBRATE_HEIGHTS` (lists), and `RADPLAYER_CALIBRATE_SOURCE_FPS_ONLY` (set to anything)
/// narrow it down.
#[test]
#[ignore = "exports and scores clips for hours: run it with cargo xtask calibrate-auto"]
fn calibrate_auto() {
    let dir = PathBuf::from(std::env::var("RADPLAYER_CALIBRATE_CLIPS").expect("set RADPLAYER_CALIBRATE_CLIPS to a folder of clips"));
    let clips = clips(&dir);
    assert!(!clips.is_empty(), "no videos in {}", dir.display());
    let sweep: Vec<f64> = list("RADPLAYER_CALIBRATE_KBPS", &SWEEP);
    let heights = list("RADPLAYER_CALIBRATE_HEIGHTS", &[]);
    let source_fps_only = std::env::var_os("RADPLAYER_CALIBRATE_SOURCE_FPS_ONLY").is_some();
    let fmts = formats();
    let work = clip_dir().join(format!("calibrate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("makes a working folder");
    let enc = encoders::detect();
    for f in &fmts {
        println!("{}: {}", lc::name(*f), enc.hw(*f).unwrap_or("the CPU encoder"));
    }
    let st = ClipState::default();
    let quiet: OnProgress = Arc::new(|_| {});
    let mut scores = vec![];
    for path in &clips {
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let p = probe::probe(&path.to_string_lossy()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let v = p.tracks.iter().find(|t| t.kind == "Video").unwrap_or_else(|| panic!("{name}: no video"));
        let (Some(src_h), Some(src_fps), Some(dur)) = (v.height, v.fps, p.duration) else {
            panic!("{name}: no size, frame rate or length")
        };
        let src_h = u32::try_from(src_h).expect("a sane height");
        let src_w = v.width.and_then(|w| u32::try_from(w).ok()).unwrap_or(src_h * 16 / 9);
        for &fmt in &fmts {
            if fmt == Format::Gif {
                scores.extend(gifs(&st, &quiet, (path, &name), (src_w, src_h, src_fps, dur), &heights, &work));
                continue;
            }
            let keep = lc::default_fps(src_fps, fmt);
            let low = lc::fps_choices(src_fps, fmt).into_iter().find(|x| *x <= 30.5).unwrap_or(keep);
            let rates = if (keep - low).abs() < 0.01 || source_fps_only { vec![keep] } else { vec![keep, low] };
            let hs = lc::res_options(src_h, fmt).into_iter().filter(|h| heights.is_empty() || heights.contains(&f64::from(*h)));
            let hs: Vec<u32> = hs.collect();
            for &f in &rates {
                for &h in &hs {
                    for &kbps in &sweep {
                        let o = ClipOpts {
                            path: path.to_string_lossy().into_owned(),
                            start: 0.0,
                            end: dur,
                            max_mb: 0.0,
                            format: fmt,
                            height: (h < src_h).then_some(h),
                            fps: ((f - src_fps).abs() > 0.01).then_some(f),
                            audio: vec![],
                            src_height: src_h,
                            max_video_kbps: None,
                            audio_kbps: 0.0,
                            sounds: vec![],
                            shot: None,
                        };
                        // the size whose bitrate is `kbps`, as `start_video_kbps` works it out
                        let target = (kbps * 1000.0 / 8.0 * dur / 0.97) as u64;
                        let file = work.join("clip.mp4");
                        st.export_video(&quiet, &o, dur, target, &file, &work, None)
                            .unwrap_or_else(|e| panic!("{name} {fmt:?} {h}p {f} fps {kbps}: {e}"));
                        let real = std::fs::metadata(&file).map_or(0.0, |m| m.len() as f64 * 8.0 / 1000.0 / dur);
                        let s = vmaf(&o, dur, (src_w, src_fps), &file, &work)
                            .unwrap_or_else(|e| panic!("{name} {fmt:?} {h}p {f} fps {kbps}: {e}"));
                        let _ = std::fs::remove_file(&file);
                        println!("{name}\t{}\t{} fps\t{h}p\t{kbps} kbps\t{real:.0} kbps\tVMAF {s:.2}", lc::name(fmt), fps_str(f));
                        scores.push(Score { clip: name.clone(), fmt, f, h, kbps, real, vmaf: s });
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    println!("\n{}", report(&scores));
}

/// GIF frame rates tried, all ones that play evenly (`lc::gif_rates`).
const GIF_FPS: [f64; 3] = [20., 12.5, 10.];

/// A clip made into GIFs at each size (480p, 360p and 240p, or `heights`) and frame rate, without a
/// max size, and scored. A GIF has no bitrate to set, so `kbps` and `real` are both the size it came
/// out at, per second.
fn gifs(
    st: &ClipState,
    quiet: &OnProgress,
    (path, name): (&Path, &str),
    (src_w, src_h, src_fps, dur): (u32, u32, f64, f64),
    heights: &[f64],
    work: &Path,
) -> Vec<Score> {
    let mut out = vec![];
    let hs = [480, 360, 240].into_iter().filter(|h| *h <= src_h && (heights.is_empty() || heights.contains(&f64::from(*h))));
    for h in hs {
        for f in list("RADPLAYER_CALIBRATE_GIF_FPS", &GIF_FPS) {
            let o = ClipOpts {
                path: path.to_string_lossy().into_owned(),
                start: 0.0,
                end: dur,
                max_mb: 0.0,
                format: Format::Gif,
                height: Some(h),
                fps: Some(f),
                audio: vec![],
                src_height: src_h,
                max_video_kbps: None,
                audio_kbps: 0.0,
                sounds: vec![],
                shot: None,
            };
            let file = work.join("clip.gif");
            st.export_gif(quiet, &o, dur, 0, &file, None).unwrap_or_else(|e| panic!("{name} GIF {h}p {f} fps: {e}"));
            let real = std::fs::metadata(&file).map_or(0.0, |m| m.len() as f64 * 8.0 / 1000.0 / dur);
            let scored = lossless(&file, work);
            let s = vmaf(&o, dur, (src_w, src_fps), &scored, work).unwrap_or_else(|e| panic!("{name} GIF {h}p {f} fps: {e}"));
            let _ = std::fs::remove_file(&file);
            let _ = std::fs::remove_file(&scored);
            println!("{name}\tGIF\t{} fps\t{h}p\t{real:.0} kbps\t{real:.0} kbps\tVMAF {s:.2}", fps_str(f));
            out.push(Score { clip: name.to_owned(), fmt: Format::Gif, f, h, kbps: real, real, vmaf: s });
        }
    }
    out
}

/// The GIF as lossless H.264 (4:4:4), made by the ffmpeg in `RADPLAYER_CALIBRATE_GIF_FFMPEG`, for an
/// ffmpeg with libvmaf that can't read GIFs; the GIF itself when it isn't set.
fn lossless(gif: &Path, work: &Path) -> PathBuf {
    let Some(ff) = std::env::var_os("RADPLAYER_CALIBRATE_GIF_FFMPEG") else { return gif.to_path_buf() };
    let out = work.join("clip.mkv");
    let a = ["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"];
    let st = std::process::Command::new(ff)
        .args(a)
        .arg(gif)
        .args(["-c:v", "libx264", "-qp", "0", "-preset", "ultrafast", "-pix_fmt", "yuv444p"])
        .arg(&out)
        .status()
        .expect("runs the GIF ffmpeg");
    assert!(st.success(), "couldn't convert {}", gif.display());
    out
}

/// What `calibrate_auto` prints at the end: the results, where each resolution starts beating the
/// next one down, and what the current thresholds lose against the best pick.
fn report(scores: &[Score]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Results\nclip\tformat\tfps\theight\tkbps\treal kbps\tVMAF");
    for s in scores {
        let _ = writeln!(out, "{}\t{}\t{}\t{}\t{}\t{:.0}\t{:.2}", s.clip, lc::name(s.fmt), fps_str(s.f), s.h, s.kbps, s.real, s.vmaf);
    }
    let _ = writeln!(out, "\nWhere each resolution starts beating the next one down (kbps; median of the clips, and each clip's)");
    let _ = writeln!(out, "format\tfps\theight\tvs\tmedian\tclips");
    for ((fmt, f, h, lower), ks) in crossovers(scores) {
        let each: Vec<String> = ks.iter().map(|k| k.map_or_else(|| "never".into(), |k| format!("{k:.0}"))).collect();
        let found: Vec<f64> = ks.iter().flatten().copied().collect();
        let m = if found.is_empty() { "never".into() } else { format!("{:.0}", median(&found)) };
        let _ = writeln!(out, "{}\t{}\t{h}p\t{lower}p\t{m}\t{}", lc::name(fmt), fps_str(f as f64 / 1000.0), each.join(" "));
    }
    let _ = writeln!(
        out,
        "\nWhere the original's frame rate starts beating 30 fps, each at its best resolution (kbps; median, and each clip's)"
    );
    let _ = writeln!(out, "format\tmedian\tclips");
    for (fmt, ks) in fps_crossovers(scores) {
        let each: Vec<String> = ks.iter().map(|k| k.map_or_else(|| "never".into(), |k| format!("{k:.0}"))).collect();
        let found: Vec<f64> = ks.iter().flatten().copied().collect();
        let m = if found.is_empty() { "never".into() } else { format!("{:.0}", median(&found)) };
        let _ = writeln!(out, "{}\t{m}\t{}", lc::name(fmt), each.join(" "));
    }
    let _ = writeln!(out, "\nThe best pick at each bitrate, per clip (height and frame rate)");
    let _ = writeln!(out, "format\tkbps\tpicks");
    for ((fmt, kbps), picks) in best_picks(scores) {
        let _ = writeln!(out, "{}\t{}\t{}", lc::name(fmt), kbps as f64 / 1000.0, picks.join(" "));
    }
    let _ = writeln!(out, "\nVMAF points the current thresholds' pick loses against the best pick (mean of the clips, and the most)");
    let _ = writeln!(out, "format\tkbps\tmean\tmost");
    for ((fmt, kbps), losses) in losses(scores) {
        let most = losses.iter().copied().fold(0.0, f64::max);
        let _ = writeln!(
            out,
            "{}\t{}\t{:.2}\t{most:.2}",
            lc::name(fmt),
            kbps as f64 / 1000.0,
            losses.iter().sum::<f64>() / losses.len() as f64
        );
    }
    out
}

/// A map key for a frame rate or bitrate: thousandths, so floats can be keys.
fn key(x: f64) -> u64 {
    (x * 1000.0).round() as u64
}

/// For each format, frame rate (in thousandths) and pair of neighbouring resolutions: per clip, the
/// lowest bitrate from which the larger scores at least as high as the smaller at every bitrate
/// tried, or None when it never does.
fn crossovers(scores: &[Score]) -> BTreeMap<(Format, u64, u32, u32), Vec<Option<f64>>> {
    // a clip, format and frame rate's scores, by height and then bitrate
    type BySize = BTreeMap<u32, BTreeMap<u64, f64>>;
    let mut by: BTreeMap<(String, Format, u64), BySize> = BTreeMap::new();
    for s in scores {
        by.entry((s.clip.clone(), s.fmt, key(s.f))).or_default().entry(s.h).or_default().insert(key(s.kbps), s.vmaf);
    }
    let mut out: BTreeMap<(Format, u64, u32, u32), Vec<Option<f64>>> = BTreeMap::new();
    for ((_, fmt, f), sizes) in by {
        let hs: Vec<u32> = sizes.keys().copied().collect();
        for w in hs.windows(2) {
            let (lower, h) = (w[0], w[1]);
            let (big, small) = (&sizes[&h], &sizes[&lower]);
            // from the top bitrate down, while the larger holds its own
            let mut from = None;
            for (k, v) in big.iter().rev() {
                match small.get(k) {
                    Some(s) if v >= s => from = Some(*k as f64 / 1000.0),
                    Some(_) => break,
                    None => {}
                }
            }
            out.entry((fmt, f, h, lower)).or_default().push(from);
        }
    }
    out
}

/// A clip, format and bitrate's best score at each frame rate (in thousandths), with its height.
type BestByFps = BTreeMap<(String, Format, u64), BTreeMap<u64, (f64, u32)>>;

fn best_by_fps(scores: &[Score]) -> BestByFps {
    let mut by = BestByFps::new();
    for s in scores {
        let e = by.entry((s.clip.clone(), s.fmt, key(s.kbps))).or_default().entry(key(s.f)).or_insert((f64::MIN, s.h));
        if s.vmaf > e.0 {
            *e = (s.vmaf, s.h);
        }
    }
    by
}

/// For each format, per clip with two frame rates: the lowest bitrate from which the original's rate,
/// at its best resolution, scores at least as high as 30 fps at its best, at every bitrate tried.
fn fps_crossovers(scores: &[Score]) -> BTreeMap<Format, Vec<Option<f64>>> {
    let mut per: BTreeMap<(String, Format), BTreeMap<u64, (f64, f64)>> = BTreeMap::new();
    for ((clip, fmt, k), rates) in best_by_fps(scores) {
        if rates.len() < 2 {
            continue;
        }
        let (low, high) = (rates.values().next().map_or(0.0, |x| x.0), rates.values().last().map_or(0.0, |x| x.0));
        per.entry((clip, fmt)).or_default().insert(k, (high, low));
    }
    let mut out: BTreeMap<Format, Vec<Option<f64>>> = BTreeMap::new();
    for ((_, fmt), ks) in per {
        let mut from = None;
        for (k, (high, low)) in ks.iter().rev() {
            if high < low {
                break;
            }
            from = Some(*k as f64 / 1000.0);
        }
        out.entry(fmt).or_default().push(from);
    }
    out
}

/// For each format and bitrate (in thousandths): per clip, the height and frame rate that scored
/// highest, as "720p60".
fn best_picks(scores: &[Score]) -> BTreeMap<(Format, u64), Vec<String>> {
    let mut out: BTreeMap<(Format, u64), Vec<String>> = BTreeMap::new();
    for ((_, fmt, k), rates) in best_by_fps(scores) {
        let best = rates.iter().max_by(|a, b| a.1.0.total_cmp(&b.1.0));
        if let Some((f, (_, h))) = best {
            out.entry((fmt, k)).or_default().push(format!("{h}p{}", fps_str(*f as f64 / 1000.0)));
        }
    }
    out
}

/// For each format and bitrate (in thousandths), per clip and frame rate Auto could use: how many
/// VMAF points the size and frame rate the current thresholds pick score under the best one tried.
fn losses(scores: &[Score]) -> BTreeMap<(Format, u64), Vec<f64>> {
    let mut by: BTreeMap<(String, Format, u64), Vec<&Score>> = BTreeMap::new();
    for s in scores {
        by.entry((s.clip.clone(), s.fmt, key(s.kbps))).or_default().push(s);
    }
    let mut out: BTreeMap<(Format, u64), Vec<f64>> = BTreeMap::new();
    for ((_, fmt, k), l) in by {
        let best = l.iter().map(|s| s.vmaf).fold(0.0, f64::max);
        let src_h = l.iter().map(|s| s.h).max().unwrap_or(0);
        // the original's rate is the highest one tried
        let src_fps = l.iter().map(|s| s.f).fold(0.0, f64::max);
        let src = lc::Source { w: 0, h: src_h, fps: src_fps, codec: String::new() };
        let kbps = k as f64 / 1000.0;
        let f = lc::auto_fps(&src, fmt, Some(kbps));
        let h = lc::auto_res(src_h, fmt, kbps, f);
        if let Some(p) = l.iter().find(|s| s.h == h && (s.f - f).abs() < 0.01) {
            out.entry((fmt, k)).or_default().push(best - p.vmaf);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> ClipOpts {
        ClipOpts {
            path: r"D:\Videos\match.mkv".into(),
            start: 10.0,
            end: 30.0,
            max_mb: 0.0,
            format: Format::H264,
            height: None,
            fps: None,
            audio: vec![],
            src_height: 1080,
            max_video_kbps: None,
            audio_kbps: 0.0,
            sounds: vec![],
            shot: None,
        }
    }

    #[test]
    fn vmaf_scores_the_export_against_the_same_stretch_of_the_original() {
        let a = vmaf_args(&opts(), 20.0, (1920, 60.0), Path::new(r"C:\T\clip.mp4"), "vmaf.json", 8).join(" ");
        assert!(a.contains(r"-i C:\T\clip.mp4 -ss 10.000 -t 20.000 -i D:\Videos\match.mkv"), "{a}");
        assert!(a.contains("[1:v]setpts=PTS-STARTPTS,scale=1920:1080:flags=bicubic,format=yuv420p[r]"), "{a}");
        assert!(a.contains("[0:v]setpts=PTS-STARTPTS,fps=60,scale=1920:1080:flags=bicubic,format=yuv420p[d]"), "{a}");
        assert!(a.contains("[d][r]libvmaf=log_fmt=json:log_path=vmaf.json:n_threads=8 -an -f null"), "{a}");
        let log = r#"{"version": "3.2.1", "pooled_metrics": {"vmaf": {"min": 80.1, "max": 99.0, "mean": 93.25}}}"#;
        assert_eq!(vmaf_mean(log), Some(93.25));
        assert_eq!(vmaf_mean("{}"), None);
        // scored at 1080p at most, the size VMAF's model was made for
        let a = vmaf_args(&ClipOpts { src_height: 2160, ..opts() }, 20.0, (3840, 60.0), Path::new("c"), "v.json", 8).join(" ");
        assert!(a.contains("scale=1920:1080:flags=bicubic") && !a.contains("2160"), "{a}");
    }

    #[test]
    fn the_report_finds_crossovers_and_losses() {
        let s = |h, kbps: f64, vmaf| Score { clip: "a".into(), fmt: Format::H264, f: 30.0, h, kbps, real: kbps, vmaf };
        // 720p beats 480p from 3000 kbps on
        let scores =
            vec![s(720, 1000., 60.), s(480, 1000., 70.), s(720, 3000., 85.), s(480, 3000., 80.), s(720, 9000., 95.), s(480, 9000., 85.)];
        let c = crossovers(&scores);
        assert_eq!(c[&(Format::H264, 30_000, 720, 480)], [Some(3000.)]);
        // the thresholds pick 480p at 1000 kbps (best), and 720p at 3000 and 9000 (best)
        let l = losses(&scores);
        assert_eq!(l[&(Format::H264, 1_000_000)], [0.0]);
        assert_eq!(l[&(Format::H264, 3_000_000)], [0.0]);
        // one frame rate only: no frame rate comparison, and the best pick is 720p30 at 3000
        assert!(fps_crossovers(&scores).is_empty());
        assert_eq!(best_picks(&scores)[&(Format::H264, 3_000_000)], ["720p30"]);
        let mut two = scores.clone();
        two.extend([(720, 1000., 50.), (720, 3000., 90.), (720, 9000., 96.)].map(|(h, kbps, vmaf)| Score { f: 60.0, ..s(h, kbps, vmaf) }));
        assert_eq!(fps_crossovers(&two)[&Format::H264], [Some(3000.)]);
        let r = report(&scores);
        assert!(r.contains("H.264\t30\t720p\t480p\t3000\t3000"), "{r}");
    }
}
