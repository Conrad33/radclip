//! Reads container-level details (codecs, resolution, frame rate, audio
//! format) from MKV/WebM and MP4/MOV files.

use serde::Serialize;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

#[derive(Serialize, Default, Clone)]
pub struct TrackInfo {
    pub kind: String,
    pub codec: String,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub fps: Option<f64>,
    pub sample_rate: Option<f64>,
    pub channels: Option<u64>,
    pub name: Option<String>,
    /// The container's "play this by default" flag (MKV Default+Enabled, MP4 tkhd enabled).
    pub default: Option<bool>,
}

#[derive(Serialize, Default, Clone)]
pub struct Probe {
    pub container: String,
    pub duration: Option<f64>,
    pub app: Option<String>,
    pub tracks: Vec<TrackInfo>,
}

fn codec_name(id: &str) -> String {
    let n = match id {
        "avc1" | "avc3" | "V_MPEG4/ISO/AVC" => "H.264 (AVC)",
        "hvc1" | "hev1" | "V_MPEGH/ISO/HEVC" => "H.265 (HEVC)",
        "av01" | "V_AV1" => "AV1",
        "vp09" | "V_VP9" => "VP9",
        "vp08" | "V_VP8" => "VP8",
        "mp4v" | "V_MPEG4/ISO/ASP" => "MPEG-4 Part 2",
        "apcn" | "apch" | "apcs" | "apco" | "ap4h" | "V_PRORES" => "Apple ProRes",
        "mp4a" => "AAC",
        "Opus" | "A_OPUS" => "Opus",
        "ac-3" | "A_AC3" => "AC-3",
        "ec-3" | "A_EAC3" => "E-AC-3",
        "fLaC" | "A_FLAC" => "FLAC",
        "A_MPEG/L3" | ".mp3" => "MP3",
        "A_VORBIS" => "Vorbis",
        "sowt" | "twos" | "lpcm" | "ipcm" => "PCM",
        _ if id.starts_with("A_AAC") => "AAC",
        _ if id.starts_with("A_PCM") => "PCM",
        _ if id.starts_with("S_") => "Subtitles",
        _ => return id.trim().to_string(),
    };
    n.to_string()
}

pub fn probe(path: &str) -> Result<Probe, String> {
    if has_ext(path, &["mkv", "webm"]) {
        mkv(path).or_else(|e| mp4(path).map_err(|_| e))
    } else {
        mp4(path).or_else(|e| mkv(path).map_err(|_| e))
    }
}

/// Whether the path ends in one of `exts` (no dot), ignoring case.
fn has_ext(path: &str, exts: &[&str]) -> bool {
    std::path::Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn mkv(path: &str) -> Result<Probe, String> {
    use matroska::{Settings, Tracktype};
    let m = matroska::open(path).map_err(|e| e.to_string())?;
    let webm = m
        .tracks
        .iter()
        .all(|t| t.codec_id.starts_with("V_VP") || t.codec_id == "V_AV1" || t.codec_id == "A_OPUS" || t.codec_id == "A_VORBIS")
        && has_ext(path, &["webm"]);
    let app = [m.info.writing_app.trim(), m.info.muxing_app.trim()].into_iter().find(|s| !s.is_empty()).map(str::to_string);
    let mut p = Probe {
        container: if webm { "WebM".into() } else { "Matroska (MKV)".into() },
        duration: m.info.duration.map(|d| d.as_secs_f64()),
        app,
        tracks: vec![],
    };
    for t in &m.tracks {
        let mut ti = TrackInfo {
            kind: match t.tracktype {
                Tracktype::Video => "Video",
                Tracktype::Audio => "Audio",
                Tracktype::Subtitle => "Subtitles",
                _ => "Other",
            }
            .into(),
            codec: codec_name(&t.codec_id),
            name: t.name.clone().filter(|n| !n.trim().is_empty()),
            default: Some(t.default && t.enabled),
            ..Default::default()
        };
        match &t.settings {
            Settings::Video(v) => {
                ti.width = Some(v.pixel_width);
                ti.height = Some(v.pixel_height);
                ti.fps = t.default_duration.map(|d| d.as_secs_f64()).filter(|d| *d > 0.0).map(|d| 1.0 / d);
            }
            Settings::Audio(a) => {
                ti.sample_rate = Some(a.sample_rate);
                ti.channels = Some(a.channels);
            }
            Settings::None => {}
        }
        p.tracks.push(ti);
    }
    Ok(p)
}

// ---------- MP4 / MOV ----------

fn be16(b: &[u8], o: usize) -> Option<u64> {
    b.get(o..o + 2).map(|s| u64::from(u16::from_be_bytes([s[0], s[1]])))
}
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
    if b.first() == Some(&1) {
        Some((be32(b, 20)?, be64(b, 24)?))
    } else {
        Some((be32(b, 12)?, be32(b, 16)?))
    }
}

