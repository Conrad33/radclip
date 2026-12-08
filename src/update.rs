//! Update checks and installs from GitHub releases.
//!
//! The latest release is read from the GitHub API. Its installer is only run if it carries a valid
//! Ed25519 signature (`<installer>.sig`, 64 bytes over the whole file) made with the release key, whose
//! public half is below, so a tampered download is never installed. Downloads use Windows' own
//! curl.exe, which keeps TLS out of the app.

use crate::process;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const REPO: &str = "Conrad33/radclip";
const PUBKEY: [u8; 32] = [
    0xa8, 0x7e, 0xfd, 0x11, 0xcd, 0x87, 0x2a, 0x59, 0xcc, 0xb2, 0xb5, 0xe0, 0xb3, 0xbe, 0x13, 0xf7, 0x0d, 0xb0, 0xbe, 0x2b, 0x6c, 0xa1,
    0x05, 0x50, 0x45, 0x16, 0x67, 0x1e, 0x28, 0x33, 0x33, 0xa4,
];

#[derive(Serialize, Deserialize, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: String,
    pub installer_url: String,
    pub sig_url: String,
}

pub fn curl() -> Command {
    let mut c = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    process::no_window(&mut c);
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
        std::path::Path::new(n).extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) && n.to_lowercase().contains("setup")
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
    verify_with(&PUBKEY, data, sig)
}

fn verify_with(public_key: &[u8; 32], data: &[u8], sig: &[u8]) -> Result<(), String> {
    use ed25519_dalek::{Signature, VerifyingKey};
    let sig: [u8; 64] = sig.try_into().map_err(|_| "The update's signature is missing or damaged".to_string())?;
    let key = VerifyingKey::from_bytes(public_key).map_err(|_| "Bad update key".to_string())?;
    key.verify_strict(data, &Signature::from_bytes(&sig))
        .map_err(|_| "The update's signature doesn't match, so it wasn't installed".to_string())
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
    // the version names the saved installer, so it can't be allowed to point anywhere else
    if info.version.is_empty() || !info.version.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return Err("Unexpected version".into());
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
    c.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // the installer outlives the app: no console, and not in the app's process group
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        c.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    c.spawn().map_err(|e| format!("Couldn't start the installer: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::json;

    fn release(tag: &str, assets: &[&str]) -> serde_json::Value {
        json!({
            "tag_name": tag,
            "body": "What's new",
            "assets": assets.iter().map(|n| json!({
                "name": n,
                "browser_download_url": format!("https://github.com/{REPO}/releases/download/{tag}/{n}"),
            })).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn newer_compares_numerically() {
        assert!(newer("v1.10.0", "1.9.9"));
        assert!(newer("1.0.1", "1.0"));
        assert!(newer("V2", "1.99.99"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("1.0", "1.0.0"));
        assert!(!newer("v1.2.0", "1.10.0"));
    }

    #[test]
    fn parse_ver_treats_junk_as_zero() {
        assert_eq!(parse_ver(" v1.2.x "), vec![1, 2, 0]);
    }

    #[test]
    fn from_release_picks_the_signed_setup() {
        let j = release("v1.2.0", &["RadClip-1.2.0.zip", "RadClip-Setup-1.2.0.exe", "RadClip-Setup-1.2.0.exe.sig"]);
        let u = from_release(&j, "1.1.0").unwrap();
        assert_eq!(u.version, "1.2.0");
        assert_eq!(u.notes, "What's new");
        assert!(u.installer_url.ends_with("/RadClip-Setup-1.2.0.exe"));
        assert!(u.sig_url.ends_with("/RadClip-Setup-1.2.0.exe.sig"));
    }

    #[test]
    fn from_release_ignores_old_or_unsigned_releases() {
        let signed = ["RadClip-Setup-1.2.0.exe", "RadClip-Setup-1.2.0.exe.sig"];
        assert!(from_release(&release("v1.2.0", &signed), "1.2.0").is_none());
        assert!(from_release(&release("v1.2.0", &["RadClip-Setup-1.2.0.exe"]), "1.0.0").is_none());
        assert!(from_release(&release("v1.2.0", &["RadClip-1.2.0.zip"]), "1.0.0").is_none());
        assert!(from_release(&json!({}), "1.0.0").is_none());
    }

    #[test]
    fn verify_accepts_only_a_matching_signature() {
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let public = key.verifying_key().to_bytes();
        let data = b"installer bytes";
        let sig = key.sign(data).to_bytes();
        assert_eq!(verify_with(&public, data, &sig), Ok(()));
        assert!(verify_with(&public, b"tampered bytes", &sig).unwrap_err().contains("doesn't match"));
        assert!(verify_with(&public, data, &sig[..63]).unwrap_err().contains("missing or damaged"));
    }

    /// Releases are signed by OpenSSL in CI (build.yml: `openssl pkeyutl -sign -rawin`), not by this
    /// crate, so a signature made the same way by a throwaway key has to pass. Without this, an
    /// ed25519-dalek update that broke signing and checking alike would still pass the test above.
    #[test]
    fn openssl_signatures_verify() {
        // `openssl genpkey -algorithm ed25519`, its raw public key, and the signature of DATA
        const PUBLIC: [u8; 32] = [
            194, 132, 186, 61, 252, 236, 126, 191, 110, 112, 18, 11, 60, 151, 198, 154, 230, 49, 231, 45, 22, 189, 45, 27, 141, 58, 67,
            154, 49, 104, 235, 121,
        ];
        const SIG: [u8; 64] = [
            32, 176, 202, 100, 156, 73, 227, 96, 88, 172, 96, 46, 207, 110, 197, 77, 11, 162, 63, 135, 25, 15, 81, 88, 37, 235, 236, 89,
            231, 106, 255, 148, 218, 219, 215, 234, 233, 137, 168, 231, 93, 113, 216, 106, 56, 197, 175, 78, 152, 49, 53, 140, 175, 10,
            150, 132, 137, 26, 231, 65, 202, 69, 52, 7,
        ];
        const DATA: &[u8] = b"RadClip test installer bytes";
        assert_eq!(verify_with(&PUBLIC, DATA, &SIG), Ok(()));
        assert!(verify_with(&PUBLIC, b"RadClip test installer bytez", &SIG).is_err());
    }

    #[test]
    fn the_release_key_rejects_a_test_signature() {
        let sig = SigningKey::from_bytes(&[7u8; 32]).sign(b"x").to_bytes();
        assert!(verify(b"x", &sig).is_err());
    }

    #[test]
    fn install_refuses_other_addresses_and_odd_versions() {
        let info = |url: &str, version: &str| UpdateInfo {
            version: version.into(),
            notes: String::new(),
            installer_url: url.into(),
            sig_url: String::new(),
        };
        let ok_url = format!("https://github.com/{REPO}/releases/download/v1/RadClip-Setup-1.exe");
        assert_eq!(install(&info("https://example.com/RadClip-Setup.exe", "1.0")), Err("Unexpected download address".into()));
        assert_eq!(install(&info(&ok_url, r"..\..\evil")), Err("Unexpected version".into()));
        assert_eq!(install(&info(&ok_url, "1.0/../../evil")), Err("Unexpected version".into()));
        assert_eq!(install(&info(&ok_url, "")), Err("Unexpected version".into()));
    }
}
