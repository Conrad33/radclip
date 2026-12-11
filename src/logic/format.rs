//! Text for times, sizes, rates and paths.

/// Player time: 1:05, 12:34, 1:02:03.
pub fn fmt(t: f64) -> String {
    let t = if t.is_finite() { t.max(0.0) as u64 } else { 0 };
    let (h, m, s) = (t / 3600, t / 60 % 60, t % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Clip time to a tenth of a second: 1:05.3.
pub fn fmt3(t: f64) -> String {
    let t = if t.is_finite() { t.max(0.0) } else { 0.0 };
    // the small allowance stops floating point turning 65.3 into 1:05.2
    let tenths = (t * 10.0 + 1e-6) as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

/// A video's length, rounded to the second: 0:07, 1:02:03.
pub fn dur_str(d: f64) -> String {
    fmt(d.round())
}

/// A time for a file name, with no characters Windows refuses: 1-05.250, 1-02-03.000.
pub fn stamp(t: f64) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    let (h, m, s, r) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
    if h > 0 { format!("{h}-{m:02}-{s:02}.{r:03}") } else { format!("{m}-{s:02}.{r:03}") }
}

/// File size: 12.3 MB, 456 MB, 1.23 GB.
pub fn size(b: u64) -> String {
    let b = b as f64;
    if b >= 1e9 {
        format!("{:.2} GB", b / 1e9)
    } else if b >= 1e8 {
        format!("{:.0} MB", b / 1e6)
    } else {
        format!("{:.1} MB", b / 1e6)
    }
}

/// Clip size, always to a tenth of a megabyte.
pub fn mb_str(b: f64) -> String {
    format!("{:.1} MB", b / 1e6)
}

/// Frame rate: whole rates as is, the common NTSC rates to two places (29.97), halves to one (12.5),
/// anything else rounded (35.218 → 35).
pub fn fps_str(r: f64) -> String {
    let n = r.round();
    if (r - n).abs() < 0.01 {
        return format!("{n:.0}");
    }
    let ntsc = (r * 1.001).round();
    if (r * 1.001 - ntsc).abs() < 0.01 && [24.0, 30.0, 48.0, 60.0, 120.0].contains(&ntsc) {
        return format!("{r:.2}");
    }
    if (r * 2.0 - (r * 2.0).round()).abs() < 0.01 {
        return format!("{r:.1}");
    }
    format!("{n:.0}")
}

/// Audio channel layout, or None when unknown.
pub fn chans(n: Option<u64>) -> Option<String> {
    match n? {
        0 => None,
        1 => Some("Mono".into()),
        2 => Some("Stereo".into()),
        6 => Some("5.1".into()),
        8 => Some("7.1".into()),
        n => Some(format!("{n} channels")),
    }
}

/// Sample rate: 48 kHz, 44.1 kHz.
pub fn khz(r: Option<f64>) -> Option<String> {
    let r = r.filter(|r| *r > 0.0)?;
    Some(format!("{} kHz", (r / 100.0).round() / 10.0))
}

/// The folder part of a path.
pub fn dir_of(p: &str) -> &str {
    p.rfind(['\\', '/']).map_or(p, |i| &p[..i])
}

/// A path's last part.
pub fn base_of(p: &str) -> &str {
    p.rfind(['\\', '/']).map_or(p, |i| &p[i + 1..])
}

/// A file name without its extension.
pub fn stem(name: &str) -> &str {
    name.rfind('.').map_or(name, |i| &name[..i])
}

/// Digits in groups of three: 12,345.
pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Whether version a is newer than b (numeric parts, optional leading v; a part that isn't a number is 0).
pub fn ver_newer(a: &str, b: &str) -> bool {
    let parts =
        |s: &str| s.trim().trim_start_matches(['v', 'V']).split('.').map(|x| x.trim().parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (mut x, mut y) = (parts(a), parts(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x > y
}

/// An error's first line, cut to n characters.
pub fn first_line(e: &str, n: usize) -> String {
    e.lines().next().unwrap_or("").chars().take(n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!([fmt(65.9), fmt(754.0), fmt(3723.0), fmt(f64::NAN), fmt(-1.0)], ["1:05", "12:34", "1:02:03", "0:00", "0:00"]);
        assert_eq!([fmt3(65.3), fmt3(0.0), fmt3(59.99)], ["1:05.3", "0:00.0", "0:59.9"]);
        assert_eq!([dur_str(6.6), dur_str(3723.0)], ["0:07", "1:02:03"]);
        assert_eq!([stamp(65.25), stamp(3723.0)], ["1-05.250", "1-02-03.000"]);
    }

    #[test]
    fn sizes_and_rates() {
        assert_eq!([size(12_300_000), size(456_000_000), size(1_230_000_000)], ["12.3 MB", "456 MB", "1.23 GB"]);
        assert_eq!([fps_str(60.0), fps_str(29.97), fps_str(12.5), fps_str(35.218), fps_str(59.94)], ["60", "29.97", "12.5", "35", "59.94"]);
        assert_eq!([khz(Some(48000.0)), khz(Some(44100.0))], [Some("48 kHz".into()), Some("44.1 kHz".into())]);
        assert_eq!([thousands(5), thousands(1234), thousands(1_234_567)], ["5", "1,234", "1,234,567"]);
    }

    #[test]
    fn paths_and_versions() {
        assert_eq!((dir_of(r"C:\a\b.mp4"), base_of(r"C:\a\b.mp4"), stem("a.b.mkv")), (r"C:\a", "b.mp4", "a.b"));
        assert!(ver_newer("1.0.10", "1.0.9") && ver_newer("v1.1", "1.0.5") && !ver_newer("1.0", "1.0.0") && !ver_newer("0.9", "1.0"));
        assert!(ver_newer("V2", "1.99.99") && ver_newer(" v1.2.1 ", "1.2.x") && !ver_newer("v1.2.0", "1.10.0"));
        assert_eq!(first_line("abc\ndef", 2), "ab");
    }
}