/// hdlr names that muxers write for every track, so they say nothing about it. Any name containing
/// "handler" (`SoundHandler`, "Apple Video Media Handler", "L-SMASH Audio Handler"…) counts too.
const GENERIC_TRACK_NAMES: &[&str] =
    &["SoundHandle", "VideoHandle", "Core Media Audio", "Core Media Video", "ISO Media file produced by Google Inc."];

/// A track's name from udta/name, or a hdlr name that isn't a generic placeholder.
fn track_name(trak: &[u8], mdia: &[u8]) -> Option<String> {
    let clean = |b: &[u8]| {
        let s = String::from_utf8_lossy(b).trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string();
        (!s.is_empty()).then_some(s)
    };
    if let Some(n) = child(trak, b"udta").and_then(|u| child(u, b"name")).and_then(clean) {
        return Some(n);
    }
    let h = child(mdia, b"hdlr")?;
    let raw = h.get(24..)?;
    // QuickTime stores a length-prefixed string, MP4 a null-terminated one
    let raw = if !raw.is_empty() && raw[0] as usize == raw.len() - 1 { &raw[1..] } else { raw };
    let n = clean(raw)?;
    (!GENERIC_TRACK_NAMES.iter().any(|g| n.eq_ignore_ascii_case(g)) && !n.to_ascii_lowercase().contains("handler")).then_some(n)
}

/// Reads the ftyp brand and the whole moov box, which holds every track's sample index.
fn read_moov(path: &str) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    let mut pos = 0u64;
    let (mut moov, mut brand) = (None, None);
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).map_err(|e| e.to_string())?;
        let mut size = be32(&h, 0).unwrap();
        let ty = [h[4], h[5], h[6], h[7]];
        let mut hdr = 8;
        if size == 1 {
            f.read_exact(&mut h[8..16]).map_err(|e| e.to_string())?;
            size = be64(&h, 8).unwrap();
            hdr = 16;
        } else if size == 0 {
            size = len - pos;
        }
        if size < hdr {
            break;
        }
        if &ty == b"ftyp" || &ty == b"moov" {
            let n = (size - hdr).min(256 * 1024 * 1024) as usize;
            let mut buf = vec![0u8; n];
            f.read_exact(&mut buf).map_err(|e| e.to_string())?;
            if &ty == b"ftyp" {
                brand = buf.get(0..4).map(<[u8]>::to_vec);
            } else {
                moov = Some(buf);
                break;
            }
        }
        pos += size;
    }
    Ok((moov.ok_or("no movie header found")?, brand))
}

fn mp4(path: &str) -> Result<Probe, String> {
    let (moov, brand) = read_moov(path)?;
    let qt = brand.as_deref() == Some(b"qt  ");
    let mut p = Probe { container: if qt { "QuickTime (MOV)".into() } else { "MP4".into() }, ..Default::default() };
    if let Some((ts, d)) = child(&moov, b"mvhd").and_then(time_box) {
        if ts > 0 {
            p.duration = Some(d as f64 / ts as f64);
        }
    }
    for (t, trak) in boxes(&moov) {
        if &t != b"trak" {
            continue;
        }
        let Some(mdia) = child(trak, b"mdia") else {
            continue;
        };
        let handler = child(mdia, b"hdlr").and_then(|h| h.get(8..12)).unwrap_or(b"????");
        let timescale = child(mdia, b"mdhd").and_then(time_box).map_or(0, |x| x.0);
        let stbl = child(mdia, b"minf").and_then(|m| child(m, b"stbl"));
        let stsd = stbl.and_then(|s| child(s, b"stsd"));
        let fourcc = stsd.and_then(|s| s.get(12..16)).map_or_default(|c| String::from_utf8_lossy(c).to_string());
        let enabled = child(trak, b"tkhd").and_then(|t| t.get(3)).map(|f| f & 1 == 1);
        let mut ti = TrackInfo { codec: codec_name(&fourcc), name: track_name(trak, mdia), default: enabled, ..Default::default() };
        match handler {
            b"vide" => {
                ti.kind = "Video".into();
                let s = stsd.unwrap_or(&[]);
                ti.width = be16(s, 40);
                ti.height = be16(s, 42);
                if let Some(stts) = stbl.and_then(|s| child(s, b"stts")) {
                    let n = be32(stts, 4).unwrap_or(0) as usize;
                    let (mut count, mut total) = (0u64, 0u64);
                    for i in 0..n {
                        let (Some(c), Some(d)) = (be32(stts, 8 + i * 8), be32(stts, 12 + i * 8)) else {
                            break;
                        };
                        count += c;
                        total += c * d;
                    }
                    if total > 0 && timescale > 0 {
                        ti.fps = Some(count as f64 * timescale as f64 / total as f64);
                    }
                }
            }
            b"soun" => {
                ti.kind = "Audio".into();
                let s = stsd.unwrap_or(&[]);
                ti.channels = be16(s, 32);
                ti.sample_rate = be32(s, 40).map(|r| (r >> 16) as f64).filter(|r| *r > 0.0);
            }
            b"subt" | b"text" | b"sbtl" => ti.kind = "Subtitles".into(),
            _ => continue,
        }
        p.tracks.push(ti);
    }
    Ok(p)
}

