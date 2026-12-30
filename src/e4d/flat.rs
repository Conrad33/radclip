//! The game's flat pictures: sprites, letters, and what's put together from them, in the game's pixels.
//!
//! How they're stored and laid out follows embertide-blender (see THIRD-PARTY-NOTICES.txt).

use super::bytes::{Bad, Bytes, Res, check};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

/// The most dots along a side, and pictures in a file.
const MAX_SIDE: i32 = 1024;
const MAX_PICTURES: usize = 4096;

/// A picture. It can be smaller than the space it takes up.
pub struct Sprite {
    /// tells sprites apart
    pub id: u64,
    /// the space it takes up
    pub size: (i32, i32),
    /// where in that space its dots are
    pub left: i32,
    pub top: i32,
    pub w: usize,
    pub h: usize,
    /// red, green, blue and opacity
    pub dots: Vec<[u8; 4]>,
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A picture made here, of all the space it takes up.
pub fn made_sprite(w: i32, h: i32, dots: Vec<[u8; 4]>) -> Sprite {
    Sprite { id: next_id(), size: (w, h), left: 0, top: 0, w: w as usize, h: h as usize, dots }
}

/// Sprites with a number from here on change from one picture to the next.
const CHANGING: u64 = 1 << 63;

/// A picture made here that's another each time, for the only one of its kind and size on the screen.
pub fn changing_sprite(kind: bool, w: i32, h: i32, dots: Vec<[u8; 4]>) -> Sprite {
    Sprite { id: CHANGING | u64::from(kind) << 48 | (w as u64) << 24 | h as u64, ..made_sprite(w, h, dots) }
}

impl Sprite {
    pub fn changes(&self) -> bool {
        self.id >= CHANGING
    }

    pub fn mirrored(&self, across: bool, down: bool) -> Self {
        let turned = |v: usize, n: usize, yes: bool| if yes { n - 1 - v } else { v };
        let from = |i: usize| turned(i / self.w, self.h, down) * self.w + turned(i % self.w, self.w, across);
        let left = if across { self.size.0 - self.left - self.w as i32 } else { self.left };
        let top = if down { self.size.1 - self.top - self.h as i32 } else { self.top };
        let dots = (0..self.dots.len()).map(|i| self.dots[from(i)]).collect();
        Self { id: next_id(), size: self.size, left, top, w: self.w, h: self.h, dots }
    }
}

/// One white dot, to stretch and colour.
pub static DOT: LazyLock<Arc<Sprite>> =
    LazyLock::new(|| Arc::new(Sprite { id: 0, size: (1, 1), left: 0, top: 0, w: 1, h: 1, dots: vec![[255; 4]] }));

/// Reads a file of pictures: their dots come first, and what they look like at the end.
pub fn sprites(data: &[u8]) -> Res<Vec<Arc<Sprite>>> {
    let n = Bytes::from(data, data.len().saturating_sub(2))?.u16()? as usize;
    check((1..=MAX_PICTURES).contains(&n), "how many pictures there are")?;
    let sizes = data.len().checked_sub(7 + n * 8).ok_or(Bad("a short picture"))?;
    let mut b = Bytes::from(data, sizes)?;
    let size = (b.u16()?, b.u16()?);
    check(size.0 <= MAX_SIDE && size.1 <= MAX_SIDE, "a picture's size")?;
    let colours = b.u8()? as usize;
    let mut each = || (0..n).map(|_| b.u16()).collect::<Res<Vec<i32>>>();
    let (lefts, tops, widths, heights) = (each()?, each()?, each()?, each()?);
    let mut b = Bytes::from(data, sizes.checked_sub(colours * 3).ok_or(Bad("a short picture"))?)?;
    let mut palette = vec![[0; 4]];
    for _ in 0..colours {
        palette.push([b.u8()? as u8, b.u8()? as u8, b.u8()? as u8, 255]);
    }
    let mut b = Bytes::new(data);
    let one = |i: usize| {
        let (left, top, w, h) = (lefts[i], tops[i], widths[i] as usize, heights[i] as usize);
        check(left + widths[i] <= MAX_SIDE && top + heights[i] <= MAX_SIDE, "a picture's size")?;
        let flags = b.u8()?;
        let place = |i: usize| if flags & 1 == 1 { i / h + i % h * w } else { i };
        let mut dots = vec![[0; 4]; w * h];
        for (i, c) in b.take(w * h)?.iter().enumerate() {
            dots[place(i)] = palette.get(usize::from(*c)).copied().unwrap_or_default();
        }
        if flags & 2 == 2 {
            for (i, a) in b.take(w * h)?.iter().enumerate() {
                dots[place(i)][3] = *a;
            }
        }
        Ok(Arc::new(Sprite { id: next_id(), size, left, top, w, h, dots }))
    };
    (0..n).map(one).collect()
}

/// A letter with what the text around it says about how it looks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Letter {
    code: u8,
    /// instead of the whole text's
    colour: Option<i32>,
    under: Option<i32>,
    strike: Option<i32>,
}

