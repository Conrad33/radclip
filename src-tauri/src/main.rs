#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! The commands the page calls. Each one is a thin wrapper: the work happens in the modules, and
//! anything slow runs off the main thread.

mod about;
mod clip;
mod encoders;
mod folder;
mod frames;
mod probe;
mod process;
mod recover;
mod shell;
mod thumbs;
mod update;

use std::path::{Path, PathBuf};
use tauri::{Emitter, Manager};

/// Runs blocking work on Tauri's thread pool.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
struct Target {
    folder: String,
    files: Vec<folder::Item>,
    start: Option<String>,
}

/// A folder, or a file (opens its folder and starts on that file).
#[tauri::command]
fn open_target(app: tauri::AppHandle, path: String) -> Result<Target, String> {
    let p = PathBuf::from(&path);
    let meta = std::fs::metadata(&p).map_err(|e| format!("Can't open {path}: {e}"))?;
    let (dir, start) =
        if meta.is_dir() { (p.clone(), None) } else { (p.parent().map(Path::to_path_buf).ok_or("That file has no folder")?, Some(path)) };
    let _ = app.asset_protocol_scope().allow_directory(&dir, false);
    let mut files = folder::videos(&dir)?;
    let start = start.map(|s| {
        if let Some(f) = folder::find(&files, &s) {
            f.path.clone()
        } else {
            // a file the list doesn't include (another extension): add it so it can play
            let _ = app.asset_protocol_scope().allow_file(&p);
            files.push(folder::item(&p, &meta));
            s
        }
    });
    let folder = dir.file_name().map_or_else(|| dir.to_string_lossy().into_owned(), |s| s.to_string_lossy().into_owned());
    Ok(Target { folder, files, start })
}

/// The file or folder the app was started with (the first argument that isn't a switch).
fn path_arg(args: &[String]) -> Option<String> {
    args.iter().skip(1).find(|a| !a.starts_with('-')).cloned()
}

#[tauri::command]
fn initial_path() -> Option<String> {
    path_arg(&std::env::args().collect::<Vec<_>>())
}

/// The page has started (so the startup watchdog stands down).
#[tauri::command]
fn page_ready(state: tauri::State<recover::State>) {
    state.page_ready();
}

/// The page's current video and time, kept so a recovery can reopen it there.
#[tauri::command]
fn note_position(state: tauri::State<recover::State>, path: String, t: f64) {
    state.note(path, t);
}

/// Where to pick up after a recovery, if the page is starting after one.
#[tauri::command]
fn resume_point(state: tauri::State<recover::State>) -> Option<recover::Resume> {
    state.take_resume()
}

/// After a recovery, once: the failure, so the page can say an error happened.
#[tauri::command]
fn recovery_notice(state: tauri::State<recover::State>) -> Option<recover::Failure> {
    state.take_notice()
}

#[derive(serde::Serialize)]
struct Errors {
    /// newest first
    failures: Vec<recover::Failure>,
    /// crash dump files WebView2 has written
    dumps: usize,
}

/// The logged failures, for Diagnostics.
#[tauri::command]
fn recent_errors(app: tauri::AppHandle, state: tauri::State<recover::State>) -> Errors {
    Errors { failures: state.errors(), dumps: recover::dump_dir(&app).map_or(0, |d| recover::count_dumps(&d)) }
}

/// Opens the folder WebView2 writes its crash dumps to.
#[tauri::command]
fn open_crash_dumps(app: tauri::AppHandle) -> Result<(), String> {
    let dir = recover::dump_dir(&app).ok_or("Not found")?;
    if !dir.is_dir() {
        return Err("No crash dumps".into());
    }
    shell::open(dir.as_os_str())
}

#[tauri::command]
async fn probe_file(path: String) -> Result<probe::Probe, String> {
    blocking(move || probe::probe(&path)).await?
}

#[tauri::command]
async fn clip_encoders() -> encoders::Encoders {
    blocking(encoders::detect).await.unwrap_or_default()
}

#[tauri::command]
async fn clip_export(app: tauri::AppHandle, opts: clip::ClipOpts) -> Result<clip::ClipDone, String> {
    blocking(move || app.state::<clip::ClipState>().export(&app, opts)).await?
}

#[tauri::command]
fn clip_cancel(app: tauri::AppHandle) {
    app.state::<clip::ClipState>().cancel();
}

#[tauri::command]
fn save_clip(from: String, to: String) -> Result<(), String> {
    clip::save_clip(&from, &to)
}

#[tauri::command]
async fn thumbs(app: tauri::AppHandle, path: String, duration: f64, w: u32, h: u32) -> Result<thumbs::Thumbs, String> {
    let t = blocking(move || thumbs::timeline(&path, duration, w, h)).await??;
    let _ = app.asset_protocol_scope().allow_file(&t.sheet);
    Ok(t)
}

#[tauri::command]
async fn list_thumb(path: String) -> Result<thumbs::ListThumb, String> {
    blocking(move || thumbs::list_thumb(&path)).await?
}

