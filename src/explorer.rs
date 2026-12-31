//! Thumbnails of recordings in Explorer. The DLL Windows asks for them (`thumbs/`) starts RadPlayer with
//! `--thumbnail`, without a window, and hands it the recording: Windows doesn't say where that is. This makes its
//! picture, downloading what of the game it needs, and tells Explorer to ask again.

use crate::{e4d, picture, settings};
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_ABANDONED_0, WAIT_OBJECT_0};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, WaitForMultipleObjects};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, IShellWindows, IWebBrowser2, KF_FLAG_DEFAULT, PathCreateFromUrlW, SHCNE_UPDATEITEM, SHCNF_FLUSH, SHCNF_PATHW,
    SHChangeNotify, SHGetKnownFolderPath, ShellWindows,
};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR};

/// As large as Explorer shows them on most screens: it makes them smaller itself.
const SIZE: (u32, u32) = (512, 288);
/// How many are made at once. Each reads its own copy of what it needs of the game, about 110 MB.
const AT_ONCE: u32 = 4;
/// The largest recording that's read, and the most memory making a picture can take.
const MAX_BYTES: u64 = 128 << 20;
const MEMORY: usize = 3 << 30;
/// How long making a picture can take, downloads too, and how long to wait for others before that.
const LONGEST: Duration = Duration::from_mins(3);
const WAIT: Duration = Duration::from_mins(20);
/// How many pictures to keep. Explorer has its own copies too.
const KEEP: usize = 2000;

/// What the DLL said of a recording: the name for its picture, and the file's size, time and name.
#[derive(Debug, PartialEq)]
struct Asked {
    key: String,
    size: u64,
    time: u64,
    name: String,
}

impl Asked {
    fn parse(args: &[String]) -> Option<Self> {
        let [key, size, time, name] = args else { return None };
        let fine = key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit());
        // it goes after a folder
        let plain = Path::new(name).file_name().is_some_and(|n| n == name.as_str());
        (fine && plain).then_some(Self { key: key.clone(), size: size.parse().ok()?, time: time.parse().ok()?, name: name.clone() })
    }
}

fn dir() -> PathBuf {
    settings::dir().join("thumbs").join("explorer")
}

/// Makes the picture the DLL asked for with these arguments (after `--thumbnail`).
pub fn run(args: &[String]) {
    let Some(asked) = Asked::parse(args) else { return };
    // Explorer asks for each in a few sizes: one is enough
    let Some(_only) = only(&asked.key) else { return };
    let dir = dir();
    let (jpg, none, copy) =
        (dir.join(format!("{}.jpg", asked.key)), dir.join(format!("{}.none", asked.key)), dir.join(format!("{}.e4d", asked.key)));
    if jpg.exists() || std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    // all of it first: Explorer waits for that
    let mut all = vec![];
    let read = std::io::stdin().lock().take(MAX_BYTES + 1).read_to_end(&mut all);
    if read.is_err() || all.is_empty() || all.len() as u64 > MAX_BYTES {
        return;
    }
    limit();
    if !turn() {
        return;
    }
    // it's stopped if it hangs, and tried again some other time
    let (late, late_copy) = (none.clone(), copy.clone());
    std::thread::spawn(move || {
        std::thread::sleep(LONGEST);
        let _ = std::fs::write(late, "");
        let _ = std::fs::remove_file(late_copy);
        std::process::exit(1);
    });
    let made = std::fs::write(&copy, all).map_err(|e| e.to_string()).and_then(|()| {
        // SAFETY: plain call; the thread uses COM until the process ends.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        make(&copy, &jpg)
    });
    let _ = std::fs::remove_file(&copy);
    if made.is_ok() {
        let _ = std::fs::remove_file(none);
        for path in places(&asked) {
            tell(&path);
        }
    } else {
        // the DLL leaves it alone for a while
        let _ = std::fs::write(none, "");
    }
    tidy(&dir, KEEP);
}

/// Draws the recording as Up next does. One that lacks something isn't kept, as Explorer wouldn't ask again.
fn make(recording: &Path, jpg: &Path) -> Result<(), String> {
    let mut film = e4d::Filmed::small(&recording.to_string_lossy(), true, || true)?;
    let at = (film.duration() * 0.1).min(30.);
    let (p, whole) = film.sheet(&[at], SIZE, 1, &|| true)?;
    if !whole {
        return Err("Download failed".into());
    }
    let part = jpg.with_extension("part");
    let data = picture::jpeg(&p).map_err(|e| e.to_string())?;
    std::fs::write(&part, data).and_then(|()| std::fs::rename(&part, jpg)).map_err(|e| e.to_string())
}

/// Something held until the process ends, by this one alone. None if another has it.
fn only(key: &str) -> Option<HANDLE> {
    // SAFETY: a name that outlives the call; the handle is kept until the process ends.
    unsafe {
        let m = CreateMutexW(None, false, &HSTRING::from(format!("Local\\RadPlayer.thumbnail.{key}"))).ok()?;
        (GetLastError() != ERROR_ALREADY_EXISTS).then_some(m)
    }
}

/// Waits to be one of the few that work at once, which this process then is until it ends, however it ends.
fn turn() -> bool {
    // SAFETY: names that outlive the calls, and handles that are kept until the process ends.
    unsafe {
        let all: Vec<HANDLE> = (0..AT_ONCE)
            .filter_map(|i| CreateMutexW(None, false, &HSTRING::from(format!("Local\\RadPlayer.thumbnails.{i}"))).ok())
            .collect();
        let got = WaitForMultipleObjects(&all, false, WAIT.as_millis() as u32).0;
        // one that ended without giving its turn back counts too
        let is = |first: u32| (first..first + all.len() as u32).contains(&got);
        !all.is_empty() && (is(WAIT_OBJECT_0.0) || is(WAIT_ABANDONED_0.0))
    }
}

