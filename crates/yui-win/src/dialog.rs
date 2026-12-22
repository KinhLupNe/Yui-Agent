//! The dialog in front, if there is one: a window whose owner is disabled
//! until it is answered.

use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{GW_OWNER, GetWindow};

use crate::focus::{self, Win};

/// The modal window in front. None when an ordinary window is.
pub fn in_front() -> Option<Win> {
    let w = focus::foreground();
    if w.is_null() || focus::is_shell_surface(w) {
        return None;
    }
    // SAFETY: plain queries on window handles.
    let blocked = unsafe {
        let owner = GetWindow(w.hwnd(), GW_OWNER).ok()?;
        !owner.is_invalid() && !IsWindowEnabled(owner).as_bool()
    };
    blocked.then_some(w)
}