#[tauri::command]
async fn cache_info() -> thumbs::CacheInfo {
    blocking(thumbs::cache_info).await.unwrap_or_default()
}

#[tauri::command]
fn open_cache_folder() -> Result<(), String> {
    let dir = thumbs::list_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    shell::open(dir.as_os_str())
}

#[tauri::command]
async fn frame_times(path: String) -> Result<Vec<f64>, String> {
    blocking(move || frames::frame_times(&path)).await?
}

#[tauri::command]
fn show_in_folder(path: String) -> Result<(), String> {
    shell::show_in_folder(&path)
}

#[tauri::command]
fn copy_file(path: String) -> Result<(), String> {
    shell::copy_file(&path)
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
    let path = request.headers().get("x-path").and_then(|v| v.to_str().ok()).map(percent_decode).ok_or("no path")?;
    if !Path::new(&path).extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        return Err("Frames are saved as .png".into());
    }
    match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => std::fs::write(&path, bytes).map_err(|e| format!("Couldn't save: {e}")),
        tauri::ipc::InvokeBody::Json(_) => Err("no image data".into()),
    }
}

/// Decodes %XX escapes (the page escapes the path so any character survives an HTTP header).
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
fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Where this build came from: a release, a pull request's test build, or a development build.
#[tauri::command]
fn build_info() -> about::BuildInfo {
    about::BuildInfo::current()
}

#[tauri::command]
async fn check_update() -> Result<Option<update::UpdateInfo>, String> {
    blocking(update::check).await?
}

/// Downloads and verifies the update, starts its installer, then closes the app so it can be replaced.
#[tauri::command]
async fn install_update(app: tauri::AppHandle, info: update::UpdateInfo) -> Result<(), String> {
    blocking(move || update::install(&info)).await??;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        app.exit(0);
    });
    Ok(())
}

/// Opens the project page, a page about this build (its release, pull request, commit or CI run), or
/// the licence notices that ship next to the exe. Nothing else.
#[tauri::command]
fn open_external(what: String) -> Result<(), String> {
    let build = |part: &str| about::BuildInfo::current().link(part).ok_or("Not available");
    let target: std::ffi::OsString = match what.as_str() {
        "github" => format!("https://github.com/{}", update::REPO).into(),
        "releases" => format!("https://github.com/{}/releases", update::REPO).into(),
        "build-version" => build("version")?.into(),
        "build-pr" => build("pr")?.into(),
        "build-commit" => build("commit")?.into(),
        "build-run" => build("run")?.into(),
        "notices" => {
            std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("THIRD-PARTY-NOTICES.txt"))).ok_or("Not found")?.into()
        }
        _ => return Err("Not allowed".into()),
    };
    shell::open(&target)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let relaunch = recover::Relaunch::parse(&args);
    // relaunched after a failure: let the old app finish exiting first, since it holds the
    // single-instance lock and the new one would otherwise hand its arguments to it and quit
    if let Some(pid) = relaunch.wait_pid {
        recover::wait_for(pid);
    }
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
        .manage(recover::State::new(&relaunch, path_arg(&args), recover::log_path()))
        .setup(|app| {
            let dir = thumbs::list_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = app.asset_protocol_scope().allow_directory(&dir, false);
            if let Some(w) = app.get_webview_window("main") {
                recover::watch_processes(app.handle(), &w);
            }
            recover::watch_startup(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            open_target,
            initial_path,
            page_ready,
            note_position,
            resume_point,
            recovery_notice,
            recent_errors,
            open_crash_dumps,
            probe_file,
            clip_encoders,
            clip_export,
            clip_cancel,
            show_in_folder,
            copy_file,
            save_clip,
            thumbs,
            list_thumb,
            frame_times,
            cache_info,
            open_cache_folder,
            clipboard_text,
            save_frame,
            app_version,
            build_info,
            check_update,
            install_update,
            open_external
        ])
        .run(tauri::generate_context!())
        .expect("error while running RadClip");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_arg_skips_the_exe_and_switches() {
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert_eq!(path_arg(&args(&["RadClip.exe", "--flag", r"D:\a.mkv"])).as_deref(), Some(r"D:\a.mkv"));
        assert_eq!(path_arg(&args(&["RadClip.exe"])), None);
        assert_eq!(path_arg(&args(&[r"D:\only-the-exe.exe"])), None);
    }

    #[test]
    fn percent_decode_handles_escapes_and_unicode() {
        assert_eq!(percent_decode("C%3A%5CVideos%5Cframe%201.png"), r"C:\Videos\frame 1.png");
        assert_eq!(percent_decode("%E2%9C%93.png"), "✓.png");
        // a stray % or a bad escape is kept as is
        assert_eq!(percent_decode("100%.png"), "100%.png");
        assert_eq!(percent_decode("%zz%4"), "%zz%4");
    }
}
