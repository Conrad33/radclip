//! The videos and audio files in a folder, for the Up next list.

use crate::logic::playlist::VideoFile;
use std::path::Path;

/// The file types RadPlayer lists and opens. The installer's file types (`installer/radplayer.iss`,
/// checked by `cargo xtask installer`) and the open dialog's (`exchange.rs`) are these too.
pub const VIDEO_EXTS: &[&str] =
    &["mp4", "m4v", "mkv", "webm", "mov", "ogv", "avi", "ts", "m2ts", "mts", "flv", "3gp", "mpg", "mpeg", "vob", "wmv", "asf", "e4d"];
pub const AUDIO_EXTS: &[&str] =
    &["mp3", "m4a", "aac", "flac", "wav", "ogg", "oga", "opus", "wma", "mka", "aiff", "aif", "wv", "ape", "dts"];

fn has_ext(p: &Path, exts: &[&str]) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// A video or audio file RadPlayer plays.
pub fn is_media(p: &Path) -> bool {
    has_ext(p, VIDEO_EXTS) || has_ext(p, AUDIO_EXTS)
}

/// An audio file, by its name.
pub fn is_audio(p: &Path) -> bool {
    has_ext(p, AUDIO_EXTS)
}

pub fn item(p: &Path, m: &std::fs::Metadata) -> VideoFile {
    let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_millis() as f64);
    VideoFile {
        name: p.file_name().map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        path: p.to_string_lossy().into_owned(),
        size: m.len(),
        mtime,
    }
}

/// Every video and audio file directly in `dir`, unsorted (the list sorts them).
pub fn videos(dir: &Path) -> Result<Vec<VideoFile>, String> {
    let mut files = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let p = e.path();
        if is_media(&p)
            && let Some(m) = e.metadata().ok().filter(std::fs::Metadata::is_file)
        {
            files.push(item(&p, &m));
        }
    }
    Ok(files)
}

/// The list entry for `path`. Windows paths aren't case-sensitive, so case is ignored.
pub fn find<'a>(files: &'a [VideoFile], path: &str) -> Option<&'a VideoFile> {
    files.iter().find(|f| f.path.to_lowercase() == path.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_media_ignores_case_and_rejects_other_files() {
        assert!(is_media(Path::new(r"D:\Videos\Replay.MKV")));
        assert!(is_media(Path::new("clip.mp4")));
        assert!(is_media(Path::new(r"D:\Music\Song.FLAC")));
        assert!(is_audio(Path::new("song.mp3")));
        assert!(!is_audio(Path::new("clip.mp4")));
        assert!(!is_media(Path::new("notes.txt")));
        assert!(!is_media(Path::new("mp4")));
    }

    #[test]
    fn videos_lists_only_video_and_audio_files() {
        let dir = std::env::temp_dir().join(format!("radplayer-folder-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub.mp4")).unwrap();
        std::fs::write(dir.join("a.mp4"), b"1234").unwrap();
        std::fs::write(dir.join("b.txt"), b"x").unwrap();
        std::fs::write(dir.join("c.mp3"), b"x").unwrap();
        let files = videos(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let mut files = files.unwrap();
        files.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["a.mp4", "c.mp3"]);
        assert_eq!(files[0].name, "a.mp4");
        assert_eq!(files[0].size, 4);
        assert!(files[0].mtime > 0.0);
    }

    /// The installer registers every type the app opens, under the right ProgID, and its check
    /// (`cargo xtask installer`) looks for the same ones.
    #[test]
    fn the_installer_registers_these_types() {
        let read = |p: &str| std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(p)).unwrap();
        let iss = read("installer/radplayer.iss");
        let emits: Vec<&str> = iss.lines().filter(|l| l.starts_with("#emit Assoc(")).collect();
        let want: Vec<String> = VIDEO_EXTS
            .iter()
            .map(|e| format!("#emit Assoc(\"{e}\", PROGID)"))
            .chain(AUDIO_EXTS.iter().map(|e| format!("#emit Assoc(\"{e}\", AUDIO_PROGID)")))
            .collect();
        assert_eq!(emits, want);
        let xtask = read("xtask/src/installer.rs");
        let list = |name: &str, exts: &[&str]| {
            let quoted: Vec<String> = exts.iter().map(|e| format!("\"{e}\"")).collect();
            format!("const {name}: [&str; {}] = [{}];", exts.len(), quoted.join(", "))
        };
        // as rustfmt lays the lists out, on one line or several
        let flat = |s: &str| s.split_whitespace().collect::<String>();
        assert!(flat(&xtask).contains(&flat(&list("EXTS", VIDEO_EXTS))), "xtask's EXTS");
        assert!(flat(&xtask).contains(&flat(&list("AUDIO_EXTS", AUDIO_EXTS))), "xtask's AUDIO_EXTS");
    }

    #[test]
    fn find_ignores_case() {
        let files = [VideoFile { name: "A.mp4".into(), path: r"D:\V\A.mp4".into(), size: 0, mtime: 0.0 }];
        assert_eq!(find(&files, r"d:\v\a.MP4").map(|f| f.name.as_str()), Some("A.mp4"));
        assert!(find(&files, r"d:\v\b.mp4").is_none());
    }
}
