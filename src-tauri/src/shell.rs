//! Handing things to Windows: opening folders and links, showing a file in Explorer and putting a
//! file on the clipboard.

use crate::process;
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

/// Puts the file itself on the clipboard, so it pastes into chat apps and Explorer.
pub fn copy_file(path: &str) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("Only on Windows".into());
    }
    let ok = process::no_window(&mut Command::new("powershell"))
        .args(["-NoProfile", "-NonInteractive", "-Command", &set_clipboard_command(path)])
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        Ok(())
    } else {
        Err("Couldn't copy the file".into())
    }
}

/// The PowerShell command that copies a file, with the path quoted for PowerShell.
fn set_clipboard_command(path: &str) -> String {
    format!("Set-Clipboard -LiteralPath '{}'", path.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_command_quotes_the_path() {
        assert_eq!(set_clipboard_command(r"C:\a b\c.mp4"), r"Set-Clipboard -LiteralPath 'C:\a b\c.mp4'");
        assert_eq!(set_clipboard_command(r"C:\it's.mp4"), r"Set-Clipboard -LiteralPath 'C:\it''s.mp4'");
    }
}
