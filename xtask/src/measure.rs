//! How long two RadPlayer builds take to show a video, measured from outside the app: each is started in
//! turn, and the screen is watched until the magenta test video shows in its window. For changes CI
//! can't judge, like starting on a real graphics card. Each exe needs radclip-av.dll next to it; close
//! any RadPlayer first, as a running copy is handed the video.

use crate::{Args, median};
use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

pub fn run(a: &Args) -> Result<(), String> {
    let (old, new) = (a.need("old")?, a.need("new")?);
    let runs = a.number("runs", 10)?;
    let video = a.video("magenta.mp4")?;
    let (mut o, mut n) = (Vec::new(), Vec::new());
    // the first start of each only warms up the disk cache
    for i in 0..=runs {
        for (name, exe, times) in [("old", old, &mut o), ("new", new, &mut n)] {
            match time(exe, &video)? {
                Some(t) => {
                    println!("{name} {i}: {t:.0} ms");
                    if i > 0 {
                        times.push(t);
                    }
                }
                None => println!("{name} {i}: not shown within 8 s"),
            }
            sleep(Duration::from_millis(1500));
        }
    }
    for (name, times) in [("old", &o), ("new", &n)] {
        if let (Some(lo), Some(hi)) = (times.iter().copied().reduce(f64::min), times.iter().copied().reduce(f64::max)) {
            println!("{name}: median {:.0} ms, fastest {lo:.0}, slowest {hi:.0}", median(times));
        }
    }
    Ok(())
}

/// Ms from starting the exe until two points in its window show magenta; None if not within 8 s.
fn time(exe: &str, video: &Path) -> Result<Option<f64>, String> {
    let t = Instant::now();
    let mut p = Command::new(exe).arg(video).spawn().map_err(|e| format!("{exe}: {e}"))?;
    let mut hit = None;
    let mut window = None;
    while t.elapsed() < Duration::from_secs(8) {
        if let Some((h, (l, top, r, b))) = crate::win::main_window(p.id()) {
            window = Some(h);
            let (cx, cy) = ((l + r) / 2, (top + b) / 2);
            if magenta(crate::win::pixel(cx, cy - 40)) && magenta(crate::win::pixel(cx - 60, cy - 40)) {
                hit = Some(t.elapsed().as_secs_f64() * 1000.0);
                break;
            }
        }
        sleep(Duration::from_millis(1));
    }
    // closed as a user would, then killed if it hasn't gone in 3 s
    if let Some(h) = window {
        crate::win::close(h);
    }
    let closing = Instant::now();
    while p.try_wait().ok().flatten().is_none() && closing.elapsed() < Duration::from_secs(3) {
        sleep(Duration::from_millis(20));
    }
    let _ = p.kill();
    let _ = p.wait();
    Ok(hit)
}

fn magenta((r, g, b): (u8, u8, u8)) -> bool {
    r > 200 && g < 70 && b > 200
}

#[cfg(test)]
mod tests {
    #[test]
    fn magenta_and_not() {
        assert!(super::magenta((255, 0, 255)));
        assert!(super::magenta((210, 60, 220)));
        assert!(!super::magenta((255, 255, 255)));
        assert!(!super::magenta((0, 0, 0)));
    }
}
