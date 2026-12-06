//! Update checks and installs from GitHub releases.
//!
//! The latest release is read from the GitHub API. Its installer is only run if it carries a valid
//! Ed25519 signature (`<installer>.sig`, 64 bytes over the whole file) made with the release key, whose
//! public half is below, so a tampered download is never installed. Downloads use Windows' own
//! curl.exe, which keeps TLS out of the app.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::{Command, Stdio};

const REPO: &str = "Conrad33/radclip";
const PUBKEY: [u8; 32] = [
    0xa8, 0x7e, 0xfd, 0x11, 0xcd, 0x87, 0x2a, 0x59, 0xcc, 0xb2, 0xb5, 0xe0, 0xb3, 0xbe, 0x13, 0xf7,
    0x0d, 0xb0, 0xbe, 0x2b, 0x6c, 0xa1, 0x05, 0x50, 0x45, 0x16, 0x67, 0x1e, 0x28, 0x33, 0x33, 0xa4,
];

#[derive(Serialize, Deserialize, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: String,
    pub installer_url: String,
    pub sig_url: String,
}

fn curl() -> Command {
    let mut c = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c.args(["-fsSL", "--retry", "2", "-H", "User-Agent: RadClip"]);
    c.stdin(Stdio::null()).stderr(Stdio::piped());
    c
}

fn fetch(url: &str, accept: &str, max_time: &str) -> Result<Vec<u8>, String> {
    let out = curl()
        .args(["--max-time", max_time, "-H", &format!("Accept: {accept}"), url])
        .output()
        .map_err(|e| format!("Couldn't run curl: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() { "Couldn't reach GitHub".into() } else { err });
    }
    Ok(out.stdout)
}

fn parse_ver(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.trim().parse().unwrap_or(0)).collect()
}

fn newer(latest: &str, current: &str) -> bool {
    let (a, b) = (parse_ver(latest), parse_ver(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

/// The latest release if it's newer than this build and has a signed installer.
pub fn check() -> Result<Option<UpdateInfo>, String> {
    let body = fetch(&format!("https://api.github.com/repos/{REPO}/releases/latest"), "application/vnd.github+json", "20")?;
    let j: serde_json::Value = serde_json::from_slice(&body).map_err(|_| "Unexpected reply from GitHub".to_string())?;
    Ok(from_release(&j, env!("CARGO_PKG_VERSION")))
}

/// Picks the update out of a GitHub release: newer than `current`, with a setup .exe and its .sig.
pub fn from_release(j: &serde_json::Value, current: &str) -> Option<UpdateInfo> {
    let tag = j["tag_name"].as_str().unwrap_or("");
    if tag.is_empty() || !newer(tag, current) {
        return None;
    }
    let assets = j["assets"].as_array().cloned().unwrap_or_default();
    let url = |pred: &dyn Fn(&str) -> bool| {
        assets.iter().find_map(|a| {
            let n = a["name"].as_str()?;
            pred(n).then(|| a["browser_download_url"].as_str().map(String::from)).flatten()
        })
    };
    let installer_url = url(&|n: &str| {
        let n = n.to_lowercase();
        n.ends_with(".exe") && n.contains("setup")
    })?;
    let inst_name = installer_url.rsplit('/').next().unwrap_or("").to_string();
    let sig_url = url(&|n: &str| n == format!("{inst_name}.sig"))?;
    Some(UpdateInfo {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        notes: j["body"].as_str().unwrap_or("").to_string(),
        installer_url,
        sig_url,
    })
}

/// Checks a file against its 64-byte signature made with the release key.
pub fn verify(data: &[u8], sig: &[u8]) -> Result<(), String> {
    use ed25519_dalek::{Signature, VerifyingKey};
    let sig: [u8; 64] = sig.try_into().map_err(|_| "The update's signature is missing or damaged".to_string())?;
    let key = VerifyingKey::from_bytes(&PUBKEY).map_err(|_| "Bad update key".to_string())?;
    key.verify_strict(data, &Signature::from_bytes(&sig))
        .map_err(|_| "The update's signature doesn't match, so it wasn't installed".to_string())
}

#[cfg(test)]
pub fn newer_pub(a: &str, b: &str) -> bool {
    newer(a, b)
}

fn update_dir() -> PathBuf {
    std::env::temp_dir().join("RadClip Update")
}

/// Download the installer and its signature, check the signature, then start the installer silently.
/// The installer closes the app, installs, and starts the new version.
pub fn install(info: &UpdateInfo) -> Result<(), String> {
    if !info.installer_url.starts_with(&format!("https://github.com/{REPO}/releases/download/")) {
        return Err("Unexpected download address".into());
    }
    let dir = update_dir();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let data = fetch(&info.installer_url, "application/octet-stream", "600")?;
    let sig = fetch(&info.sig_url, "application/octet-stream", "60")?;
    verify(&data, &sig)?;
    let path = dir.join(format!("RadClip-Setup-{}.exe", info.version));
    std::fs::write(&path, &data).map_err(|e| e.to_string())?;
    let mut c = Command::new(&path);
    c.arg("/S").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0000_0008 | 0x0000_0200); // detached, new process group
    }
    c.spawn().map_err(|e| format!("Couldn't start the installer: {e}"))?;
    Ok(())
}
