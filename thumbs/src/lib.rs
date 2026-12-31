//! Thumbnails of recordings (.e4d) in Explorer: the DLL Windows asks for them. Windows runs it in a process
//! of its own (dllhost), not in Explorer.
//!
//! Explorer asks for one thumbnail at a time and waits for each, so nothing is drawn here. If the picture was
//! made before, it's given. If not, RadPlayer is started without a window to make it (`src/explorer.rs`), the
//! answer is that there's none, and RadPlayer tells Explorer to ask again once there is.

// it's the app's, which also writes pictures
#[allow(dead_code)]
#[path = "../../src/picture.rs"]
mod picture;

use std::cell::RefCell;
use std::ffi::{OsString, c_void};
use std::io::Write;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER, E_UNEXPECTED, HMODULE, S_FALSE};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, HBITMAP};
use windows::Win32::System::Com::{
    CoTaskMemFree, IClassFactory, IClassFactory_Impl, ISequentialStream, IStream, STATFLAG_DEFAULT, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithStream, IInitializeWithStream_Impl};
use windows::Win32::UI::Shell::{IThumbnailProvider, IThumbnailProvider_Impl, WTS_ALPHATYPE, WTS_E_FAILEDEXTRACTION, WTSAT_RGB};
use windows::core::{BOOL, GUID, HRESULT, IUnknown, Interface, PCWSTR, Ref, Result, implement};

/// What the installer registers this under.
const CLSID: GUID = GUID::from_u128(0x7c1f6a52_3d0e_4b7b_9a55_e2c48b16d9f3);
/// The largest recording RadPlayer reads.
const MAX_BYTES: u64 = 128 << 20;
/// How long a recording that no picture could be made of is left alone.
const REST: Duration = Duration::from_mins(10);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

/// The recording Explorer asks about: what it says of the file, and a name for its picture made from that.
struct Asked {
    name: String,
    size: u64,
    time: u64,
    key: String,
}

fn asked(s: &IStream) -> Result<Asked> {
    let mut st = STATSTG::default();
    // SAFETY: Stat fills in `st`; the name in it is ours to free, and isn't used after that.
    let name = unsafe {
        s.Stat(&raw mut st, STATFLAG_DEFAULT)?;
        let name = if st.pwcsName.is_null() { String::new() } else { String::from_utf16_lossy(st.pwcsName.as_wide()) };
        CoTaskMemFree(Some(st.pwcsName.0.cast()));
        name
    };
    let name = Path::new(&name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let time = u64::from(st.mtime.dwHighDateTime) << 32 | u64::from(st.mtime.dwLowDateTime);
    let all = format!("{name}|{}|{time}", st.cbSize);
    // FNV-1a, as for the app's own thumbnails: the same in every version
    let key = all.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    Ok(Asked { name, size: st.cbSize, time, key: format!("{key:016x}") })
}

/// Gives the recording's picture if it's in RadPlayer's folder, else has `make` make one, for next time.
/// Nothing is made before a recording was first opened in RadPlayer: only then may the game's files be downloaded.
fn picture(s: &IStream, folder: &Path, most: u32, make: impl FnOnce(&Asked, &IStream) -> Option<()>) -> Result<picture::Pixels> {
    let a = asked(s)?;
    let pictures = folder.join(r"thumbs\explorer");
    if let Ok(jpg) = std::fs::read(pictures.join(format!("{}.jpg", a.key))) {
        return picture::decode(&jpg, most);
    }
    let failed = std::fs::metadata(pictures.join(format!("{}.none", a.key))).and_then(|m| m.modified()).ok();
    let rests = failed.is_some_and(|t| t.elapsed().is_ok_and(|t| t < REST));
    if !rests && (1..=MAX_BYTES).contains(&a.size) && folder.join("game").is_dir() {
        let _ = make(&a, s);
    }
    Err(WTS_E_FAILEDEXTRACTION.into())
}

/// Starts RadPlayer to make the picture, and hands it the recording. It has read all of it before it does anything else.
fn start(a: &Asked, s: &IStream) -> Option<()> {
    let mut app = Command::new(own_folder()?.join("RadPlayer.exe"))
        .args(["--thumbnail", &a.key, &a.size.to_string(), &a.time.to_string(), &a.name])
        .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    copy(s, app.stdin.take()?)
}

/// The whole stream. Stops early if RadPlayer does, because it's making this picture already.
fn copy(s: &IStream, mut to: impl Write) -> Option<()> {
    let s: ISequentialStream = {
        // SAFETY: a COM call on a live stream.
        unsafe { s.Seek(0, STREAM_SEEK_SET, None).ok()? };
        s.cast().ok()?
    };
    let mut part = vec![0u8; 256 << 10];
    loop {
        let mut got = 0;
        // SAFETY: the stream writes at most the length it's told, and says how much it did.
        unsafe { s.Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&raw mut got)).ok().ok()? };
        if got == 0 {
            return Some(());
        }
        to.write_all(part.get(..got as usize)?).ok()?;
    }
}

