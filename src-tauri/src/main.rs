#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clip;
mod probe;
mod update;

use std::path::{Path, PathBuf};
use tauri::{Emitter, Manager};

const EXT: &[&str] = &["mp4", "m4v", "mkv", "webm", "mov", "ogv"];

#[derive(serde::Serialize)]
struct Item {
    name: String,
    path: String,
    size: u64,
    mtime: f64,
}

#[derive(serde::Serialize)]
struct Target {
    folder: String,
    files: Vec<Item>,
    start: Option<String>,
}

fn is_video(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| EXT.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn item(p: &Path, m: &std::fs::Metadata) -> Item {
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0);
    Item {
        name: p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        path: p.to_string_lossy().into_owned(),
        size: m.len(),
        mtime,
    }
}

/// A folder, or a file (opens its folder and starts on that file).
#[tauri::command]
fn open_target(app: tauri::AppHandle, path: String) -> Result<Target, String> {
    let p = PathBuf::from(&path);
    let meta = std::fs::metadata(&p).map_err(|e| format!("Can't open {path}: {e}"))?;
    let (dir, start) = if meta.is_dir() {
        (p.clone(), None)
    } else {
        (p.parent().map(Path::to_path_buf).ok_or("That file has no folder")?, Some(path.clone()))
    };
    let _ = app.asset_protocol_scope().allow_directory(&dir, false);
    let mut files = Vec::new();
    for e in std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
        let fp = e.path();
        if !is_video(&fp) {
            continue;
        }
        if let Ok(m) = e.metadata() {
            if m.is_file() {
                files.push(item(&fp, &m));
            }
        }
    }
    // Windows paths aren't case-sensitive, so match the opened file to its list entry ignoring case
    let start = match start {
        Some(s) => match files.iter().find(|f| f.path.to_lowercase() == s.to_lowercase()) {
            Some(f) => Some(f.path.clone()),
            None => {
                let _ = app.asset_protocol_scope().allow_file(&p);
                files.push(item(&p, &meta));
                Some(s)
            }
        },
        None => None,
    };
    let folder = dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.to_string_lossy().into_owned());
    Ok(Target { folder, files, start })
}

fn path_arg(args: &[String]) -> Option<String> {
    args.iter().skip(1).find(|a| !a.starts_with('-')).cloned()
}

