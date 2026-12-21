//! Files and pictures in and out of the window: dragging the finished clip out, files dropped on the
//! window, the clipboard, and the open and save dialogs. Each runs on the window's thread, from
//! `window::request` or from Windows' drag and drop calls.

use crate::folder::{AUDIO_EXTS, VIDEO_EXTS};
use crate::picture::{Pixels, png};
use crate::window::{TIMER, with_app};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, Ref, Result, implement, w};

type Error = windows::core::Error;

/// Drags a file out of the window as a copy, the way Explorer does: the shell's own description of
/// the file, so folders, the desktop and other apps take it as they take a file from Explorer, with
/// `still` under the pointer. Returns when it's dropped or cancelled, with the video still playing.
pub fn drag_out(hwnd: HWND, path: &str, still: Option<&Pixels>) -> Result<()> {
    // SAFETY: shell and OLE calls on objects made here, on the window's thread.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
        if let Some(p) = still {
            let helper: Result<IDragSourceHelper> = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER);
            if let (Ok(helper), Some(bmp)) = (helper, bitmap(p)) {
                let img = SHDRAGIMAGE {
                    sizeDragImage: SIZE { cx: p.w as i32, cy: p.h as i32 },
                    ptOffset: POINT { x: p.w as i32 / 2, y: p.h as i32 / 2 },
                    hbmpDragImage: bmp,
                    crColorKey: COLORREF(0xffff_ffff),
                };
                // the helper owns the bitmap from here; without a picture the drag still works
                if helper.InitializeFromBitmap(&raw const img, &data).is_err() {
                    let _ = DeleteObject(bmp.into());
                }
            }
        }
        SetTimer(Some(hwnd), TIMER, 8, None);
        DRAGGING_OUT.store(true, Ordering::Relaxed);
        let mut effect = DROPEFFECT_NONE;
        let r = DoDragDrop(&data, &IDropSource::from(DragSource), DROPEFFECT_COPY, &raw mut effect);
        DRAGGING_OUT.store(false, Ordering::Relaxed);
        let _ = KillTimer(Some(hwnd), TIMER);
        r.ok()
    }
}

/// Set while the finished clip is dragged out, so the window doesn't take it back: dropped there, it
/// would open the clip and close the panel showing it.
static DRAGGING_OUT: AtomicBool = AtomicBool::new(false);

/// A top-down 32-bit bitmap of `p`, for the drag picture.
fn bitmap(p: &Pixels) -> Option<HBITMAP> {
    if p.data.len() != p.w as usize * p.h as usize * 4 {
        return None;
    }
    // SAFETY: bits points to the new bitmap's memory, p.w × p.h × 4 bytes, checked above to be p.data's
    // length.
    unsafe {
        let bi = crate::first::bitmap_info((p.w, p.h));
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(None, &raw const bi, DIB_RGB_COLORS, &raw mut bits, None, 0).ok()?;
        std::ptr::copy_nonoverlapping(p.data.as_ptr(), bits.cast::<u8>(), p.data.len());
        Some(bmp)
    }
}

#[implement(IDropSource)]
struct DragSource;

impl IDropSource_Impl for DragSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> windows::core::HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            windows::core::HRESULT(0)
        }
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> windows::core::HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Shows a file dialog, with the video still playing behind it.
fn ask(hwnd: HWND, d: &IFileDialog) -> Option<String> {
    // SAFETY: COM calls on the caller's dialog; the path it returns is freed here.
    unsafe {
        SetTimer(Some(hwnd), TIMER, 8, None);
        let r = d.Show(Some(hwnd)).and_then(|()| d.GetResult()).and_then(|i| i.GetDisplayName(SIGDN_FILESYSPATH));
        let _ = KillTimer(Some(hwnd), TIMER);
        let p = r.ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

/// A dialog's file type filter: "*.mp4;*.mkv".
fn spec(exts: &[&str]) -> HSTRING {
    HSTRING::from(exts.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";"))
}

pub fn pick(hwnd: HWND, folder: bool) -> Option<String> {
    // SAFETY: COM calls on a dialog made here.
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = d.SetTitle(if folder { w!("Open a folder") } else { w!("Open a video or audio file") });
        let o = d.GetOptions().ok()?;
        if folder {
            d.SetOptions(o | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        } else {
            let (both, video, audio) = (spec(&[VIDEO_EXTS, AUDIO_EXTS].concat()), spec(VIDEO_EXTS), spec(AUDIO_EXTS));
            let f = [
                COMDLG_FILTERSPEC { pszName: w!("Videos and audio"), pszSpec: PCWSTR(both.as_ptr()) },
                COMDLG_FILTERSPEC { pszName: w!("Videos"), pszSpec: PCWSTR(video.as_ptr()) },
                COMDLG_FILTERSPEC { pszName: w!("Audio"), pszSpec: PCWSTR(audio.as_ptr()) },
                COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
            ];
            d.SetOptions(o | FOS_FORCEFILESYSTEM).ok()?;
            d.SetFileTypes(&f).ok()?;
        }
        ask(hwnd, &d)
    }
}

pub fn save(hwnd: HWND, title: PCWSTR, to: &str, kind: (PCWSTR, PCWSTR, PCWSTR)) -> Option<String> {
    // SAFETY: COM calls on a dialog made here; the filter strings are static.
    unsafe {
        use crate::logic::format::{base_of, dir_of};
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = d.SetTitle(title);
        let _ = d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: kind.0, pszSpec: kind.1 }]);
        let _ = d.SetDefaultExtension(kind.2);
        let _ = d.SetFileName(&HSTRING::from(base_of(to)));
        if let Ok(f) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir_of(to)), None) {
            let _ = d.SetFolder(&f);
        }
        ask(hwnd, &d)
    }
}

