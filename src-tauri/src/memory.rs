//! WebView2's memory target. While the window is minimized and nothing is playing, WebView2 is asked
//! for its low target: it trims caches and the graphics process's memory, about 200 MB less in use
//! with a 1080p video open. That can slow WebView2 down, so it goes back to normal as soon as the
//! window is restored or playback starts.

use std::sync::Mutex;

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
struct Inputs {
    minimized: bool,
    playing: bool,
    low: bool,
}

static STATE: Mutex<Inputs> = Mutex::new(Inputs { minimized: false, playing: false, low: false });

/// Applies a change to the inputs; returns the new target if it changed.
fn update(f: impl FnOnce(&mut Inputs)) -> Option<bool> {
    let mut s = STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(&mut s);
    let low = s.minimized && !s.playing;
    (low != s.low).then(|| {
        s.low = low;
        low
    })
}

/// The window was minimized or restored.
pub fn minimized(window: &tauri::WebviewWindow, minimized: bool) {
    if let Some(low) = update(|s| s.minimized = minimized) {
        set_low(window, low);
    }
}

/// The page started or stopped playing.
pub fn playing(window: &tauri::WebviewWindow, playing: bool) {
    if let Some(low) = update(|s| s.playing = playing) {
        set_low(window, low);
    }
}

#[cfg(windows)]
fn set_low(window: &tauri::WebviewWindow, low: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;
    let level = if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
    let _ = window.with_webview(move |wv| {
        // SAFETY: COM calls on the window's own WebView2 controller, on its UI thread. Older
        // WebView2 runtimes without ICoreWebView2_19 are left as they are.
        unsafe {
            if let Ok(core) = wv.controller().CoreWebView2().and_then(|c| c.cast::<ICoreWebView2_19>()) {
                let _ = core.SetMemoryUsageTargetLevel(level);
            }
        }
    });
}
#[cfg(not(windows))]
fn set_low(_: &tauri::WebviewWindow, _: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_only_while_minimized_and_not_playing() {
        // one test, since the state is shared
        assert_eq!(update(|s| s.playing = true), None);
        assert_eq!(update(|s| s.minimized = true), None, "minimized but playing");
        assert_eq!(update(|s| s.playing = false), Some(true), "paused while minimized");
        assert_eq!(update(|s| s.playing = false), None, "no change, no call");
        assert_eq!(update(|s| s.minimized = false), Some(false), "restored");
        assert_eq!(update(|s| s.minimized = true), Some(true));
        assert_eq!(update(|s| s.playing = true), Some(false), "playing while minimized");
    }
}
