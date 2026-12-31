#![windows_subsystem = "windows"]
//! RadPlayer: a video player with a clip exporter.

mod about;
mod actions;
mod app;
mod audio;
mod av;
#[rustfmt::skip]
mod avsys;
mod clip;
mod e4d;
mod encoders;
mod engine;
mod exchange;
mod explorer;
mod first;
mod folder;
mod frames;
mod gpu;
mod logic;
mod overlays;
mod picture;
mod probe;
mod process;
mod recover;
mod report;
mod settings;
mod shell;
mod stretch;
mod subs;
mod thumbs;
mod timing;
mod ui;
mod update;
mod window;

/// Asks RivaTuner Statistics Server to leave RadPlayer alone: it looks for this name among the exe's
/// exports (`build.rs` puts it there), and 0 keeps its overlay and frame limit out. A user who wants
/// them can still set `ForceHooking=1` in an RTSS profile for RadPlayer.
#[used]
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static RTSSHooksCompatibility: u32 = 0;

/// The file or folder the app was started with (the first argument that isn't a switch).
fn path_arg(args: &[String]) -> Option<String> {
    args.iter().skip(1).find(|a| !a.starts_with('-')).cloned()
}

fn main() {
    timing::mark("main");
    overlays::block();
    settings::move_from_radclip();
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    // for Explorer, without a window
    if args.get(1).is_some_and(|a| a == "--thumbnail") {
        return explorer::run(&args[2..]);
    }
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
    fn rtss_finds_its_opt_out_in_the_exe() {
        use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        // SAFETY: the running exe's own handle, which stays loaded, and a constant name.
        let found = unsafe { GetProcAddress(GetModuleHandleW(None).unwrap(), windows::core::s!("RTSSHooksCompatibility")) };
        let value = found.expect("not exported") as *const u32;
        assert_eq!(value, &raw const RTSSHooksCompatibility);
        // SAFETY: it's the static above.
        assert_eq!(unsafe { value.read() }, 0);
    }

    #[test]
    fn path_arg_skips_the_exe_and_switches() {
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert_eq!(path_arg(&args(&["RadPlayer.exe", "--flag", r"D:\a.mkv"])).as_deref(), Some(r"D:\a.mkv"));
        assert_eq!(path_arg(&args(&["RadPlayer.exe"])), None);
        assert_eq!(path_arg(&args(&[r"D:\only-the-exe.exe"])), None);
    }
}