const SPACE: u8 = b' ';

/// The colours codes such as `@mes_hl_red@` stand for, from the game's script 9790. Those from `mes_hl_red`
/// on are others where the chat is see-through, which recordings don't say: these are for the usual one.
/// `league_txt` isn't here, as its colour is another for each league.
const CODES: [(&str, i32); 50] = [
    ("red", 0xff_0000),
    ("gre", 0x00_ff00),
    ("blu", 0x00_00ff),
    ("yel", 0xff_ff00),
    ("cya", 0x00_ffff),
    ("mag", 0xff_00ff),
    ("whi", 0xff_ffff),
    ("bla", 0x00_0000),
    ("dre", 0x80_0000),
    ("dbl", 0x00_0080),
    ("dma", 0x80_0080),
    ("lre", 0xff_9040),
    ("or1", 0xff_b000),
    ("or2", 0xff_7000),
    ("or3", 0xff_3000),
    ("or4", 0xff_981f),
    ("gr1", 0xc0_ff00),
    ("gr2", 0x80_ff00),
    ("gr3", 0x40_ff00),
    ("sailing_customisation_highlight", 0xff_981f),
    ("qj_normal", 0x00_0080),
    ("qj_highlight", 0x80_0000),
    ("qj_done", 0xff_0000),
    ("ttip_list", 0x7f_7f7f),
    ("ttip_emph_red", 0x7c_0808),
    ("ttip_emph_red2", 0x7c_0808),
    ("farm_dead", 0x7f_0000),
    ("farm_diseased", 0x00_3f00),
    ("mes_hl_red", 0xe0_0a19),
    ("mes_hl_gre", 0x06_600c),
    ("mes_hl_pur", 0x68_00bf),
    ("mes_hl_mag", 0xef_0083),
    ("mes_hl_blu", 0x00_00b2),
    ("mes_hl_cya", 0x00_ffff),
    ("mes_hl_ora", 0xb2_5000),
    ("sail_txt", 0x00_5f7f),
    ("tblock_txt", 0x4f_006f),
    ("tempoross_warn", 0xd3_0b0b),
    ("tempoross_info", 0x18_2ce5),
    ("tempoross_win", 0x91_00b5),
    ("tempoross_default", 0xd3_0b0b),
    ("sw_mes_red", 0xb2_0000),
    ("sw_mes_blu", 0x00_00b2),
    ("sw_mes_pur", 0x7f_007f),
    ("q_mes", 0x08_1190),
    ("ap_mes", 0x00_00ff),
    ("league_task_comp", 0x06_600c),
    ("xmas_mes", 0x06_600c),
    ("ach_comp", 0x06_600c),
    ("hcm_wf", 0x7a_5b00),
];

/// A code such as `@red@` at the start of a text, and what's after it.
fn coded(text: &str) -> Option<(&str, &str)> {
    let (name, after) = text.strip_prefix('@')?.split_once('@')?;
    let fits = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_';
    (!name.is_empty() && name.bytes().all(fits)).then_some((name, after))
}

