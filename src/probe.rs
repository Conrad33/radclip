//! A file's details for the info and clip panels (container, codecs, resolution, frame rate, audio
//! format, track names), read from its header with FFmpeg's libraries.

use crate::av;
use crate::avsys::*;

#[derive(Default, Clone)]
pub struct TrackInfo {
    pub kind: String,
    pub codec: String,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub fps: Option<f64>,
    pub sample_rate: Option<f64>,
    pub channels: Option<u64>,
    pub name: Option<String>,
    /// The container's "play this by default" flag (MKV Default, MP4 tkhd enabled).
    pub default: Option<bool>,
}

#[derive(Default, Clone)]
pub struct Probe {
    pub container: String,
    pub duration: Option<f64>,
    pub app: Option<String>,
    pub tracks: Vec<TrackInfo>,
}

/// A codec's name as the panels show it; else the decoder's description, else the file's four letters.
fn codec_name(s: &av::StreamAbout) -> String {
    let n = match s.codec {
        AV_CODEC_ID_H264 => "H.264 (AVC)",
        AV_CODEC_ID_HEVC => "H.265 (HEVC)",
        AV_CODEC_ID_AV1 => "AV1",
        AV_CODEC_ID_VP9 => "VP9",
        AV_CODEC_ID_VP8 => "VP8",
        AV_CODEC_ID_MPEG4 => "MPEG-4 Part 2",
        AV_CODEC_ID_MPEG1VIDEO => "MPEG-1",
        AV_CODEC_ID_MPEG2VIDEO => "MPEG-2",
        AV_CODEC_ID_WMV1 | AV_CODEC_ID_WMV2 => "WMV",
        AV_CODEC_ID_WMV3 => "WMV 9",
        AV_CODEC_ID_VC1 => "VC-1",
        AV_CODEC_ID_PRORES => "Apple ProRes",
        AV_CODEC_ID_AAC => "AAC",
        AV_CODEC_ID_OPUS => "Opus",
        AV_CODEC_ID_AC3 => "AC-3",
        AV_CODEC_ID_EAC3 => "E-AC-3",
        AV_CODEC_ID_FLAC => "FLAC",
        AV_CODEC_ID_MP3 => "MP3",
        AV_CODEC_ID_MP2 => "MP2",
        AV_CODEC_ID_DTS => "DTS",
        AV_CODEC_ID_TRUEHD => "TrueHD",
        AV_CODEC_ID_WAVPACK => "WavPack",
        AV_CODEC_ID_APE => "Monkey's Audio",
        AV_CODEC_ID_VORBIS => "Vorbis",
        AV_CODEC_ID_ALAC => "ALAC",
        AV_CODEC_ID_WMAV1 | AV_CODEC_ID_WMAV2 => "WMA",
        AV_CODEC_ID_WMAPRO => "WMA Pro",
        AV_CODEC_ID_PCM_S16LE..AV_CODEC_ID_ADPCM_IMA_QT => "PCM",
        _ if s.kind == AVMEDIA_TYPE_SUBTITLE => "Subtitles",
        _ if !s.codec_desc.is_empty() => return s.codec_desc.clone(),
        _ => return String::from_utf8_lossy(&s.fourcc.to_le_bytes()).trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string(),
    };
    n.to_string()
}

/// Handler names that muxers write for every MP4 track, so they say nothing about it. Any name
/// containing "handler" (`SoundHandler`, "Apple Video Media Handler", "L-SMASH Audio Handler"…) counts too.
const GENERIC_TRACK_NAMES: &[&str] =
    &["SoundHandle", "VideoHandle", "Core Media Audio", "Core Media Video", "ISO Media file produced by Google Inc."];

fn tag<'a>(tags: &'a [(String, String)], key: &str) -> Option<&'a str> {
    tags.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.trim()).filter(|v| !v.is_empty())
}

/// A track's title, or its MP4 name, or an MP4 handler name that isn't a generic placeholder.
fn track_name(tags: &[(String, String)]) -> Option<String> {
    let generic = |n: &str| GENERIC_TRACK_NAMES.iter().any(|g| n.eq_ignore_ascii_case(g)) || n.to_ascii_lowercase().contains("handler");
    tag(tags, "title").or_else(|| tag(tags, "name")).or_else(|| tag(tags, "handler_name").filter(|n| !generic(n))).map(str::to_string)
}

