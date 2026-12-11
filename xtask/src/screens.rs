//! What a pull request changes in the interface: the screens `window::tests::ui_screens` draws with
//! main's code (`--old`) and the pull request's (`--new`), compared pixel by pixel. The ones that
//! differ go in `--out`, with an animated picture that switches between the two (and a close up of
//! where they differ), and a picture of what changed; `comment.md` shows them for Build to post on
//! the pull request. With no difference there's no comment.md, only `screens.txt`,
//! which lists every screen as same, changed, new or removed.

use crate::Args;
use std::fmt::Write as _;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

/// A colour value this far apart or less is the same: rounding, not a change.
const SAME: u8 = 2;

pub fn run(a: &Args) -> Result<(), String> {
    let (old, new, out) = (Path::new(a.need("old")?), Path::new(a.need("new")?), Path::new(a.need("out")?));
    let commits = a.get("old-commit").zip(a.get("new-commit"));
    let (olds, news) = (names(old), names(new));
    if news.is_empty() {
        return Err(format!("no screens in {}", new.display()));
    }
    let mut found = Vec::new();
    for n in &news {
        let after = read(&new.join(format!("{n}.png")))?;
        let change = if olds.contains(n) {
            let before = read(&old.join(format!("{n}.png")))?;
            match changes(&before, &after) {
                None => continue,
                Some(c) => Change::Changed(before, c),
            }
        } else {
            Change::New
        };
        found.push((n.clone(), after, change));
    }
    let gone: Vec<_> = olds.iter().filter(|n| !news.contains(n)).cloned().collect();
    let mut list = String::new();
    for n in news.iter().chain(&gone) {
        let kind = found.iter().find(|f| f.0 == *n).map_or(if gone.contains(n) { "removed" } else { "same" }, |f| f.2.word());
        let _ = writeln!(list, "{n}: {kind}");
    }
    print!("{list}");
    // always there, so Build has something to hand on
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    std::fs::write(out.join("screens.txt"), list).map_err(|e| e.to_string())?;
    if found.is_empty() && gone.is_empty() {
        return Ok(());
    }
    for d in ["before", "after", "changes", "blink", "close"] {
        std::fs::create_dir_all(out.join(d)).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    for (n, after, change) in &found {
        write(&out.join(format!("after/{n}.png")), after)?;
        if let Change::Changed(before, c) = change {
            write(&out.join(format!("before/{n}.png")), before)?;
            write(&out.join(format!("changes/{n}.png")), &c.picture)?;
            if let Some(b) = c.blink.as_ref() {
                blink(&out.join(format!("blink/{n}.png")), &b.0, &b.1)?;
            }
            if let Some(z) = c.close.as_ref() {
                blink(&out.join(format!("close/{n}.png")), &z.0, &z.1)?;
            }
        }
    }
    let md = comment(&found, &gone, olds.is_empty(), commits, news.len() + gone.len());
    std::fs::write(out.join("comment.md"), md).map_err(|e| e.to_string())
}

/// Starts a comment, so Build finds its own to update.
pub const MARK: &str = "<!-- radclip-ui-screens -->";

/// The comment, with `{images}` where the address of the folder the pictures are put in goes.
fn comment(found: &[(String, Img, Change)], gone: &[String], none_before: bool, commits: Option<(&str, &str)>, total: usize) -> String {
    let short = |c: &str| c.get(..7).unwrap_or(c).to_string();
    let mut s = format!("{MARK}\n### Screens this pull request changes\n\n");
    if none_before {
        let _ = writeln!(s, "Main doesn't draw these screens yet, so here are all {total} as this pull request draws them.\n");
    } else {
        let n = found.len() + gone.len();
        let (old, new) =
            commits.map_or((String::new(), String::new()), |(o, n)| (format!(" (`{}`)", short(o)), format!(" (`{}`)", short(n))));
        let _ = writeln!(s, "{n} of {total} screens differ between main{old} and this pull request{new}, drawn on the same machine.\n");
    }
    for (n, _, change) in found {
        let _ = writeln!(s, "#### {n}\n");
        match change {
            Change::New => {
                if !none_before {
                    s.push_str("A new screen.\n\n");
                }
                let _ = writeln!(s, "<img src=\"{{images}}/after/{n}.png\" width=\"640\">\n");
            }
            Change::Changed(_, c) => {
                // one picture that switches between the two, so the eye catches what moved
                if c.blink.is_some() {
                    let _ = writeln!(s, "<img src=\"{{images}}/blink/{n}.png\">\n");
                }
                if c.close.is_some() {
                    let _ = writeln!(s, "Close up:\n\n<img src=\"{{images}}/close/{n}.png\">\n");
                }
                let _ = writeln!(
                    s,
                    "<details><summary>Side by side, and the {} pixels that changed in magenta</summary>\n\n\
                     <table><tr><th>Main</th><th>This pull request</th></tr><tr>\
                     <td><img src=\"{{images}}/before/{n}.png\"></td>\
                     <td><img src=\"{{images}}/after/{n}.png\"></td></tr></table>\n\n\
                     <img src=\"{{images}}/changes/{n}.png\">\n</details>\n",
                    thousands(c.pixels)
                );
            }
        }
    }
    if !gone.is_empty() {
        let _ = writeln!(s, "No longer drawn: {}.\n", gone.join(", "));
    }
    s.push_str("<sub>");
    if found.iter().any(|f| matches!(&f.2, Change::Changed(_, c) if c.blink.is_some())) {
        s.push_str("The moving pictures switch between main (grey label) and this pull request (blue label) every second. ");
    }
    s.push_str("Drawn by `window::tests::ui_screens` with the test videos. Click a picture to see it full size.</sub>\n");
    s
}

fn thousands(n: usize) -> String {
    let d = n.to_string();
    let mut s = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            s.push(',');
        }
        s.push(c);
    }
    s
}

