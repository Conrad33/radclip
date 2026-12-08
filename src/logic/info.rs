//! The video info panel's text.

use crate::logic::format::{chans, fmt, khz, size, thousands};
use crate::probe::TrackInfo;

/// A video codec's short name: H.264, HEVC, AV1…
fn codec_name(c: &str) -> String {
    c.replace(" (AVC)", "").replace("H.265 (HEVC)", "HEVC")
}

/// A container's short name; from the file's extension when the details couldn't be read.
pub fn container_name(container: &str, file: &str) -> String {
    match container {
        "" => file.rsplit('.').next().unwrap_or("").to_uppercase(),
        "Matroska (MKV)" => "MKV".into(),
        "QuickTime (MOV)" => "MOV".into(),
        c => c.into(),
    }
}

/// What muxed the file: OBS for any OBS build.
pub fn muxed_by(app: &str) -> &str {
    if app.to_lowercase().contains("obs") {
        "OBS"
    } else {
        app
    }
}

pub struct Tiles<'a> {
    pub height: u64,
    pub fps: f64,
    pub codec: Option<&'a str>,
    pub dur: f64,
    pub file_size: u64,
    pub container: String,
    pub ft: Option<&'a [f64]>,
}

/// The panel's six tiles, as (value, label). With a variable frame rate the rate after the height comes
/// from the frame timings (frames ÷ length).
pub fn tiles(o: &Tiles) -> [(String, &'static str); 6] {
    let vfr = o.ft.filter(|f| crate::logic::frames::is_vfr(f));
    let rate = vfr.map_or(o.fps, |f| (f.len() - 1) as f64 / f[f.len() - 1]);
    let dash = || "–".to_string();
    let res = match (o.height, o.fps > 0.0) {
        (0, _) => dash(),
        (h, true) => format!("{h}p{rate:.0}"),
        (h, false) => format!("{h}p"),
    };
    let known = o.dur > 0.0;
    [
        (res, if vfr.is_some() { "Resolution · variable fps" } else { "Resolution" }),
        (o.codec.map_or_else(dash, codec_name), "Video codec"),
        (if known && o.file_size > 0 { format!("{:.1}", o.file_size as f64 * 8.0 / o.dur / 1e6) } else { dash() }, "Mbps"),
        (if known { fmt(o.dur) } else { dash() }, "Length"),
        (size(o.file_size), "Size"),
        (o.container.clone(), "Container"),
    ]
}

/// An audio track's row: its name (or Track n) and codec · kHz · channels.
pub fn audio_row(t: &TrackInfo, i: usize) -> (String, String) {
    let d = [Some(t.codec.clone()).filter(|c| !c.is_empty()), khz(t.sample_rate), chans(t.channels)];
    (
        t.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Track {}", i + 1)),
        d.into_iter().flatten().collect::<Vec<_>>().join(" · "),
    )
}

/// Frame 1,234 of 5,678.
pub fn counter(i: usize, n: usize) -> String {
    format!("Frame {} of {}", thousands(i.min(n.saturating_sub(1)) + 1), thousands(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!([codec_name("H.264 (AVC)"), codec_name("H.265 (HEVC)"), codec_name("AV1")], ["H.264", "HEVC", "AV1"]);
        assert_eq!([container_name("Matroska (MKV)", "a"), container_name("", "clip.webm")], ["MKV", "WEBM"]);
        assert_eq!([muxed_by("OBS Studio (30.1.2)"), muxed_by("Lavf61.1.100")], ["OBS", "Lavf61.1.100"]);
        assert_eq!([counter(1233, 5678), counter(9, 5)], ["Frame 1,234 of 5,678", "Frame 5 of 5"]);
    }

    #[test]
    fn tile_text() {
        let mut o = Tiles {
            height: 1080,
            fps: 59.94,
            codec: Some("H.264 (AVC)"),
            dur: 60.,
            file_size: 75_000_000,
            container: "MPEG-4".into(),
            ft: None,
        };
        assert_eq!(tiles(&o).map(|t| t.0), ["1080p60", "H.264", "10.0", "1:00", "75.0 MB", "MPEG-4"]);
        let ft = crate::logic::frames::tests::dropping(400, 10);
        o.ft = Some(&ft);
        assert_eq!(tiles(&o)[0], ("1080p55".into(), "Resolution · variable fps"));
    }
}
