//! The player's rules: where seeking may go, when Next works, playback speeds, preview placement and
//! fitting the video to whole pixels.

/// Playback speeds, slowest first; Normal is 1.
pub const RATES: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

pub fn rate_label(r: f64) -> String {
    if r == 1.0 {
        "Normal".into()
    } else {
        format!("{r}×")
    }
}

/// The speed d steps faster or slower than r, within the list; from Normal when r isn't in it.
pub fn step_rate(r: f64, d: i32) -> f64 {
    let i = RATES.iter().position(|x| *x == r).unwrap_or(3) as i32;
    RATES[(i + d).clamp(0, RATES.len() as i32 - 1) as usize]
}

/// What a seek by s seconds says on screen: +5 s, −10 s.
pub fn seek_text(s: f64) -> String {
    format!("{}{} s", if s > 0.0 { '+' } else { '−' }, s.abs())
}

/// Where a seek lands: inside the video, and inside the clip range while one applies.
pub fn seek_limit(t: f64, dur: f64, clip: Option<(f64, f64)>) -> f64 {
    let t = t.min(dur).max(0.0);
    clip.map_or(t, |(s, e)| t.max(s).min(e))
}

/// Whether Next has nowhere to go.
pub fn next_disabled(idx: Option<usize>, count: usize, shuffle: bool, auto: bool, loop_all: bool) -> bool {
    match idx {
        None => true,
        Some(_) if shuffle => count < 2 && !loop_all,
        Some(i) => i + 1 >= count && !(auto && loop_all),
    }
}

/// A popup's centre over a bar at x, kept `half` its width inside it.
pub fn centre_in(x: f32, half: f32, width: f32) -> f32 {
    x.max(half).min(width - half)
}

/// The video's box in a w×h window, in whole pixels: (left, top, width, height).
pub fn fit_box(vw: f64, vh: f64, w: u32, h: u32) -> (i32, i32, u32, u32) {
    let (fw, fh) = (f64::from(w), f64::from(h));
    let k = (fw / vw).min(fh / vh);
    let (bw, bh) = ((vw * k).round().max(1.0), (vh * k).round().max(1.0));
    (((fw - bw) / 2.0).round() as i32, ((fh - bh) / 2.0).round() as i32, bw as u32, bh as u32)
}

/// Where a menu opened at (x, y) goes: 4 px inside the window; above the pointer when it would run off
/// the bottom.
pub fn menu_spot(x: f32, y: f32, (w, h): (f32, f32), (ww, wh): (f32, f32)) -> (f32, f32) {
    (x.min(ww - w - 4.0).max(4.0), if y + h > wh - 4.0 { y - h } else { y }.max(4.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_and_seeks() {
        assert_eq!([(1.0, 1), (1.0, -1), (2.0, 1), (0.25, -1), (1.1, 1)].map(|(r, d)| step_rate(r, d)), [1.25, 0.75, 2.0, 0.25, 1.25]);
        assert_eq!([rate_label(1.0), rate_label(1.5)], ["Normal", "1.5×"]);
        assert_eq!([seek_text(5.0), seek_text(-10.0)], ["+5 s", "−10 s"]);
        assert_eq!(
            [
                seek_limit(-3., 60., None),
                seek_limit(70., 60., None),
                seek_limit(5., 60., Some((10., 20.))),
                seek_limit(25., 60., Some((10., 20.)))
            ],
            [0., 60., 10., 20.]
        );
    }

    #[test]
    fn next_button() {
        assert!(!next_disabled(Some(0), 3, false, true, false) && next_disabled(None, 3, false, true, false));
        assert!(next_disabled(Some(2), 3, false, true, false) && !next_disabled(Some(2), 3, false, true, true));
        assert!(next_disabled(Some(2), 3, false, false, true) && !next_disabled(Some(2), 3, true, true, false));
        assert!(next_disabled(Some(0), 1, true, true, false) && !next_disabled(Some(0), 1, true, true, true));
    }

    #[test]
    fn boxes() {
        assert_eq!(fit_box(1920., 1080., 2000, 1080), (40, 0, 1920, 1080));
        assert_eq!(fit_box(1920., 1080., 1920, 1200), (0, 60, 1920, 1080));
        assert_eq!(centre_in(10., 32., 500.), 32.);
        assert_eq!(menu_spot(990., 790., (200., 100.), (1000., 800.)), (796., 690.));
    }
}
