//! Keeps other programs' overlays out of RadPlayer: NVIDIA's, Steam's, Discord's and so on. They work by
//! getting a DLL of theirs into the app, which then draws over every frame. The names are in `BLOCKED`.
//!
//! Windows tells the app about each DLL after mapping it and before running any of its code. For one on
//! the list, the start of its entry point is replaced (in this process's copy, not the file) with
//! "return FALSE", which is how a DLL says it can't start: Windows unloads it, and whoever asked for it
//! gets an error, as on a PC without that overlay. If Windows ever stops telling, nothing is blocked and
//! nothing else changes.
//!
//! A program that records with one of these (NVIDIA's Instant Replay of one app, Medal) can't record
//! RadPlayer's window that way; recording the desktop still works. OBS isn't on the list, since it only
//! gets in when someone picks RadPlayer to capture.
//!
//! The overlays' names can change with their updates: `.github/workflows/overlays.yml` checks every day.

use std::ffi::c_void;
use std::sync::OnceLock;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{s, w};

/// The overlays' DLLs, in lower case.
const BLOCKED: [&str; 10] = [
    "nvspcap64.dll",             // NVIDIA App: loaded by the graphics driver
    "amdihk64.dll",              // AMD Software: loaded by the graphics driver
    "gameoverlayrenderer64.dll", // Steam
    "discordhook64.dll",         // Discord's older overlay; its new one is a window of its own
    "owclient.dll",              // Overwolf
    "ow-graphics-hook64.dll",    // Overwolf
    "eosovh-win64-shipping.dll", // Epic Games
    "igo64.dll",                 // EA app
    "uplay_overlay64.dll",       // Ubisoft Connect
    "medal-hook64.dll",          // Medal
];

/// `xor eax, eax; ret`: an entry point that returns FALSE.
const REFUSE: [u8; 3] = [0x31, 0xc0, 0xc3];

const LOADED: u32 = 1;
const PAGE_READWRITE: u32 = 4;

#[repr(C)]
struct UnicodeString {
    /// in bytes
    len: u16,
    max: u16,
    text: *const u16,
}

/// What Windows passes for a loaded DLL (`LDR_DLL_LOADED_NOTIFICATION_DATA`).
#[repr(C)]
struct Loaded {
    flags: u32,
    path: *const UnicodeString,
    name: *const UnicodeString,
    base: *mut u8,
    size: u32,
}

type Notify = unsafe extern "system" fn(u32, *const Loaded, *mut c_void);
type Register = unsafe extern "system" fn(u32, Notify, *const c_void, *mut *mut c_void) -> i32;
type Protect = unsafe extern "system" fn(*mut c_void, *mut *mut c_void, *mut usize, u32, *mut u32) -> i32;

/// `NtProtectVirtualMemory`, found before it's needed: `on_load` may only call into ntdll.
static PROTECT: OnceLock<Protect> = OnceLock::new();

/// Starts blocking, for as long as the app runs. False if this Windows can't.
pub fn block() -> bool {
    if !cfg!(target_arch = "x86_64") {
        return false;
    }
    // SAFETY: ntdll is in every process and never unloaded. The two functions have these signatures
    // (Microsoft documents both), and `on_load` is there as long as the process.
    unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else { return false };
        let (Some(register), Some(protect)) =
            (GetProcAddress(ntdll, s!("LdrRegisterDllNotification")), GetProcAddress(ntdll, s!("NtProtectVirtualMemory")))
        else {
            return false;
        };
        let register = std::mem::transmute::<unsafe extern "system" fn() -> isize, Register>(register);
        if PROTECT.set(std::mem::transmute::<unsafe extern "system" fn() -> isize, Protect>(protect)).is_err() {
            return true; // already blocking
        }
        let mut cookie = std::ptr::null_mut();
        register(0, on_load, std::ptr::null(), &raw mut cookie) == 0
    }
}

/// Windows calls this with the loader's lock held, so it doesn't allocate, wait or load anything.
unsafe extern "system" fn on_load(reason: u32, dll: *const Loaded, _: *mut c_void) {
    if reason != LOADED {
        return;
    }
    // SAFETY: for LOADED, Windows passes a `Loaded` with a counted name, valid during the call.
    let (name, base, size) = unsafe {
        let (d, n) = (&*dll, &*(*dll).name);
        if n.text.is_null() {
            return;
        }
        (std::slice::from_raw_parts(n.text, usize::from(n.len) / 2), d.base, d.size as usize)
    };
    if is_blocked(name) {
        // SAFETY: Windows has just mapped the DLL there, and none of its code has run.
        unsafe { refuse(base, size) };
    }
}

