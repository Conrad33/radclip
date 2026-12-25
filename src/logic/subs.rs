//! Subtitles as text: reading SubRip, WebVTT and ASS (their styling is left out), which track plays, what
//! shows at a moment, and the choices for how they look, which are YouTube's.

/// One subtitle: from `s` to `e` seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub s: f64,
    pub e: f64,
    pub text: String,
}

/// A subtitle track, in the video or in a file beside it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    /// the language's code ("en", "eng"), or empty
    pub lang: String,
    /// the track's own name, or empty
    pub name: String,
    /// the file's "play this by default" flag
    pub default: bool,
    /// only for parts in another language
    pub forced: bool,
}

/// How a track's text is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// SubRip, WebVTT or plain text
    Plain,
    /// one ASS event, as Matroska stores it
    Ass,
    /// MP4's timed text: the length, then the text
    Mov,
}

// ---------- languages ----------

/// Language names by their codes: ISO 639-1, then 639-2 (two where it has two).
const LANGS: &[(&str, &str)] = &[
    ("Arabic", "ar ara"),
    ("Bengali", "bn ben"),
    ("Bulgarian", "bg bul"),
    ("Catalan", "ca cat"),
    ("Chinese", "zh zho chi"),
    ("Croatian", "hr hrv"),
    ("Czech", "cs ces cze"),
    ("Danish", "da dan"),
    ("Dutch", "nl nld dut"),
    ("English", "en eng"),
    ("Estonian", "et est"),
    ("Filipino", "fil tl tgl"),
    ("Finnish", "fi fin"),
    ("French", "fr fra fre"),
    ("German", "de deu ger"),
    ("Greek", "el ell gre"),
    ("Hebrew", "he heb iw"),
    ("Hindi", "hi hin"),
    ("Hungarian", "hu hun"),
    ("Icelandic", "is isl ice"),
    ("Indonesian", "id ind"),
    ("Italian", "it ita"),
    ("Japanese", "ja jpn"),
    ("Korean", "ko kor"),
    ("Latvian", "lv lav"),
    ("Lithuanian", "lt lit"),
    ("Malay", "ms msa may"),
    ("Norwegian", "no nor nb nob nn nno"),
    ("Persian", "fa fas per"),
    ("Polish", "pl pol"),
    ("Portuguese", "pt por"),
    ("Romanian", "ro ron rum"),
    ("Russian", "ru rus"),
    ("Serbian", "sr srp"),
    ("Slovak", "sk slk slo"),
    ("Slovenian", "sl slv"),
    ("Spanish", "es spa"),
    ("Swedish", "sv swe"),
    ("Tamil", "ta tam"),
    ("Telugu", "te tel"),
    ("Thai", "th tha"),
    ("Turkish", "tr tur"),
    ("Ukrainian", "uk ukr"),
    ("Urdu", "ur urd"),
    ("Vietnamese", "vi vie"),
];

/// A language's name from its code ("en", "eng", "en-US") or its name in English, in any case.
fn language(s: &str) -> Option<&'static str> {
    let code = s.split(['-', '_']).next().unwrap_or("");
    let found = |(name, codes): &&(&str, &str)| s.eq_ignore_ascii_case(name) || codes.split(' ').any(|c| c.eq_ignore_ascii_case(code));
    LANGS.iter().find(found).map(|l| l.0)
}

/// The tracks' names in the menu: "English", or "English - SDH" with a name of its own. Two that would
/// read the same are numbered.
pub fn labels(tracks: &[Track]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for (i, t) in tracks.iter().enumerate() {
        // "und" is Matroska's and MP4's code for a language that isn't known
        let lang = language(&t.lang).unwrap_or(if t.lang.eq_ignore_ascii_case("und") { "" } else { &t.lang });
        let own = if t.name.is_empty() && t.forced { "Forced" } else { &t.name };
        let s = match (lang, own) {
            ("", "") => format!("Track {}", i + 1),
            ("", n) => n.into(),
            (l, n) if n.is_empty() || n.eq_ignore_ascii_case(l) => l.into(),
            (l, n) => format!("{l} - {n}"),
        };
        let mut name = s.clone();
        for n in 2.. {
            if !out.contains(&name) {
                break;
            }
            name = format!("{s} ({n})");
        }
        out.push(name);
    }
    out
}

