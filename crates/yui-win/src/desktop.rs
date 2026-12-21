//! Monitors, DPI and the pointer position, all in physical pixels.

use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, MONITORINFOF_PRIMARY};
use windows::core::BOOL;

use yui_core::coords::{Desktop, Monitor, Rect};

/// Once per process, before any window: per-monitor DPI aware v2, so every
/// coordinate Windows hands out or takes is a physical pixel.
pub fn init_dpi() {
    // SAFETY: a process-wide setting; it fails harmlessly when a manifest set it.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: data is the Vec passed by `desktop` below, alive for the call.
    let out = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a monitor handle from EnumDisplayMonitors and a sized struct.
    if unsafe { GetMonitorInfoW(m, &mut info) }.as_bool() {
        let (mut dx, mut dy) = (96u32, 96u32);
        // SAFETY: plain query with out pointers.
        let _ = unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
        let r = info.rcMonitor;
        out.push(Monitor {
            rect: Rect::from_ltrb(r.left, r.top, r.right, r.bottom),
            scale: dx.max(48) as f64 / 96.0,
            primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    BOOL(1)
}

/// Every monitor, physical rectangles and scales.
pub fn desktop() -> Desktop {
    let mut monitors: Vec<Monitor> = Vec::new();
    // SAFETY: the callback only writes into `monitors`, which outlives the call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut monitors as *mut _ as isize));
    }
    Desktop { monitors }
}

/// Where the pointer really is.
pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: a plain read into a local.
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}
