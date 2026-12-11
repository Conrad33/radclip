//! Child processes: the bundled ffmpeg, and making sure none of them shows a console window or
//! outlives the app.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

/// Keeps a child process from opening a console window.
pub fn no_window(c: &mut Command) -> &mut Command {
    c.creation_flags(CREATE_NO_WINDOW)
}

/// ffmpeg next to the exe (the installed app), else whatever is on PATH (development).
fn ffmpeg_path() -> PathBuf {
    let exe = "ffmpeg.exe";
    let local = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default().join(exe);
    if local.exists() { local } else { PathBuf::from(exe) }
}

/// An ffmpeg command.
pub fn ffmpeg() -> Command {
    let mut c = Command::new(ffmpeg_path());
    no_window(&mut c);
    c
}

/// An ffmpeg command at below-normal priority, for background work (previews, frame counts) that
/// must never compete with playback.
pub fn ffmpeg_background() -> Command {
    let mut c = Command::new(ffmpeg_path());
    c.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    c
}

/// Puts ffmpeg processes in a job that Windows closes when the app exits, however it exits, so a
/// thumbnail or export run can never outlive the app and lock ffmpeg.exe during an update.
pub fn track(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    // the job's handle, as a number so it can be shared between threads; 0 if there's none
    static JOB: OnceLock<usize> = OnceLock::new();
    let job = *JOB.get_or_init(|| {
        // SAFETY: plain Win32 calls with valid arguments; the handle is kept for the life of the process.
        unsafe {
            let Ok(h) = CreateJobObjectW(None, windows::core::PCWSTR::null()) else { return 0 };
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                std::mem::size_of_val(&info) as u32,
            );
            h.0 as usize
        }
    });
    if job != 0 {
        // SAFETY: both handles are valid: the job lives for the whole run and the child was just spawned.
        unsafe {
            let _ = AssignProcessToJobObject(HANDLE(job as *mut _), HANDLE(child.as_raw_handle()));
        }
    }
}

/// Runs a command to completion; true if it succeeded.
pub fn run(c: &mut Command) -> bool {
    match c.spawn() {
        Ok(mut child) => {
            track(&child);
            child.wait().is_ok_and(|s| s.success())
        }
        Err(_) => false,
    }
}

/// Runs ffmpeg with these arguments and collects what it printed.
pub fn ffmpeg_output(args: &[&str]) -> Option<Output> {
    let child = ffmpeg().args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    track(&child);
    child.wait_with_output().ok()
}