/// The track to turn on: the one picked in this video, else the first in the language picked last, else
/// the file's default, else the first. Forced tracks come last: they leave most of the speech out.
pub fn pick(tracks: &[Track], sel: Option<usize>, lang: &str) -> Option<usize> {
    if let Some(i) = sel.filter(|i| *i < tracks.len()) {
        return Some(i);
    }
    let want = language(lang);
    let rank = |t: &Track| (t.forced, want.is_none() || language(&t.lang) != want, !t.default);
    (0..tracks.len()).min_by_key(|i| rank(&tracks[*i]))
}

/// A subtitle file's track, from what its name has after the video's: "Film.en.sdh.srt" is English, SDH.
/// None when it isn't the video's.
pub fn beside(video_stem: &str, file_stem: &str) -> Option<Track> {
    let rest = file_stem.get(video_stem.len()..).filter(|_| file_stem.to_lowercase().starts_with(&video_stem.to_lowercase()))?;
    if !rest.is_empty() && !rest.starts_with('.') {
        return None;
    }
    let mut t = Track::default();
    let mut names = vec![];
    for part in rest.split('.').filter(|p| !p.is_empty()) {
        if t.lang.is_empty() && language(part).is_some() {
            t.lang = part.into();
        } else if part.eq_ignore_ascii_case("forced") {
            t.forced = true;
        } else if ["sdh", "cc", "hi"].iter().any(|x| part.eq_ignore_ascii_case(x)) {
            names.push(part.to_uppercase());
        } else {
            names.push(part.into());
        }
    }
    t.name = names.join(" ");
    Some(t)
}

// ---------- reading ----------

/// The text of a subtitle packet from a video; None when it shows nothing.
pub fn packet(kind: Kind, data: &[u8]) -> Option<String> {
    // Matroska can pack text with zlib, which radclip-av.dll is built without, so it comes as it is.
    // Text never starts with this byte pair: the second isn't a letter in any of zlib's headers.
    let unpacked;
    let data = if data.len() > 2 && data[0] == 0x78 && matches!(data[1], 0x01 | 0x5e | 0x9c | 0xda) {
        unpacked = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, 1 << 20).ok();
        unpacked.as_deref().unwrap_or(data)
    } else {
        data
    };
    let s = match kind {
        Kind::Plain => plain(&String::from_utf8_lossy(data)),
        // ReadOrder, Layer, Style, Name, MarginL, MarginR, MarginV, Effect, Text
        Kind::Ass => ass_text(String::from_utf8_lossy(data).splitn(9, ',').nth(8)?),
        Kind::Mov => {
            let n = usize::from(u16::from_be_bytes([*data.first()?, *data.get(1)?]));
            let text = data.get(2..2 + n)?;
            // plain text, but ffmpeg leaves SubRip's character codes in when it makes an MP4 from it
            unescape(match text {
                [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
                _ => String::from_utf8_lossy(text).into_owned(),
            })
        }
    };
    tidy(&s)
}

fn utf16(b: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|c| unit(*c)).collect::<Vec<_>>())
}

/// A subtitle file's text, from UTF-8 or UTF-16; None when it's neither, so in an older encoding.
pub fn decode(b: &[u8]) -> Option<String> {
    match b {
        [0xff, 0xfe, rest @ ..] => Some(utf16(rest, u16::from_le_bytes)),
        [0xfe, 0xff, rest @ ..] => Some(utf16(rest, u16::from_be_bytes)),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        _ => String::from_utf8(b.to_vec()).ok(),
    }
}

/// Every subtitle in a file's text, by start time.
pub fn parse(text: &str) -> Vec<Cue> {
    let mut v = if text.lines().any(|l| l.trim_start().starts_with("Dialogue:")) { parse_ass(text) } else { parse_srt(text) };
    v.sort_by(|a, b| a.s.total_cmp(&b.s));
    v
}

