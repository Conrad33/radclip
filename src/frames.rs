//! Start time of every video frame, read from the file's packet timestamps without decoding. Lets the
//! app count real frames in variable-frame-rate recordings.

use crate::av;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicU64, Ordering};

// only the newest count runs to the end: starting one (the user switched videos) stops the last
static COUNT_GEN: AtomicU64 = AtomicU64::new(0);

/// Frame times in seconds from the first frame; stops early when another count starts. MP4 and MOV:
/// from the sample index, in milliseconds; anything else: from every video packet, which reads the
/// whole file.
pub fn frame_times(path: &str) -> Result<Vec<f64>, String> {
    let epoch = COUNT_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    times_until(path, || COUNT_GEN.load(Ordering::SeqCst) != epoch)
}

fn times_until(path: &str, stop: impl Fn() -> bool) -> Result<Vec<f64>, String> {
    if let Some(t) = mp4_frame_times(path) {
        return Ok(t);
    }
    let (pts, base) = av::Input::open(path)?.video_times(stop).ok_or("cancelled")?;
    from_zero(pts, base).ok_or_else(|| "no frames".into())
}

/// Timestamps in display order with duplicates dropped, in seconds from the first. None with fewer
/// than two frames.
fn from_zero(mut pts: Vec<i64>, base: f64) -> Option<Vec<f64>> {
    if pts.len() < 2 {
        return None;
    }
    pts.sort_unstable();
    pts.dedup();
    let p0 = pts[0];
    Some(pts.into_iter().map(|p| (p - p0) as f64 * base).collect())
}

// ---------- MP4 / MOV sample index ----------
//
// FFmpeg reads this index too, but radclip-av.dll has no way to ask for it without reading every
// packet's data, which takes seconds on a long recording.

fn be32(b: &[u8], o: usize) -> Option<u64> {
    b.get(o..o + 4).map(|s| u64::from(u32::from_be_bytes([s[0], s[1], s[2], s[3]])))
}
fn be64(b: &[u8], o: usize) -> Option<u64> {
    b.get(o..o + 8).map(|s| u64::from_be_bytes(s.try_into().unwrap()))
}

/// Child boxes of a payload: (type, payload).
fn boxes(mut b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = vec![];
    while b.len() >= 8 {
        let mut size = be32(b, 0).unwrap_or(0) as usize;
        let ty: [u8; 4] = b[4..8].try_into().unwrap();
        let mut hdr = 8;
        if size == 1 {
            size = be64(b, 8).unwrap_or(0) as usize;
            hdr = 16;
        } else if size == 0 {
            size = b.len();
        }
        if size < hdr || size > b.len() {
            break;
        }
        out.push((ty, &b[hdr..size]));
        b = &b[size..];
    }
    out
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "box types read best as b\"moov\" literals")]
fn child<'a>(b: &'a [u8], ty: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(b).into_iter().find(|(t, _)| t == ty).map(|(_, p)| p)
}

/// (timescale, duration) from mvhd/mdhd.
fn time_box(b: &[u8]) -> Option<(u64, u64)> {
    if b.first() == Some(&1) { Some((be32(b, 20)?, be64(b, 24)?)) } else { Some((be32(b, 12)?, be32(b, 16)?)) }
}

/// Reads the whole moov box, which holds every track's sample index.
fn read_moov(path: &str) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut pos = 0u64;
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let mut size = be32(&h, 0)?;
        let mut hdr = 8;
        if size == 1 {
            f.read_exact(&mut h[8..16]).ok()?;
            size = be64(&h, 8)?;
            hdr = 16;
        } else if size == 0 {
            size = len - pos;
        }
        if size < hdr {
            return None;
        }
        if &h[4..8] == b"moov" {
            let mut buf = vec![0u8; (size - hdr).min(256 * 1024 * 1024) as usize];
            f.read_exact(&mut buf).ok()?;
            return Some(buf);
        }
        pos += size;
    }
    None
}