enum Change {
    New,
    Changed(Img, Changes),
}

impl Change {
    fn word(&self) -> &'static str {
        match self {
            Change::New => "new",
            Change::Changed(..) => "changed",
        }
    }
}

/// An RGB picture.
struct Img {
    w: u32,
    h: u32,
    rgb: Vec<u8>,
}

struct Changes {
    pixels: usize,
    /// the new screen, faded and grey, with the pixels that changed in magenta
    picture: Img,
    /// the two labelled, to switch between; None when their sizes differ
    blink: Option<(Img, Img)>,
    /// the same, cut to where they differ and enlarged; None when that's most of the screen
    close: Option<(Img, Img)>,
}

/// The screens' names (their files without `.png`), sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "png"))
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .collect();
    v.sort();
    v
}

/// What differs between two pictures, or None when nothing does.
fn changes(a: &Img, b: &Img) -> Option<Changes> {
    let mut picture = Img { w: b.w, h: b.h, rgb: Vec::with_capacity(b.rgb.len()) };
    let mut pixels = 0;
    // where they differ: left, top, right and bottom, inclusive
    let mut area = (u32::MAX, u32::MAX, 0, 0);
    for (i, p) in b.rgb.as_chunks::<3>().0.iter().enumerate() {
        let x = i % b.w as usize;
        let y = i / b.w as usize;
        // a picture of another size differs wherever the two don't overlap
        let q = (x < a.w as usize && y < a.h as usize).then(|| &a.rgb[(y * a.w as usize + x) * 3..][..3]);
        let differs = q.is_none_or(|q| p.iter().zip(q).any(|(u, v)| u.abs_diff(*v) > SAME));
        if differs {
            pixels += 1;
            let (x, y) = (x as u32, y as u32);
            area = (area.0.min(x), area.1.min(y), area.2.max(x), area.3.max(y));
            picture.rgb.extend([255, 0, 255]);
        } else {
            let grey = ((u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2])) / 10 / 3 + 20) as u8;
            picture.rgb.extend([grey; 3]);
        }
    }
    let sized = a.w != b.w || a.h != b.h;
    if pixels == 0 && !sized {
        return None;
    }
    let blink = (!sized).then(|| (label(a, Side::Main), label(b, Side::Pr)));
    let close = if sized || pixels == 0 { None } else { close_up(a, b, area) };
    Some(Changes { pixels, picture, blink, close })
}

