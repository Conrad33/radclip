//! Child processes: the bundled ffmpeg, and making sure none of them shows a console window or
//! outlives the app.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

/// Keeps a child process from opening a console window.
pub fn no_window(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// ffmpeg next to the exe (the installed app), else whatever is on PATH (development).
fn ffmpeg_path() -> PathBuf {
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let local = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default().join(exe);
    if local.exists() {
        local
    } else {
        PathBuf::from(exe)
    }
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
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    c
}

/// Puts ffmpeg processes in a job that Windows closes when the app exits, however it exits, so a
/// thumbnail or export run can never outlive the app and lock ffmpeg.exe during an update.
#[cfg(windows)]
pub fn track(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    static JOB: OnceLock<usize> = OnceLock::new();
    let job = *JOB.get_or_init(|| {
        // SAFETY: plain Win32 calls with valid arguments; the handle is kept for the life of the process.
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return 0;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                std::mem::size_of_val(&info) as u32,
            );
            h as usize
        }
    });
    if job != 0 {
        // SAFETY: both handles are valid: the job lives for the whole run and the child was just spawned.
        unsafe {
            AssignProcessToJobObject(job as _, child.as_raw_handle().cast());
        }
    }
}
#[cfg(not(windows))]
pub fn track(_: &Child) {}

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
