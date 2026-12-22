//! Moving windows (`window "Bảng vẽ" aside`): Yui asks Windows to put any
//! window somewhere instead of dragging its title bar, then reads back
//! where the window really is. The places are in `yui_core::place`.

use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, IsIconic, IsWindowVisible, IsZoomed, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowPos, ShowWindowAsync,
};
use windows::core::BOOL;

use crate::desktop;
use crate::focus::{self, Win};
use yui_core::coords::Rect;
use yui_core::place::{self, Place};

/// The title of the Yui bar itself: it places itself, never moved here.
const BAR_TITLE: &str = "Yui";

fn dwm<T: Default>(w: Win, what: windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut v = T::default();
    // SAFETY: an out value of the attribute's own type and size.
    unsafe { DwmGetWindowAttribute(w.hwnd(), what, &mut v as *mut T as *mut _, size_of::<T>() as u32) }.ok()?;
    Some(v)
}

/// The window as the user sees it, without its invisible resize borders.
pub fn seen_rect(w: Win) -> Rect {
    match dwm::<RECT>(w, DWMWA_EXTENDED_FRAME_BOUNDS) {
        Some(r) if r.right > r.left && r.bottom > r.top => Rect::from_ltrb(r.left, r.top, r.right, r.bottom),
        _ => focus::window_rect(w),
    }
}