/// The part of both around `area`, enlarged to be seen: up to 4 times, to about 640 by 400. None
/// when it's over half the screen across or down, which the whole screen shows as well.
fn close_up(a: &Img, b: &Img, area: (u32, u32, u32, u32)) -> Option<(Img, Img)> {
    const PAD: u32 = 16;
    let (x0, y0) = (area.0.saturating_sub(PAD), area.1.saturating_sub(PAD));
    let (x1, y1) = ((area.2 + PAD + 1).min(b.w), (area.3 + PAD + 1).min(b.h));
    let (w, h) = (x1 - x0, y1 - y0);
    if w * 2 > b.w || h * 2 > b.h {
        return None;
    }
    let k = (640 / w).min(400 / h).clamp(1, 4);
    let cut = |i: &Img| {
        let mut rgb = Vec::with_capacity((w * h * k * k * 3) as usize);
        for y in 0..h * k {
            for x in 0..w * k {
                let at = (((y0 + y / k) * i.w + x0 + x / k) * 3) as usize;
                rgb.extend_from_slice(&i.rgb[at..at + 3]);
            }
        }
        Img { w: w * k, h: h * k, rgb }
    };
    Some((label(&cut(a), Side::Main), label(&cut(b), Side::Pr)))
}

#[derive(Clone, Copy)]
enum Side {
    Main,
    Pr,
}

/// A strip above the picture saying whose it is: MAIN on grey, PR on blue.
fn label(img: &Img, side: Side) -> Img {
    const STRIP: u32 = 32;
    // 5 by 7 letters, a row of bits each, drawn 3 times the size
    const K: u32 = 3;
    const M: [u8; 7] = [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001];
    const A: [u8; 7] = [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001];
    const I: [u8; 7] = [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b11111];
    const N: [u8; 7] = [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001];
    const P: [u8; 7] = [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000];
    const R: [u8; 7] = [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001];
    let (word, bg): (&[[u8; 7]], [u8; 3]) = match side {
        Side::Main => (&[M, A, I, N], [0x3a, 0x3a, 0x3a]),
        Side::Pr => (&[P, R], [0x1f, 0x6f, 0xeb]),
    };
    let mut out = Img { w: img.w, h: img.h + STRIP, rgb: bg.repeat((img.w * STRIP) as usize) };
    for (n, glyph) in word.iter().enumerate() {
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..5 {
                if bits & (0b10000 >> col) == 0 {
                    continue;
                }
                for (dx, dy) in (0..K).flat_map(|dx| (0..K).map(move |dy| (dx, dy))) {
                    let x = 10 + n as u32 * 6 * K + col * K + dx;
                    let y = 5 + row as u32 * K + dy;
                    if x < out.w {
                        let at = ((y * out.w + x) * 3) as usize;
                        out.rgb[at..at + 3].copy_from_slice(&[255; 3]);
                    }
                }
            }
        }
    }
    out.rgb.extend_from_slice(&img.rgb);
    out
}

fn read(p: &Path) -> Result<Img, String> {
    let why = |e: &dyn std::fmt::Display| format!("{}: {e}", p.display());
    let mut d = png::Decoder::new(BufReader::new(File::open(p).map_err(|e| why(&e))?));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().map_err(|e| why(&e))?;
    let mut buf = vec![0; r.output_buffer_size().ok_or_else(|| why(&"too big"))?];
    let info = r.next_frame(&mut buf).map_err(|e| why(&e))?;
    let n = info.color_type.samples();
    let rgb = buf[..info.buffer_size()]
        .chunks_exact(n)
        .flat_map(|c| match n {
            1 | 2 => [c[0]; 3],
            _ => [c[0], c[1], c[2]],
        })
        .collect();
    Ok(Img { w: info.width, h: info.height, rgb })
}

