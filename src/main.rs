#![windows_subsystem = "windows"]
//! RadClip: a video player with a clip exporter.

mod about;
mod actions;
mod app;
mod audio;
mod av;
#[rustfmt::skip]
mod avsys;
mod clip;
mod encoders;
mod engine;
mod exchange;
mod first;
mod folder;
mod frames;
mod gpu;
mod logic;
mod picture;
mod probe;
mod process;
mod recover;
mod report;
mod settings;
mod shell;
mod stretch;
mod thumbs;
mod timing;
mod ui;
mod update;
mod window;

/// The file or folder the app was started with (the first argument that isn't a switch).
fn path_arg(args: &[String]) -> Option<String> {
    args.iter().skip(1).find(|a| !a.starts_with('-')).cloned()
}

fn pl_file(i: folder::Item) -> logic::playlist::VideoFile {
    logic::playlist::VideoFile { name: i.name, path: i.path, size: i.size, mtime: i.mtime }
}

fn main() {
    timing::mark("main");
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    let mut relaunch = recover::Relaunch::parse(&args);
    let mut path = path_arg(&args).map(|p| std::path::absolute(&p).map_or(p, |a| a.to_string_lossy().into_owned()));
    // started by the installer after an update: pick up where the old version was
    if let (None, None) = (&path, relaunch.at)
        && let Some(r) = recover::take_after_update()
    {
        (relaunch.at, relaunch.playing, path) = (Some(r.at), r.playing, Some(r.path));
    }
    // restarted after a failure: let the old copy finish exiting first
    if let Some(pid) = relaunch.wait_pid {
        recover::wait_for(pid);
    }
    // a file goes to the window used last, unless this copy was asked for a window of its own or is
    // a restart after a failure
    let new = args.iter().any(|a| a == "--new") || relaunch.cause.is_some();
    if !new && window::hand_over(path.as_deref()) {
        return;
    }
    recover::install(&relaunch, path.clone());
    recover::install_panic_hook();
    // debug builds can crash, panic or hang on purpose, to try recovery
    #[cfg(debug_assertions)]
    recover::rehearse(&args);
    let start = recover::state().take_recovery();
    if let Err(e) = window::run(|app| app.start(start.resume, start.cause, path)) {
        panic!("{e:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_arg_skips_the_exe_and_switches() {
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert_eq!(path_arg(&args(&["RadClip.exe", "--flag", r"D:\a.mkv"])).as_deref(), Some(r"D:\a.mkv"));
        assert_eq!(path_arg(&args(&["RadClip.exe"])), None);
        assert_eq!(path_arg(&args(&[r"D:\only-the-exe.exe"])), None);
    }
}