/// Every video frame's presentation time (seconds from the first frame), read from the MP4/MOV
/// sample index in the moov box: no media data is read, so even a long file takes milliseconds.
/// None when the file isn't MP4/MOV, is fragmented (frames indexed elsewhere), or the index
/// doesn't add up; the caller then reads every packet instead.
fn mp4_frame_times(path: &str) -> Option<Vec<f64>> {
    let moov = read_moov(path)?;
    if child(&moov, b"mvex").is_some() {
        return None; // fragmented
    }
    let trak = boxes(&moov)
        .into_iter()
        .filter(|(t, _)| t == b"trak")
        .map(|(_, b)| b)
        .find(|trak| child(trak, b"mdia").and_then(|m| child(m, b"hdlr")).and_then(|h| h.get(8..12)) == Some(b"vide"))?;
    let mdia = child(trak, b"mdia")?;
    let timescale = child(mdia, b"mdhd").and_then(time_box)?.0;
    if timescale == 0 {
        return None;
    }
    let stbl = child(child(mdia, b"minf")?, b"stbl")?;
    let samples = be32(child(stbl, b"stsz")?, 8)? as usize;
    if !(2..=50_000_000).contains(&samples) {
        return None;
    }
    // decode times: stts = (count, delta) runs
    let stts = child(stbl, b"stts")?;
    let mut pts: Vec<i64> = Vec::with_capacity(samples);
    let mut dts: i64 = 0;
    for e in 0..be32(stts, 4)? as usize {
        let (n, d) = (be32(stts, 8 + e * 8)?, be32(stts, 12 + e * 8)? as i64);
        for _ in 0..n {
            if pts.len() == samples {
                return None;
            }
            pts.push(dts);
            dts += d;
        }
    }
    if pts.len() != samples {
        return None;
    }
    // display offsets: ctts = (count, offset) runs; version 1 offsets are signed
    if let Some(ctts) = child(stbl, b"ctts") {
        let signed = ctts.first() == Some(&1);
        let mut i = 0usize;
        for e in 0..be32(ctts, 4)? as usize {
            let n = be32(ctts, 8 + e * 8)? as usize;
            let raw = be32(ctts, 12 + e * 8)? as u32;
            let off = if signed { i64::from(raw as i32) } else { i64::from(raw) };
            for _ in 0..n {
                *pts.get_mut(i)? += off;
                i += 1;
            }
        }
        if i != samples {
            return None;
        }
    }
    pts.sort_unstable();
    pts.dedup();
    let p0 = pts[0];
    Some(pts.into_iter().map(|p| (p - p0) as f64 / timescale as f64).collect())
}

#[cfg(test)]
#[expect(clippy::trivially_copy_pass_by_ref, reason = "box types read best as b\"moov\" literals, as in the code above")]
mod tests {
    use super::*;

    /// Every frame's time, in each format.
    #[test]
    fn lists_the_frames_of_every_format() {
        for f in crate::thumbs::format_clips() {
            let t = times_until(&f, || false).unwrap_or_else(|e| panic!("{f}: {e}"));
            assert!((58..=62).contains(&t.len()), "{f}: {} frames", t.len());
        }
    }

    #[test]
    fn packets_in_display_order_from_zero() {
        // stored I P B B: shown 0 3 1 2
        assert_eq!(from_zero(vec![100, 103, 101, 102], 0.5), Some(vec![0.0, 0.5, 1.0, 1.5]));
    }

    #[test]
    fn packets_drop_duplicates_and_need_two_frames() {
        assert_eq!(from_zero(vec![-10, 20, 20], 0.1).map(|t| t.len()), Some(2));
        assert_eq!(from_zero(vec![5], 1.0), None);
        assert_eq!(from_zero(vec![], 1.0), None);
    }

    /// One box: size, type, payload.
    fn bx(ty: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut b = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(ty);
        b.extend_from_slice(payload);
        b
    }

    fn cat(parts: &[Vec<u8>]) -> Vec<u8> {
        parts.concat()
    }

    fn be(n: u32) -> [u8; 4] {
        n.to_be_bytes()
    }

    /// mvhd/mdhd version 0: timescale at 12, duration at 16.
    fn time_payload(timescale: u32, duration: u32) -> Vec<u8> {
        cat(&[vec![0; 12], be(timescale).to_vec(), be(duration).to_vec(), vec![0; 8]])
    }

    fn hdlr(kind: &[u8; 4], name: &str) -> Vec<u8> {
        bx(b"hdlr", &cat(&[vec![0; 8], kind.to_vec(), vec![0; 12], name.as_bytes().to_vec(), vec![0]]))
    }

    /// (count, value) runs, as in stts and ctts.
    fn runs(ty: &[u8; 4], version: u8, entries: &[(u32, u32)]) -> Vec<u8> {
        let mut p = vec![version, 0, 0, 0];
        p.extend_from_slice(&be(entries.len() as u32));
        for (n, v) in entries {
            p.extend_from_slice(&be(*n));
            p.extend_from_slice(&be(*v));
        }
        bx(ty, &p)
    }

    fn stsz(samples: u32) -> Vec<u8> {
        bx(b"stsz", &cat(&[vec![0; 8], be(samples).to_vec()]))
    }

    /// A video track: avc1 at `w`×`h`, timescale 600, the given stts and optional ctts.
    fn video_trak(w: u16, h: u16, stts: &[(u32, u32)], ctts: Option<(u8, &[(u32, u32)])>, samples: u32) -> Vec<u8> {
        let mut entry = vec![0; 8];
        entry[4..8].copy_from_slice(b"avc1");
        entry.extend_from_slice(&[0; 24]);
        entry.extend_from_slice(&w.to_be_bytes());
        entry.extend_from_slice(&h.to_be_bytes());
        let stsd = bx(b"stsd", &cat(&[vec![0; 8], entry, vec![0; 40]]));
        let mut stbl = cat(&[stsd, runs(b"stts", 0, stts), stsz(samples)]);
        if let Some((v, c)) = ctts {
            stbl.extend(runs(b"ctts", v, c));
        }
        let mdia = cat(&[bx(b"mdhd", &time_payload(600, 0)), hdlr(b"vide", "VideoHandler"), bx(b"minf", &bx(b"stbl", &stbl))]);
        bx(b"trak", &cat(&[bx(b"tkhd", &[0, 0, 0, 1]), bx(b"mdia", &mdia)]))
    }