/// Reads the tags and codes about how letters look, line by line. Others are left out.
fn letters(text: &str) -> Vec<Vec<Letter>> {
    const STRIKE: i32 = 0x80_0000;
    let mut lines = vec![vec![]];
    let mut style = Letter::default();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some((name, after)) = coded(rest) {
            rest = after;
            match name {
                "clr" => style = Letter::default(),
                "clr_u" => style.under = None,
                "clr_str" => style.strike = None,
                "clr_shad" => {}
                // one that isn't known has the text's own colour, as `mes_normal` and `clr_col` do
                _ => style.colour = CODES.iter().find(|k| k.0 == name).map(|k| k.1),
            }
            continue;
        }
        let tag = if c == '<' { rest[1..].split_once('>') } else { None };
        let letter = if let Some((tag, after)) = tag {
            rest = after;
            let (name, value) = tag.split_once('=').unwrap_or((tag, ""));
            let colour = i32::from_str_radix(value, 16).ok();
            match name {
                "br" => lines.push(vec![]),
                "col" | "/col" => style.colour = colour,
                "u" => style.under = Some(colour.unwrap_or(0)),
                "/u" => style.under = None,
                "str" => style.strike = Some(colour.unwrap_or(STRIKE)),
                "/str" => style.strike = None,
                _ => {}
            }
            match name {
                "lt" => '<',
                "gt" => '>',
                "nbsp" => '\u{a0}',
                "shy" => '\u{ad}',
                "times" => '×',
                "euro" => '€',
                "copy" => '©',
                "reg" => '®',
                _ => continue,
            }
        } else {
            rest = &rest[c.len_utf8()..];
            c
        };
        if let Some(l) = lines.last_mut() {
            l.push(Letter { code: code(letter) as u8, ..style });
        }
    }
    lines
}

/// Letters by their code in Windows-1252.
pub struct Font {
    /// from the top of a line to the bottom of its letters
    pub ascent: i32,
    advances: Vec<u8>,
    letters: Arc<Vec<Arc<Sprite>>>,
}

fn code(c: char) -> usize {
    /// The characters 128 to 159 stand for.
    const EXTRA: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•',
        '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match u32::from(c) {
        n @ (0..=127 | 160..=255) => n as usize,
        _ => EXTRA.iter().position(|e| *e == c).map_or(usize::from(b'?'), |i| 128 + i),
    }
}

impl Font {
    /// `sizes` is how wide each letter is, and then how high they are.
    pub fn new(sizes: &[u8], letters: Arc<Vec<Arc<Sprite>>>) -> Res<Self> {
        check(sizes.len() > 256 && letters.len() >= 256, "a font")?;
        Ok(Self { ascent: i32::from(sizes[256]), advances: sizes[..256].to_vec(), letters })
    }

    /// Text from `x`, with the bottom of its letters at `y`.
    pub fn write(&self, out: &mut Vec<Piece>, text: &str, x: i32, y: i32, colour: i32, shadow: bool) {
        let mut x = x;
        for c in text.chars().map(code) {
            let letter = |x: i32, y: i32, colour| Piece::new(&self.letters[c], x, y - self.ascent).coloured(colour);
            out.extend(shadow.then(|| letter(x + 1, y + 1, 0)));
            out.push(letter(x, y, colour));
            x += i32::from(self.advances[c]);
        }
    }

    /// How wide a line is.
    pub fn long(&self, line: &[Letter]) -> i32 {
        line.iter().map(|l| i32::from(self.advances[usize::from(l.code)])).sum()
    }

