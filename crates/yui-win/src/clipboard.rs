//! Long text goes through the clipboard (design 6.2), and the clipboard is
//! put back afterwards. Every format held in global memory is copied out
//! and restored, which covers text, rich text, HTML and browsers' private
//! formats. A clipboard holding a GDI object that cannot be rebuilt from
//! another format (a bare bitmap, a metafile) is not borrowed: the caller
//! must then find another way to enter the text.

use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::core::w;

use crate::input;

const CF_BITMAP: u32 = 2;
const CF_METAFILEPICT: u32 = 3;
const CF_PALETTE: u32 = 9;
const CF_ENHMETAFILE: u32 = 14;
const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;
const CF_OWNERDISPLAY: u32 = 0x80;
const CF_DSPBITMAP: u32 = 0x82;
const CF_DSPMETAFILEPICT: u32 = 0x83;
const CF_DSPENHMETAFILE: u32 = 0x8E;
const CF_UNICODETEXT: u32 = 13;
/// Clipboard contents larger than this are not borrowed.
const MAX_BACKUP_BYTES: usize = 64 << 20;

struct Open;

impl Open {
    fn new() -> Result<Open, String> {
        for _ in 0..10 {
            // SAFETY: opening for this thread; closed in Drop.
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Open);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err("clipboard đang bị app khác giữ".into())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: we opened it.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// A copy of what was on the clipboard: (format, bytes) for each format.
type Backup = Vec<(u32, Vec<u8>)>;

/// Formats whose handle is not global memory.
fn is_gdi(f: u32) -> bool {
    matches!(
        f,
        CF_BITMAP
            | CF_METAFILEPICT
            | CF_PALETTE
            | CF_ENHMETAFILE
            | CF_OWNERDISPLAY
            | CF_DSPBITMAP
            | CF_DSPMETAFILEPICT
            | CF_DSPENHMETAFILE
    ) || (0x200..=0x3FF).contains(&f)
}

/// Copy every format on the clipboard. Err when something on it could not
/// be put back.
fn backup(_open: &Open) -> Result<Backup, String> {
    let mut formats = Vec::new();
    let mut f = 0u32;
    loop {
        // SAFETY: the clipboard is open on this thread.
        f = unsafe { EnumClipboardFormats(f) };
        if f == 0 {
            break;
        }
        formats.push(f);
    }
    let has_dib = formats.iter().any(|f| *f == CF_DIB || *f == CF_DIBV5);
    let mut out = Vec::new();
    let mut total = 0usize;
    for f in formats {
        if is_gdi(f) {
            // A bitmap is rebuilt by Windows from the DIB we keep.
            if f == CF_BITMAP && has_dib || f == CF_PALETTE && has_dib {
                continue;
            }
            return Err("clipboard đang chứa hình hoặc dữ liệu không sao lưu được".into());
        }
        // SAFETY: reading a global-memory format while the clipboard is open.
        unsafe {
            let Ok(h) = GetClipboardData(f) else { continue };
            let g = HGLOBAL(h.0);
            let n = GlobalSize(g);
            let p = GlobalLock(g) as *const u8;
            if p.is_null() {
                continue;
            }
            total += n;
            if total > MAX_BACKUP_BYTES {
                let _ = GlobalUnlock(g);
                return Err("clipboard đang chứa dữ liệu quá lớn".into());
            }
            let bytes = std::slice::from_raw_parts(p, n).to_vec();
            let _ = GlobalUnlock(g);
            out.push((f, bytes));
        }
    }
    Ok(out)
}

fn put(format: u32, bytes: &[u8]) -> Result<(), String> {
    // SAFETY: the clipboard is open on this thread; the memory handed to
    // SetClipboardData belongs to the system afterwards.
    unsafe {
        let g = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)).map_err(|e| format!("clipboard: {e}"))?;
        let p = GlobalLock(g) as *mut u8;
        if p.is_null() {
            return Err("clipboard: không ghi được".into());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(g);
        SetClipboardData(format, Some(HANDLE(g.0))).map_err(|e| format!("clipboard: {e}"))?;
    }
    Ok(())
}

fn restore(_open: &Open, old: &Backup) {
    // SAFETY: the clipboard is open on this thread.
    unsafe {
        let _ = EmptyClipboard();
    }
    for (f, bytes) in old {
        let _ = put(*f, bytes);
    }
}

fn write_text(_open: &Open, text: &str) -> Result<(), String> {
    // SAFETY: the clipboard is open on this thread.
    unsafe { EmptyClipboard() }.map_err(|e| format!("clipboard: {e}"))?;
    let units: Vec<u8> = text
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    put(CF_UNICODETEXT, &units)?;
    // Keep Yui's text out of the clipboard history and cloud clipboard.
    // SAFETY: registering a well-known format name.
    let skip = unsafe { RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")) };
    if skip != 0 {
        let _ = put(skip, &[0]);
    }
    Ok(())
}

/// Paste `text` with Ctrl+V into the focused window, then restore the
/// clipboard. `Ok(false)`: the clipboard could not be borrowed and nothing
/// was pasted.
pub fn paste(text: &str) -> Result<bool, String> {
    let old = {
        let Ok(open) = Open::new() else { return Ok(false) };
        let Ok(old) = backup(&open) else {
            return Ok(false);
        };
        if write_text(&open, text).is_err() {
            restore(&open, &old);
            return Ok(false);
        }
        old
    };
    let r = (|| {
        input::modifier_guard()?;
        input::key(0x11, true)?;
        input::key(0x56, true)?;
        input::key(0x56, false)?;
        input::key(0x11, false)
    })();
    if r.is_err() {
        input::cleanup(false);
    }
    // Let the app read the clipboard before it is put back.
    std::thread::sleep(Duration::from_millis(200));
    if let Ok(open) = Open::new() {
        restore(&open, &old);
    }
    r.map(|_| true)
}
