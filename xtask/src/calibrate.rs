//! `cargo xtask calibrate-auto`: runs the app's ignored test `clip::calibrate::calibrate_auto`, which
//! exports and scores clips with the app's own export code, with an ffmpeg.exe that has libvmaf (the
//! one RadPlayer ships doesn't) first on PATH.

use crate::{Args, repo};
use std::path::Path;
use std::process::Command;

pub fn run(a: &Args) -> Result<(), String> {
    let clips = a.first().ok_or("give the folder of clips")?;
    let clips = std::path::absolute(clips).map_err(|e| e.to_string())?;
    if !clips.is_dir() {
        return Err(format!("no folder at {}", clips.display()));
    }
    let ffmpeg = std::path::absolute(a.need("ffmpeg")?).map_err(|e| e.to_string())?;
    if ffmpeg.file_name().is_none_or(|n| !n.eq_ignore_ascii_case("ffmpeg.exe")) || !ffmpeg.is_file() {
        return Err(format!("--ffmpeg must be an ffmpeg.exe: {}", ffmpeg.display()));
    }
    let filters = Command::new(&ffmpeg).args(["-hide_banner", "-filters"]).output().map_err(|e| format!("{}: {e}", ffmpeg.display()))?;
    if !String::from_utf8_lossy(&filters.stdout).contains("libvmaf") {
        return Err(format!("{} has no libvmaf filter", ffmpeg.display()));
    }
    let dir = ffmpeg.parent().unwrap_or(Path::new("."));
    let path = std::env::join_paths(
        std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
    )
    .map_err(|e| e.to_string())?;
    let mut cmd = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cmd.current_dir(repo())
        .args(["test", "--bin", "radplayer", "--", "--ignored", "--exact", "clip::calibrate::calibrate_auto", "--nocapture"])
        .env("PATH", path)
        .env("RADPLAYER_CALIBRATE_CLIPS", &clips);
    for (opt, var) in
        [("formats", "RADPLAYER_CALIBRATE_FORMATS"), ("kbps", "RADPLAYER_CALIBRATE_KBPS"), ("heights", "RADPLAYER_CALIBRATE_HEIGHTS")]
    {
        if let Some(v) = a.get(opt) {
            cmd.env(var, v);
        }
    }
    match a.get("rates") {
        None | Some("both") => {}
        Some("source") => {
            cmd.env("RADPLAYER_CALIBRATE_SOURCE_FPS_ONLY", "1");
        }
        Some(r) => return Err(format!("--rates is source or both, not {r}")),
    }
    let status = cmd.status().map_err(|e| format!("cargo didn't start: {e}"))?;
    if status.success() { Ok(()) } else { Err("the calibration failed".into()) }
}