    /// A stereo 48 kHz AAC track named `name`.
    fn audio_trak(name: &str) -> Vec<u8> {
        let mut entry = vec![0; 8];
        entry[4..8].copy_from_slice(b"mp4a");
        entry.extend_from_slice(&[0; 16]);
        entry.extend_from_slice(&2u16.to_be_bytes()); // channels, at 32 in stsd
        entry.extend_from_slice(&[0; 6]);
        entry.extend_from_slice(&be(48_000 << 16)); // 16.16 sample rate, at 40
        let stsd = bx(b"stsd", &cat(&[vec![0; 8], entry]));
        let mdia = cat(&[bx(b"mdhd", &time_payload(48_000, 0)), hdlr(b"soun", name), bx(b"minf", &bx(b"stbl", &stsd))]);
        bx(b"trak", &cat(&[bx(b"tkhd", &[0, 0, 0, 0]), bx(b"mdia", &mdia)]))
    }

    fn file(brand: &[u8; 4], moov_children: &[Vec<u8>]) -> Vec<u8> {
        cat(&[bx(b"ftyp", &cat(&[brand.to_vec(), vec![0; 4]])), bx(b"mdat", &[1, 2, 3]), bx(b"moov", &moov_children.concat())])
    }

    /// Writes the bytes to a temp file named after the test and runs `f` on its path.
    fn with_file<T>(name: &str, bytes: &[u8], f: impl FnOnce(&str) -> T) -> T {
        let p = std::env::temp_dir().join(format!("radplayer-frames-{name}-{}.mp4", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        let r = f(p.to_str().unwrap());
        let _ = std::fs::remove_file(&p);
        r
    }

    #[test]
    fn boxes_handle_64_bit_sizes_to_end_and_truncation() {
        let mut big = vec![0, 0, 0, 1];
        big.extend_from_slice(b"free");
        big.extend_from_slice(&20u64.to_be_bytes());
        big.extend_from_slice(&[9; 4]);
        let mut to_end = vec![0, 0, 0, 0];
        to_end.extend_from_slice(b"mdat");
        to_end.extend_from_slice(&[7; 3]);
        let b = cat(&[big, to_end]);
        let found = boxes(&b);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], (*b"free", &[9u8; 4][..]));
        assert_eq!(found[1], (*b"mdat", &[7u8; 3][..]));
        // a box claiming more than is there ends the list
        assert_eq!(boxes(&[0, 0, 0, 99, b'm', b'o', b'o', b'v', 1]), [] as [([u8; 4], &[u8]); 0]);
    }

    #[test]
    fn time_box_reads_both_versions() {
        assert_eq!(time_box(&time_payload(1000, 5000)), Some((1000, 5000)));
        let mut v1 = vec![1, 0, 0, 0];
        v1.extend_from_slice(&[0; 16]);
        v1.extend_from_slice(&be(90_000));
        v1.extend_from_slice(&123_456_789_012u64.to_be_bytes());
        assert_eq!(time_box(&v1), Some((90_000, 123_456_789_012)));
    }

    #[test]
    fn frame_times_follow_display_order() {
        // 4 frames 20 ticks apart (600 per second), shown in the order I P B B → ctts offsets
        let ctts: &[(u32, u32)] = &[(1, 20), (1, 60), (1, 0), (1, 20)];
        let bytes = file(b"isom", &[video_trak(64, 64, &[(4, 20)], Some((0, ctts)), 4)]);
        let t = with_file("ft", &bytes, mp4_frame_times).unwrap();
        // pts 20, 80, 40, 80 → deduplicated 20, 40, 80 → from zero
        assert_eq!(t, vec![0.0, 20.0 / 600.0, 60.0 / 600.0]);
    }

    #[test]
    fn frame_times_with_signed_offsets() {
        let ctts: &[(u32, u32)] = &[(1, 0), (1, (-10i32) as u32)];
        let bytes = file(b"isom", &[video_trak(64, 64, &[(2, 30)], Some((1, ctts)), 2)]);
        let t = with_file("signed", &bytes, mp4_frame_times).unwrap();
        assert_eq!(t, vec![0.0, 20.0 / 600.0]);
    }

    #[test]
    fn frame_times_give_up_on_fragmented_or_inconsistent_files() {
        let frag = file(b"isom", &[video_trak(64, 64, &[(4, 20)], None, 4), bx(b"mvex", &[])]);
        assert_eq!(with_file("frag", &frag, mp4_frame_times), None);
        // the stts says 3 frames, the stsz 4
        let bad = file(b"isom", &[video_trak(64, 64, &[(3, 20)], None, 4)]);
        assert_eq!(with_file("bad", &bad, mp4_frame_times), None);
        let audio_only = file(b"isom", &[audio_trak("a")]);
        assert_eq!(with_file("audio", &audio_only, mp4_frame_times), None);
    }
}