/// Replaces what's on the clipboard.
pub fn clipboard(hwnd: HWND, items: &[(u32, Vec<u8>)]) -> Result<()> {
    // SAFETY: each memory block is locked while it's filled, within its size, then handed to the clipboard.
    unsafe {
        // another program may have it open for a moment
        let mut open = OpenClipboard(Some(hwnd));
        for _ in 0..10 {
            if open.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            open = OpenClipboard(Some(hwnd));
        }
        open?;
        let put = || -> Result<()> {
            EmptyClipboard()?;
            for (format, data) in items {
                let m = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
                let p = GlobalLock(m);
                if p.is_null() {
                    return Err(Error::from_thread());
                }
                std::ptr::copy_nonoverlapping(data.as_ptr(), p.cast(), data.len());
                let _ = GlobalUnlock(m);
                SetClipboardData(*format, Some(HANDLE(m.0)))?;
            }
            Ok(())
        };
        let r = put();
        let _ = CloseClipboard();
        r
    }
}

/// A picture as PNG (what browsers and chat apps take) and as a bitmap (everything else).
pub fn copy_picture(hwnd: HWND, p: &Pixels) -> Result<()> {
    // SAFETY: reads only within the pixels' own length.
    unsafe {
        let h = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: p.w as i32,
            biHeight: p.h as i32,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let mut dib = std::slice::from_raw_parts((&raw const h).cast::<u8>(), size_of::<BITMAPINFOHEADER>()).to_vec();
        for row in p.data.chunks_exact((p.w * 4) as usize).rev() {
            dib.extend_from_slice(row);
        }
        clipboard(hwnd, &[(RegisterClipboardFormatW(w!("PNG")), png(p)?), (CF_DIB.0.into(), dib)])
    }
}

/// The file itself, so it pastes into chat apps and Explorer.
pub fn copy_file(hwnd: HWND, path: &str) -> Result<()> {
    // SAFETY: clipboard calls, as in clipboard().
    unsafe {
        let h = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, pt: POINT::default(), fNC: false.into(), fWide: true.into() };
        let mut d = std::slice::from_raw_parts((&raw const h).cast::<u8>(), size_of::<DROPFILES>()).to_vec();
        d.extend(path.encode_utf16().chain([0, 0]).flat_map(u16::to_le_bytes));
        clipboard(hwnd, &[(CF_HDROP.0.into(), d)])
    }
}

pub fn clipboard_text(hwnd: HWND) -> Option<String> {
    // SAFETY: the clipboard's text is read while locked, up to its terminating zero.
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let s = GetClipboardData(CF_UNICODETEXT.0.into()).ok().and_then(|h| {
            let m = HGLOBAL(h.0);
            let p = GlobalLock(m).cast::<u16>();
            let s = (!p.is_null()).then(|| PWSTR(p).to_string().ok()).flatten();
            let _ = GlobalUnlock(m);
            s
        });
        let _ = CloseClipboard();
        s
    }
}

/// Files dragged onto the window.
#[implement(IDropTarget)]
pub struct Drop;

fn dropped(d: Ref<IDataObject>) -> Option<String> {
    // SAFETY: the data object comes from Windows; its file list is read within the length it gives and released.
    unsafe {
        let f = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let mut m = d.as_ref()?.GetData(&raw const f).ok()?;
        let h = HDROP(m.u.hGlobal.0);
        let mut b = vec![0u16; DragQueryFileW(h, 0, None) as usize + 1];
        let n = DragQueryFileW(h, 0, Some(&mut b)) as usize;
        ReleaseStgMedium(&raw mut m);
        (n > 0).then(|| String::from_utf16_lossy(&b[..n]))
    }
}

fn hover(on: bool) {
    with_app(|a| (a.win.drop, a.dirty) = (on, true));
}

impl IDropTarget_Impl for Drop_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: Windows passes a live data object and effect.
        unsafe {
            let ok = !DRAGGING_OUT.load(Ordering::Relaxed) && dropped(d).is_some();
            hover(ok);
            *e = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        let on = with_app(|a| a.win.drop).unwrap_or(false);
        // SAFETY: as above.
        unsafe { *e = if on { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        hover(false);
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        hover(false);
        // SAFETY: as above.
        unsafe {
            if DRAGGING_OUT.load(Ordering::Relaxed) {
                *e = DROPEFFECT_NONE;
                return Ok(());
            }
            *e = DROPEFFECT_COPY;
            if let Some(p) = dropped(d) {
                with_app(|a| a.open_path(&p));
            }
        }
        Ok(())
    }
}