fn is_blocked(name: &[u16]) -> bool {
    let same = |b: &str| {
        name.len() == b.len() && name.iter().zip(b.bytes()).all(|(&c, b)| u8::try_from(c).is_ok_and(|c| c.to_ascii_lowercase() == b))
    };
    BLOCKED.iter().any(|b| same(b))
}

/// Makes the DLL's entry point return FALSE.
///
/// # Safety
/// `base` is a DLL of `size` bytes that Windows has mapped and not started yet.
unsafe fn refuse(base: *mut u8, size: usize) {
    let Some(protect) = PROTECT.get() else { return };
    // SAFETY: the headers of a DLL Windows accepted are whole: the PE header's offset is at 0x3c, and
    // the entry point's 40 bytes into that header.
    let entry = unsafe {
        let pe = base.add(0x3c).cast::<u32>().read_unaligned() as usize;
        base.add(pe + 40).cast::<u32>().read_unaligned() as usize
    };
    if entry == 0 || entry + REFUSE.len() > size {
        return;
    }
    // SAFETY: the bytes are inside the DLL, and nothing runs or reads them while they're writable.
    // Writing gives this process its own copy of the page.
    unsafe {
        let at = base.add(entry);
        let change = |to: u32| {
            let (mut page, mut len, mut old) = (at.cast::<c_void>(), REFUSE.len(), 0);
            // -1 is this process
            (protect(std::ptr::without_provenance_mut(usize::MAX), &raw mut page, &raw mut len, to, &raw mut old) == 0).then_some(old)
        };
        if let Some(old) = change(PAGE_READWRITE) {
            at.copy_from_nonoverlapping(REFUSE.as_ptr(), REFUSE.len());
            change(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use windows::Win32::Foundation::{ERROR_DLL_INIT_FAILED, FreeLibrary};
    use windows::Win32::System::LibraryLoader::LoadLibraryW;
    use windows::core::HSTRING;

    /// Loads a DLL and lets it go again.
    fn load(dll: &Path) -> windows::core::Result<()> {
        // SAFETY: a DLL file; the handle is only used to free it.
        unsafe { LoadLibraryW(&HSTRING::from(dll)).and_then(|h| FreeLibrary(h)) }
    }

    #[test]
    fn only_the_listed_names_are_blocked() {
        let blocked = |n: &str| is_blocked(&n.encode_utf16().collect::<Vec<_>>());
        assert!(blocked("nvspcap64.dll") && blocked("GameOverlayRenderer64.dll") && blocked("DiscordHook64.DLL"));
        assert!(!blocked("nvwgf2umx.dll") && !blocked("graphics-hook64.dll") && !blocked("nvspcap64.dll2") && !blocked(""));
        assert!(BLOCKED.iter().all(|b| *b == b.to_ascii_lowercase()));
    }

    /// One of Windows' own DLLs, under each overlay's name and under another one.
    #[test]
    fn windows_refuses_the_blocked_dlls_and_loads_others() {
        assert!(block());
        let dir = std::env::temp_dir().join(format!("radplayer-overlays-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let real = Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\version.dll");
        let copy = |name: &str| {
            let to = dir.join(name);
            std::fs::copy(&real, &to).unwrap();
            load(&to)
        };
        let refused = BLOCKED.map(|b| copy(b).err().map(|e| e.code()));
        let other = copy("another.dll");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(refused, [Some(ERROR_DLL_INIT_FAILED.to_hresult()); BLOCKED.len()]);
        other.unwrap();
    }

    /// The overlays' real DLLs, as they are today: `overlays.yml` downloads them. Every DLL in the folder
    /// has to be one that's blocked, and refused.
    #[test]
    #[ignore = "needs the overlays' DLLs in RADPLAYER_OVERLAY_DLLS"]
    fn overlay_dlls_are_refused() {
        assert!(block());
        let dir = std::env::var("RADPLAYER_OVERLAY_DLLS").expect("set RADPLAYER_OVERLAY_DLLS to a folder of DLLs");
        let mut n = 0;
        for f in std::fs::read_dir(dir).unwrap() {
            let f = f.unwrap().path();
            let code = load(&f).err().map(|e| e.code());
            assert_eq!(code, Some(ERROR_DLL_INIT_FAILED.to_hresult()), "{}", f.display());
            n += 1;
        }
        assert!(n > 0, "no DLLs");
    }
}
