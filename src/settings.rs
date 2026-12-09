//! Settings kept between runs, in settings.json in the RadClip folder.

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::path::PathBuf;

/// %LOCALAPPDATA%\RadClip
pub fn dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("RadClip")
}

pub struct Settings {
    map: Map<String, Value>,
    dirty: bool,
}

impl Settings {
    pub fn load() -> Settings {
        // tests start from the defaults and never touch the real file
        let text = if cfg!(test) { String::new() } else { std::fs::read_to_string(dir().join("settings.json")).unwrap_or_default() };
        Settings { map: serde_json::from_str(&text).unwrap_or_default(), dirty: false }
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str, default: T) -> T {
        self.map.get(key).and_then(|v| T::deserialize(v).ok()).unwrap_or(default)
    }

    pub fn set(&mut self, key: &str, value: impl Serialize) {
        let v = serde_json::to_value(value).unwrap_or(Value::Null);
        if self.map.get(key) != Some(&v) {
            self.map.insert(key.into(), v);
            self.dirty = true;
        }
    }

    /// Writes changes, through a second file so a crash can't leave half of one.
    pub fn save(&mut self) {
        if !std::mem::take(&mut self.dirty) || cfg!(test) {
            return;
        }
        let (p, part) = (dir().join("settings.json"), dir().join("settings.json.part"));
        let _ = std::fs::create_dir_all(dir());
        if std::fs::write(&part, serde_json::to_vec_pretty(&self.map).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&part, &p);
        }
    }
}
