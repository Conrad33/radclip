//! The videos in a folder, for the Up next list.

use serde::Serialize;
use std::path::Path;

const VIDEO_EXTS: &[&str] = &["mp4", "m4v", "mkv", "webm", "mov", "ogv"];

#[derive(Serialize, Debug)]
pub struct Item {
    pub name: String,
    pub path: String,
    pub size: u64,
    /// modified time, in milliseconds since 1970
    pub mtime: f64,
}

pub fn is_video(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| VIDEO_EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

pub fn item(p: &Path, m: &std::fs::Metadata) -> Item {
    let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_millis() as f64);
    Item {
        name: p.file_name().map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        path: p.to_string_lossy().into_owned(),
        size: m.len(),
        mtime,
    }
}

/// Every video file directly in `dir`, unsorted (the list sorts them).
pub fn videos(dir: &Path) -> Result<Vec<Item>, String> {
    let mut files = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let p = e.path();
        if is_video(&p) {
            if let Some(m) = e.metadata().ok().filter(std::fs::Metadata::is_file) {
                files.push(item(&p, &m));
            }
        }
    }
    Ok(files)
}

/// The list entry for `path`. Windows paths aren't case-sensitive, so case is ignored.
pub fn find<'a>(files: &'a [Item], path: &str) -> Option<&'a Item> {
    files.iter().find(|f| f.path.to_lowercase() == path.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_video_ignores_case_and_rejects_other_files() {
        assert!(is_video(Path::new(r"D:\Videos\Replay.MKV")));
        assert!(is_video(Path::new("clip.mp4")));
        assert!(!is_video(Path::new("notes.txt")));
        assert!(!is_video(Path::new("mp4")));
    }

    #[test]
    fn videos_lists_only_video_files() {
        let dir = std::env::temp_dir().join(format!("radclip-folder-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub.mp4")).unwrap();
        std::fs::write(dir.join("a.mp4"), b"1234").unwrap();
        std::fs::write(dir.join("b.txt"), b"x").unwrap();
        let files = videos(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let files = files.unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "a.mp4");
        assert_eq!(files[0].size, 4);
        assert!(files[0].mtime > 0.0);
    }

    #[test]
    fn find_ignores_case() {
        let files = [Item { name: "A.mp4".into(), path: r"D:\V\A.mp4".into(), size: 0, mtime: 0.0 }];
        assert_eq!(find(&files, r"d:\v\a.MP4").map(|f| f.name.as_str()), Some("A.mp4"));
        assert!(find(&files, r"d:\v\b.mp4").is_none());
    }
}
