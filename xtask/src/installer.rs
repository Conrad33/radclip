//! Installs RadPlayer with the given installer and checks it, then updates it the way the updater does
//! and uninstalls it. For CI's Build workflow, on a clean machine: it really installs RadPlayer for the
//! current user, so don't run it on your own PC. With `--from`, an installer from when the app was
//! called RadClip, it installs that first and checks the update moves everything to the new name.

use crate::Args;
use crate::win::{processes, reg_has, reg_key, reg_subkeys, reg_text};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const EXTS: [&str; 18] =
    ["mp4", "m4v", "mkv", "webm", "mov", "ogv", "avi", "ts", "m2ts", "mts", "flv", "3gp", "mpg", "mpeg", "vob", "wmv", "asf", "e4d"];
/// The DLL Explorer asks for thumbnails of recordings, and where .e4d names it.
const THUMBS: &str = r"Software\Classes\CLSID\{7C1F6A52-3D0E-4B7B-9A55-E2C48B16D9F3}";
const THUMBNAILS: &str = r"Software\Classes\.e4d\ShellEx\{E357FCCD-A995-4576-B01F-234630154E96}";
const AUDIO_EXTS: [&str; 15] = ["mp3", "m4a", "aac", "flac", "wav", "ogg", "oga", "opus", "wma", "mka", "aiff", "aif", "wv", "ape", "dts"];
/// Each file type RadPlayer registers, and its ProgID.
fn types() -> impl Iterator<Item = (&'static str, &'static str)> {
    EXTS.into_iter().map(|e| (e, "RadPlayer.Video")).chain(AUDIO_EXTS.into_iter().map(|e| (e, "RadPlayer.Audio")))
}
// the updater's arguments (src/update.rs)
const SILENT: [&str; 3] = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"];

struct Checks(u32);

impl Checks {
    fn check(&mut self, name: &str, ok: bool) {
        if ok {
            println!("ok    {name}");
        } else {
            println!("FAIL  {name}");
            self.0 += 1;
        }
    }
}

/// Waits up to `secs` for `cond`.
fn wait_until(secs: u64, mut cond: impl FnMut() -> bool) -> bool {
    let t = Instant::now();
    while !cond() {
        if t.elapsed() > Duration::from_secs(secs) {
            return false;
        }
        sleep(Duration::from_millis(250));
    }
    true
}

fn env_dir(var: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_default())
}

