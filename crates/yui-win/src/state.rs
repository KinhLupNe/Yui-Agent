//! State shared between the executor, the mover, the hook thread and the
//! pointer layer. Hook callbacks only touch atomics.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use yui_core::held::Held;
use yui_core::motion::Flight;

/// Who has the controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Control {
    /// Yui is not driving: user input is ignored by the arbiter.
    Idle = 0,
    /// Yui is driving.
    Driving = 1,
    /// The user touched the mouse or keyboard: wait for their word.
    Paused = 2,
    /// Esc twice (or Ctrl+C, or the hooks died): stop for good.
    Stopped = 3,
}

static CONTROL: AtomicU8 = AtomicU8::new(Control::Idle as u8);
/// The low-level hooks are installed and alive.
pub static HOOKS_ALIVE: AtomicBool = AtomicBool::new(false);

pub fn control() -> Control {
    match CONTROL.load(Ordering::SeqCst) {
        1 => Control::Driving,
        2 => Control::Paused,
        3 => Control::Stopped,
        _ => Control::Idle,
    }
}

pub fn set_control(c: Control) {
    CONTROL.store(c as u8, Ordering::SeqCst);
}

/// Pause only from Driving (a pause never undoes a stop).
pub fn pause() {
    let _ = CONTROL.compare_exchange(
        Control::Driving as u8,
        Control::Paused as u8,
        Ordering::SeqCst,
        Ordering::SeqCst,
    );
}

pub fn stop() {
    set_control(Control::Stopped);
}

/// Why driving must end now, if it must.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    Paused,
    Stopped,
}

pub fn halted() -> Option<Halt> {
    match control() {
        Control::Paused => Some(Halt::Paused),
        Control::Stopped => Some(Halt::Stopped),
        _ => None,
    }
}

/// Keys and buttons Yui holds. Locked briefly around each SendInput.
static HELD: Mutex<Held> = Mutex::new(Held::new());

pub fn held() -> MutexGuard<'static, Held> {
    HELD.lock().unwrap_or_else(|p| p.into_inner())
}

/// What the pointer layer draws: the flight in progress (read at render
/// time, so the drawn cursor and the real one never drift a frame apart),
/// the last position, button state and the last click.
#[derive(Debug, Clone, Copy)]
pub struct Pointer {
    pub flight: Option<(Flight, Instant)>,
    pub pos: (f64, f64),
    pub pressed: bool,
    pub clicked_at: Option<Instant>,
    /// Show the layer (Yui is driving).
    pub visible: bool,
}

static POINTER: Mutex<Pointer> = Mutex::new(Pointer {
    flight: None,
    pos: (0.0, 0.0),
    pressed: false,
    clicked_at: None,
    visible: false,
});

pub fn pointer() -> MutexGuard<'static, Pointer> {
    POINTER.lock().unwrap_or_else(|p| p.into_inner())
}
