//! How long RadPlayer takes to show a video's first frame, from the times it writes to startup.txt
//! (`src/timing.rs`). CI runs it on every pull request.

use crate::{Args, median};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

pub fn run(a: &Args) -> Result<(), String> {
    let new = a.need("new")?;
    let runs = a.number("runs", 7)?;
    let video = a.video("alpha.mp4")?;
    if let Some(old) = a.get("old") {
        compare(new, old, runs, &video)
    } else if let Some(before) = a.get("before") {
        let before: f64 = before.parse().map_err(|_| format!("--before isn't a number: {before}"))?;
        early(new, before, runs, &video)
    } else {
        Err("give --old to compare with, or --before".into())
    }
}

/// Starts the two in turn, so how fast the machine happens to be cancels out.
fn compare(new: &str, old: &str, runs: u32, video: &Path) -> Result<(), String> {
    let (mut n, mut o) = (Vec::new(), Vec::new());
    // the first start of each only warms up the disk cache
    for i in 0..=runs {
        for (name, exe, times) in [("old", old, &mut o), ("new", new, &mut n)] {
            let line = start_once(exe, video)?;
            println!("{name} {i}: {line}");
            if i > 0 {
                times.push(ms(&line)?);
            }
        }
    }
    let (o, n) = (median(&o), median(&n));
    println!("median: main {o} ms, this build {n} ms");
    if slower(n, o) {
        return Err(format!("starting is slower than on main: {n} ms against {o} ms"));
    }
    Ok(())
}

/// More than 15 ms and more than 15% slower: less is noise on CI's machines.
fn slower(new: f64, old: f64) -> bool {
    new > old + 15.0 && new > old * 1.15
}

fn early(new: &str, before: f64, runs: u32, video: &Path) -> Result<(), String> {
    for i in 1..=runs {
        let line = start_once(new, video)?;
        println!("{i}: {line}");
        check_early(&line, before)?;
    }
    Ok(())
}

fn check_early(line: &str, before: f64) -> Result<(), String> {
    if !line.contains("early picture") {
        return Err("the early picture wasn't made".into());
    }
    let t = ms(line)?;
    if t >= before {
        return Err(format!("the first frame took {t} ms, not under {before}"));
    }
    // the interface is drawn on the CPU over the early picture (first.rs), so it comes before the device too
    if mark(line, "interface").is_none_or(|t| t >= before) {
        return Err("the interface didn't show before the graphics device was ready".into());
    }
    Ok(())
}

/// The line's first number: ms until the first frame showed.
fn ms(line: &str) -> Result<f64, String> {
    line.split(' ').next().and_then(|t| t.parse().ok()).ok_or_else(|| format!("no time in {line:?}"))
}

/// A mark's time in the line: "interface 131", not "interface drawn 122".
fn mark(line: &str, name: &str) -> Option<f64> {
    let key = format!("{name} ");
    line.match_indices(&key).find_map(|(i, _)| {
        let rest = &line[i + key.len()..];
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        rest[..end].parse().ok()
    })
}

fn log() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("RadPlayer").join("startup.txt")
}

fn written() -> Option<SystemTime> {
    std::fs::metadata(log()).and_then(|m| m.modified()).ok()
}

/// Starts the exe with the video, waits for its startup line, closes it. Returns the line.
fn start_once(exe: &str, video: &Path) -> Result<String, String> {
    let was = written();
    let mut p = Command::new(exe).arg(video).spawn().map_err(|e| format!("{exe}: {e}"))?;
    let t = Instant::now();
    let result = (|| {
        while written() <= was {
            if p.try_wait().ok().flatten().is_some() {
                return Err(format!("{exe} closed by itself"));
            }
            if t.elapsed() > Duration::from_secs(20) {
                return Err(format!("{exe} didn't show the first frame"));
            }
            sleep(Duration::from_millis(50));
        }
        // written off RadPlayer's main thread: wait until it can be read whole
        sleep(Duration::from_millis(100));
        let text = std::fs::read_to_string(log()).map_err(|e| e.to_string())?;
        Ok(text.lines().next().unwrap_or_default().to_string())
    })();
    // the next start mustn't find this one still running, or it hands the video over to it
    let _ = p.kill();
    let _ = p.wait();
    sleep(Duration::from_millis(300));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    // as timing.rs writes it
    const LINE: &str = "131 ms  (main 14, window 32, file open 61, first frame decoded 91, early picture 96, \
                        interface drawn 122, shown 131, interface 131)";

    #[test]
    fn reads_the_times() {
        assert_eq!(ms(LINE), Ok(131.0));
        assert_eq!(mark(LINE, "interface"), Some(131.0));
        assert_eq!(mark(LINE, "nothing"), None);
        assert!(ms("first frame").is_err());
    }

    #[test]
    fn the_early_picture_and_interface_come_first() {
        assert!(check_early(LINE, 300.0).is_ok());
        assert!(check_early(LINE, 131.0).is_err());
        assert!(check_early("54 ms  (shown 54, interface 54)", 300.0).is_err());
        assert!(check_early("54 ms  (early picture 31, interface drawn 40, shown 54)", 300.0).is_err());
    }

    #[test]
    fn only_clearly_slower_fails() {
        assert!(!slower(60.0, 50.0)); // 10 ms
        assert!(!slower(130.0, 115.0)); // 15 ms
        assert!(!slower(1100.0, 1000.0)); // 10%
        assert!(slower(80.0, 50.0));
    }
}
