//! The interface's screens, kept in `test/screens` like golden files: `window::tests::ui_screens`
//! draws them into a folder (`--new`), and this compares them with the kept ones (`--golden`) pixel by
//! pixel. A screen that differs, or is new, is copied over its kept one and one no longer drawn is
//! deleted, so the pull request's diff shows what changed in the interface. Differences of rounding
//! don't count, so the files don't change for nothing.

use crate::Args;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

/// A colour value this far apart or less is the same: rounding, not a change.
const SAME: u8 = 2;

pub fn run(a: &Args) -> Result<(), String> {
    let (golden, new) = (Path::new(a.need("golden")?), Path::new(a.need("new")?));
    let (olds, news) = (names(golden), names(new));
    if news.is_empty() {
        return Err(format!("no screens in {}", new.display()));
    }
    std::fs::create_dir_all(golden).map_err(|e| format!("{}: {e}", golden.display()))?;
    let mut changed = 0;
    for n in &news {
        let (from, to) = (new.join(format!("{n}.png")), golden.join(format!("{n}.png")));
        let kind = if !olds.contains(n) {
            "new"
        } else if differ(&read(&to)?, &read(&from)?) {
            "changed"
        } else {
            println!("{n}: same");
            continue;
        };
        println!("{n}: {kind}");
        std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        changed += 1;
    }
    for n in olds.iter().filter(|n| !news.contains(n)) {
        println!("{n}: removed");
        let p = golden.join(format!("{n}.png"));
        std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        changed += 1;
    }
    println!("{changed} of the screens in {} updated", golden.display());
    Ok(())
}

/// An RGB picture.
struct Img {
    w: u32,
    h: u32,
    rgb: Vec<u8>,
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

/// Whether two pictures differ by more than rounding anywhere, or in size.
fn differ(a: &Img, b: &Img) -> bool {
    a.w != b.w || a.h != b.h || a.rgb.iter().zip(&b.rgb).any(|(u, v)| u.abs_diff(*v) > SAME)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn img(w: u32, h: u32, px: [u8; 3]) -> Img {
        Img { w, h, rgb: px.repeat((w * h) as usize) }
    }

    fn save(p: &Path, i: &Img) {
        let mut e = png::Encoder::new(std::io::BufWriter::new(File::create(p).unwrap()), i.w, i.h);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&i.rgb).unwrap();
    }

    #[test]
    fn rounding_is_no_change_and_a_pixel_is() {
        let a = img(4, 3, [10, 20, 30]);
        assert!(!differ(&a, &img(4, 3, [12, 18, 30])));
        let mut b = img(4, 3, [10, 20, 30]);
        b.rgb[(4 + 2) * 3] = 200;
        assert!(differ(&a, &b));
        assert!(differ(&a, &img(2, 3, [10, 20, 30])));
    }

    #[test]
    fn the_kept_screens_follow_the_new_ones() {
        let dir = std::env::temp_dir().join(format!("radplayer-screens-{}", std::process::id()));
        let (golden, new) = (dir.join("golden"), dir.join("new"));
        for d in [&golden, &new] {
            std::fs::create_dir_all(d).unwrap();
        }
        let grey = img(5, 2, [100; 3]);
        save(&golden.join("same.png"), &grey);
        save(&golden.join("changed.png"), &grey);
        save(&golden.join("gone.png"), &grey);
        // within rounding: kept as it is
        save(&new.join("same.png"), &img(5, 2, [101; 3]));
        save(&new.join("changed.png"), &img(5, 2, [200; 3]));
        save(&new.join("added.png"), &grey);
        let opts = [("golden", &golden), ("new", &new)].map(|(k, v)| (k.to_string(), v.to_string_lossy().into_owned()));
        run(&Args { opts: opts.into_iter().collect(), plain: vec![] }).unwrap();
        let left = names(&golden);
        let same = read(&golden.join("same.png")).unwrap().rgb[0];
        let changed = read(&golden.join("changed.png")).unwrap().rgb[0];
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(left, ["added", "changed", "same"]);
        assert_eq!((same, changed), (100, 200));
    }
}