/// The folder this DLL is in, which is RadPlayer's.
fn own_folder() -> Option<PathBuf> {
    let mut m = HMODULE::default();
    let mut path = vec![0u16; 32 << 10];
    // SAFETY: the address is in this DLL, which stays loaded as its code is running; the name goes in a buffer
    // of the length given.
    let n = unsafe {
        let how = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        GetModuleHandleExW(how, PCWSTR((DllCanUnloadNow as *const ()).cast()), &raw mut m).ok()?;
        GetModuleFileNameW(Some(m), &mut path) as usize
    };
    Some(PathBuf::from(OsString::from_wide(&path[..n])).parent()?.to_path_buf())
}

/// The picture as a bitmap for Windows, which frees it.
fn bitmap(p: &picture::Pixels) -> Result<HBITMAP> {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: p.w as i32,
        // from the top down
        biHeight: -(p.h as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: the bitmap has room for w * h pixels of 4 bytes, which is what there is.
    unsafe {
        let b = CreateDIBSection(None, &raw const info, DIB_RGB_COLORS, &raw mut bits, None, 0)?;
        std::ptr::copy_nonoverlapping(p.data.as_ptr(), bits.cast::<u8>(), p.data.len());
        Ok(b)
    }
}

/// The recording, between Windows giving it and asking for its thumbnail.
#[derive(Default)]
struct Held(RefCell<Option<IStream>>);

// SAFETY: the installer registers the provider for COM's `Apartment` threads and it isn't agile, so COM makes,
// calls and releases it on one thread; another gets at it through that one.
unsafe impl Send for Held {}
// SAFETY: as above.
unsafe impl Sync for Held {}

#[implement(IThumbnailProvider, IInitializeWithStream, Agile = false)]
#[derive(Default)]
struct Provider(Held);

impl IInitializeWithStream_Impl for Provider_Impl {
    fn Initialize(&self, stream: Ref<IStream>, _mode: u32) -> Result<()> {
        *self.0.0.borrow_mut() = Some(stream.ok()?.clone());
        Ok(())
    }
}

impl IThumbnailProvider_Impl for Provider_Impl {
    fn GetThumbnail(&self, most: u32, out: *mut HBITMAP, alpha: *mut WTS_ALPHATYPE) -> Result<()> {
        let s = self.0.0.borrow_mut().take().ok_or(E_UNEXPECTED)?;
        let data = std::env::var_os("LOCALAPPDATA").ok_or(E_UNEXPECTED)?;
        let b = bitmap(&picture(&s, &Path::new(&data).join("RadPlayer"), most.max(1), start)?)?;
        // SAFETY: Windows gives places for both.
        unsafe {
            out.write(b);
            alpha.write(WTSAT_RGB);
        }
        Ok(())
    }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let p: IUnknown = Provider::default().into();
        // SAFETY: COM gives an interface to ask for and a place for it.
        unsafe { p.query(iid, out).ok() }
    }

    fn LockServer(&self, _lock: BOOL) -> Result<()> {
        Ok(())
    }
}