/// The free part (no taskbar) of the monitor a rectangle is mostly on.
fn work_area(r: Rect) -> Option<Rect> {
    let rc = RECT {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a rectangle in, a sized struct out.
    let ok = unsafe { GetMonitorInfoW(MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool();
    let a = info.rcWork;
    (ok && a.right > a.left && a.bottom > a.top).then(|| Rect::from_ltrb(a.left, a.top, a.right, a.bottom))
}

unsafe extern "system" fn each(h: HWND, data: LPARAM) -> BOOL {
    // SAFETY: data is the Vec passed by `open_windows`, alive for the call.
    let out = unsafe { &mut *(data.0 as *mut Vec<Win>) };
    // SAFETY: plain read.
    if unsafe { IsWindowVisible(h) }.as_bool() {
        out.push(Win::from(h));
    }
    BOOL(1)
}

/// The windows a person could mean, front first: (window, title, exe).
pub fn open_windows() -> Vec<(Win, String, String)> {
    let mut all: Vec<Win> = Vec::new();
    // SAFETY: the callback only writes into `all`, alive for the call.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize));
    }
    all.into_iter()
        .filter(|w| !focus::is_shell_surface(*w) && dwm::<u32>(*w, DWMWA_CLOAKED).unwrap_or(0) == 0)
        .filter_map(|w| {
            let title = focus::title(w);
            let exe = focus::exe_name(focus::pid_of(w)).unwrap_or_default();
            let bar = title == BAR_TITLE && exe.eq_ignore_ascii_case("yui-bar.exe");
            // The desktop itself, and layers without a title.
            let desktop = matches!(focus::class_of(w).as_str(), "Progman" | "WorkerW");
            (!title.is_empty() && !bar && !desktop).then_some((w, title, exe))
        })
        .collect()
}

/// The window a name means, or the names there are.
pub fn find(name: &str) -> Result<Win, String> {
    let all = open_windows();
    let names: Vec<(&str, &str)> = all.iter().map(|(_, t, e)| (t.as_str(), e.as_str())).collect();
    match place::which(name, &names) {
        Some(i) => Ok(all[i].0),
        None => Err(format!(
            "không có cửa sổ nào tên \"{name}\"; đang mở: {}",
            all.iter()
                .take(12)
                .map(|(_, t, _)| format!("\"{t}\""))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// Ask Windows to put the visible frame of `w` at `r`.
fn set(w: Win, r: Rect) -> Result<(), String> {
    // Windows places the frame with its invisible borders.
    let (seen, whole) = (seen_rect(w), focus::window_rect(w));
    let (l, t) = (seen.x - whole.x, seen.y - whole.y);
    let (rr, b) = (whole.right() - seen.right(), whole.bottom() - seen.bottom());
    // SAFETY: a plain call on a window handle; asynchronous, so a hung app
    // does not hold Yui up.
    unsafe {
        SetWindowPos(
            w.hwnd(),
            None,
            r.x - l,
            r.y - t,
            r.w + l + rr,
            r.h + t + b,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        )
    }
    .map_err(|e| format!("Windows không cho dời \"{}\": {e}", focus::title(w)))
}

fn close(a: Rect, b: Rect) -> bool {
    let near = |x: i32, y: i32| (x - y).abs() <= 3;
    near(a.x, b.x) && near(a.y, b.y) && near(a.w, b.w) && near(a.h, b.h)
}

/// Wait until the window stops moving (at most ~600 ms); where it is.
fn settled(w: Win) -> Rect {
    let mut last = seen_rect(w);
    for _ in 0..12 {
        nap(50);
        let now = seen_rect(w);
        if now == last {
            return now;
        }
        last = now;
    }
    last
}

fn wait_for(what: impl Fn() -> bool) -> bool {
    for _ in 0..20 {
        if what() {
            return true;
        }
        nap(40);
    }
    what()
}

/// Put `w` at `to` and say where it really ended up. `avoid` is the window
/// being worked on; `at` the physical point for `Place::At`.
pub fn put(w: Win, to: Place, avoid: Option<Rect>, at: Option<(i32, i32)>) -> Result<String, String> {
    focus::check_access(w)?;
    let title = focus::title(w);
    // SAFETY: plain queries and an asynchronous request on a window handle.
    let (iconic, zoomed) = unsafe { (IsIconic(w.hwnd()).as_bool(), IsZoomed(w.hwnd()).as_bool()) };
    let show = |cmd| unsafe {
        let _ = ShowWindowAsync(w.hwnd(), cmd);
    };
    // SAFETY: as above.
    let is = |f: unsafe fn(HWND) -> BOOL| unsafe { f(w.hwnd()) }.as_bool();
    let done = |ok: bool, what: &str| {
        if ok {
            Ok(format!("cửa sổ \"{title}\" {what}"))
        } else {
            Err(format!("cửa sổ \"{title}\" không chịu {what}"))
        }
    };
    match to {
        Place::Max => {
            show(SW_MAXIMIZE);
            return done(wait_for(|| is(IsZoomed)), "đã phóng to");
        }
        Place::Min => {
            show(SW_MINIMIZE);
            return done(wait_for(|| is(IsIconic)), "đã thu nhỏ");
        }
        Place::Restore if iconic || zoomed => {
            show(SW_RESTORE);
            return done(
                wait_for(|| !is(IsIconic) && (iconic || !is(IsZoomed))),
                "đã về cỡ thường",
            );
        }
        Place::Restore => return done(true, "vốn đã ở cỡ thường"),
        Place::Front => {
            focus::focus(w)?;
            return done(true, "đã ở trên cùng");
        }
        _ => {}
    }
    if iconic || zoomed {
        // A minimised window can come back maximised: once more then.
        for _ in 0..2 {
            show(SW_RESTORE);
            if wait_for(|| !is(IsIconic) && !is(IsZoomed)) {
                break;
            }
        }
        settled(w);
    }
    let from = seen_rect(w);
    let area = work_area(from).ok_or("không đọc được vùng làm việc của màn hình")?;
    let want = match to {
        Place::At { .. } => {
            let (x, y) = at.ok_or("thiếu điểm đặt cửa sổ")?;
            place::fit(Rect { x, y, ..from }, area)
        }
        Place::Other => {
            let d = desktop::desktop();
            if d.monitors.len() < 2 {
                return Err("máy chỉ có một màn hình".into());
            }
            let (cx, cy) = from.center();
            let here = d.monitors.iter().position(|m| m.rect.contains(cx, cy)).unwrap_or(0);
            let next = d.monitors[(here + 1) % d.monitors.len()].rect;
            let there = work_area(next).unwrap_or(next);
            place::fit(
                Rect {
                    x: there.x + (from.x - area.x),
                    y: there.y + (from.y - area.y),
                    ..from
                },
                there,
            )
        }
        _ => place::rect(to, from, area, avoid).ok_or("chỗ này chưa làm được")?,
    };
    // A short glide, so the user sees where it went; the size changes once.
    const STEPS: i32 = 9;
    for i in 1..=STEPS {
        let k = i as f64 / STEPS as f64;
        let e = 1.0 - (1.0 - k).powi(3);
        let mix = |a: i32, b: i32| a + ((b - a) as f64 * e).round() as i32;
        set(
            w,
            Rect {
                x: mix(from.x, want.x),
                y: mix(from.y, want.y),
                ..want
            },
        )?;
        nap(14);
    }
    let mut now = settled(w);
    if !close(now, want) {
        // Another scale on the new monitor resizes the window on its way.
        set(w, want)?;
        now = settled(w);
    }
    if !close(now, want) && now.w > want.w {
        // It refuses to be this small: keep the side it was sent to.
        let keep = Rect {
            x: if want.right() >= place_right(want) {
                want.right() - now.w
            } else {
                want.x
            },
            y: want.y,
            w: now.w,
            h: now.h,
        };
        let there = work_area(want).unwrap_or(area);
        set(w, place::fit(keep, there))?;
        now = settled(w);
    }
    if close(now, from) && !close(from, want) {
        return Err(format!("cửa sổ \"{title}\" không chịu dời (vẫn ở chỗ cũ)"));
    }
    Ok(format!(
        "cửa sổ \"{title}\" giờ ở {},{} cỡ {}x{}{}",
        now.x,
        now.y,
        now.w,
        now.h,
        if close(now, want) {
            ""
        } else {
            " (app không cho đúng cỡ đã xin)"
        }
    ))
}

/// The right edge of the free area a rectangle is on (minus a pixel or two).
fn place_right(r: Rect) -> i32 {
    work_area(r).map_or(i32::MAX, |a| a.right() - 3)
}
