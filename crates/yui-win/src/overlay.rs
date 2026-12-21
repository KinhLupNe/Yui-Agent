//! Layer 2 (design 7.1, 11.2 item 9): the Yui pointer and the "Yui is in
//! control" pill. Native layered windows, click-through, always on top,
//! never activated, hidden from screen capture (WDA_EXCLUDEFROMCAPTURE,
//! Windows 10 2004 and later). The pointer's position comes from the mouse
//! interpolator itself (`state::pointer`), evaluated at render time, not
//! from GetCursorPos, so the drawn ring and the real pointer stay together.
//! Frames are paced by DwmFlush (the compositor's refresh).
//!
//! Drawing is software (`yui_core::art`) into a 32-bit DIB pushed with
//! UpdateLayeredWindow; the window is small (96 px at 100%), so this is
//! cheap. Direct2D/DirectComposition comes with layer 1 in phase 3.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_LEFT,
    DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FF_DONTCARE, FW_SEMIBOLD, GetTextExtentPoint32W,
    HBITMAP, HDC, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, HTTRANSPARENT, HWND_TOPMOST, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowDisplayAffinity,
    SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WM_NCHITTEST,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::desktop;
use crate::state;
use yui_core::art::{self, Canvas, CursorLook, RIPPLE_MS, WHITE};
use yui_core::coords::Desktop;

pub const PILL_TEXT: &str = "Yui đang điều khiển · Esc 2 lần để dừng";

/// Show or hide the layer (shown while Yui drives).
pub fn show(visible: bool) {
    let mut p = state::pointer();
    p.visible = visible;
    if visible {
        let (x, y) = desktop::cursor();
        if p.flight.is_none() {
            p.pos = (x as f64, y as f64);
        }
    }
}

/// Play the click ripple.
pub fn clicked() {
    state::pointer().clicked_at = Some(Instant::now());
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// A 32-bit top-down DIB selected into a memory DC.
struct Surface {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    w: usize,
    h: usize,
}

impl Surface {
    fn new(w: usize, h: usize) -> Option<Surface> {
        // SAFETY: standard GDI calls; every object is released in Drop.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bmp.into());
            Some(Surface {
                dc,
                bmp,
                old,
                bits: bits as *mut u32,
                w,
                h,
            })
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the DIB holds w*h 32-bit pixels for the surface's lifetime.
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.w * self.h) }
    }

    fn put(&mut self, c: &Canvas) {
        self.pixels().copy_from_slice(&c.px);
    }

    /// Push to a layered window at a screen position.
    fn present(&self, hwnd: HWND, x: i32, y: i32) {
        let dst = POINT { x, y };
        let size = SIZE {
            cx: self.w as i32,
            cy: self.h as i32,
        };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: our window and DC, valid structs.
        unsafe {
            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&dst),
                Some(&size),
                Some(self.dc),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: releasing what `new` created.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

fn make_window(title: PCWSTR) -> Option<HWND> {
    // SAFETY: a click-through, never-activated popup of our own class.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("YuiPointerLayer"),
            title,
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(module.into()),
            None,
        )
        .ok()?;
        // Hidden from screenshots, recordings and screen sharing.
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        Some(hwnd)
    }
}