    /// The lines of a text, where words that don't fit go to the next.
    pub fn lines(&self, text: &str, width: i32) -> Vec<Vec<Letter>> {
        let mut out = vec![];
        for all in letters(text) {
            let (mut start, mut brk, mut used) = (0, 0, 0);
            for (i, l) in all.iter().enumerate() {
                used += i32::from(self.advances[usize::from(l.code)]);
                if used > width && brk > start && l.code != SPACE {
                    out.push(all[start..brk].to_vec());
                    start = brk;
                    used = self.long(&all[start..=i]);
                }
                if l.code == SPACE || l.code == b'-' {
                    brk = i + 1;
                }
            }
            out.push(all[start..].to_vec());
        }
        for l in &mut out {
            l.pop_if(|l| l.code == SPACE);
        }
        out
    }

    /// One line from `x`, with the bottom of its letters at `y` and `spare` more between words.
    #[allow(clippy::too_many_arguments)]
    pub fn line(&self, out: &mut Vec<Piece>, line: &[Letter], x: i32, y: i32, colour: i32, shadow: bool, spare: f32) {
        let mut along = x as f32;
        for l in line {
            let (x, c) = (along as i32, usize::from(l.code));
            let w = i32::from(self.advances[c]);
            let letter = |x: i32, y: i32, colour| Piece::new(&self.letters[c], x, y - self.ascent).coloured(colour);
            out.extend(shadow.then(|| letter(x + 1, y + 1, 0)));
            out.push(letter(x, y, l.colour.unwrap_or(colour)));
            out.extend(l.under.map(|c| Piece::area(x, y + 1, w, 1, c)));
            out.extend(l.strike.map(|c| Piece::area(x, y - self.ascent * 3 / 10, w, 1, c)));
            along += w as f32 + if l.code == SPACE { spare } else { 0. };
        }
    }

    /// Text in a box, laid out as the game does. `across` and `down` are 0 for the start, 1 for the
    /// middle, 2 for the end and 3 for all of it, and `apart` how far lines are, or 0.
    pub fn paragraph(&self, out: &mut Vec<Piece>, text: &str, at: [i32; 4], [across, down, apart]: [i32; 3], colour: i32, shadow: bool) {
        let [x, y, w, h] = at;
        let mut apart = if apart > 0 { apart } else { self.ascent };
        let drawn = || self.letters.iter().filter(|l| l.h > 0);
        let above = self.ascent - drawn().map(|l| l.top).min().unwrap_or(0);
        let below = drawn().map(|l| l.top + l.h as i32).max().unwrap_or(0) - self.ascent;
        // without room for a second line it stays on one
        let single = h < apart + above + below && h < apart * 2;
        let lines = self.lines(text, if single { i32::MAX } else { w });
        let n = lines.len() as i32;
        let spare = h - above - below - apart * (n - 1);
        let first = y
            + above
            + match if down == 3 && n == 1 { 1 } else { down } {
                1 => spare / 2,
                2 => spare,
                3 => {
                    let more = (spare / (n + 1)).max(0);
                    apart += more;
                    more
                }
                _ => 0,
            };
        for (i, line) in (0..).zip(&lines) {
            let spare = w - self.long(line);
            let spaces = line.iter().filter(|l| l.code == SPACE).count();
            let between = if across == 3 && i < n - 1 && spaces > 0 { spare as f32 / spaces as f32 } else { 0. };
            let start = match across {
                1 => spare >> 1,
                2 => spare,
                _ => 0,
            };
            self.line(out, line, x + start, first + i * apart, colour, shadow, between);
        }
    }

    /// Text on one line around `x`, with a shadow.
    pub fn centred(&self, out: &mut Vec<Piece>, text: &str, x: i32, y: i32, colour: i32) {
        let line = letters(text).join(&Letter { code: SPACE, ..Letter::default() });
        self.line(out, &line, x - self.long(&line) / 2, y, colour, true, 0.);
    }
}

/// A sprite somewhere, in the game's pixels to the right and down.
#[derive(Clone)]
pub struct Piece {
    pub sprite: Arc<Sprite>,
    /// where the space it takes up starts
    pub at: [f32; 2],
    /// how large each of its dots is
    pub stretch: [f32; 2],
    /// what its colours are multiplied by, and its opacity
    pub colour: [u8; 4],
    /// what's outside of this isn't shown: left, top, right and bottom
    pub clip: Option<[f32; 4]>,
}