/// How Windows gets at the thumbnails.
///
/// # Safety
/// The pointers are COM's: two ids to read, and a place for an interface.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(class: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if class.is_null() || iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: none of them is null, and the caller says what they are.
    unsafe {
        out.write(std::ptr::null_mut());
        if class.read() != CLSID {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let f: IUnknown = Factory.into();
        f.query(iid, out)
    }
}

/// It stays loaded until its process ends, which is a few seconds after the last thumbnail.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, STGM_READ};
    use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;
    use windows::core::HSTRING;

    fn stream(path: &Path) -> IStream {
        // SAFETY: plain calls with a path that outlives them.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            SHCreateStreamOnFileEx(&HSTRING::from(path), STGM_READ.0, 0, false, None).unwrap()
        }
    }

    #[test]
    fn a_picture_is_asked_for_once_and_then_given() {
        let folder = std::env::temp_dir().join(format!("radplayer-explorer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let pictures = folder.join(r"thumbs\explorer");
        std::fs::create_dir_all(&pictures).unwrap();
        let file = folder.join("a fight.e4d");
        std::fs::write(&file, vec![7; 300_000]).unwrap();
        let s = stream(&file);
        assert!(picture(&s, &folder, 96, |_, _| panic!("no recording was opened yet")).is_err());

        std::fs::create_dir(folder.join("game")).unwrap();
        let mut got = vec![];
        let made = picture(&s, &folder, 96, |a, s| {
            assert_eq!((a.name.as_str(), a.size), ("a fight.e4d", 300_000));
            assert!(a.time > 0 && a.key.len() == 16);
            copy(s, &mut got)
        });
        assert!(made.is_err() && got == vec![7; 300_000]);

        let empty = folder.join("empty.e4d");
        std::fs::write(&empty, "").unwrap();
        assert!(picture(&stream(&empty), &folder, 96, |_, _| panic!("there's nothing in it")).is_err());

        let key = asked(&s).unwrap().key;
        std::fs::write(pictures.join(format!("{key}.none")), "").unwrap();
        assert!(picture(&s, &folder, 96, |_, _| panic!("it was just tried")).is_err());

        let p = picture::Pixels { w: 512, h: 288, data: [10, 20, 200, 255].repeat(512 * 288) };
        std::fs::write(pictures.join(format!("{key}.jpg")), picture::jpeg(&p).unwrap()).unwrap();
        let p = picture(&s, &folder, 96, |_, _| panic!("it's there")).unwrap();
        assert_eq!((p.w, p.h), (96, 54));
        let b = bitmap(&p).unwrap();
        let mut is = BITMAP::default();
        // SAFETY: a bitmap made here, asked about in a struct of the size given, and freed once.
        unsafe {
            assert!(GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some((&raw mut is).cast())) > 0);
            let _ = DeleteObject(b.into());
        }
        assert_eq!((is.bmWidth, is.bmHeight, is.bmBitsPixel), (96, 54, 32));
        drop(s);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn windows_gets_the_provider_by_its_id() {
        let mut f: *mut c_void = std::ptr::null_mut();
        // SAFETY: ids to read and places for what's asked for, as COM does it.
        unsafe {
            assert_eq!(DllGetClassObject(&GUID::zeroed(), &IClassFactory::IID, &raw mut f), CLASS_E_CLASSNOTAVAILABLE);
            DllGetClassObject(&CLSID, &IClassFactory::IID, &raw mut f).ok().unwrap();
            let f = IClassFactory::from_raw(f);
            let p: IInitializeWithStream = f.CreateInstance(None).unwrap();
            assert!(p.cast::<IThumbnailProvider>().is_ok());
        }
    }

    /// The installer registers this DLL's id.
    #[test]
    fn the_installer_has_the_id() {
        let iss = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../installer/radplayer.iss")).unwrap();
        // as it writes a {
        assert!(iss.contains(&format!("#define THUMBS_ID \"{{{{{CLSID:?}}}\"")), "{CLSID:?}");
    }
}
