//! Crash reports to Sentry, sent only once the user has agreed. Three kinds:
//! - panics in the app, through the Sentry SDK's panic hook;
//! - uncaught errors in the page, which the page passes here;
//! - WebView2 crashes: after a restart, the crash dump the crash log's newest entry names, tagged
//!   with that entry's values.
//!
//! Everything is sent with Windows' own curl.exe, like the updater, so the app carries no TLS code.
//! The user's profile folder and the open video's path are taken out of reports before they leave.

use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};

const DSN: &str = "https://9b670acb63a8b0cb33825072ce34abea@o4512562607161344.ingest.us.sentry.io/4512562620989440";

/// The user's answer about sending crash reports.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Consent {
    /// not asked yet
    Ask,
    On,
    Off,
}

/// Whether reports go out right now (consent is on).
static ENABLED: AtomicBool = AtomicBool::new(false);
/// The open video's path, kept out of reports.
static VIDEO: Mutex<Option<String>> = Mutex::new(None);

/// Where the answer is kept.
fn consent_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("RadClip").join("crash-reports.txt")
}

pub fn read_consent(path: &Path) -> Consent {
    match std::fs::read_to_string(path).unwrap_or_default().trim() {
        "on" => Consent::On,
        "off" => Consent::Off,
        _ => Consent::Ask,
    }
}

fn write_consent(path: &Path, on: bool) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, if on { "on\n" } else { "off\n" })
}

pub fn consent() -> Consent {
    read_consent(&consent_path())
}

/// At startup: starts reporting if the user agreed, and after a crash restart sends the dump.
pub fn start(restarted: bool) {
    if consent() == Consent::On {
        enable();
        if restarted {
            send_dump_later();
        }
    }
}

/// Records the user's answer. Saying yes right after a crash restart also sends that crash.
pub fn set_consent(on: bool, restarted: bool) -> Result<(), String> {
    write_consent(&consent_path(), on).map_err(|e| e.to_string())?;
    if on {
        enable();
        if restarted {
            send_dump_later();
        }
    } else {
        ENABLED.store(false, Ordering::SeqCst);
    }
    Ok(())
}

/// Keeps the open video's path out of reports.
pub fn note_video(path: &str) {
    *VIDEO.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(path.to_string());
}

fn enable() {
    static INIT: Once = Once::new();
    ENABLED.store(true, Ordering::SeqCst);
    INIT.call_once(|| {
        let build = crate::about::BuildInfo::current();
        let factory = |_: &sentry::ClientOptions| Arc::new(Curl) as Arc<dyn sentry::Transport>;
        let mut opts = sentry::ClientOptions::new();
        opts.dsn = DSN.parse().ok();
        opts.release = Some(build.label().into());
        opts.environment = Some(environment(&build).into());
        opts.send_default_pii = false;
        opts.transport = Some(Arc::new(factory));
        opts.before_send = Some(Arc::new(|mut event| {
            if !ENABLED.load(Ordering::SeqCst) {
                return None;
            }
            event.server_name = None;
            event.user = None;
            event.message = event.message.map(|m| scrub(&m));
            for e in &mut event.exception.values {
                e.value = e.value.as_deref().map(scrub);
            }
            for v in event.extra.values_mut() {
                if let Some(s) = v.as_str() {
                    *v = scrub(s).into();
                }
            }
            Some(event)
        }));
        let guard = sentry::init(opts);
        // the client lives as long as the app; sending is synchronous, so nothing waits on exit
        std::mem::forget(guard);
    });
}

fn environment(build: &crate::about::BuildInfo) -> &'static str {
    match build.kind {
        crate::about::Kind::Release => "release",
        crate::about::Kind::Pr => "pr",
        crate::about::Kind::Main => "main",
        crate::about::Kind::Dev => "dev",
    }
}

/// Takes the user's profile folder and the open video out of a text.
fn scrub(s: &str) -> String {
    let video = VIDEO.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let profile = std::env::var("USERPROFILE").ok();
    scrub_with(s, video.as_deref(), profile.as_deref())
}

