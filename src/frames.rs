//! Start time of every video frame, read from the file's packet timestamps without decoding. Lets the
//! app count real frames in variable-frame-rate recordings.

use crate::{probe, process};
use std::process::{Child, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

// only one count runs at a time: starting a new one (the user switched videos) stops the last
static COUNTING: Mutex<Option<Child>> = Mutex::new(None);
static COUNT_GEN: AtomicU64 = AtomicU64::new(0);

fn counting() -> std::sync::MutexGuard<'static, Option<Child>> {
    COUNTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Stops the running count, if any, and puts `next` in its place; returns this count's number.
fn take_count_slot(next: Option<Child>) -> u64 {
    // numbering and hand-over happen under one lock, so the newest count always has the highest number
    let (epoch, old) = {
        let mut g = counting();
        let old = std::mem::replace(&mut *g, next);
        (COUNT_GEN.fetch_add(1, Ordering::SeqCst) + 1, old)
    };
    if let Some(mut old) = old {
        let _ = old.kill();
        let _ = old.wait();
    }
    epoch
}

/// Frame times in seconds from the first frame. MP4/MOV: read from the sample index in
/// milliseconds; anything else: ffmpeg lists every packet of the whole file.
pub fn frame_times(path: &str) -> Result<Vec<f64>, String> {
    if let Some(t) = probe::mp4_frame_times(path) {
        take_count_slot(None);
        return Ok(t);
    }
    let mut child = process::ffmpeg_background()
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-i", path, "-map", "0:v:0", "-c", "copy", "-f", "framecrc", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    process::track(&child);
    let mut stdout = child.stdout.take().ok_or("no output")?;
    let epoch = take_count_slot(Some(child));
    let mut raw = Vec::new();
    let _ = std::io::Read::read_to_end(&mut stdout, &mut raw);
    // reap our process if it is still the current one (a newer count may have replaced and killed it)
    {
        let mut g = counting();
        if g.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(Some(_)))) {
            *g = None;
        }
    }
    if COUNT_GEN.load(Ordering::SeqCst) != epoch {
        return Err("cancelled".into()); // a newer count stopped this one partway
    }
    parse_framecrc(&String::from_utf8_lossy(&raw)).ok_or_else(|| "no frames".into())
}

/// Frame times from ffmpeg's framecrc listing: the stream's time base (`#tb 0: 1/1000`), then one
/// line per packet (`0, dts, pts, duration, size, crc`). Packets are sorted by display time and
/// duplicates dropped. None with fewer than two frames.
fn parse_framecrc(text: &str) -> Option<Vec<f64>> {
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
        return None;
    }
    pts.sort_unstable();
    pts.dedup();
    let p0 = pts[0];
    Some(pts.into_iter().map(|p| (p - p0) as f64 * num / den).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every frame's time, in each format: from the container for MP4 and MOV, else from ffmpeg.exe.
    /// One at a time, as a new count stops the one before.
    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn ffmpeg_lists_the_frames_of_every_format() {
        for f in crate::thumbs::format_clips() {
            let t = frame_times(&f).unwrap_or_else(|e| panic!("{f}: {e}"));
            assert!((58..=62).contains(&t.len()), "{f}: {} frames", t.len());
        }
    }

    #[test]
    fn framecrc_in_display_order_from_zero() {
        let text = "#software: Lavf61\n#tb 0: 1/1000\n#media_type 0: video\n\
                    0,        -33,         67,       33,    50000, 0x1\n\
                    0,          0,          0,       33,     9000, 0x2\n\
                    0,         33,         33,       33,     9000, 0x3\n";
        assert_eq!(parse_framecrc(text), Some(vec![0.0, 0.033, 0.067]));
    }

    #[test]
    fn framecrc_uses_the_streams_time_base_and_drops_duplicates() {
        let text = "#tb 0: 1/90000\n0, 0, 3000, 3000, 1, 0x1\n0, 1, 6000, 3000, 1, 0x1\n0, 2, 6000, 3000, 1, 0x1\n";
        let t = parse_framecrc(text).unwrap();
        assert_eq!(t.len(), 2);
        assert!((t[1] - 1.0 / 30.0).abs() < 1e-9);
    }

    #[test]
    fn framecrc_ignores_other_streams_and_needs_two_frames() {
        assert_eq!(parse_framecrc("#tb 0: 1/1000\n1, 0, 0, 1, 1, 0x1\n1, 1, 1, 1, 1, 0x1\n0, 0, 0, 1, 1, 0x1\n"), None);
        assert_eq!(parse_framecrc(""), None);
    }
}
