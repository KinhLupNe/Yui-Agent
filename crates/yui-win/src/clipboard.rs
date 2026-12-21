//! Long text goes through the clipboard (design 6.2), and the clipboard is
//! put back afterwards. Only a clipboard holding text (or nothing) is
//! borrowed: anything else (an image, files) cannot be restored faithfully,
//! so the caller types character by character instead.

use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};

use crate::input;

const CF_TEXT: u32 = 1;
const CF_OEMTEXT: u32 = 7;
const CF_UNICODETEXT: u32 = 13;
const CF_LOCALE: u32 = 16;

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

/// What is on the clipboard: Ok(None) when empty, Ok(Some(text)) when it
/// holds text only, Err when it holds something that cannot be restored.
fn read_text_only(_open: &Open) -> Result<Option<String>, String> {
    let mut f = 0u32;
    let mut any = false;
    loop {
        // SAFETY: the clipboard is open on this thread.
        f = unsafe { EnumClipboardFormats(f) };
        if f == 0 {
            break;
        }
        any = true;
        if ![CF_TEXT, CF_OEMTEXT, CF_UNICODETEXT, CF_LOCALE].contains(&f) {
            return Err("clipboard đang chứa thứ không phải chữ".into());
        }
    }
    if !any {
        return Ok(None);
    }
    // SAFETY: reading CF_UNICODETEXT while the clipboard is open.
    unsafe {
        let h = GetClipboardData(CF_UNICODETEXT).map_err(|e| format!("clipboard: {e}"))?;
        let g = HGLOBAL(h.0);
        let p = GlobalLock(g) as *const u16;
        if p.is_null() {
            return Err("clipboard: không đọc được".into());
        }
        let max = GlobalSize(g) / 2;
        let mut n = 0;
        while n < max && *p.add(n) != 0 {
            n += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        let _ = GlobalUnlock(g);
        Ok(Some(s))
    }
}

fn write_text(_open: &Open, text: Option<&str>) -> Result<(), String> {
    // SAFETY: the clipboard is open on this thread; the memory handed to
    // SetClipboardData belongs to the system afterwards.
    unsafe {
        EmptyClipboard().map_err(|e| format!("clipboard: {e}"))?;
        let Some(text) = text else { return Ok(()) };
        let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let g = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2).map_err(|e| format!("clipboard: {e}"))?;
        let p = GlobalLock(g) as *mut u16;
        if p.is_null() {
            return Err("clipboard: không ghi được".into());
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), p, units.len());
        let _ = GlobalUnlock(g);
        SetClipboardData(CF_UNICODETEXT, Some(HANDLE(g.0))).map_err(|e| format!("clipboard: {e}"))?;
    }
    Ok(())
}

/// Paste `text` with Ctrl+V into the focused window, then restore the
/// clipboard. `Ok(false)`: the clipboard could not be borrowed and nothing
/// was pasted, so type the text instead.
pub fn paste(text: &str) -> Result<bool, String> {
    let old = {
        let Ok(open) = Open::new() else { return Ok(false) };
        let Ok(old) = read_text_only(&open) else {
            return Ok(false);
        };
        if write_text(&open, Some(text)).is_err() {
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
        let _ = write_text(&open, old.as_deref());
    }
    r.map(|_| true)
}
