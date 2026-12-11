//! The Windows calls the tasks need, as safe functions: windows, the screen's pixels, processes and
//! the registry.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, HWND, LPARAM, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_ANY, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// ---------- windows and the screen ----------

/// A window's place on the screen: left, top, right, bottom.
pub type Rect = (i32, i32, i32, i32);

/// The process's biggest visible window.
pub fn main_window(pid: u32) -> Option<(HWND, Rect)> {
    struct Find {
        pid: u32,
        best: Option<(HWND, Rect)>,
        area: i64,
    }
    unsafe extern "system" fn each(h: HWND, p: LPARAM) -> BOOL {
        // SAFETY: `p` is the `Find` main_window passes to EnumWindows, alive until it returns, and
        // EnumWindows calls this on main_window's thread only
        let f = unsafe { &mut *(p.0 as *mut Find) };
        let mut wp = 0;
        let mut r = RECT::default();
        // SAFETY: `h` is a window EnumWindows found; the out pointers are to locals
        let visible = unsafe { GetWindowThreadProcessId(h, Some(&raw mut wp)) != 0 && wp == f.pid && IsWindowVisible(h).as_bool() };
        // SAFETY: as above
        if visible && unsafe { GetWindowRect(h, &raw mut r) }.is_ok() {
            let a = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
            if a > f.area {
                f.area = a;
                f.best = Some((h, (r.left, r.top, r.right, r.bottom)));
            }
        }
        true.into()
    }
    let mut f = Find { pid, best: None, area: 0 };
    // SAFETY: `each` matches WNDENUMPROC, and `f` outlives the call, which runs the callbacks before returning
    let _ = unsafe { EnumWindows(Some(each), LPARAM((&raw mut f) as isize)) };
    f.best
}

/// Asks a window to close, as clicking its X does.
pub fn close(h: HWND) {
    // SAFETY: posting to a window that has gone fails harmlessly
    let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

/// The colour of a pixel on the screen, as (red, green, blue).
pub fn pixel(x: i32, y: i32) -> (u8, u8, u8) {
    // SAFETY: the screen's DC is released before returning; GetPixel on it only reads
    let c = unsafe {
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y);
        ReleaseDC(None, dc);
        c.0
    };
    (c as u8, (c >> 8) as u8, (c >> 16) as u8)
}

// ---------- processes ----------

/// A running process, kept open so its exit can be seen even after its id is reused.
pub struct Process {
    pub id: u32,
    handle: HANDLE,
}

impl Process {
    pub fn exited(&self) -> bool {
        // SAFETY: `handle` is open with SYNCHRONIZE until drop
        unsafe { WaitForSingleObject(self.handle, 0) == WAIT_OBJECT_0 }
    }

    pub fn kill(&self) {
        // SAFETY: as above, with PROCESS_TERMINATE; a process that has exited fails harmlessly
        let _ = unsafe { TerminateProcess(self.handle, 1) };
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: closed once, here
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

/// The running processes started from this exe.
pub fn processes(exe: &Path) -> Vec<Process> {
    let mut found = Vec::new();
    // SAFETY: the snapshot is closed before returning; `e` is the size Process32FirstW/NextW expect
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &raw mut e).is_ok();
        while more {
            let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE;
            if let Ok(h) = OpenProcess(access, false, e.th32ProcessID) {
                let p = Process { id: e.th32ProcessID, handle: h };
                if image(h).is_some_and(|i| same_file(&i, exe)) {
                    found.push(p);
                }
            }
            more = Process32NextW(snap, &raw mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    found
}

fn image(h: HANDLE) -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    let mut n = buf.len() as u32;
    // SAFETY: `n` is the buffer's length in characters, and is set to what was written
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &raw mut n) }.is_ok();
    ok.then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])))
}

fn same_file(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

// ---------- the registry (the current user's) ----------

/// A text value; `None` for the key's default value.
pub fn reg_text(key: &str, name: Option<&str>) -> Option<String> {
    let (k, n) = (wide(key), name.map(wide));
    let np = n.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
    let mut buf = [0u16; 2048];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: the strings are null-terminated, and `bytes` is the buffer's size in bytes, set to what was written
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            np,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            Some(&raw mut bytes),
        )
    };
    (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..(bytes as usize / 2).saturating_sub(1)]))
}

/// Whether a value of any type is there.
pub fn reg_has(key: &str, name: &str) -> bool {
    let (k, n) = (wide(key), wide(name));
    let mut bytes = 0;
    // SAFETY: the strings are null-terminated; with no buffer it only reports the size
    let r =
        unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_ANY, None, None, Some(&raw mut bytes)) };
    r == ERROR_SUCCESS
}

fn open(key: &str) -> Option<HKEY> {
    let k = wide(key);
    let mut h = HKEY::default();
    // SAFETY: the string is null-terminated and `h` a local
    (unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), None, KEY_READ, &raw mut h) } == ERROR_SUCCESS).then_some(h)
}

pub fn reg_key(key: &str) -> bool {
    open(key)
        .map(|h| {
            // SAFETY: opened just above
            unsafe { RegCloseKey(h) }
        })
        .is_some()
}

/// The names of a key's subkeys.
pub fn reg_subkeys(key: &str) -> Vec<String> {
    let Some(h) = open(key) else { return Vec::new() };
    let mut names = Vec::new();
    for i in 0.. {
        let mut buf = [0u16; 256];
        let mut n = buf.len() as u32;
        // SAFETY: `h` is open, and `n` is the buffer's length in characters, set to what was written
        let r = unsafe { RegEnumKeyExW(h, i, Some(PWSTR(buf.as_mut_ptr())), &raw mut n, None, None, None, None) };
        if r != ERROR_SUCCESS {
            break;
        }
        names.push(String::from_utf16_lossy(&buf[..n as usize]));
    }
    // SAFETY: opened above, closed once
    let _ = unsafe { RegCloseKey(h) };
    names
}