/// Every video frame's presentation time (seconds from the first frame), read from the MP4/MOV
/// sample index in the moov box: no media data is read, so even a long file takes milliseconds.
/// None when the file isn't MP4/MOV, is fragmented (frames indexed elsewhere), or the index
/// doesn't add up; the caller then falls back to reading the file with ffmpeg.
pub fn mp4_frame_times(path: &str) -> Option<Vec<f64>> {
    let (moov, _) = read_moov(path).ok()?;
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
        let p = std::env::temp_dir().join(format!("radclip-probe-{name}-{}.mp4", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        let r = f(p.to_str().unwrap());
        let _ = std::fs::remove_file(&p);
        r
    }

    #[test]
    fn codec_names() {
        assert_eq!(codec_name("avc1"), "H.264 (AVC)");
        assert_eq!(codec_name("V_MPEGH/ISO/HEVC"), "H.265 (HEVC)");
        assert_eq!(codec_name("A_AAC/MPEG4/LC"), "AAC");
        assert_eq!(codec_name("A_PCM/INT/LIT"), "PCM");
        assert_eq!(codec_name("S_TEXT/UTF8"), "Subtitles");
        assert_eq!(codec_name(" xyz "), "xyz");
    }

    #[test]
    fn has_ext_ignores_case() {
        assert!(has_ext(r"D:\a.MKV", &["mkv", "webm"]));
        assert!(!has_ext("a.mp4", &["mkv"]));
        assert!(!has_ext("mkv", &["mkv"]));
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
    fn probes_an_mp4() {
        let bytes =
            file(b"isom", &[bx(b"mvhd", &time_payload(1000, 12_500)), video_trak(1920, 1080, &[(600, 10)], None, 600), audio_trak("Game")]);
        let p = with_file("mp4", &bytes, probe).unwrap();
        assert_eq!(p.container, "MP4");
        assert_eq!(p.duration, Some(12.5));
        let v = &p.tracks[0];
        assert_eq!((v.kind.as_str(), v.codec.as_str(), v.width, v.height), ("Video", "H.264 (AVC)", Some(1920), Some(1080)));
        assert_eq!(v.fps, Some(60.0));
        assert_eq!(v.default, Some(true));
        assert_eq!(v.name, None, "a generic handler name isn't a track name");
        let a = &p.tracks[1];
        assert_eq!((a.kind.as_str(), a.codec.as_str(), a.channels, a.sample_rate), ("Audio", "AAC", Some(2), Some(48_000.0)));
        assert_eq!(a.name.as_deref(), Some("Game"));
        assert_eq!(a.default, Some(false));
    }

    #[test]
    fn probes_a_quicktime_mov() {
        let bytes = file(b"qt  ", &[bx(b"mvhd", &time_payload(600, 600))]);
        assert_eq!(with_file("mov", &bytes, probe).unwrap().container, "QuickTime (MOV)");
    }

    #[test]
    fn probe_fails_on_a_file_that_isnt_a_video() {
        assert!(with_file("junk", b"not a video at all", probe).is_err());
        assert!(probe("does-not-exist.mp4").is_err());
    }

    #[test]
    fn track_names_skip_generic_handlers() {
        for generic in ["SoundHandler", "Core Media Audio", "L-SMASH Audio Handler", "  "] {
            assert_eq!(track_name(&[], &hdlr(b"soun", generic)), None, "{generic}");
        }
        assert_eq!(track_name(&[], &hdlr(b"soun", "Microphone")).as_deref(), Some("Microphone"));
        // QuickTime's length-prefixed name
        let mut qt = cat(&[vec![0; 8], b"soun".to_vec(), vec![0; 12]]);
        qt.push(4);
        qt.extend_from_slice(b"Chat");
        assert_eq!(track_name(&[], &bx(b"hdlr", &qt)).as_deref(), Some("Chat"));
        // udta/name wins over the handler
        let trak = bx(b"udta", &bx(b"name", b"Commentary"));
        assert_eq!(track_name(&trak, &hdlr(b"soun", "Microphone")).as_deref(), Some("Commentary"));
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
