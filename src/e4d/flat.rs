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

/// One white dot, to stretch and colour.
pub static DOT: LazyLock<Arc<Sprite>> =
    LazyLock::new(|| Arc::new(Sprite { id: 0, size: (1, 1), left: 0, top: 0, w: 1, h: 1, dots: vec![[255; 4]] }));

/// Reads a file of pictures: their dots come first, and what they look like at the end.
pub fn sprites(data: &[u8]) -> Res<Vec<Arc<Sprite>>> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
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
        Ok(Arc::new(Sprite { id: NEXT.fetch_add(1, Ordering::Relaxed), size, left, top, w, h, dots }))
    };
    (0..n).map(one).collect()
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

    pub fn width(&self, text: &str) -> i32 {
        text.chars().map(|c| i32::from(self.advances[code(c)])).sum()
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

    /// Text around `x`, with a shadow.
    pub fn centred(&self, out: &mut Vec<Piece>, text: &str, x: i32, y: i32, colour: i32) {
        self.write(out, text, x - self.width(text) / 2, y, colour, true);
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
    /// the middle of the top edge
    Top,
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
    fn only_what_is_inside_shows() {
        let p = Piece::area(10, 10, 20, 4, 0).clipped([0., 0., 15., 100.]);
        assert_eq!(p.shown(), Some([[10., 10., 15., 14.], [0., 0., 0.25, 1.]]));
        assert_eq!(p.clipped([40., 0., 50., 100.]).shown(), None);
    }
}
