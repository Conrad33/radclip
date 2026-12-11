//! Settings kept between runs, in settings.json in the RadClip folder. Every window is a copy of the
//! app with its own settings, read as it starts; each writes only the ones it changed, so windows
//! don't undo each other's.

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// %LOCALAPPDATA%\RadClip
pub fn dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("RadClip")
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
}