/// Keeps a bad recording from taking all memory, and Windows from saying anything if this crashes.
fn limit() {
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION { ProcessMemoryLimit: MEMORY, ..Default::default() };
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    // SAFETY: plain calls; the struct is of the size given, and the job's handle is kept until the process ends.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        if let Ok(job) = CreateJobObjectW(None, PCWSTR::null()) {
            let size = size_of_val(&info) as u32;
            let _ = SetInformationJobObject(job, JobObjectExtendedLimitInformation, std::ptr::from_ref(&info).cast(), size);
            let _ = AssignProcessToJobObject(job, GetCurrentProcess());
        }
    }
}

/// Where the recording can be: in the folders Explorer has open, and on the desktop. In any other (search
/// results, a file dialog) its picture shows the next time that's opened.
fn places(asked: &Asked) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = open_folders().into_iter().chain(desktop()).filter_map(|f| found(&f, asked)).collect();
    all.sort();
    all.dedup();
    all
}

/// The recording in a folder, if it's there.
fn found(folder: &Path, asked: &Asked) -> Option<PathBuf> {
    let path = folder.join(&asked.name);
    let m = std::fs::metadata(&path).ok()?;
    (m.len() == asked.size && m.last_write_time() == asked.time).then_some(path)
}

fn open_folders() -> Vec<PathBuf> {
    // SAFETY: COM is running on this thread, and the calls are on objects that live until the end.
    unsafe {
        let Ok(all) = CoCreateInstance::<_, IShellWindows>(&ShellWindows, None, CLSCTX_ALL) else { return vec![] };
        let one = |i: i32| {
            let url = all.Item(&i.into()).ok()?.cast::<IWebBrowser2>().ok()?.LocationURL().ok()?;
            folder_of(&String::from_utf16_lossy(&url))
        };
        (0..all.Count().unwrap_or(0)).filter_map(one).collect()
    }
}

/// The folder at an address like `file:///C:/My%20recordings`.
fn folder_of(url: &str) -> Option<PathBuf> {
    let mut path = vec![0u16; 32 << 10];
    let mut n = path.len() as u32;
    // SAFETY: the address outlives the call, and the path goes in a buffer of the length given.
    unsafe { PathCreateFromUrlW(&HSTRING::from(url), PWSTR(path.as_mut_ptr()), &raw mut n, 0).ok()? };
    path.get(..n as usize).map(|p| PathBuf::from(String::from_utf16_lossy(p)))
}

fn desktop() -> Option<PathBuf> {
    // SAFETY: Windows gives a string that's ours to free, and it isn't used after that.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).ok()?;
        let path = p.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(p.0.cast()));
        path
    }
}

/// Has Explorer ask for a file's thumbnail again.
fn tell(path: &Path) {
    let path = HSTRING::from(path);
    // SAFETY: the path outlives the call, which waits until Windows has passed it on.
    unsafe { SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW | SHCNF_FLUSH, Some(path.as_ptr().cast()), None) };
}

/// Deletes the oldest pictures past `most`, and what's left of any that weren't finished.
fn tidy(dir: &Path, most: usize) {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<_> = all.filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    all.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut n = 0;
    for (at, path) in all {
        let kept = path.extension().is_some_and(|x| x == "jpg");
        n += usize::from(kept);
        let old = at.elapsed().is_ok_and(|t| t > Duration::from_hours(24));
        if if kept { n > most } else { old } {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(size: u64, time: u64) -> Asked {
        Asked { key: "0123456789abcdef".into(), size, time, name: "a fight.e4d".into() }
    }

    #[test]
    fn only_a_plain_name_is_taken() {
        let of = |key: &str, name: &str| Asked::parse(&[key, "4", "5", name].map(String::from));
        assert_eq!(of("0123456789abcdef", "a fight.e4d"), Some(asked(4, 5)));
        assert_eq!(of(r"..\3456789abcdef", "a.e4d"), None);
        assert_eq!(of("0123456789abcdef", r"..\a.e4d"), None);
        assert_eq!(of("0123456789abcdef", ""), None);
        assert_eq!(Asked::parse(&[]), None);
    }

    #[test]
    fn the_recording_is_found_by_what_explorer_says_of_it() {
        let folder = std::env::temp_dir().join(format!("radplayer explorer {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a fight.e4d");
        std::fs::write(&path, "1234").unwrap();
        let time = std::fs::metadata(&path).unwrap().last_write_time();
        assert_eq!(found(&folder, &asked(4, time)), Some(path));
        assert_eq!(found(&folder, &asked(4, time + 1)), None, "another file of that name");
        assert_eq!(found(&folder, &asked(5, time)), None);
        let url = format!("file:///{}", folder.display()).replace('\\', "/").replace(' ', "%20");
        assert_eq!(folder_of(&url), Some(folder.clone()));
        assert_eq!(folder_of(""), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_oldest_pictures_go_first() {
        let folder = std::env::temp_dir().join(format!("radplayer-explorer-tidy-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, hours) in [("a.jpg", 1), ("b.jpg", 2), ("c.jpg", 3), ("d.none", 1), ("e.none", 30), ("f.e4d", 30)] {
            let f = std::fs::File::create(folder.join(name)).unwrap();
            f.set_modified(std::time::SystemTime::now() - Duration::from_hours(hours)).unwrap();
        }
        tidy(&folder, 2);
        let mut left: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(left, ["a.jpg", "b.jpg", "d.none"]);
    }
}
