//! Subtitle files beside a video (Film.srt or Film.en.vtt for Film.mkv), and the fonts to show them in.

use crate::logic::format as lf;
use crate::logic::subs::{self, Cue, Track};
use std::path::Path;
use windows::Win32::Globalization::{CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};

const EXTS: [&str; 4] = ["srt", "vtt", "ass", "ssa"];
/// More than any subtitle file has.
const MOST: u64 = 32 << 20;

/// The subtitle files for the video at `path`, by name. Ones that can't be read or have nothing in them
/// are left out.
pub fn beside(path: &str) -> Vec<(Track, Vec<Cue>)> {
    let path = Path::new(path);
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return vec![] };
    let name = name.to_string_lossy();
    let mut found = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        let p = e.path();
        if p.extension().is_some_and(|x| EXTS.iter().any(|y| x.eq_ignore_ascii_case(y)))
            && let Some(t) = subs::beside(lf::stem(&name), lf::stem(&file))
            && e.metadata().is_ok_and(|m| m.len() <= MOST)
            && let Ok(b) = std::fs::read(&p)
        {
            let cues = subs::parse(&subs::decode(&b).unwrap_or_else(|| ansi(&b)));
            if !cues.is_empty() {
                found.push((file, t, cues));
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found.into_iter().map(|(_, t, c)| (t, c)).collect()
}

/// One of Windows' fonts, kept for the life of the app, like every font egui has.
pub fn font(file: &str) -> Option<&'static [u8]> {
    Some(std::fs::read(Path::new(crate::ui::FONTS).join(file)).ok()?.leak())
}

/// Text in this PC's own older encoding, which subtitle files that aren't Unicode usually have.
fn ansi(b: &[u8]) -> String {
    // a character is at least a byte, and at most one UTF-16 unit for each
    let mut w = vec![0u16; b.len()];
    // SAFETY: a plain call: both buffers' own sizes are given.
    let n = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut w)) };
    String::from_utf16_lossy(&w[..usize::try_from(n).unwrap_or(0)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_files_beside_a_video() {
        let of = |v: &str| beside(&format!("{}/test/media/{v}", env!("CARGO_MANIFEST_DIR")));
        let got = of("subs/beside.mp4");
        assert_eq!(got.iter().map(|(t, c)| (t.lang.as_str(), c.len())).collect::<Vec<_>>(), [("en", 2), ("fr", 2)]);
        assert_eq!(got[1].1[0], Cue { s: 0.5, e: 1.5, text: "Première ligne".into() });
        assert_eq!(of("subs/inside.mkv"), []);
    }

    #[test]
    fn older_encodings_read_as_text() {
        assert_eq!(ansi(b"plain"), "plain");
        assert_eq!(ansi(b""), "");
    }
}
