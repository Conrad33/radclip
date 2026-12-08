//! Handing things to Windows: opening folders and links, and showing a file in Explorer.

use std::process::Command;

/// Opens a folder, file or web address with its default program.
pub fn open(target: &std::ffi::OsStr) -> Result<(), String> {
    Command::new(if cfg!(windows) { "explorer.exe" } else { "xdg-open" }).arg(target).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Opens Explorer with the file selected.
pub fn show_in_folder(path: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // explorer needs /select,"path" as one raw argument
        Command::new("explorer").raw_arg(format!("/select,\"{path}\"")).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Only on Windows".into())
    }
}