impl Piece {
    pub fn new(sprite: &Arc<Sprite>, x: i32, y: i32) -> Self {
        Self { sprite: sprite.clone(), at: [x as f32, y as f32], stretch: [1.; 2], colour: [255; 4], clip: None }
    }

    pub fn coloured(self, rgb: i32) -> Self {
        let [_, r, g, b] = rgb.to_be_bytes();
        Self { colour: [r, g, b, self.colour[3]], ..self }
    }

    pub fn clipped(self, clip: [f32; 4]) -> Self {
        Self { clip: Some(clip), ..self }
    }

    /// A box of one colour.
    pub fn area(x: i32, y: i32, w: i32, h: i32, rgb: i32) -> Self {
        Self { stretch: [w as f32, h as f32], ..Self::new(&DOT, x, y).coloured(rgb) }
    }

    /// Where its dots are: left, top, right and bottom, and the same in its own dots. `None` if none show.
    pub fn shown(&self) -> Option<[[f32; 4]; 2]> {
        let s = &self.sprite;
        let from = [self.at[0] + s.left as f32 * self.stretch[0], self.at[1] + s.top as f32 * self.stretch[1]];
        let to = [from[0] + s.w as f32 * self.stretch[0], from[1] + s.h as f32 * self.stretch[1]];
        let clip = self.clip.unwrap_or([f32::MIN, f32::MIN, f32::MAX, f32::MAX]);
        let at = [from[0].max(clip[0]), from[1].max(clip[1]), to[0].min(clip[2]), to[1].min(clip[3])];
        let dots = std::array::from_fn(|i| (at[i] - from[i % 2]) / self.stretch[i % 2]);
        (at[0] < at[2] && at[1] < at[3] && self.colour[3] > 0).then_some([at, dots])
    }
}

/// Where on the picture pieces are measured from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    /// so far above a point of the world
    Over([f64; 3], f64),
}

/// Pieces that go together.
pub struct Sign {
    pub anchor: Anchor,
    pub pieces: Vec<Piece>,
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A file of pictures `w` by `h`, `n` of them, of one colour.
    pub fn file(n: u16, w: u16, h: u16, rgb: [u8; 3]) -> Vec<u8> {
        let mut d = vec![];
        for _ in 0..n {
            d.push(0);
            d.extend(vec![1; usize::from(w * h)]);
        }
        d.extend(rgb);
        d.extend([w.to_be_bytes(), h.to_be_bytes()].concat());
        d.push(1);
        for v in [0, 0, w, h] {
            (0..n).for_each(|_| d.extend(v.to_be_bytes()));
        }
        d.extend(n.to_be_bytes());
        d
    }

    #[test]
    fn sprites_have_places_and_opacity() {
        // two: one dot at 1, 0 and then two in a column, half clear
        let mut d = vec![0, 1, 3, 1, 0, 128, 255, 10, 20, 30, 0, 2, 0, 2, 1];
        for v in [[1, 0], [0, 0], [1, 1], [1, 2]] {
            d.extend(v.iter().flat_map(|v: &u16| v.to_be_bytes()));
        }
        d.extend([0, 2]);
        let s = sprites(&d).unwrap();
        assert_eq!((s.len(), s[0].size, s[0].left, s[0].w, s[0].dots[0]), (2, (2, 2), 1, 1, [10, 20, 30, 255]));
        assert_eq!((s[1].h, &s[1].dots[..]), (2, &[[10, 20, 30, 128], [0, 0, 0, 255]][..]));
        for i in 0..d.len() {
            let _ = sprites(&d[..i]);
        }
        assert!(sprites(&[]).is_err());
    }

