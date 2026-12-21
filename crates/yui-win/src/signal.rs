//! "Stop now" from another process: the command bar asks a running
//! `yui ask` to stop when the user talks over it (barge-in). A named
//! event per process, `Local\Yui.Stop.<pid>`: the first side to create it
//! makes it, the other opens the same one, so the order does not matter.

use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::core::HSTRING;

use crate::{input, state};

pub fn stop_name(pid: u32) -> String {
    format!("Local\\Yui.Stop.{pid}")
}

/// In `yui`: a thread that stops this process's run when signalled, the
/// same way as Esc twice (held keys and buttons are let go).
pub fn watch_stop() {
    let name = HSTRING::from(stop_name(std::process::id()));
    // SAFETY: a named manual-reset event; the handle lives for the process.
    let Ok(ev) = (unsafe { CreateEventW(None, true, false, &name) }) else {
        return;
    };
    let ev = ev.0 as isize;
    let _ = std::thread::Builder::new().name("yui-stop".into()).spawn(move || {
        let h = windows::Win32::Foundation::HANDLE(ev as *mut _);
        // SAFETY: waiting on our own handle.
        if unsafe { WaitForSingleObject(h, INFINITE) } == WAIT_OBJECT_0 {
            state::stop();
            input::cleanup(true);
        }
    });
}

/// In the bar: ask the `yui` with this pid to stop. True if signalled.
pub fn send_stop(pid: u32) -> bool {
    let name = HSTRING::from(stop_name(pid));
    // SAFETY: create-or-open the named event, set it, close our handle.
    unsafe {
        let Ok(ev) = CreateEventW(None, true, false, &name) else {
            return false;
        };
        let ok = SetEvent(ev).is_ok();
        let _ = CloseHandle(ev);
        ok
    }
}