fn write(p: &PathBuf, img: &Img) -> Result<(), String> {
    let why = |e: &dyn std::fmt::Display| format!("{}: {e}", p.display());
    let f = std::io::BufWriter::new(File::create(p).map_err(|e| why(&e))?);
    let mut e = png::Encoder::new(f, img.w, img.h);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::High);
    let mut w = e.write_header().map_err(|e| why(&e))?;
    w.write_image_data(&img.rgb).map_err(|e| why(&e))
}

/// An animated PNG that shows `a`, then `b`, a second each, over and over.
fn blink(p: &Path, a: &Img, b: &Img) -> Result<(), String> {
    let why = |e: &dyn std::fmt::Display| format!("{}: {e}", p.display());
    let f = std::io::BufWriter::new(File::create(p).map_err(|e| why(&e))?);
    let mut e = png::Encoder::new(f, a.w, a.h);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::High);
    e.set_animated(2, 0).map_err(|e| why(&e))?;
    e.set_frame_delay(1, 1).map_err(|e| why(&e))?;
    let mut w = e.write_header().map_err(|e| why(&e))?;
    w.write_image_data(&a.rgb).map_err(|e| why(&e))?;
    w.write_image_data(&b.rgb).map_err(|e| why(&e))?;
    w.finish().map_err(|e| why(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(w: u32, h: u32, px: [u8; 3]) -> Img {
        Img { w, h, rgb: px.repeat((w * h) as usize) }
    }

    #[test]
    fn rounding_is_no_change_and_a_pixel_is() {
        let a = img(4, 3, [10, 20, 30]);
        assert!(changes(&a, &img(4, 3, [12, 18, 30])).is_none());
        let mut b = img(4, 3, [10, 20, 30]);
        b.rgb[(4 + 2) * 3] = 200;
        let c = changes(&a, &b).unwrap();
        assert_eq!(c.pixels, 1);
        assert_eq!(&c.picture.rgb[(4 + 2) * 3..][..3], [255, 0, 255]);
        // labelled above, 32 pixels
        let (m, p) = c.blink.unwrap();
        assert_eq!((m.w, m.h, p.h), (4, 3 + 32, 3 + 32));
        // another size is a change, even where the two overlap, with nothing to switch between
        let c = changes(&a, &img(2, 3, [10, 20, 30])).unwrap();
        assert!(c.blink.is_none() && c.close.is_none());
    }

    #[test]
    fn a_small_change_gets_a_close_up() {
        let a = img(1280, 720, [0, 0, 0]);
        let mut b = img(1280, 720, [0, 0, 0]);
        for x in 600..640 {
            b.rgb[(300 * 1280 + x) * 3] = 255;
        }
        let (m, p) = changes(&a, &b).unwrap().close.unwrap();
        // 40 + 32 across and 1 + 32 down, 4 times as big, under the label
        assert_eq!((m.w, m.h), (72 * 4, 33 * 4 + 32));
        assert_eq!((p.w, p.h), (m.w, m.h));
        // a change across the screen has none
        let mut wide = img(1280, 720, [0, 0, 0]);
        wide.rgb[0] = 255;
        wide.rgb[(719 * 1280 + 1279) * 3] = 255;
        assert!(changes(&a, &wide).unwrap().close.is_none());
    }

    #[test]
    fn the_blink_is_a_png_with_two_frames() {
        let dir = std::env::temp_dir().join(format!("radclip-blink-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("b.png");
        blink(&p, &img(6, 4, [0, 0, 0]), &img(6, 4, [255, 255, 255])).unwrap();
        let r = png::Decoder::new(BufReader::new(File::open(&p).unwrap())).read_info().unwrap();
        let frames = r.info().animation_control().map(|a| a.num_frames);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(frames, Some(2));
    }

    #[test]
    fn pictures_go_through_png() {
        let dir = std::env::temp_dir().join(format!("radclip-screens-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.png");
        let mut a = img(5, 2, [1, 2, 3]);
        a.rgb[4] = 250;
        write(&p, &a).unwrap();
        let b = read(&p).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((b.w, b.h, b.rgb), (a.w, a.h, a.rgb));
    }

    #[test]
    fn numbers_have_commas() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(1234), "1,234");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}
