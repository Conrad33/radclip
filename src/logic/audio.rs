//! The Audio setting: which of a video's tracks play, and how the settings menu names the choice.

use crate::logic::format::{chans, khz};
use crate::probe::TrackInfo;

/// The tracks to play. A choice made for one video carries over to the next only when it has the same
/// number of tracks (`sel_n`); otherwise, and with no choice made, the default.
pub fn play_tracks(sel: Option<&[usize]>, sel_n: usize, n: usize, def: &[usize]) -> Vec<usize> {
    sel.filter(|s| !s.is_empty() && sel_n == n && s.iter().all(|i| *i < n)).unwrap_or(def).to_vec()
}

/// Ticking or unticking track i. The last ticked track stays ticked: silence is the mute button's job.
pub fn pick_track(sel: &[usize], i: usize) -> Vec<usize> {
    let on = !sel.contains(&i);
    if !on && sel.len() <= 1 {
        return sel.to_vec();
    }
    toggle_track(sel, i, on)
}

/// The selection with track n ticked or unticked, in track order.
pub fn toggle_track(sel: &[usize], n: usize, on: bool) -> Vec<usize> {
    let mut v: Vec<usize> = sel.iter().copied().filter(|x| *x != n).collect();
    if on {
        v.push(n);
        v.sort_unstable();
    }
    v
}

/// A track's name in the menu: "Track 2", or "Track 2 · mic" when it has a name.
pub fn track_label(i: usize, name: &str) -> String {
    if name.is_empty() {
        format!("Track {}", i + 1)
    } else {
        format!("Track {} · {name}", i + 1)
    }
}

/// What the menu's Audio row says: the track's name (or number) for one, "All" for all, else the numbers.
pub fn audio_label(sel: &[usize], names: &[String]) -> String {
    let n = names.len();
    if n < 2 {
        return String::new();
    }
    if let [one] = sel {
        let mut c = names[*one].chars();
        return c.next().map_or_else(|| format!("Track {}", one + 1), |f| f.to_uppercase().collect::<String>() + c.as_str());
    }
    if sel.len() == n {
        return "All".into();
    }
    format!("Tracks {}", sel.iter().map(|i| (i + 1).to_string()).collect::<Vec<_>>().join(", "))
}

/// An NVIDIA `ShadowPlay` recording with its game and mic tracks kept apart (both unnamed).
pub fn is_shadowplay_pair(tracks: &[TrackInfo], file: &str) -> bool {
    tracks.len() == 2 && file.to_lowercase().contains(".dvr.") && tracks.iter().all(|t| t.name.as_deref().unwrap_or("").is_empty())
}

/// The audio tracks a video starts with.
pub fn default_audio(tracks: &[TrackInfo], file: &str) -> Vec<usize> {
    let n = tracks.len();
    if n <= 1 {
        return (0..n).collect();
    }
    // ShadowPlay's separate tracks are game + mic with no mix track, so both belong
    if is_shadowplay_pair(tracks, file) {
        return vec![0, 1];
    }
    // otherwise the file's own default flags; if they don't single anything out, track 1
    let flagged: Vec<usize> = (0..n).filter(|i| tracks[*i].default == Some(true)).collect();
    if flagged.is_empty() || flagged.len() == n {
        vec![0]
    } else {
        flagged
    }
}

/// A track's extra name (its own, or game/mic for a `ShadowPlay` pair) and detail line.
pub fn track_text(t: &TrackInfo, i: usize, shadowplay: bool) -> (String, String) {
    let name = t.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| match (shadowplay, i) {
        (false, _) => String::new(),
        (true, 0) => "game".into(),
        (true, _) => "mic".into(),
    });
    let codec = Some(t.codec.clone()).filter(|c| !c.is_empty());
    (name, [chans(t.channels), khz(t.sample_rate), codec].into_iter().flatten().collect::<Vec<_>>().join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(name: &str, default: bool) -> TrackInfo {
        TrackInfo { name: Some(name.into()), default: Some(default), ..Default::default() }
    }

    #[test]
    fn choosing_tracks() {
        assert_eq!(play_tracks(None, 0, 2, &[0]), [0]);
        assert_eq!(play_tracks(Some(&[0, 1]), 2, 2, &[0]), [0, 1]);
        assert_eq!(play_tracks(Some(&[0, 1]), 2, 3, &[0]), [0]);
        assert_eq!(play_tracks(Some(&[]), 2, 2, &[0]), [0]);
        assert_eq!(
            (pick_track(&[0], 1), pick_track(&[2], 0), pick_track(&[0, 1], 0), pick_track(&[1], 1)),
            (vec![0, 1], vec![0, 2], vec![1], vec![1])
        );
        assert_eq!((toggle_track(&[0, 2], 2, true), toggle_track(&[0], 0, false)), (vec![0, 2], vec![]));
    }

    #[test]
    fn labels() {
        let n = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert_eq!(audio_label(&[0], &n(&[""])), "");
        assert_eq!(audio_label(&[1], &n(&["", ""])), "Track 2");
        assert_eq!(audio_label(&[1], &n(&["game", "mic"])), "Mic");
        assert_eq!(audio_label(&[0, 1], &n(&["game", "mic"])), "All");
        assert_eq!(audio_label(&[0, 2], &n(&["", "", ""])), "Tracks 1, 3");
        assert_eq!(track_label(1, "mic"), "Track 2 · mic");
    }

    #[test]
    fn defaults() {
        assert_eq!(default_audio(&[], "a.mp4"), Vec::<usize>::new());
        assert_eq!(default_audio(&[t("", false)], "a.mp4"), [0]);
        assert_eq!(default_audio(&[t("", false), t("", false)], "Game 2026.DVR.mp4"), [0, 1]);
        assert_eq!(default_audio(&[t("Game", false), t("Mic", false)], "Game.DVR.mp4"), [0]);
        assert_eq!(default_audio(&[t("", false), t("", true), t("", false)], "a.mkv"), [1]);
        assert_eq!(default_audio(&[t("", true), t("", true)], "a.mkv"), [0]);
    }

    #[test]
    fn details() {
        let a = TrackInfo { codec: "AAC".into(), channels: Some(6), sample_rate: Some(44100.0), ..Default::default() };
        assert_eq!(track_text(&a, 1, true), ("mic".into(), "5.1 · 44.1 kHz · AAC".into()));
    }
}