fn scrub_with(s: &str, video: Option<&str>, profile: Option<&str>) -> String {
    let mut out = s.to_string();
    if let Some(v) = video.filter(|v| !v.is_empty()) {
        out = out.replace(v, "<video>");
        // also on its own, e.g. in a title or a URL's last part
        if let Some(name) = Path::new(v).file_name().and_then(|n| n.to_str()).filter(|n| n.len() > 3) {
            out = out.replace(name, "<video>");
        }
    }
    if let Some(p) = profile.filter(|p| p.len() > 3) {
        out = replace_ignore_case(&out, p, "%USERPROFILE%");
        out = replace_ignore_case(&out, &p.replace('\\', "/"), "%USERPROFILE%");
    }
    out
}

fn replace_ignore_case(s: &str, from: &str, to: &str) -> String {
    let (lower, needle) = (s.to_lowercase(), from.to_lowercase());
    // lowercasing can change byte lengths outside ASCII; then fall back to an exact match
    if lower.len() != s.len() || needle.len() != from.len() {
        return s.replace(from, to);
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(at) = lower[i..].find(&needle) {
        out.push_str(&s[i..i + at]);
        out.push_str(to);
        i += at + needle.len();
    }
    out.push_str(&s[i..]);
    out
}

/// Sends envelopes with curl.exe, synchronously, so a panic's report is out before the app exits.
struct Curl;

impl sentry::Transport for Curl {
    fn send_envelope(&self, envelope: sentry::Envelope) {
        let mut body = Vec::new();
        if envelope.to_writer(&mut body).is_err() {
            return;
        }
        let Ok(dsn) = DSN.parse::<sentry::types::Dsn>() else { return };
        let auth = format!("X-Sentry-Auth: Sentry sentry_version=7, sentry_key={}, sentry_client=radclip", dsn.public_key());
        let child = crate::update::curl()
            .args(["--max-time", "15", "-X", "POST", "-H", "Content-Type: application/x-sentry-envelope", "-H", &auth])
            .args(["--data-binary", "@-", dsn.envelope_api_url().as_str()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(&body);
            }
            let _ = child.wait();
        }
    }
}

/// An uncaught error from the page.
pub fn page_error(name: &str, message: &str, stack: &str) {
    if !ENABLED.load(Ordering::SeqCst) {
        return;
    }
    let mut event = sentry::protocol::Event {
        level: sentry::Level::Error,
        logger: Some("page".into()),
        exception: vec![sentry::protocol::Exception {
            ty: if name.is_empty() { "Error".into() } else { name.into() },
            value: Some(message.into()),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    };
    if !stack.is_empty() {
        event.extra.insert("stack".into(), stack.into());
    }
    event.tags.insert("side".into(), "page".into());
    sentry::capture_event(event);
}

/// Sends the last crash's dump in the background.
fn send_dump_later() {
    std::thread::spawn(|| {
        let _ = send_last_dump();
    });
}

/// Which dump was sent last, so the same crash isn't sent twice.
fn sent_path() -> PathBuf {
    consent_path().with_file_name("crash-report-sent.txt")
}

/// The dump a log entry names, if it's in the crash folder.
fn entry_dump(fields: &[(String, String)], dir: &Path) -> Option<PathBuf> {
    let name = &fields.iter().find(|(k, _)| k == "dump")?.1;
    // only a plain file name in that folder
    if name.contains(['/', '\\']) || name.contains("..") {
        return None;
    }
    let p = dir.join(name);
    p.is_file().then_some(p)
}

/// Sends the dump the crash log's newest entry names: a restarted copy's last crash.
fn send_last_dump() -> Result<(), String> {
    if !ENABLED.load(Ordering::SeqCst) {
        return Ok(());
    }
    let fields = crate::recover::latest_entry(&crate::recover::log_path());
    let dump = entry_dump(&fields, &crate::recover::crash_dir()).ok_or("No crash dump")?;
    let name = dump.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    if std::fs::read_to_string(sent_path()).unwrap_or_default().trim() == name {
        return Ok(());
    }
    upload_dump(&dump, &fields)?;
    let _ = std::fs::write(sent_path(), name);
    Ok(())
}

/// The `sentry` form field sent with a dump: release, environment, and the crash log's values as tags.
fn dump_fields(fields: &[(String, String)]) -> serde_json::Value {
    let build = crate::about::BuildInfo::current();
    let mut tags = serde_json::Map::new();
    for (k, v) in fields {
        if matches!(k.as_str(), "kind" | "reason" | "exit code" | "module" | "action" | "webview2") {
            tags.insert(k.replace(' ', "_"), scrub(v).into());
        }
    }
    serde_json::json!({ "release": build.label(), "environment": environment(&build), "tags": tags })
}

/// Uploads a dump to Sentry's minidump endpoint.
pub fn upload_dump(dump: &Path, fields: &[(String, String)]) -> Result<(), String> {
    let dsn: sentry::types::Dsn = DSN.parse().map_err(|_| "Bad DSN")?;
    let url = format!("https://{}/api/{}/minidump/?sentry_key={}", dsn.host(), dsn.project_id(), dsn.public_key());
    let out = crate::update::curl()
        .args(["--max-time", "120", "-F", &format!("upload_file_minidump=@{}", dump.display())])
        .args(["--form-string", &format!("sentry={}", dump_fields(fields))])
        .arg(url)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consent_reads_the_saved_answer() {
        let dir = std::env::temp_dir().join(format!("radclip-test-{}-consent", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("crash-reports.txt");
        assert_eq!(read_consent(&p), Consent::Ask);
        write_consent(&p, true).unwrap();
        assert_eq!(read_consent(&p), Consent::On);
        write_consent(&p, false).unwrap();
        assert_eq!(read_consent(&p), Consent::Off);
        std::fs::write(&p, "garbage").unwrap();
        assert_eq!(read_consent(&p), Consent::Ask);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scrubbing_removes_the_profile_and_the_video() {
        let s = r"Couldn't open D:\Clips\match night.mp4 (match night.mp4) from C:\USERS\conrad\AppData and C:/Users/Conrad/x";
        let out = scrub_with(s, Some(r"D:\Clips\match night.mp4"), Some(r"C:\Users\Conrad"));
        assert_eq!(out, r"Couldn't open <video> (<video>) from %USERPROFILE%\AppData and %USERPROFILE%/x");
        // nothing to take out
        assert_eq!(scrub_with("plain", None, None), "plain");
    }

    #[test]
    fn dump_tags_come_from_the_crash_log() {
        let fields: Vec<(String, String)> = [
            ("kind", "BROWSER_PROCESS_EXITED"),
            ("exit code", "0xC0000005"),
            ("video", r"D:\secret.mp4 @ 1:23"),
            ("dumps", r"C:\somewhere"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
        let v = dump_fields(&fields);
        assert_eq!(v["tags"]["kind"], "BROWSER_PROCESS_EXITED");
        assert_eq!(v["tags"]["exit_code"], "0xC0000005");
        // the video and folders stay home
        assert!(v["tags"].get("video").is_none() && v["tags"].get("dumps").is_none());
        assert_eq!(v["release"], crate::about::BuildInfo::current().label());
    }

    #[test]
    fn the_dump_is_the_one_the_entry_names() {
        let dir = std::env::temp_dir().join(format!("radclip-test-{}-entry-dump", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("2026-12-07 13-57-50.dmp"), b"").unwrap();
        let f = |v: &str| vec![("kind".to_string(), "X".to_string()), ("dump".to_string(), v.to_string())];
        assert_eq!(entry_dump(&f("2026-12-07 13-57-50.dmp"), &dir), Some(dir.join("2026-12-07 13-57-50.dmp")));
        // missing, or not a plain name in the folder
        assert_eq!(entry_dump(&f("2026-12-06 10-00-00.dmp"), &dir), None);
        assert_eq!(entry_dump(&f("../crash-reports.txt"), &dir), None);
        assert_eq!(entry_dump(&f(r"C:\x.dmp"), &dir), None);
        // no dump line
        assert_eq!(entry_dump(&f("")[..1], &dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