/// SubRip and WebVTT: a line with the times, then text up to an empty line.
fn parse_srt(text: &str) -> Vec<Cue> {
    let mut lines = text.lines();
    let mut out = vec![];
    while let Some(l) = lines.next() {
        let Some((a, b)) = l.split_once("-->") else { continue };
        // WebVTT's position settings follow the end time
        let (Some(s), Some(e)) = (time(a), b.split_whitespace().next().and_then(time)) else { continue };
        let body: Vec<&str> = lines.by_ref().take_while(|l| !l.trim().is_empty()).collect();
        if let Some(text) = tidy(&plain(&body.join("\n"))) {
            out.push(Cue { s, e, text });
        }
    }
    out
}

fn parse_ass(text: &str) -> Vec<Cue> {
    // the order of the fields, which the events' Format line gives; the text is always last
    let mut at = (1, 2, 10);
    let mut out = vec![];
    let mut events = false;
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            events = l.eq_ignore_ascii_case("[Events]");
        } else if let Some(f) = l.strip_prefix("Format:").filter(|_| events) {
            let f: Vec<&str> = f.split(',').map(str::trim).collect();
            let find = |n: &str, or| f.iter().position(|x| x.eq_ignore_ascii_case(n)).unwrap_or(or);
            at = (find("Start", 1), find("End", 2), f.len());
        } else if let Some(d) = l.strip_prefix("Dialogue:") {
            let f: Vec<&str> = d.splitn(at.2, ',').collect();
            let get = |i: usize| f.get(i).and_then(|t| time(t));
            if let (Some(s), Some(e), true) = (get(at.0), get(at.1), f.len() == at.2)
                && let Some(text) = tidy(&ass_text(f[at.2 - 1]))
            {
                out.push(Cue { s, e, text });
            }
        }
    }
    out
}

/// Seconds from "1:02:03,456", "02:03.456" or "0:02:03.45".
fn time(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    s.split(':').try_fold(0.0, |t, p| p.parse::<f64>().ok().filter(|p| *p >= 0.0).map(|p| t * 60.0 + p))
}

/// SubRip's and WebVTT's text without tags (`<i>`, `<00:01.000>`, `{\an8}`), and with characters
/// written by name put in.
fn plain(s: &str) -> String {
    let s = strip(s, '<', '>', |c| c.is_ascii_alphanumeric() || c == '/');
    unescape(strip(&s, '{', '}', |c| c == '\\'))
}

/// `&amp;` and the like as the characters they stand for.
fn unescape(s: String) -> String {
    [("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", " "), ("&lrm;", ""), ("&rlm;", ""), ("&amp;", "&")]
        .iter()
        .fold(s, |s, (a, b)| s.replace(a, b))
}

/// An ASS event's text without its styling. A drawing isn't text, so nothing is left of one.
fn ass_text(s: &str) -> String {
    let drawing = |t: &str| t.split("\\p").skip(1).any(|r| r.starts_with(|c: char| ('1'..='9').contains(&c)));
    if s.split('{').skip(1).filter_map(|t| t.split('}').next()).any(drawing) {
        return String::new();
    }
    strip(s, '{', '}', |_| true).replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ")
}

