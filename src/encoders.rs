//! Which graphics-card encoders work on this machine, found once at startup with a one-frame test
//! encode of each.

use crate::clip::Format;
use crate::process;
use serde::Serialize;
use std::sync::OnceLock;

/// How one encoder's test went.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    /// no card or driver of this make
    Absent,
    /// the card is there but can't encode this format
    Unsupported,
    /// the card is there but the encoder didn't work
    Failed,
}

/// One graphics-card encoder's startup test.
#[derive(Serialize, Clone, Debug)]
pub struct EncTest {
    pub name: String,
    pub vendor: String,
    pub status: Status,
    /// ffmpeg's message when it didn't work
    pub error: Option<String>,
}

/// Why a format is encoded on the CPU.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum CpuReason {
    /// no compatible card
    #[serde(rename = "none")]
    NoCard,
    Unsupported,
    Failed,
}

/// Where one format gets encoded.
#[derive(Serialize, Clone, Default, Debug, PartialEq)]
pub struct FormatEnc {
    /// the graphics-card encoder used, None for the CPU
    pub hw: Option<String>,
    /// "NVIDIA" or "AMD" when `hw` is set
    pub vendor: Option<String>,
    /// why it's on the CPU
    pub reason: Option<CpuReason>,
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

impl Encoders {
    /// The graphics-card encoder for a format, if one works.
    pub fn hw(&self, format: Format) -> Option<&str> {
        match format {
            Format::H264 => self.h264.hw.as_deref(),
            Format::Hevc => self.hevc.hw.as_deref(),
            Format::Av1 => self.av1.hw.as_deref(),
            Format::Gif => None,
        }
    }
}

/// Every graphics-card encoder tested, NVIDIA first (the tested one), then AMD.
const HW_ENCODERS: [(&str, &str); 6] = [
    ("h264_nvenc", "NVIDIA"),
    ("hevc_nvenc", "NVIDIA"),
    ("av1_nvenc", "NVIDIA"),
    ("h264_amf", "AMD"),
    ("hevc_amf", "AMD"),
    ("av1_amf", "AMD"),
];

/// What a failed test's ffmpeg output means. The "absent" messages are the ones ffmpeg prints when
/// the driver files of that make aren't installed; "unsupported" when the card is there but can't
/// encode the format (NVIDIA RTX 30 and AV1, AMD RX 6000 and AV1).
fn classify(stderr: &str) -> Status {
    const ABSENT: [&str; 4] =
        ["Cannot load nvcuda.dll", "Cannot load nvEncodeAPI", "No CUDA capable devices found", "amfrt64.dll failed to open"];
    const UNSUPPORTED: [&str; 2] = ["Codec not supported", "CreateComponent("];
    if ABSENT.iter().any(|m| stderr.contains(m)) {
        Status::Absent
    } else if UNSUPPORTED.iter().any(|m| stderr.contains(m)) {
        Status::Unsupported
    } else {
        Status::Failed
    }
}

/// The encoder's own first message (lines tagged "[name @ 0x...]"), else ffmpeg's last line.
fn encoder_message(name: &str, stderr: &str) -> Option<String> {
    let tag = format!("[{name} @");
    let own = stderr.lines().find_map(|l| {
        let rest = &l[l.find(&tag)?..];
        rest.find("] ").map(|j| rest[j + 2..].trim().to_string())
    });
    own.or_else(|| stderr.lines().map(str::trim).rfind(|l| !l.is_empty()).map(String::from)).map(|m| m.chars().take(200).collect())
}

/// A one-frame test encode. The frame comes from a filter, not a lavfi input: an input would need
/// the `wrapped_avframe` decoder, which the trimmed ffmpeg doesn't include, and the test would always fail.
fn try_encoder(name: &str, vendor: &str) -> EncTest {
    let o = process::ffmpeg_output(&[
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
        status: if ok { Status::Ok } else { classify(&stderr) },
        error: if ok { None } else { encoder_message(name, &stderr) },
    }
}

/// The first encoder that works is used. When none does, a card that is there but failed says more
/// than one that can't do the format, which says more than no card.
fn choose(tests: &[&EncTest]) -> FormatEnc {
    if let Some(t) = tests.iter().find(|t| t.status == Status::Ok) {
        return FormatEnc { hw: Some(t.name.clone()), vendor: Some(t.vendor.clone()), ..Default::default() };
    }
    if let Some(t) = tests.iter().find(|t| t.status == Status::Failed) {
        return FormatEnc {
            reason: Some(CpuReason::Failed),
            failed_vendor: Some(t.vendor.clone()),
            error: t.error.clone(),
            ..Default::default()
        };
    }
    let reason = if tests.iter().any(|t| t.status == Status::Unsupported) { CpuReason::Unsupported } else { CpuReason::NoCard };
    FormatEnc { reason: Some(reason), ..Default::default() }
}

/// The version from `ffmpeg -version`'s first line ("ffmpeg version n7.1 Copyright…" → "7.1").
fn parse_version(stdout: &str) -> Option<String> {
    stdout.split_whitespace().nth(2).map(|v| v.trim_start_matches('n').to_string())
}

/// The encoders, tested on first use and remembered for the rest of the run.
pub fn detect() -> Encoders {
    static ENCODERS: OnceLock<Encoders> = OnceLock::new();
    ENCODERS
        .get_or_init(|| {
            let version = process::ffmpeg_output(&["-hide_banner", "-version"])
                .filter(|o| o.status.success())
                .map(|o| parse_version(&String::from_utf8_lossy(&o.stdout)).unwrap_or_default());
            if version.is_none() {
                return Encoders::default();
            }
            let tests: Vec<EncTest> = std::thread::scope(|s| {
                let hs: Vec<_> = HW_ENCODERS.iter().map(|(n, v)| s.spawn(move || try_encoder(n, v))).collect();
                hs.into_iter().map(|h| h.join().expect("encoder test thread panicked")).collect()
            });
            let pick = |prefix: &str| choose(&tests.iter().filter(|t| t.name.starts_with(prefix)).collect::<Vec<_>>());
            Encoders { ffmpeg: true, version, h264: pick("h264_"), hevc: pick("hevc_"), av1: pick("av1_"), tests: tests.clone() }
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ffmpeg.exe RadClip ships has every encoder it uses: the CPU ones encode a frame, and the
    /// graphics cards' are built in (they need the card to run).
    #[test]
    #[ignore = "runs ffmpeg.exe"]
    fn ffmpeg_has_every_encoder_radclip_uses() {
        for e in ["libx264", "libx265", "libsvtav1"] {
            let t = try_encoder(e, "CPU");
            assert_eq!(t.status, Status::Ok, "{e}: {:?}", t.error);
        }
        let o = process::ffmpeg_output(&["-hide_banner", "-encoders"]).expect("ffmpeg.exe runs");
        let list = String::from_utf8_lossy(&o.stdout);
        for (name, _) in HW_ENCODERS {
            assert!(list.lines().any(|l| l.split_whitespace().nth(1) == Some(name)), "{name} isn't built in");
        }
    }

    fn test(name: &str, vendor: &str, status: Status) -> EncTest {
        EncTest { name: name.into(), vendor: vendor.into(), status, error: (status == Status::Failed).then(|| "boom".into()) }
    }

    #[test]
    fn classify_recognises_missing_drivers() {
        assert_eq!(classify("[h264_nvenc @ 0x1] Cannot load nvcuda.dll\n"), Status::Absent);
        assert_eq!(classify("[av1_amf @ 0x1] DLL amfrt64.dll failed to open\n"), Status::Absent);
        assert_eq!(classify("No CUDA capable devices found"), Status::Absent);
    }

    #[test]
    fn classify_recognises_unsupported_formats() {
        assert_eq!(classify("[av1_nvenc @ 0x1] Codec not supported"), Status::Unsupported);
        assert_eq!(classify("[av1_amf @ 0x1] CreateComponent(AMFVideoEncoder_AV1) failed"), Status::Unsupported);
    }

    #[test]
    fn classify_treats_anything_else_as_failed() {
        assert_eq!(classify("[h264_nvenc @ 0x1] OpenEncodeSessionEx failed: out of memory (10)"), Status::Failed);
        assert_eq!(classify(""), Status::Failed);
    }

    #[test]
    fn encoder_message_prefers_the_encoders_own_line() {
        let err = "Stream mapping: ...\n[h264_nvenc @ 0000021] OpenEncodeSessionEx failed: unsupported device (2)\nConversion failed!\n";
        assert_eq!(encoder_message("h264_nvenc", err).as_deref(), Some("OpenEncodeSessionEx failed: unsupported device (2)"));
    }

    #[test]
    fn encoder_message_falls_back_to_the_last_line() {
        assert_eq!(encoder_message("h264_amf", "first\n\nConversion failed!\n  \n").as_deref(), Some("Conversion failed!"));
        assert_eq!(encoder_message("h264_amf", ""), None);
    }

    #[test]
    fn encoder_message_is_capped_at_200_characters() {
        let long = format!("[av1_amf @ 0x1] {}", "x".repeat(500));
        assert_eq!(encoder_message("av1_amf", &long).map(|m| m.chars().count()), Some(200));
    }

    #[test]
    fn choose_takes_the_first_working_encoder() {
        let (n, a) = (test("h264_nvenc", "NVIDIA", Status::Absent), test("h264_amf", "AMD", Status::Ok));
        let f = choose(&[&n, &a]);
        assert_eq!(f.hw.as_deref(), Some("h264_amf"));
        assert_eq!(f.vendor.as_deref(), Some("AMD"));
        assert_eq!(f.reason, None);
    }

    #[test]
    fn choose_reports_a_failed_card_over_an_unsupported_one() {
        let (n, a) = (test("av1_nvenc", "NVIDIA", Status::Unsupported), test("av1_amf", "AMD", Status::Failed));
        let f = choose(&[&n, &a]);
        assert_eq!(f.hw, None);
        assert_eq!(f.reason, Some(CpuReason::Failed));
        assert_eq!(f.failed_vendor.as_deref(), Some("AMD"));
        assert_eq!(f.error.as_deref(), Some("boom"));
    }

    #[test]
    fn choose_reports_unsupported_over_no_card() {
        let (n, a) = (test("av1_nvenc", "NVIDIA", Status::Unsupported), test("av1_amf", "AMD", Status::Absent));
        assert_eq!(choose(&[&n, &a]).reason, Some(CpuReason::Unsupported));
        let (n, a) = (test("av1_nvenc", "NVIDIA", Status::Absent), test("av1_amf", "AMD", Status::Absent));
        assert_eq!(choose(&[&n, &a]).reason, Some(CpuReason::NoCard));
    }

    #[test]
    fn hw_picks_the_formats_encoder_and_never_one_for_gif() {
        let e = Encoders { h264: FormatEnc { hw: Some("h264_nvenc".into()), ..Default::default() }, ..Default::default() };
        assert_eq!(e.hw(Format::H264), Some("h264_nvenc"));
        assert_eq!(e.hw(Format::Av1), None);
        assert_eq!(e.hw(Format::Gif), None);
    }

    #[test]
    fn parse_version_strips_the_n_prefix() {
        assert_eq!(parse_version("ffmpeg version n7.1 Copyright (c) 2000-2024").as_deref(), Some("7.1"));
        assert_eq!(parse_version("ffmpeg version 6.0-full_build Copyright").as_deref(), Some("6.0-full_build"));
        assert_eq!(parse_version("ffmpeg"), None);
    }

    #[test]
    fn json_matches_what_the_page_reads() {
        let f = FormatEnc { reason: Some(CpuReason::NoCard), ..Default::default() };
        assert_eq!(serde_json::to_value(&f).unwrap()["reason"], "none");
        let t = test("h264_nvenc", "NVIDIA", Status::Unsupported);
        assert_eq!(serde_json::to_value(&t).unwrap()["status"], "unsupported");
    }
}