    #[test]
    fn text_goes_from_letter_to_letter() {
        let letters = Arc::new(sprites(&file(256, 2, 3, [255; 3])).unwrap());
        let mut sizes = vec![4; 257];
        sizes[256] = 9;
        let f = Font::new(&sizes, letters).unwrap();
        let mut out = vec![];
        f.centred(&mut out, "ab", 10, 20, 0xff_0000);
        let at: Vec<_> = out.iter().map(|p| (p.at, p.colour[0])).collect();
        assert_eq!(at, [([7., 12.], 0), ([6., 11.], 255), ([11., 12.], 0), ([10., 11.], 255)]);
        assert_eq!([code('A'), code('€'), code('é'), code('字')], [65, 128, 233, 63]);
    }

    #[test]
    fn text_is_laid_out_in_its_box() {
        let letters = Arc::new(sprites(&file(256, 2, 3, [255; 3])).unwrap());
        let f = Font::new(&[vec![4; 256], vec![9]].concat(), letters).unwrap();
        let read = |l: &[Letter]| l.iter().map(|l| char::from(l.code)).collect::<String>();
        let lines = |t, w| f.lines(t, w).iter().map(|l| read(l)).collect::<Vec<_>>();
        assert_eq!(lines("one two three", 32), ["one two", "three"]);
        assert_eq!(lines("a<br>b <img=3><lt>c", 100), ["a", "b <c"]);
        assert_eq!(lines("<open", 4), ["<open"]);
        assert_eq!(lines("@red@a @nothing_known@b me@here.com @ @@ @RED@", 400), ["a b me@here.com @ @@ @RED@"]);
        let place = |align, h| {
            let mut out = vec![];
            f.paragraph(&mut out, "ab <col=ff0000>cd</col>", [100, 50, 20, h], align, 0xff, false);
            out.iter().map(|p| (p.at[0], p.at[1], p.colour[0])).collect::<Vec<_>>()
        };
        // letters are 3 high and start 9 above the line: from the top, and in the middle of one line
        assert_eq!(place([0, 0, 0], 40)[..2], [(100., 50., 0), (104., 50., 0)]);
        let end = place([2, 2, 0], 40);
        assert_eq!((end.len(), end[0], end[4]), (5, (100., 87., 0), (116., 87., 255)));
        let two = {
            let mut out = vec![];
            f.paragraph(&mut out, "ab cd", [0, 0, 12, 40], [1, 0, 12], 0, true);
            out
        };
        assert_eq!((two.len(), two[1].at, two[5].at), (8, [2., 0.], [2., 12.]));
    }

    #[test]
    fn codes_colour_what_follows() {
        let colours = |t: &str| letters(t)[0].iter().map(|l| l.colour).collect::<Vec<_>>();
        let (red, magenta) = (Some(0xff_0000), Some(0xef_0083));
        assert_eq!(colours("a@red@b@mes_hl_mag@c</col>d"), [None, red, magenta, None]);
        assert_eq!(colours("@red@a@mes_normal@b@red@c@not_known@d<col=ff0000>e@clr@f"), [red, None, red, None, red, None]);
        let l = letters("<u>a@clr_u@b<str>c@clr_str@d");
        assert_eq!(
            l[0].iter().map(|l| (l.under.is_some(), l.strike.is_some())).collect::<Vec<_>>(),
            [(true, false), (false, false), (false, true), (false, false)]
        );
    }

    #[test]
    fn sprites_mirror_in_their_space() {
        let s = Sprite { size: (5, 3), left: 1, top: 0, ..made_sprite(2, 1, vec![[1; 4], [2; 4]]) };
        let m = s.mirrored(true, true);
        assert_eq!((m.left, m.top, &m.dots[..]), (2, 2, &[[2; 4], [1; 4]][..]));
    }

    #[test]
    fn only_what_is_inside_shows() {
        let p = Piece::area(10, 10, 20, 4, 0).clipped([0., 0., 15., 100.]);
        assert_eq!(p.shown(), Some([[10., 10., 15., 14.], [0., 0., 0.25, 1.]]));
        assert_eq!(p.clipped([40., 0., 50., 100.]).shown(), None);
    }
}