/// Leaves out every part from `open` to `close` whose first character is `tag`.
fn strip(s: &str, open: char, close: char, tag: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(open) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        match rest.find(close) {
            Some(j) if rest[1..].starts_with(&tag) => rest = &rest[j + 1..],
            _ => {
                out.push(open);
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// Lines without space around them or empty ones between; None when nothing is left.
fn tidy(s: &str) -> Option<String> {
    let s = s.trim_end_matches('\0').lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    (!s.is_empty()).then_some(s)
}

// ---------- playing ----------

/// Adds a subtitle read while playing, in order; one that's there already (read again after a seek) isn't.
pub fn add(cues: &mut Vec<Cue>, c: Cue) {
    let i = cues.partition_point(|x| x.s <= c.s);
    if !cues[..i].iter().rev().take_while(|x| x.s == c.s).any(|x| *x == c) {
        cues.insert(i, c);
    }
}

/// What shows at `t`, the earliest first.
pub fn at(cues: &[Cue], t: f64) -> Vec<&str> {
    let mut v: Vec<&str> = vec![];
    for c in cues[..cues.partition_point(|c| c.s <= t)].iter().filter(|c| t < c.e) {
        // ASS layers the same text for outlines and shadows
        if !v.contains(&c.text.as_str()) {
            v.push(&c.text);
        }
    }
    v
}

// ---------- how they look ----------

/// One of the subtitle options: its choices, and the one it starts with.
pub struct Style {
    pub name: &'static str,
    pub choices: &'static [(&'static str, u32)],
    pub start: usize,
}

/// Places in `STYLES`.
pub const FAMILY: usize = 0;
pub const COLOUR: usize = 1;
pub const SIZE: usize = 2;
pub const BACK_COLOUR: usize = 3;
pub const BACK_OPACITY: usize = 4;
pub const WINDOW_COLOUR: usize = 5;
pub const WINDOW_OPACITY: usize = 6;
pub const EDGE: usize = 7;
pub const OPACITY: usize = 8;

/// The font families' values.
pub const MONO_SERIF: u32 = 0;
pub const SERIF: u32 = 1;
pub const MONO_SANS: u32 = 2;
pub const SANS: u32 = 3;
pub const CASUAL: u32 = 4;
pub const CURSIVE: u32 = 5;
pub const SMALL_CAPS: u32 = 6;

/// The edge styles' values.
pub const DROP_SHADOW: u32 = 1;
pub const RAISED: u32 = 2;
pub const DEPRESSED: u32 = 3;
pub const OUTLINE: u32 = 4;

/// YouTube's colours for captions, 0xRRGGBB. Its black is this dark grey.
const COLOURS: &[(&str, u32)] = &[
    ("White", 0xffffff),
    ("Yellow", 0xffff00),
    ("Green", 0x00ff00),
    ("Cyan", 0x00ffff),
    ("Blue", 0x0000ff),
    ("Magenta", 0xff00ff),
    ("Red", 0xff0000),
    ("Black", 0x080808),
];

const OPACITIES: &[(&str, u32)] = &[("0%", 0), ("25%", 25), ("50%", 50), ("75%", 75), ("100%", 100)];

/// The options, in YouTube's order and with its choices.
pub const STYLES: [Style; 9] = [
    Style {
        name: "Font family",
        choices: &[
            ("Monospaced Serif", MONO_SERIF),
            ("Proportional Serif", SERIF),
            ("Monospaced Sans-Serif", MONO_SANS),
            ("Proportional Sans-Serif", SANS),
            ("Casual", CASUAL),
            ("Cursive", CURSIVE),
            ("Small Capitals", SMALL_CAPS),
        ],
        start: 3,
    },
    Style { name: "Font color", choices: COLOURS, start: 0 },
    Style {
        name: "Font size",
        choices: &[("50%", 50), ("75%", 75), ("100%", 100), ("150%", 150), ("200%", 200), ("300%", 300), ("400%", 400)],
        start: 2,
    },
    Style { name: "Background color", choices: COLOURS, start: 7 },
    Style { name: "Background opacity", choices: OPACITIES, start: 3 },
    Style { name: "Window color", choices: COLOURS, start: 7 },
    Style { name: "Window opacity", choices: OPACITIES, start: 0 },
    Style {
        name: "Character edge style",
        choices: &[("None", 0), ("Drop Shadow", DROP_SHADOW), ("Raised", RAISED), ("Depressed", DEPRESSED), ("Outline", OUTLINE)],
        start: 0,
    },
    Style { name: "Font opacity", choices: &[("25%", 25), ("50%", 50), ("75%", 75), ("100%", 100)], start: 3 },
];

/// The options picked, as places in each one's choices.
pub type Look = [usize; STYLES.len()];

pub fn start_look() -> Look {
    STYLES.map(|s| s.start)
}

/// Saved options, with any that isn't a choice back to where it starts.
pub fn checked_look(l: Look) -> Look {
    std::array::from_fn(|i| if l[i] < STYLES[i].choices.len() { l[i] } else { STYLES[i].start })
}

/// An option's value.
pub fn value(l: &Look, i: usize) -> u32 {
    STYLES[i].choices[l[i]].1
}

/// The file in Windows' fonts for a family, when it isn't one the interface already has.
pub fn font_file(family: u32) -> Option<&'static str> {
    match family {
        MONO_SERIF => Some("cour.ttf"),
        SERIF => Some("times.ttf"),
        CASUAL => Some("comic.ttf"),
        CURSIVE => Some("segoesc.ttf"),
        _ => None,
    }
}