pub fn run(a: &Args) -> Result<(), String> {
    let installer = Path::new(a.first().ok_or("give the installer")?);
    let from = a.get("from").map(Path::new);
    // an update keeps the folder RadClip was installed in
    let app = env_dir("LOCALAPPDATA").join(if from.is_some() { r"Programs\RadClip" } else { r"Programs\RadPlayer" });
    let exe = app.join("RadPlayer.exe");
    let data = env_dir("LOCALAPPDATA").join("RadPlayer");
    let programs = env_dir("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs");
    let shortcut = programs.join("RadPlayer.lnk");
    // the installer's id is still RadClip's, so updates replace that install
    let uninstall_key = format!(r"{UNINSTALL}\RadClip_is1");
    let mut c = Checks(0);

    // waits for the installer alone, not the app it starts
    let run_installer = |c: &mut Checks, installer: &Path, what: &str| {
        let code = Command::new(installer).args(SILENT).spawn().ok().and_then(|mut p| {
            let t = Instant::now();
            loop {
                if let Ok(Some(s)) = p.try_wait() {
                    return Some(s.code());
                }
                if t.elapsed() > Duration::from_secs(180) {
                    return None;
                }
                sleep(Duration::from_millis(250));
            }
        });
        c.check(&format!("{what} finishes"), code.is_some());
        c.check(&format!("{what} exits with 0 (got {:?})", code.flatten()), code == Some(Some(0)));
    };

    let install = |c: &mut Checks, what: &str| run_installer(c, installer, what);

    let old_data = env_dir("LOCALAPPDATA").join("RadClip");
    let mut old_running = Vec::new();
    if let Some(old) = from {
        println!("=== install RadClip, from before the rename");
        // what an earlier run left (crash logs) would stop the folder being moved
        let _ = std::fs::remove_dir_all(&data);
        run_installer(&mut c, old, "RadClip's install");
        let old_exe = app.join("RadClip.exe");
        c.check("RadClip is running", wait_until(20, || !processes(&old_exe).is_empty()));
        sleep(Duration::from_secs(3));
        old_running = processes(&old_exe);
        std::fs::create_dir_all(&old_data).map_err(|e| e.to_string())?;
        std::fs::write(old_data.join("settings.json"), r#"{"renameTest":1}"#).map_err(|e| e.to_string())?;
    }

    println!("=== install");
    install(&mut c, "install");
    if from.is_some() {
        println!("=== what RadClip had is RadPlayer's");
        c.check("RadClip was closed", wait_until(20, || old_running.iter().all(|p| p.exited())));
        c.check("RadClip.exe is gone", !app.join("RadClip.exe").exists());
        c.check("RadClip's shortcut is gone", !programs.join("RadClip.lnk").exists());
        c.check(r"Applications\RadClip.exe is gone", !reg_key(r"Software\Classes\Applications\RadClip.exe"));
        c.check("RadClip is out of Default apps", reg_text(r"Software\RegisteredApplications", Some("RadClip")).is_none());
        c.check(r"Software\RadClip is gone", !reg_key(r"Software\RadClip"));
        // moved by RadPlayer as it starts
        let moved = || std::fs::read_to_string(data.join("settings.json")).is_ok_and(|t| t.contains("renameTest"));
        c.check("RadClip's settings are in the RadPlayer folder", wait_until(20, moved));
        c.check("the RadClip folder is gone", !old_data.exists());
    }
    for f in [
        "RadPlayer.exe",
        "radclip-av.dll",
        "radplayer_thumbs.dll",
        "ffmpeg.exe",
        "LICENSE.txt",
        "THIRD-PARTY-NOTICES.txt",
        "COPYING.GPLv3.txt",
        "unins000.exe",
    ] {
        c.check(&format!("installed {f}"), app.join(f).exists());
    }
    c.check("Start menu shortcut", shortcut.exists());
    c.check("in Apps (uninstall entry)", reg_text(&uninstall_key, Some("DisplayName")).as_deref() == Some("RadPlayer"));
    let open = format!("\"{}\" \"%1\"", exe.display());
    c.check("opens videos with RadPlayer", reg_text(r"Software\Classes\RadPlayer.Video\shell\open\command", None).as_ref() == Some(&open));
    c.check("opens audio with RadPlayer", reg_text(r"Software\Classes\RadPlayer.Audio\shell\open\command", None).as_ref() == Some(&open));
    // a default set to RadClip before the rename still names its ProgID; it's in no Open with list, so
    // RadPlayer isn't listed twice
    c.check("RadClip.Video opens RadPlayer", reg_text(r"Software\Classes\RadClip.Video\shell\open\command", None) == Some(open));
    for (e, _) in types() {
        c.check(
            &format!("RadClip.Video is not in .{e}'s Open with list"),
            !reg_has(&format!(r"Software\Classes\.{e}\OpenWithProgids"), "RadClip.Video"),
        );
    }
    c.check(
        "in Default apps",
        reg_text(r"Software\RegisteredApplications", Some("RadPlayer")).as_deref() == Some(r"Software\RadPlayer\Capabilities"),
    );
    for (e, prog) in types() {
        c.check(&format!("in .{e}'s Open with list"), reg_has(&format!(r"Software\Classes\.{e}\OpenWithProgids"), prog));
        c.check(
            &format!(".{e} in Default apps"),
            reg_text(r"Software\RadPlayer\Capabilities\FileAssociations", Some(&format!(".{e}"))).as_deref() == Some(prog),
        );
    }
    let dll = reg_text(&format!(r"{THUMBS}\InprocServer32"), None);
    c.check("Windows knows the thumbnails' DLL", dll.is_some_and(|d| Path::new(&d) == app.join("radplayer_thumbs.dll")));
    c.check("recordings' thumbnails come from it", reg_text(THUMBNAILS, None).is_some_and(|id| THUMBS.ends_with(&id)));
    let ffmpeg = Command::new(app.join("ffmpeg.exe")).args(["-hide_banner", "-version"]).output();
    c.check("the installed ffmpeg runs", ffmpeg.is_ok_and(|o| o.status.success()));

    println!("=== RadPlayer starts after installing");
    c.check("RadPlayer is running", wait_until(20, || !processes(&exe).is_empty()));
    sleep(Duration::from_secs(3));
    let first = processes(&exe);
    c.check("and still running 3 s later", first.len() == 1);

    println!("=== update over the running app, as the updater does");
    install(&mut c, "update");
    c.check("the old RadPlayer was closed", wait_until(20, || first.iter().all(|p| p.exited())));
    let old: Vec<u32> = first.iter().map(|p| p.id).collect();
    c.check("the new RadPlayer is running", wait_until(20, || processes(&exe).iter().any(|p| !old.contains(&p.id))));
    let entries = reg_subkeys(UNINSTALL).iter().filter(|k| k.starts_with("RadClip") || k.starts_with("RadPlayer")).count();
    c.check("still one uninstall entry", entries == 1);

    println!("=== uninstall");
    for p in processes(&exe) {
        p.kill();
    }
    wait_until(20, || processes(&exe).is_empty());
    // what RadPlayer leaves in its data folder: settings and thumbnails go, crash logs stay
    for (dir, file, text) in [("", "settings.json", "{}"), ("thumbs", "a.jpg", "x"), ("game", "a.dat", "x"), ("crashes", "a.txt", "x")] {
        std::fs::create_dir_all(data.join(dir)).map_err(|e| e.to_string())?;
        std::fs::write(data.join(dir).join(file), text).map_err(|e| e.to_string())?;
    }
    // the uninstaller copies itself to the temp folder and runs from there, so wait for what it removes
    Command::new(app.join("unins000.exe")).args(SILENT).spawn().map_err(|e| format!("starting the uninstaller: {e}"))?;
    c.check("the install folder is gone", wait_until(60, || !app.exists()));
    c.check("the uninstall entry is gone", wait_until(30, || !reg_key(&uninstall_key)));
    c.check("the shortcut is gone", !shortcut.exists());
    c.check("RadPlayer.Video is gone", !reg_key(r"Software\Classes\RadPlayer.Video"));
    c.check("RadPlayer.Audio is gone", !reg_key(r"Software\Classes\RadPlayer.Audio"));
    c.check("RadClip.Video is gone", !reg_key(r"Software\Classes\RadClip.Video"));
    c.check(r"Applications\RadPlayer.exe is gone", !reg_key(r"Software\Classes\Applications\RadPlayer.exe"));
    c.check("out of Default apps", reg_text(r"Software\RegisteredApplications", Some("RadPlayer")).is_none());
    c.check(r"Software\RadPlayer is gone", !reg_key(r"Software\RadPlayer"));
    for (e, prog) in types() {
        c.check(&format!("out of .{e}'s Open with list"), !reg_has(&format!(r"Software\Classes\.{e}\OpenWithProgids"), prog));
    }
    c.check("the thumbnails' DLL is out of the registry", !reg_key(THUMBS) && !reg_key(THUMBNAILS));
    c.check("settings deleted", !data.join("settings.json").exists());
    c.check("thumbnails deleted", !data.join("thumbs").exists());
    c.check("game files deleted", !data.join("game").exists());
    c.check("crash logs kept", data.join(r"crashes\a.txt").exists());

    println!();
    if c.0 > 0 {
        return Err(format!("{} check(s) failed", c.0));
    }
    println!("all checks passed");
    Ok(())
}
