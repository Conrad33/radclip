//! Preview images: the timeline's sprite sheet and the Up next list's thumbnails, both cached on
//! disk and made from keyframes only, so even long files take moments.

use crate::{clip, process};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;

/// A cache file name for a video: a hash of its path, size and modified time, so an edited or replaced
/// file gets new entries. FNV-1a, because unlike the standard library's hasher its output never
/// changes between builds, so the cache survives app updates.
fn cache_key(path: &str, meta: &std::fs::Metadata) -> String {
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    format!("{:016x}", fnv1a(format!("{path}|{}|{mtime}", meta.len()).as_bytes()))
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

// ---------- timeline previews ----------

#[derive(Debug, PartialEq)]
pub struct Thumbs {
    pub sheet: String,
    pub cols: u32,
    pub rows: u32,
    pub count: u32,
    pub interval: f64,
    pub w: u32,
    pub h: u32,
}

/// The sheet's layout: up to 100 frames 240 px wide, at least a second apart, 10 to a row.
fn sheet_layout(duration: f64, src_w: u32, src_h: u32) -> (u32, u32, u32, u32, f64) {
    let w = 240u32;
    let h = ((f64::from(w) * f64::from(src_h) / f64::from(src_w) / 2.0).round() as u32 * 2).max(2);
    let interval = (duration / 100.0).max(1.0);
    let count = ((duration / interval).ceil() as u32).clamp(1, 100);
    let cols = 10u32.min(count);
    (w, h, cols, count, interval)
}

/// Makes (or reuses) a sprite sheet of preview frames for the timeline. A recording's stops being made
/// once `go_on` says so.
pub fn timeline(path: &str, duration: f64, src_w: u32, src_h: u32, go_on: &dyn Fn() -> bool) -> Result<Thumbs, String> {
    if duration.is_nan() || duration <= 0.0 || src_w == 0 || src_h == 0 {
        return Err("no video".into());
    }
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let (w, h, cols, count, interval) = sheet_layout(duration, src_w, src_h);
    let rows = count.div_ceil(cols);
    let dir = clip::clip_dir();
    let _ = std::fs::create_dir_all(&dir);
    let sheet = dir.join(format!("thumbs_{}.jpg", cache_key(path, &meta)));
    let out = Thumbs { sheet: sheet.to_string_lossy().into_owned(), cols, rows, count, interval, w, h };
    if sheet.exists() {
        return Ok(out);
    }
    if crate::e4d::is_recording(path) {
        return recorded_timeline(path, out, go_on);
    }
    let part = sheet.with_extension("jpg.part");
    let ok = process::run(
        process::ffmpeg_background()
            .args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-skip_frame", "nokey", "-i", path, "-an", "-sn", "-vf"])
            .arg(format!("fps=1/{interval},scale={w}:{h},tile={cols}x{rows}"))
            .args(["-frames:v", "1", "-q:v", "4", "-f", "image2"])
            .arg(&part)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    );
    if !ok {
        let _ = std::fs::remove_file(&part);
        return Err("couldn't make previews".into());
    }
    std::fs::rename(&part, &sheet).map_err(|e| e.to_string())?;
    Ok(out)
}

/// The sheet of a recording. One that lacks some of the game's files is made again the next time.
fn recorded_timeline(path: &str, mut out: Thumbs, go_on: &dyn Fn() -> bool) -> Result<Thumbs, String> {
    let at: Vec<f64> = (0..out.count).map(|i| (f64::from(i) + 0.5) * out.interval).collect();
    let (sheet, whole) = crate::e4d::Filmed::small(path, false, go_on)?.sheet(&at, (out.w, out.h), out.cols, go_on)?;
    if !whole {
        out.sheet = Path::new(&out.sheet).with_extension("part.jpg").to_string_lossy().into_owned();
    }
    save(&sheet, Path::new(&out.sheet))?;
    Ok(out)
}

/// Writes a picture so that there's never half of one there.
fn save(p: &crate::picture::Pixels, to: &Path) -> Result<(), String> {
    let part = to.with_extension("jpg.part");
    let jpg = crate::picture::jpeg(p).map_err(|e| e.to_string())?;
    std::fs::write(&part, jpg).and_then(|()| std::fs::rename(&part, to)).map_err(|e| e.to_string())
}

// ---------- Up next thumbnails ----------

pub struct ListThumb {
    /// Path of the cached JPG, if a frame could be read.
    pub thumb: Option<String>,
    /// Length in seconds, if ffmpeg could read it.
    pub dur: Option<f64>,
    /// some of the game's files a recording's picture needs aren't on this computer
    pub lacks: bool,
}

/// Where Up next thumbnails are kept between runs.
pub fn list_dir() -> PathBuf {
    crate::settings::dir().join("thumbs")
}

const LIST_KEEP: usize = 20_000;

/// Deletes the oldest cached thumbnails once there are more than `LIST_KEEP` videos' worth.
fn prune_list() {
    let Ok(rd) = std::fs::read_dir(list_dir()) else { return };
    let mut entries: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "dur"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if entries.len() <= LIST_KEEP {
        return;
    }
    entries.sort();
    let extra = entries.len() - (LIST_KEEP * 9 / 10);
    for (_, p) in entries.into_iter().take(extra) {
        let _ = std::fs::remove_file(p.with_extension("jpg"));
        let _ = std::fs::remove_file(&p);
    }
}

/// Thumbnail and length for one file in the Up next list, cached on disk by path, size and date.
/// Only one keyframe is decoded, so this takes a fraction of a second even for long files. `download` is for
/// a recording: whether what its picture needs may be downloaded.
pub fn list_thumb(path: &str, download: bool) -> Result<ListThumb, String> {
    static PRUNED: OnceLock<()> = OnceLock::new();
    PRUNED.get_or_init(|| {
        std::thread::spawn(prune_list);
    });
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let dir = list_dir();
    let _ = std::fs::create_dir_all(&dir);
    let base = dir.join(cache_key(path, &meta));
    let jpg = base.with_extension("jpg");
    let durf = base.with_extension("dur");
    let found = |dur: Option<f64>| ListThumb { thumb: jpg.exists().then(|| jpg.to_string_lossy().into_owned()), dur, lacks: false };
    let part = base.with_extension("jpg.part");
    let grab = |at: f64| {
        let ok = process::run(
            process::ffmpeg_background()
                .args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-skip_frame", "nokey", "-noaccurate_seek", "-ss"])
                .arg(format!("{at:.3}"))
                .args(["-i", path, "-an", "-sn", "-dn", "-frames:v", "1", "-vf", "scale=240:-2", "-q:v", "5", "-f", "image2"])
                .arg(&part)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        );
        let made = ok && part.exists() && std::fs::rename(&part, &jpg).is_ok();
        if !made {
            let _ = std::fs::remove_file(&part);
        }
        made
    };
    // an audio file's picture is its cover, if it has one
    let audio = crate::folder::is_audio(Path::new(path));
    if let Ok(s) = std::fs::read_to_string(&durf) {
        // cached with no picture, maybe by a version that didn't try the first keyframe
        if !jpg.exists() && !audio && !crate::e4d::is_recording(path) {
            grab(0.0);
        }
        return Ok(found(s.trim().parse().ok().filter(|d: &f64| *d > 0.0)));
    }
    if crate::e4d::is_recording(path) {
        let mut film = crate::e4d::Filmed::small(path, download, || true)?;
        let dur = film.duration();
        let (w, h, ..) = sheet_layout(dur, crate::e4d::SIZE.0, crate::e4d::SIZE.1);
        // made again later if some of the game's files aren't here
        let whole = match film.sheet(&[(dur * 0.1).min(30.0)], (w, h), 1, &|| true) {
            Ok((p, whole)) => save(&p, &jpg).is_ok() && whole,
            Err(_) => false,
        };
        if whole {
            let _ = std::fs::write(&durf, format!("{dur:.3}"));
        }
        return Ok(ListThumb { lacks: !whole, ..found(Some(dur)) });
    }
    // 1. the length, from the file's header
    let probe = crate::probe::probe(path).ok();
    let dur = probe.as_ref().and_then(|p| p.duration).filter(|d| *d > 0.0);
    if probe.is_some_and(|p| !p.tracks.iter().any(|t| t.kind == "Video")) {
        let _ = cover_thumb(path, &part) && std::fs::rename(&part, &jpg).is_ok();
    } else {
        // 2. one keyframe about 10% in (at most 30 s), scaled to 240 px wide. A video with no keyframe
        // from there on (a short clip, or a recording with one keyframe at the start) gives no frame and
        // still succeeds: the first keyframe then
        let at = dur.map_or(0.0, |d| (d * 0.1).min(30.0));
        let _ = grab(at) || (at > 0.0 && grab(0.0));
    }
    let _ = std::fs::write(&durf, dur.map_or_default(|d| format!("{d:.3}")));
    Ok(found(dur))
}

/// An audio file's cover as a list thumbnail (240 px across or down) in `to`; false if it has none.
fn cover_thumb(path: &str, to: &Path) -> bool {
    let Some(bytes) = crate::av::Input::open(path).ok().and_then(|i| i.cover()) else { return false };
    let jpg = crate::picture::decode(&bytes, 240).and_then(|p| crate::picture::jpeg(&p));
    jpg.is_ok_and(|j| std::fs::write(to, j).is_ok())
}

// ---------- Diagnostics (About) ----------

/// The thumbnail cache's size, for About's Diagnostics.
#[derive(Default)]
pub struct CacheInfo {
    pub videos: u64,
    pub bytes: u64,
}

pub fn cache_info() -> CacheInfo {
    let mut c = CacheInfo::default();
    for e in std::fs::read_dir(list_dir()).into_iter().flatten().flatten() {
        if let Ok(m) = e.metadata() {
            c.bytes += m.len();
            if e.path().extension().is_some_and(|x| x == "dur") {
                c.videos += 1;
            }
        }
    }
    c
}

/// The clips in test/media/formats, one in each container and codec RadPlayer reads, made by
/// tools/make-format-clips.sh. Each is 2 s at 30 fps.
#[cfg(test)]
pub fn format_clips() -> Vec<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("test/media/formats");
    // the audio files there are for playback
    let mut v: Vec<String> = std::fs::read_dir(&dir)
        .expect("test/media/formats")
        .flatten()
        .map(|e| e.path())
        .filter(|p| !crate::folder::is_audio(p))
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    v.sort();
    assert!(v.len() >= 10, "{} clips in {}", v.len(), dir.display());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With the ffmpeg.exe RadPlayer ships: the Up next thumbnail, the seek bar's previews and the
    /// length, in each format. Their caches are cleared first, so ffmpeg runs every time.
    #[test]
    fn an_audio_files_cover_is_its_thumbnail() {
        // SAFETY: starting COM on this test's thread, for the imaging component.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("test/media/formats");
        let to = std::env::temp_dir().join(format!("radplayer-cover-test-{}.jpg", std::process::id()));
        for (f, cover) in [("mp3.mp3", true), ("flac.flac", true), ("aac.m4a", false)] {
            let made = cover_thumb(&dir.join(f).to_string_lossy(), &to);
            assert_eq!(made, cover, "{f}");
            if cover {
                let p = crate::picture::load_image(&to.to_string_lossy()).unwrap();
                assert_eq!((p.w, p.h), (64, 64), "{f}");
            }
            let _ = std::fs::remove_file(&to);
        }
    }

    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn ffmpeg_reads_every_format() {
        for f in format_clips() {
            let key = cache_key(&f, &std::fs::metadata(&f).unwrap());
            for ext in ["jpg", "dur"] {
                let _ = std::fs::remove_file(list_dir().join(&key).with_extension(ext));
            }
            let _ = std::fs::remove_file(clip::clip_dir().join(format!("thumbs_{key}.jpg")));

            let d = crate::probe::probe(&f).ok().and_then(|p| p.duration).unwrap_or_else(|| panic!("{f}: no length"));
            assert!((1.9..2.2).contains(&d), "{f}: length {d}");
            let t = list_thumb(&f, false).unwrap();
            assert!(t.dur.is_some(), "{f}: no length");
            let jpg = t.thumb.unwrap_or_else(|| panic!("{f}: no thumbnail"));
            assert!(std::fs::metadata(&jpg).unwrap().len() > 0, "{f}: empty thumbnail");
            let sheet = timeline(&f, 2.0, 160, 90, &|| true).unwrap_or_else(|e| panic!("{f}: {e}"));
            assert!(std::fs::metadata(&sheet.sheet).unwrap().len() > 0, "{f}: empty previews");
        }
    }

    /// A video whose only keyframe is its first, so there's none 10% in: the thumbnail is that one,
    /// also for a video an earlier version cached without one.
    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn ffmpeg_thumbnails_a_video_with_one_keyframe() {
        for name in ["magenta.mp4", "steps.mkv"] {
            let f = format!("{}/test/media/{name}", env!("CARGO_MANIFEST_DIR"));
            let key = cache_key(&f, &std::fs::metadata(&f).unwrap());
            for ext in ["jpg", "dur"] {
                let _ = std::fs::remove_file(list_dir().join(&key).with_extension(ext));
            }
            let jpg = list_thumb(&f, false).unwrap().thumb.unwrap_or_else(|| panic!("{name}: no thumbnail"));
            assert!(std::fs::metadata(&jpg).unwrap().len() > 0, "{name}: empty thumbnail");
            // cached with its length and no picture, as earlier versions left it: tried again
            std::fs::remove_file(&jpg).unwrap();
            assert!(list_thumb(&f, false).unwrap().thumb.is_some(), "{name}: no thumbnail after a cached failure");
        }
    }

    /// Previews of a real recording, looked at by hand.
    #[test]
    #[ignore = "needs a recording, and downloads from the archive"]
    fn previews_of_a_recording() {
        let env = std::env::var("RADCLIP_E4D").unwrap();
        let path = env.split(';').next().unwrap();
        // SAFETY: COM for this thread's images.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        // previews only use what's been downloaded
        crate::e4d::download(path);
        let start = std::time::Instant::now();
        let t = list_thumb(path, false).unwrap();
        println!("{:?} {:?} in {:?}", t.thumb, t.dur, start.elapsed());
        let start = std::time::Instant::now();
        let s = timeline(path, t.dur.unwrap(), crate::e4d::SIZE.0, crate::e4d::SIZE.1, &|| true).unwrap();
        println!("{s:?} in {:?}", start.elapsed());
        assert!(t.thumb.is_some_and(|t| Path::new(&t).exists()) && Path::new(&s.sheet).exists());
    }

    #[test]
    fn fnv1a_matches_the_reference_values() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn cache_key_is_16_hex_digits_and_changes_with_the_path() {
        let meta = std::fs::metadata(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
        let a = cache_key("a.mp4", &meta);
        assert_eq!(a.len(), 16);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(a, cache_key("a.mp4", &meta));
        assert_ne!(a, cache_key("b.mp4", &meta));
    }

    #[test]
    fn sheet_layout_for_a_long_video() {
        // 1 hour: 100 frames 36 s apart, 10 by 10, 16:9 at 240 px wide
        assert_eq!(sheet_layout(3600.0, 1920, 1080), (240, 136, 10, 100, 36.0));
    }

    #[test]
    fn sheet_layout_for_a_short_video() {
        // 7.5 s: a frame a second, 8 of them in one row
        assert_eq!(sheet_layout(7.5, 1080, 1920), (240, 426, 8, 8, 1.0));
    }

    #[test]
    fn timeline_refuses_a_missing_video() {
        assert_eq!(timeline("x.mp4", 0.0, 1920, 1080, &|| true), Err("no video".into()));
        assert_eq!(timeline("x.mp4", f64::NAN, 1920, 1080, &|| true), Err("no video".into()));
        assert_eq!(timeline("x.mp4", 10.0, 0, 1080, &|| true), Err("no video".into()));
    }
}