/// The pill for one scale: background plus GDI-rendered text as a mask.
fn render_pill(scale: f64, pill: &state::Pill) -> Option<Surface> {
    let text: Vec<u16> = pill.text.as_deref().unwrap_or(PILL_TEXT).encode_utf16().collect();
    let dot = match pill.kind {
        state::PillKind::Info => art::ACCENT,
        state::PillKind::Confirm => art::AMBER,
        state::PillKind::Block => art::RED,
    };
    let font_px = (14.0 * scale).round() as i32;
    let h = (34.0 * scale).round() as usize;
    // SAFETY: a scratch DC to measure and draw text; released below.
    unsafe {
        let font = CreateFontW(
            -font_px,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            FF_DONTCARE.0 as u32,
            w!("Segoe UI"),
        );
        let probe = Surface::new(1, 1)?;
        let old = SelectObject(probe.dc, font.into());
        let mut ext = SIZE::default();
        let _ = GetTextExtentPoint32W(probe.dc, &text, &mut ext);
        SelectObject(probe.dc, old);
        drop(probe);
        let text_x = (h as f64 * 0.85).round() as i32;
        let w = (text_x + ext.cx) as usize + (h as f64 * 0.55).round() as usize;

        let mut mask_s = Surface::new(w, h)?;
        mask_s.pixels().fill(0);
        let old = SelectObject(mask_s.dc, font.into());
        SetBkMode(mask_s.dc, TRANSPARENT);
        SetTextColor(mask_s.dc, COLORREF(0x00FF_FFFF));
        let mut rc = RECT {
            left: text_x,
            top: 0,
            right: w as i32,
            bottom: h as i32,
        };
        let mut buf = text.clone();
        DrawTextW(mask_s.dc, &mut buf, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
        SelectObject(mask_s.dc, old);
        let _ = DeleteObject(font.into());
        let mask: Vec<u8> = mask_s.pixels().iter().map(|p| ((p >> 8) & 0xFF) as u8).collect();
        drop(mask_s);

        let mut canvas = art::draw_pill(w, h, dot);
        canvas.text_mask(&mask, WHITE);
        let mut out = Surface::new(w, h)?;
        out.put(&canvas);
        Some(out)
    }
}

/// Start the layer's thread. It idles (hidden) until [`show`].
pub fn start() -> Result<(), String> {
    std::thread::Builder::new()
        .name("yui-pointer-layer".into())
        .spawn(run)
        .map(|_| ())
        .map_err(|e| format!("overlay: {e}"))
}

fn pump() {
    let mut msg = MSG::default();
    // SAFETY: draining this thread's queue.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn run() {
    // SAFETY: registering our own window class once.
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: module.into(),
            lpszClassName: w!("YuiPointerLayer"),
            ..Default::default()
        };
        RegisterClassW(&wc);
    }
    let (Some(cursor_wnd), Some(pill_wnd)) = (make_window(w!("Yui pointer")), make_window(w!("Yui pill"))) else {
        return;
    };
    let mut shown = false;
    let mut desk: Desktop = desktop::desktop();
    let mut desk_at = Instant::now();
    let mut surface: Option<Surface> = None;
    let mut pill: Option<(f64, u64, Surface)> = None;
    let mut pill_at: Option<(i32, i32)> = None;
    let mut topmost_at = Instant::now();

    loop {
        pump();
        let p = *state::pointer();
        if !p.visible {
            if shown {
                // SAFETY: our windows.
                unsafe {
                    let _ = ShowWindow(cursor_wnd, SW_HIDE);
                    let _ = ShowWindow(pill_wnd, SW_HIDE);
                }
                shown = false;
                pill_at = None;
            }
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }
        if desk_at.elapsed() > Duration::from_secs(2) {
            desk = desktop::desktop();
            desk_at = Instant::now();
        }
        let now = Instant::now();
        let (pos, velocity) = match p.flight {
            Some((f, start)) => {
                let ms = (now - start).as_secs_f64() * 1000.0;
                (f.at(ms), f.velocity(ms))
            }
            None => (p.pos, (0.0, 0.0)),
        };
        let scale = desk.scale_at(pos.0, pos.1);
        let ripple = p
            .clicked_at
            .map(|t| (now - t).as_secs_f64() * 1000.0 / RIPPLE_MS)
            .filter(|q| *q < 1.0);
        let canvas = art::draw_cursor(&CursorLook {
            scale,
            velocity,
            pressed: p.pressed,
            ripple,
        });
        if surface.as_ref().is_none_or(|s| s.w != canvas.w) {
            surface = Surface::new(canvas.w, canvas.h);
        }
        if let Some(s) = surface.as_mut() {
            s.put(&canvas);
            let half = (canvas.w / 2) as i32;
            s.present(cursor_wnd, pos.0.round() as i32 - half, pos.1.round() as i32 - half);
        }

        // The pill sits at the top centre of the monitor with the pointer.
        let wanted = state::pill();
        if pill
            .as_ref()
            .is_none_or(|(s, v, _)| (*s - scale).abs() > 0.01 || *v != wanted.version)
        {
            pill = render_pill(scale, &wanted).map(|s| (scale, wanted.version, s));
            pill_at = None;
        }
        if let (Some((_, _, ps)), Some(m)) = (pill.as_ref(), desk.nearest(pos.0, pos.1)) {
            let at = (
                m.rect.x + (m.rect.w - ps.w as i32) / 2,
                m.rect.y + (24.0 * scale) as i32,
            );
            if pill_at != Some(at) {
                ps.present(pill_wnd, at.0, at.1);
                pill_at = Some(at);
            }
        }

        if !shown || topmost_at.elapsed() > Duration::from_secs(1) {
            // SAFETY: our windows; never activated.
            unsafe {
                if !shown {
                    let _ = ShowWindow(cursor_wnd, SW_SHOWNOACTIVATE);
                    let _ = ShowWindow(pill_wnd, SW_SHOWNOACTIVATE);
                }
                for h in [cursor_wnd, pill_wnd] {
                    let _ = SetWindowPos(
                        h,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
            shown = true;
            topmost_at = Instant::now();
        }
        // Wait for the compositor's next frame; fall back to ~120 Hz.
        // SAFETY: no arguments.
        if unsafe { DwmFlush() }.is_err() {
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}
