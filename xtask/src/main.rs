//! RadPlayer's development tasks, run with `cargo xtask <task>`: checks CI runs on the built app and the
//! installer, a startup measurement for a real graphics card, the interface's kept screens, and
//! measuring Auto's quality thresholds. Most start RadPlayer again and again (or install it), so not
//! while you're using the PC.

mod calibrate;
mod installer;
mod measure;
mod screens;
mod startup;
mod win;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
cargo xtask startup --new <exe> --old <exe> [--runs 7] [--video <file>]
    starts the two in turn and fails if new is clearly slower than old: its median start is more
    than 15 ms and more than 15% above old's
cargo xtask startup --new <exe> --before <ms> [--runs 7] [--video <file>]
    fails unless every start shows the early picture (painted before the graphics device is ready)
    and the interface over it within that many ms; set RADPLAYER_SLOW_GPU_MS to make the device slower
cargo xtask measure-startup --old <exe> --new <exe> [--runs 10] [--video <file>]
    times each until the magenta test video shows in its window, from outside the app, for changes
    CI can't judge, like starting on a real graphics card
cargo xtask test-installer <installer> [--from <RadClip installer>]
    installs, updates over the running app as the updater does, and uninstalls, checking each step.
    With --from, first installs that version from before the rename and checks the update moves
    it to RadPlayer. It really installs for the current user: for CI's clean machines, not your own PC
cargo xtask screens --golden <dir> --new <dir>
    updates the kept screens (test/screens) to the ones window::tests::ui_screens drew in --new,
    leaving those that only differ by rounding
cargo xtask calibrate-auto <clips folder> --ffmpeg <ffmpeg.exe with libvmaf> [--formats h264,hevc,av1] [--kbps 600,2000,6500]
        [--heights 1080,720,480] [--rates source|both]
    exports each clip in every format, frame rate and resolution Auto can pick at a sweep of
    bitrates, scores each with VMAF, and prints where each resolution starts looking better than
    the next one down and what the current thresholds lose. Hours for a few clips";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let task = args.next().unwrap_or_default();
    let result = Args::parse(args).and_then(|a| match task.as_str() {
        "startup" => startup::run(&a),
        "measure-startup" => measure::run(&a),
        "test-installer" => installer::run(&a),
        "screens" => screens::run(&a),
        "calibrate-auto" => calibrate::run(&a),
        _ => Err(format!("no task {task:?}")),
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            if task.is_empty() || !["startup", "measure-startup", "test-installer", "screens", "calibrate-auto"].contains(&task.as_str()) {
                eprintln!("\n{USAGE}");
            }
            ExitCode::FAILURE
        }
    }
}

/// `--name value` options and the plain arguments after the task's name.
pub struct Args {
    opts: HashMap<String, String>,
    plain: Vec<String>,
}

impl Args {
    fn parse(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut a = Args { opts: HashMap::new(), plain: Vec::new() };
        while let Some(s) = it.next() {
            if let Some(name) = s.strip_prefix("--") {
                let v = it.next().ok_or_else(|| format!("--{name} needs a value"))?;
                a.opts.insert(name.to_string(), v);
            } else {
                a.plain.push(s);
            }
        }
        Ok(a)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.opts.get(name).map(String::as_str)
    }

    pub fn need(&self, name: &str) -> Result<&str, String> {
        self.get(name).ok_or_else(|| format!("give --{name}"))
    }

    pub fn number(&self, name: &str, default: u32) -> Result<u32, String> {
        self.get(name).map_or(Ok(default), |v| v.parse().map_err(|_| format!("--{name} isn't a number: {v}")))
    }

    pub fn first(&self) -> Option<&str> {
        self.plain.first().map(String::as_str)
    }

    /// The video to open: `--video`, else one of the clips in test/media. An absolute path without
    /// the `\\?\` prefix `canonicalize` adds, which RadPlayer would show as the file's name.
    pub fn video(&self, clip: &str) -> Result<PathBuf, String> {
        let p = self.get("video").map_or_else(|| repo().join("test/media").join(clip), PathBuf::from);
        if !p.is_file() {
            return Err(format!("no video at {}", p.display()));
        }
        std::path::absolute(&p).map_err(|e| e.to_string())
    }
}

/// The repository's folder.
pub fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask is in the repository")
}

/// The middle value once sorted (the upper one of the two middle values for an even count).
pub fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s[s.len() / 2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_and_plain_arguments() {
        let a = Args::parse(["--new", "a.exe", "setup.exe", "--runs", "3"].map(String::from).into_iter()).unwrap();
        assert_eq!(a.get("new"), Some("a.exe"));
        assert_eq!(a.number("runs", 7), Ok(3));
        assert_eq!(a.number("before", 7), Ok(7));
        assert_eq!(a.first(), Some("setup.exe"));
        assert!(Args::parse(["--old"].map(String::from).into_iter()).is_err());
    }

    #[test]
    fn median_of_odd_and_even_counts() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), 3.0);
    }
}