/// Whether the path ends in one of `exts` (no dot), ignoring case.
fn has_ext(path: &str, exts: &[&str]) -> bool {
    std::path::Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The container's name; empty for formats the info panel names by the file's extension.
fn container(a: &av::About, path: &str) -> String {
    let webm_codecs = [AV_CODEC_ID_VP8, AV_CODEC_ID_VP9, AV_CODEC_ID_AV1, AV_CODEC_ID_OPUS, AV_CODEC_ID_VORBIS];
    // audio in an MP4 or Matroska file goes by its own name: M4A, MKA
    if has_ext(path, &["m4a", "mka"]) {
        String::new()
    } else if a.format.contains("matroska") {
        let webm = has_ext(path, &["webm"]) && a.streams.iter().all(|s| webm_codecs.contains(&s.codec));
        if webm { "WebM" } else { "Matroska (MKV)" }.into()
    } else if a.format.contains("mp4") {
        if tag(&a.tags, "major_brand") == Some("qt") { "QuickTime (MOV)" } else { "MP4" }.into()
    } else {
        String::new()
    }
}

fn track(s: &av::StreamAbout) -> Option<TrackInfo> {
    let mut t = TrackInfo { codec: codec_name(s), name: track_name(&s.tags), default: Some(s.default), ..Default::default() };
    let size = |n: i32| u64::try_from(n).ok().filter(|n| *n > 0);
    match s.kind {
        AVMEDIA_TYPE_VIDEO if !s.cover => {
            t.kind = "Video".into();
            (t.width, t.height) = (size(s.width), size(s.height));
            t.fps = Some(s.fps).filter(|f| *f > 0.0);
        }
        AVMEDIA_TYPE_AUDIO => {
            t.kind = "Audio".into();
            t.sample_rate = Some(f64::from(s.sample_rate)).filter(|r| *r > 0.0);
            t.channels = size(s.channels);
        }
        AVMEDIA_TYPE_SUBTITLE => t.kind = "Subtitles".into(),
        _ => return None,
    }
    Some(t)
}

pub fn probe(path: &str) -> Result<Probe, String> {
    let a = av::Input::open(path)?.about();
    let app = ["encoder", "writing_app", "muxing_app"].into_iter().find_map(|k| tag(&a.tags, k)).map(str::to_string);
    Ok(Probe {
        container: container(&a, path),
        duration: Some(a.duration).filter(|d| *d > 0.0),
        app,
        tracks: a.streams.iter().filter_map(track).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(name: &str) -> String {
        format!("{}/test/media/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    fn stream(codec: AVCodecID, kind: AVMediaType) -> av::StreamAbout {
        av::StreamAbout {
            kind,
            codec,
            codec_desc: String::new(),
            fourcc: 0,
            width: 0,
            height: 0,
            fps: 0.0,
            sample_rate: 0,
            channels: 0,
            default: false,
            cover: false,
            tags: vec![],
        }
    }

    #[test]
    fn codec_names() {
        assert_eq!(codec_name(&stream(AV_CODEC_ID_H264, AVMEDIA_TYPE_VIDEO)), "H.264 (AVC)");
        assert_eq!(codec_name(&stream(AV_CODEC_ID_HEVC, AVMEDIA_TYPE_VIDEO)), "H.265 (HEVC)");
        assert_eq!(codec_name(&stream(AV_CODEC_ID_PCM_S24LE, AVMEDIA_TYPE_AUDIO)), "PCM");
        assert_eq!(codec_name(&stream(AV_CODEC_ID_SUBRIP, AVMEDIA_TYPE_SUBTITLE)), "Subtitles");
        let mut s = stream(AV_CODEC_ID_NONE, AVMEDIA_TYPE_VIDEO);
        s.fourcc = u32::from_le_bytes(*b"xyz ");
        assert_eq!(codec_name(&s), "xyz");
        s.codec_desc = "Some codec".into();
        assert_eq!(codec_name(&s), "Some codec");
    }

    #[test]
    fn has_ext_ignores_case() {
        assert!(has_ext(r"D:\a.MKV", &["mkv", "webm"]));
        assert!(!has_ext("a.mp4", &["mkv"]));
        assert!(!has_ext("mkv", &["mkv"]));
    }

    #[test]
    fn track_names_skip_generic_handlers() {
        let name = |k: &str, v: &str| track_name(&[(k.to_string(), v.to_string())]);
        for generic in ["SoundHandler", "Core Media Audio", "L-SMASH Audio Handler", "  "] {
            assert_eq!(name("handler_name", generic), None, "{generic}");
        }
        assert_eq!(name("handler_name", "Microphone").as_deref(), Some("Microphone"));
        assert_eq!(name("title", "Game").as_deref(), Some("Game"));
        assert_eq!(name("name", "Chat").as_deref(), Some("Chat"));
        // a title wins over the handler
        let both = [("handler_name".to_string(), "Microphone".to_string()), ("title".to_string(), "Commentary".to_string())];
        assert_eq!(track_name(&both).as_deref(), Some("Commentary"));
    }

    #[test]
    fn probes_an_mp4() {
        let p = probe(&media("charlie.mp4")).unwrap();
        assert_eq!((p.container.as_str(), p.duration), ("MP4", Some(3.0)));
        let v = &p.tracks[0];
        assert_eq!((v.kind.as_str(), v.codec.as_str(), v.width, v.height), ("Video", "H.264 (AVC)", Some(640), Some(360)));
        assert_eq!((v.fps, v.default), (Some(30.0), Some(true)));
        let a = &p.tracks[1..];
        assert_eq!((a[0].kind.as_str(), a[0].codec.as_str(), a[0].channels, a[0].sample_rate), ("Audio", "AAC", Some(2), Some(48_000.0)));
        assert_eq!((a[1].channels, a[0].default, a[1].default), (Some(1), Some(true), Some(false)));
    }

    #[test]
    fn probes_other_containers() {
        let names = |f: &str| probe(&media(f)).map(|p| p.container).unwrap();
        assert_eq!(names("steps.mkv"), "Matroska (MKV)");
        assert_eq!(names("steps.webm"), "WebM");
        assert_eq!(names("formats/prores.mov"), "QuickTime (MOV)");
        assert_eq!(names("formats/ts.ts"), "", "named by its extension");
        assert_eq!(names("formats/aac.m4a"), "", "named by its extension");
        let mkv = probe(&media("steps.mkv")).unwrap();
        let defaults: Vec<_> = mkv.tracks.iter().map(|t| t.default).collect();
        assert_eq!(defaults, [Some(false), Some(true), Some(false)]);
    }

    #[test]
    fn probes_audio_files() {
        for (f, codec) in [
            ("aac.m4a", "AAC"),
            ("vorbis.ogg", "Vorbis"),
            ("opus.opus", "Opus"),
            ("mp3.mp3", "MP3"),
            ("flac.flac", "FLAC"),
            ("pcm.wav", "PCM"),
            ("pcm.aiff", "PCM"),
            ("wma.wma", "WMA"),
            ("wavpack.wv", "WavPack"),
            ("dts.dts", "DTS"),
            ("ape.ape", "Monkey's Audio"),
        ] {
            let p = probe(&media(&format!("formats/{f}"))).unwrap_or_else(|e| panic!("{f}: {e}"));
            // the cover isn't a track
            let kinds: Vec<_> = p.tracks.iter().map(|t| t.kind.as_str()).collect();
            assert_eq!(kinds, ["Audio"], "{f}");
            assert!(p.tracks[0].codec.contains(codec), "{f}: {}", p.tracks[0].codec);
            assert!(p.duration.is_some_and(|d| (d - 2.0).abs() < 0.15), "{f}: {:?}", p.duration);
        }
    }

    #[test]
    fn names_the_codecs_of_older_and_movie_formats() {
        let codecs = |f: &str| {
            let p = probe(&media(&format!("formats/{f}"))).unwrap_or_else(|e| panic!("{f}: {e}"));
            p.tracks.iter().map(|t| t.codec.clone()).collect::<Vec<_>>()
        };
        assert_eq!(codecs("mpeg1.mpg"), ["MPEG-1", "MP2"]);
        assert_eq!(codecs("mpeg2.vob"), ["MPEG-2", "AC-3"]);
        assert_eq!(codecs("wmv.wmv"), ["WMV", "WMA"]);
        assert_eq!(codecs("dts.mkv")[1], "DTS");
        assert_eq!(codecs("truehd.mkv")[1], "TrueHD");
    }

    #[test]
    fn probe_fails_on_a_file_that_isnt_a_video() {
        assert!(probe(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).is_err());
        assert!(probe("does-not-exist.mp4").is_err());
    }
}
