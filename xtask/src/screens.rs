//! What a pull request changes in the interface: the screens `window::tests::ui_screens` draws with
//! main's code (`--old`) and the pull request's (`--new`), compared pixel by pixel. The ones that
//! differ go in `--out` with a picture of what changed, and `comment.md` shows them side by side for
//! Build to post on the pull request. With no difference there's no comment.md, only `screens.txt`,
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
    let commits = (a.get("old-commit").unwrap_or("main"), a.get("new-commit").unwrap_or("this pull request"));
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
    for d in ["before", "after", "changes"] {
        std::fs::create_dir_all(out.join(d)).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    for (n, after, change) in &found {
        write(&out.join(format!("after/{n}.png")), after)?;
        if let Change::Changed(before, c) = change {
            write(&out.join(format!("before/{n}.png")), before)?;
            write(&out.join(format!("changes/{n}.png")), &c.picture)?;
        }
    }
    let md = comment(&found, &gone, olds.is_empty(), commits, news.len() + gone.len());
    std::fs::write(out.join("comment.md"), md).map_err(|e| e.to_string())
}

/// Starts a comment, so Build finds its own to update.
pub const MARK: &str = "<!-- radclip-ui-screens -->";

/// The comment, with `{images}` where the address of the folder the pictures are put in goes.
fn comment(found: &[(String, Img, Change)], gone: &[String], none_before: bool, (old, new): (&str, &str), total: usize) -> String {
    let short = |c: &str| c.get(..7).unwrap_or(c).to_string();
    let mut s = format!("{MARK}\n### Screens this pull request changes\n\n");
    if none_before {
        let _ = writeln!(s, "Main doesn't draw these screens yet, so here are all {total} as this pull request draws them.\n");
    } else {
        let n = found.len() + gone.len();
        let _ = writeln!(
            s,
            "{n} of {total} screens differ between main (`{}`) and this pull request (`{}`), drawn on the same machine.\n",
            short(old),
            short(new)
        );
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
                let _ = writeln!(
                    s,
                    "<table><tr><th>Main</th><th>This pull request</th></tr><tr>\
                     <td><img src=\"{{images}}/before/{n}.png\"></td>\
                     <td><img src=\"{{images}}/after/{n}.png\"></td></tr></table>\n\n\
                     <details><summary>What changed: {} pixels, in magenta</summary>\n\n\
                     <img src=\"{{images}}/changes/{n}.png\">\n</details>\n",
                    thousands(c.pixels)
                );
            }
        }
    }
    if !gone.is_empty() {
        let _ = writeln!(s, "No longer drawn: {}.\n", gone.join(", "));
    }
    s.push_str("<sub>Drawn by `window::tests::ui_screens` with the test videos. Click a picture to see it full size.</sub>\n");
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
    for (i, p) in b.rgb.as_chunks::<3>().0.iter().enumerate() {
        let x = i % b.w as usize;
        let y = i / b.w as usize;
        // a picture of another size differs wherever the two don't overlap
        let q = (x < a.w as usize && y < a.h as usize).then(|| &a.rgb[(y * a.w as usize + x) * 3..][..3]);
        let differs = q.is_none_or(|q| p.iter().zip(q).any(|(u, v)| u.abs_diff(*v) > SAME));
        if differs {
            pixels += 1;
            picture.rgb.extend([255, 0, 255]);
        } else {
            let grey = ((u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2])) / 10 / 3 + 20) as u8;
            picture.rgb.extend([grey; 3]);
        }
    }
    let sized = a.w != b.w || a.h != b.h;
    (pixels > 0 || sized).then_some(Changes { pixels, picture })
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
        // another size is a change, even where the two overlap
        assert!(changes(&a, &img(2, 3, [10, 20, 30])).is_some());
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