#[tauri::command]
async fn probe_file(path: String) -> Result<probe::Probe, String> {
    tauri::async_runtime::spawn_blocking(move || probe::probe(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn clip_encoders() -> clip::Encoders {
    tauri::async_runtime::spawn_blocking(clip::encoders).await.unwrap_or_default()
}

#[tauri::command]
async fn clip_export(app: tauri::AppHandle, opts: clip::ClipOpts) -> Result<clip::ClipDone, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let st = app2.state::<clip::ClipState>();
        st.export(&app2, opts)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn clip_cancel(app: tauri::AppHandle) {
    app.state::<clip::ClipState>().cancel();
}

#[tauri::command]
fn show_in_folder(path: String) -> Result<(), String> {
    clip::show_in_folder(&path)
}

#[tauri::command]
async fn thumbs(app: tauri::AppHandle, path: String, duration: f64, w: u32, h: u32) -> Result<clip::Thumbs, String> {
    let t = tauri::async_runtime::spawn_blocking(move || clip::thumbs(&path, duration, w, h))
        .await
        .map_err(|e| e.to_string())??;
    let _ = app.asset_protocol_scope().allow_file(&t.sheet);
    Ok(t)
}

#[tauri::command]
async fn list_thumb(path: String) -> Result<clip::ListThumb, String> {
    tauri::async_runtime::spawn_blocking(move || clip::list_thumb(&path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn frame_times(path: String) -> Result<Vec<f64>, String> {
    tauri::async_runtime::spawn_blocking(move || clip::frame_times(&path)).await.map_err(|e| e.to_string())?
}

/// Text on the clipboard, for Paste in the app's own right-click menu.
#[tauri::command]
fn clipboard_text() -> Result<String, String> {
    arboard::Clipboard::new().and_then(|mut c| c.get_text()).map_err(|e| e.to_string())
}

/// Writes a PNG frame the page captured. The bytes arrive as the raw request body
/// and the destination (from the save dialog) in the x-path header.
#[tauri::command]
fn save_frame(request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let path = request
        .headers()
        .get("x-path")
        .and_then(|v| v.to_str().ok())
        .map(percent_decode)
        .ok_or("no path")?;
    if !path.to_ascii_lowercase().ends_with(".png") {
        return Err("Frames are saved as .png".into());
    }
    match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => std::fs::write(&path, bytes).map_err(|e| format!("Couldn't save: {e}")),
        _ => Err("no image data".into()),
    }
}

fn percent_decode(s: &str) -> String {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[tauri::command]
fn save_clip(from: String, to: String) -> Result<(), String> {
    clip::save_clip(&from, &to)
}

#[tauri::command]
fn copy_file(path: String) -> Result<(), String> {
    clip::copy_file(&path)
}

#[tauri::command]
fn initial_path() -> Option<String> {
    path_arg(&std::env::args().collect::<Vec<_>>())
}

#[tauri::command]
fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[tauri::command]
async fn check_update() -> Result<Option<update::UpdateInfo>, String> {
    tauri::async_runtime::spawn_blocking(update::check).await.map_err(|e| e.to_string())?
}

/// Downloads and verifies the update, starts its installer, then closes the app so it can be replaced.
#[tauri::command]
async fn install_update(app: tauri::AppHandle, info: update::UpdateInfo) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || update::install(&info)).await.map_err(|e| e.to_string())??;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        app.exit(0);
    });
    Ok(())
}

/// Opens the project page or the licence notices that ship next to the exe. Nothing else.
#[tauri::command]
fn open_external(what: String) -> Result<(), String> {
    let target = match what.as_str() {
        "github" => "https://github.com/Conrad33/radclip".to_string(),
        "releases" => "https://github.com/Conrad33/radclip/releases".to_string(),
        "notices" => std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("THIRD-PARTY-NOTICES.txt")))
            .map(|p| p.to_string_lossy().into_owned())
            .ok_or("Not found")?,
        _ => return Err("Not allowed".into()),
    };
    std::process::Command::new(if cfg!(windows) { "explorer.exe" } else { "xdg-open" })
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The app used to be called Frame Player. Its settings live in WebView2's data folder, which is named
/// after the app identifier, so on the first run under the new name copy the old folder across.
#[cfg(windows)]
fn migrate_old_settings() {
    fn copy_dir(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            let t = to.join(e.file_name());
            if e.file_type()?.is_dir() {
                copy_dir(&e.path(), &t)?;
            } else {
                let _ = std::fs::copy(e.path(), t);
            }
        }
        Ok(())
    }
    let Some(base) = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from) else { return };
    let (old, new) = (base.join("com.conrad.frameplayer"), base.join("com.conrad.radclip"));
    if old.is_dir() && !new.exists() {
        let _ = copy_dir(&old, &new);
    }
}

fn main() {
    #[cfg(windows)]
    migrate_old_settings();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if let Some(p) = path_arg(&args) {
                let _ = app.emit("open-path", p);
            }
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(clip::ClipState::default())
        .setup(|app| {
            let dir = clip::list_thumb_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = app.asset_protocol_scope().allow_directory(&dir, false);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![open_target, initial_path, probe_file, clip_encoders, clip_export, clip_cancel, show_in_folder, copy_file, save_clip, thumbs, list_thumb, frame_times, clipboard_text, save_frame, app_version, check_update, install_update, open_external])
        .run(tauri::generate_context!())
        .expect("error while running RadClip");
}