/// The text's size for a video shown `w` by `h`: YouTube's, 16 at 640×360, but never too small to read.
pub fn font_size(w: f32, h: f32, percent: u32) -> f32 {
    let base = 16.0 * (h / 360.0).min(w / 360.0);
    (base.max(13.0) * percent as f32 / 100.0).round()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(s: f64, e: f64, text: &str) -> Cue {
        Cue { s, e, text: text.into() }
    }
    fn track(lang: &str, name: &str) -> Track {
        Track { lang: lang.into(), name: name.into(), ..Default::default() }
    }

    #[test]
    fn reads_subrip() {
        let s = "1\r\n00:00:01,500 --> 00:00:02,000\r\n<i>Hello</i>\r\n{\\an8}there\r\n\r\n2\r\n01:00:00,000 --> 01:00:01,000\r\n1 < 2 &amp; 3\r\n";
        assert_eq!(parse(s), [cue(1.5, 2.0, "Hello\nthere"), cue(3600.0, 3601.0, "1 < 2 & 3")]);
    }

    #[test]
    fn reads_webvtt() {
        let s = "WEBVTT\n\nSTYLE\n::cue { color: red }\n\nNOTE skip\n\nintro\n00:01.000 --> 00:02.500 line:0 align:start\n<v Ann>Hi <00:01.500><c>you</c>\n";
        assert_eq!(parse(s), [cue(1.0, 2.5, "Hi you")]);
    }

    #[test]
    fn reads_ass_in_time_order() {
        let s = "[V4+ Styles]\nFormat: Name, Fontname\nStyle: Default,Arial\n\n[Events]\n\
            Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
            Dialogue: 0,0:00:03.00,0:00:04.00,Default,,0,0,0,,Later, with a comma\n\
            Comment: 0,0:00:00.00,0:00:09.00,Default,,0,0,0,,not shown\n\
            Dialogue: 0,0:00:01.25,0:00:02.00,Default,,0,0,0,,{\\b1\\pos(1,2)}One\\NTwo\n\
            Dialogue: 0,0:00:01.25,0:00:02.00,Default,,0,0,0,,{\\p1}m 0 0 l 5 5{\\p0}\n";
        assert_eq!(parse(s), [cue(1.25, 2.0, "One\nTwo"), cue(3.0, 4.0, "Later, with a comma")]);
    }

    #[test]
    fn a_file_with_no_subtitles_has_none() {
        assert_eq!(parse(""), []);
        assert_eq!(parse("a --> b\ntext\n"), []);
        assert_eq!(parse("Dialogue: broken"), []);
    }

    #[test]
    fn reads_packets() {
        assert_eq!(packet(Kind::Plain, b"<b>Hi</b>").as_deref(), Some("Hi"));
        assert_eq!(packet(Kind::Ass, b"3,0,Default,,0,0,0,,{\\i1}Hi, you\\Nthere").as_deref(), Some("Hi, you\nthere"));
        // the style records after the text are left out
        assert_eq!(packet(Kind::Mov, b"\0\x02Hi\0\0\0\x08styl").as_deref(), Some("Hi"));
        assert_eq!(packet(Kind::Mov, b"\0\x06\xfe\xff\0H\0i").as_deref(), Some("Hi"));
        assert_eq!(packet(Kind::Mov, b"\0\x09A &amp; B").as_deref(), Some("A & B"));
        // MP4 fills the gaps between subtitles with empty ones
        assert_eq!(packet(Kind::Mov, b"\0\0"), None);
        assert_eq!((packet(Kind::Mov, b"\0"), packet(Kind::Mov, b"\0\x09Hi"), packet(Kind::Ass, b"1,2")), (None, None, None));
    }

    #[test]
    fn unpacks_zlib() {
        let z = miniz_oxide::deflate::compress_to_vec_zlib(b"Hello there", 6);
        assert_eq!(packet(Kind::Plain, &z).as_deref(), Some("Hello there"));
        assert_eq!(packet(Kind::Plain, b"x^2 is a square").as_deref(), Some("x^2 is a square"));
    }

    #[test]
    fn decodes_files() {
        assert_eq!(decode("é".as_bytes()).as_deref(), Some("é"));
        assert_eq!(decode(b"\xef\xbb\xbfa").as_deref(), Some("a"));
        assert_eq!(decode(b"\xff\xfea\0").as_deref(), Some("a"));
        assert_eq!(decode(b"\xfe\xff\0a").as_deref(), Some("a"));
        assert_eq!(decode(b"caf\xe9"), None);
    }

    #[test]
    fn names_tracks() {
        let t = [
            track("eng", ""),
            track("en", "SDH"),
            track("en-US", "English"),
            track("und", ""),
            track("", "Notes"),
            track("tlh", ""),
            Track { forced: true, ..track("fre", "") },
        ];
        assert_eq!(labels(&t), ["English", "English - SDH", "English (2)", "Track 4", "Notes", "tlh", "French - Forced"]);
    }

    #[test]
    fn picks_a_track() {
        let forced = Track { forced: true, default: true, ..track("en", "") };
        let t = [forced, track("fr", ""), Track { default: true, ..track("de", "") }, track("eng", "")];
        assert_eq!(pick(&t, Some(1), "de"), Some(1));
        assert_eq!(pick(&t, Some(9), "fr"), Some(1));
        assert_eq!(pick(&t, None, "en"), Some(3));
        assert_eq!(pick(&t, None, ""), Some(2));
        assert_eq!(pick(&t, None, "ja"), Some(2));
        assert_eq!((pick(&t[..1], None, ""), pick(&[], None, "en")), (Some(0), None));
    }

    #[test]
    fn matches_files_to_the_video() {
        assert_eq!(beside("Film", "film"), Some(Track::default()));
        assert_eq!(beside("Film", "Film.en.sdh"), Some(track("en", "SDH")));
        assert_eq!(beside("Film", "Film.English"), Some(track("English", "")));
        assert_eq!(beside("Film", "Film.pt-BR.forced"), Some(Track { forced: true, ..track("pt-BR", "") }));
        assert_eq!((beside("Film", "Film 2"), beside("Film", "Other"), beside("Film", "Fi")), (None, None, None));
        assert_eq!(beside("aé", "ab.en"), None);
    }

    #[test]
    fn shows_what_is_due() {
        let mut v = vec![];
        for c in [cue(2.0, 4.0, "b"), cue(1.0, 3.0, "a"), cue(2.0, 4.0, "b"), cue(2.0, 4.0, "a")] {
            add(&mut v, c);
        }
        assert_eq!(v, [cue(1.0, 3.0, "a"), cue(2.0, 4.0, "b"), cue(2.0, 4.0, "a")]);
        assert_eq!(at(&v, 0.9), Vec::<&str>::new());
        assert_eq!(at(&v, 1.0), ["a"]);
        assert_eq!(at(&v, 2.5), ["a", "b"]);
        assert_eq!(at(&v, 4.0), Vec::<&str>::new());
    }

    #[test]
    fn looks() {
        let mut l = start_look();
        assert_eq!((value(&l, COLOUR), value(&l, SIZE), value(&l, BACK_OPACITY)), (0xffffff, 100, 75));
        assert_eq!((value(&l, BACK_COLOUR), value(&l, OPACITY)), (0x080808, 100));
        assert_eq!((value(&l, FAMILY), value(&l, WINDOW_OPACITY), value(&l, EDGE), font_file(value(&l, FAMILY))), (SANS, 0, 0, None));
        l[SIZE] = 99;
        assert_eq!(checked_look(l), start_look());
        assert_eq!((font_size(640.0, 360.0, 100), font_size(1920.0, 1080.0, 150)), (16.0, 72.0));
        // a vertical video goes by its width
        assert_eq!((font_size(405.0, 720.0, 100), font_size(200.0, 100.0, 100)), (18.0, 13.0));
    }
}
