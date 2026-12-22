//! The user takes over (design 5.5): WH_MOUSE_LL and WH_KEYBOARD_LL on a
//! thread of their own. Callbacks never swallow input (always
//! CallNextHookEx) and only touch atomics, so Windows never drops them for
//! being slow.
//!
//! While Yui drives: any key press, button press, scroll or mouse move of
//! the user (input not tagged [`YUI_TAG`]) pauses at once. Esc twice within
//! one second stops for good. A paused session goes on only when the user
//! says so. If the hook thread dies, Esc can no longer be seen, so Yui stops.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, SetWindowsHookExW,
    TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN,
    WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_XBUTTONDOWN,
};

use crate::input::YUI_TAG;
use crate::state::{self, Control};

const VK_ESCAPE: u32 = 0x1B;
const VK_TAB: u32 = 0x09;
/// The Tab that approved is swallowed, and so is its key-up.
static SWALLOW_TAB_UP: AtomicBool = AtomicBool::new(false);
/// Esc twice within this many milliseconds stops.
pub const ESC_TWICE_MS: u64 = 1000;
/// A user move smaller than this (physical pixels) is jitter, not a takeover.
pub const MOVE_SLOP_PX: i64 = 3;

static CLOCK: OnceLock<Instant> = OnceLock::new();
static LAST_ESC_MS: AtomicU64 = AtomicU64::new(u64::MAX);
static LAST_X: AtomicI64 = AtomicI64::new(i64::MIN);
static LAST_Y: AtomicI64 = AtomicI64::new(i64::MIN);
static LAST_TOUCH_MS: AtomicU64 = AtomicU64::new(u64::MAX);
static PRESSES: AtomicU64 = AtomicU64::new(0);
static LAST_PRESS_MS: AtomicU64 = AtomicU64::new(0);

/// How many keys and mouse buttons the user has pressed (not moves, not
/// Esc): a guide step waits for this to change.
pub fn presses() -> u64 {
    PRESSES.load(Ordering::SeqCst)
}

/// Milliseconds since the user's last press.
pub fn ms_since_press() -> u64 {
    now_ms().saturating_sub(LAST_PRESS_MS.load(Ordering::SeqCst))
}

fn user_pressed() {
    LAST_PRESS_MS.store(now_ms(), Ordering::SeqCst);
    PRESSES.fetch_add(1, Ordering::SeqCst);
    user_touched();
}

/// Milliseconds since the user last used their mouse or keyboard
/// (u64::MAX if never).
pub fn ms_since_touch() -> u64 {
    match LAST_TOUCH_MS.load(Ordering::SeqCst) {
        u64::MAX => u64::MAX,
        t => now_ms().saturating_sub(t),
    }
}

/// The user's input so far was the request itself (typing it in the bar
/// and pressing Enter): it is not a takeover of what Yui does next.
pub fn forget_touch() {
    LAST_TOUCH_MS.store(u64::MAX, Ordering::SeqCst);
}

fn now_ms() -> u64 {
    CLOCK.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn user_touched() {
    // While the approval pill waits, any input of the user is a "no".
    if state::confirm() == state::Confirm::Waiting {
        state::answer_confirm(false);
        return;
    }
    LAST_TOUCH_MS.store(now_ms(), Ordering::SeqCst);
    if state::control() == Control::Driving && state::acting() {
        state::pause();
    }
}

fn escape() {
    if state::showing() {
        state::set_showing(false);
        return;
    }
    let c = state::control();
    if c == Control::Idle || c == Control::Stopped {
        return;
    }
    let now = now_ms();
    let last = LAST_ESC_MS.swap(now, Ordering::SeqCst);
    if last != u64::MAX && now.saturating_sub(last) <= ESC_TWICE_MS {
        state::stop();
    } else {
        state::pause();
    }
}

unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        if k.dwExtraInfo != YUI_TAG && k.vkCode == VK_TAB {
            // Tab is taken only while the approval pill waits (design 7.5).
            if down && state::confirm() == state::Confirm::Waiting {
                state::answer_confirm(true);
                SWALLOW_TAB_UP.store(true, Ordering::SeqCst);
                return LRESULT(1);
            }
            if !down && SWALLOW_TAB_UP.swap(false, Ordering::SeqCst) {
                return LRESULT(1);
            }
        }
        if k.dwExtraInfo != YUI_TAG && down {
            if k.vkCode == VK_ESCAPE && state::confirm() == state::Confirm::Waiting {
                state::answer_confirm(false);
            } else if k.vkCode == VK_ESCAPE {
                escape();
            } else {
                user_pressed();
            }
        }
    }
    // SAFETY: always pass the event on.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to an MSLLHOOKSTRUCT.
        let m = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let (x, y) = (m.pt.x as i64, m.pt.y as i64);
        let px = LAST_X.swap(x, Ordering::SeqCst);
        let py = LAST_Y.swap(y, Ordering::SeqCst);
        if m.dwExtraInfo != YUI_TAG {
            match wparam.0 as u32 {
                WM_MOUSEMOVE => {
                    if px != i64::MIN && ((x - px).abs() >= MOVE_SLOP_PX || (y - py).abs() >= MOVE_SLOP_PX) {
                        user_touched();
                    }
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                    user_pressed()
                }
                _ => {}
            }
        }
    }
    // SAFETY: always pass the event on.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Install both hooks on their own thread. Call once per process.
pub fn start() -> Result<(), String> {
    now_ms();
    let (ready_tx, ready_rx) = channel::<Result<(), String>>();
    std::thread::Builder::new()
        .name("yui-hooks".into())
        .spawn(move || {
            // SAFETY: hooks are installed and removed on this thread, which
            // runs the message loop they need.
            unsafe {
                let module = GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0));
                let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), module, 0);
                let ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), module, 0);
                let (kb, ms) = match (kb, ms) {
                    (Ok(kb), Ok(ms)) => (kb, ms),
                    (kb, ms) => {
                        if let Ok(h) = kb {
                            let _ = UnhookWindowsHookEx(h);
                        }
                        if let Ok(h) = ms {
                            let _ = UnhookWindowsHookEx(h);
                        }
                        let _ = ready_tx.send(Err("không cài được hook chuột/phím".into()));
                        return;
                    }
                };
                state::HOOKS_ALIVE.store(true, Ordering::SeqCst);
                let _ = ready_tx.send(Ok(()));
                let mut msg = MSG::default();
                loop {
                    match GetMessageW(&mut msg, None, 0, 0).0 {
                        0 => break,
                        -1 => break,
                        _ => {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                }
                let _ = UnhookWindowsHookEx(kb);
                let _ = UnhookWindowsHookEx(ms);
                // Without hooks Esc cannot be seen: fail safe.
                state::HOOKS_ALIVE.store(false, Ordering::SeqCst);
                state::stop();
            }
        })
        .map_err(|e| format!("hook: {e}"))?;
    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "hook: luồng hook không khởi động".to_string())?
}
