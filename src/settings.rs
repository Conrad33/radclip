//! Settings kept between runs, in settings.json in the RadPlayer folder. Every window is a copy of the
//! app with its own settings, read as it starts; each writes only the ones it changed, so windows
//! don't undo each other's.

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// %LOCALAPPDATA%\RadPlayer
pub fn dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("RadPlayer")
}

/// The first time RadPlayer starts after an update from when it was called RadClip, moves that name's
/// folder (settings, thumbnails, crash logs) to [`dir`]. If something in it is still open, only the
/// settings and where the old version was playing are copied.
pub fn move_from_radclip() {
    move_folder(&dir().with_file_name("RadClip"), &dir());
}

fn move_folder(old: &Path, new: &Path) {
    if new.exists() || !old.exists() || std::fs::rename(old, new).is_ok() {
        return;
    }
    let _ = std::fs::create_dir_all(new);
    for f in ["settings.json", "resume-after-update.json"] {
        let _ = std::fs::copy(old.join(f), new.join(f));
    }
}

pub struct Settings {
    map: Map<String, Value>,
    /// set since the last save
    changed: BTreeSet<String>,
}

impl Settings {
    pub fn load() -> Settings {
        // tests start from the defaults and never touch the real file
        let text = if cfg!(test) { String::new() } else { std::fs::read_to_string(dir().join("settings.json")).unwrap_or_default() };
        Settings { map: serde_json::from_str(&text).unwrap_or_default(), changed: BTreeSet::new() }
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str, default: T) -> T {
        self.map.get(key).and_then(|v| T::deserialize(v).ok()).unwrap_or(default)
    }

    pub fn set(&mut self, key: &str, value: impl Serialize) {
        let v = serde_json::to_value(value).unwrap_or(Value::Null);
        if self.map.get(key) != Some(&v) {
            self.map.insert(key.into(), v);
            self.changed.insert(key.into());
        }
    }

    /// Writes changes into the file as other windows left it, through a second file so a crash can't
    /// leave half of one.
    pub fn save(&mut self) {
        let changed = std::mem::take(&mut self.changed);
        if changed.is_empty() || cfg!(test) {
            return;
        }
        let p = dir().join("settings.json");
        let part = dir().join(format!("settings.json.{}.part", std::process::id()));
        let now = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let _ = std::fs::create_dir_all(dir());
        if std::fs::write(&part, serde_json::to_vec_pretty(&merged(now, &self.map, &changed)).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&part, &p);
        }
    }
}

/// The file's settings with this window's changes on top.
fn merged(mut file: Map<String, Value>, own: &Map<String, Value>, changed: &BTreeSet<String>) -> Map<String, Value> {
    for k in changed {
        if let Some(v) = own.get(k) {
            file.insert(k.clone(), v.clone());
        }
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_save_keeps_what_other_windows_changed() {
        let map = |v: Value| v.as_object().cloned().unwrap();
        let file = map(json!({ "vol": 0.2, "clipFormat": "gif", "auto": true }));
        let own = map(json!({ "vol": 0.8, "clipFormat": "av1", "auto": true }));
        let changed = BTreeSet::from(["vol".to_string()]);
        assert_eq!(Value::Object(merged(file, &own, &changed)), json!({ "vol": 0.8, "clipFormat": "gif", "auto": true }));
    }

    #[test]
    fn the_radclip_folder_moves_once() {
        let base = std::env::temp_dir().join(format!("radplayer-move-test-{}", std::process::id()));
        let (old, new) = (base.join("RadClip"), base.join("RadPlayer"));
        std::fs::create_dir_all(old.join("thumbs")).unwrap();
        std::fs::write(old.join("settings.json"), "{\"vol\":0.5}").unwrap();
        std::fs::write(old.join("thumbs").join("a.jpg"), "x").unwrap();
        move_folder(&old, &new);
        assert!(!old.exists());
        assert_eq!(std::fs::read_to_string(new.join("settings.json")).unwrap(), "{\"vol\":0.5}");
        assert!(new.join("thumbs").join("a.jpg").exists());
        // once there's a RadPlayer folder, a RadClip one made later is left alone
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("settings.json"), "{}").unwrap();
        move_folder(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("settings.json")).unwrap(), "{\"vol\":0.5}");
        let _ = std::fs::remove_dir_all(&base);
    }
}
