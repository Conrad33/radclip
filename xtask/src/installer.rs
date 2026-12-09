//! Installs RadClip with the given installer and checks it, then updates it the way the updater does
//! and uninstalls it. For CI's Build workflow, on a clean machine: it really installs RadClip for the
//! current user, so don't run it on your own PC.

use crate::Args;
use crate::win::{processes, reg_has, reg_key, reg_subkeys, reg_text};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const EXTS: [&str; 6] = ["mp4", "m4v", "mkv", "webm", "mov", "ogv"];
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
    let app = env_dir("LOCALAPPDATA").join(r"Programs\RadClip");
    let exe = app.join("RadClip.exe");
    let data = env_dir("LOCALAPPDATA").join("RadClip");
    let shortcut = env_dir("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs\RadClip.lnk");
    let uninstall_key = format!(r"{UNINSTALL}\RadClip_is1");
    let mut c = Checks(0);

    // waits for the installer alone, not the RadClip it starts
    let install = |c: &mut Checks, what: &str| {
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

    println!("=== install");
    install(&mut c, "install");
    for f in [
        "RadClip.exe",
        "radclip-av.dll",
        "ffmpeg.exe",
        "LICENSE.txt",
        "THIRD-PARTY-NOTICES.txt",
        "COPYING.GPLv3.txt",
        "COPYING.LGPLv2.1.txt",
        "unins000.exe",
    ] {
        c.check(&format!("installed {f}"), app.join(f).exists());
    }
    c.check("Start menu shortcut", shortcut.exists());
    c.check("in Apps (uninstall entry)", reg_text(&uninstall_key, Some("DisplayName")).as_deref() == Some("RadClip"));
    let open = format!("\"{}\" \"%1\"", exe.display());
    c.check("opens videos with RadClip", reg_text(r"Software\Classes\RadClip.Video\shell\open\command", None) == Some(open));
    c.check(
        "in Default apps",
        reg_text(r"Software\RegisteredApplications", Some("RadClip")).as_deref() == Some(r"Software\RadClip\Capabilities"),
    );
    for e in EXTS {
        c.check(&format!("in .{e}'s Open with list"), reg_has(&format!(r"Software\Classes\.{e}\OpenWithProgids"), "RadClip.Video"));
        c.check(
            &format!(".{e} in Default apps"),
            reg_text(r"Software\RadClip\Capabilities\FileAssociations", Some(&format!(".{e}"))).as_deref() == Some("RadClip.Video"),
        );
    }
    let ffmpeg = Command::new(app.join("ffmpeg.exe")).args(["-hide_banner", "-version"]).output();
    c.check("the installed ffmpeg runs", ffmpeg.is_ok_and(|o| o.status.success()));

    println!("=== RadClip starts after installing");
    c.check("RadClip is running", wait_until(20, || !processes(&exe).is_empty()));
    sleep(Duration::from_secs(3));
    let first = processes(&exe);
    c.check("and still running 3 s later", first.len() == 1);

    println!("=== update over the running app, as the updater does");
    install(&mut c, "update");
    c.check("the old RadClip was closed", wait_until(20, || first.iter().all(|p| p.exited())));
    let old: Vec<u32> = first.iter().map(|p| p.id).collect();
    c.check("the new RadClip is running", wait_until(20, || processes(&exe).iter().any(|p| !old.contains(&p.id))));
    let entries = reg_subkeys(UNINSTALL).iter().filter(|k| k.starts_with("RadClip")).count();
    c.check("still one uninstall entry", entries == 1);

    println!("=== uninstall");
    for p in processes(&exe) {
        p.kill();
    }
    wait_until(20, || processes(&exe).is_empty());
    // what RadClip leaves in its data folder: settings and thumbnails go, crash logs stay
    for (dir, file, text) in [("", "settings.json", "{}"), ("thumbs", "a.jpg", "x"), ("crashes", "a.txt", "x")] {
        std::fs::create_dir_all(data.join(dir)).map_err(|e| e.to_string())?;
        std::fs::write(data.join(dir).join(file), text).map_err(|e| e.to_string())?;
    }
    // the uninstaller copies itself to the temp folder and runs from there, so wait for what it removes
    Command::new(app.join("unins000.exe")).args(SILENT).spawn().map_err(|e| format!("starting the uninstaller: {e}"))?;
    c.check("the install folder is gone", wait_until(60, || !app.exists()));
    c.check("the uninstall entry is gone", wait_until(30, || !reg_key(&uninstall_key)));
    c.check("the shortcut is gone", !shortcut.exists());
    c.check("RadClip.Video is gone", !reg_key(r"Software\Classes\RadClip.Video"));
    c.check(r"Applications\RadClip.exe is gone", !reg_key(r"Software\Classes\Applications\RadClip.exe"));
    c.check("out of Default apps", reg_text(r"Software\RegisteredApplications", Some("RadClip")).is_none());
    c.check(r"Software\RadClip is gone", !reg_key(r"Software\RadClip"));
    for e in EXTS {
        c.check(&format!("out of .{e}'s Open with list"), !reg_has(&format!(r"Software\Classes\.{e}\OpenWithProgids"), "RadClip.Video"));
    }
    c.check("settings deleted", !data.join("settings.json").exists());
    c.check("thumbnails deleted", !data.join("thumbs").exists());
    c.check("crash logs kept", data.join(r"crashes\a.txt").exists());

    println!();
    if c.0 > 0 {
        return Err(format!("{} check(s) failed", c.0));
    }
    println!("all checks passed");
    Ok(())
}
