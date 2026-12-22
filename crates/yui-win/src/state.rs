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

/// What Yui is using at this moment. The user's own mouse and keyboard
/// pause Yui only when they reach for the same thing: while the model
/// thinks, or Yui draws or waits, they are free to use the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Using {
    Nothing = 0,
    Mouse = 1,
    Keys = 2,
    Both = 3,
}

static USING: AtomicU8 = AtomicU8::new(Using::Nothing as u8);

pub fn set_using(u: Using) {
    USING.store(u as u8, Ordering::SeqCst);
}

/// Whether a touch of `by` is in the way of what Yui does.
pub fn in_the_way(by: Using) -> bool {
    USING.load(Ordering::SeqCst) & by as u8 != 0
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

/// The approval pill (design 5.4): Tab approves, any other input of the
/// user rejects, and running out of time rejects. Never approved by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Confirm {
    None = 0,
    Waiting = 1,
    Approved = 2,
    Rejected = 3,
}

static CONFIRM: AtomicU8 = AtomicU8::new(Confirm::None as u8);

pub fn confirm() -> Confirm {
    match CONFIRM.load(Ordering::SeqCst) {
        1 => Confirm::Waiting,
        2 => Confirm::Approved,
        3 => Confirm::Rejected,
        _ => Confirm::None,
    }
}

pub fn set_confirm(c: Confirm) {
    CONFIRM.store(c as u8, Ordering::SeqCst);
}

/// Decide a waiting approval (only once).
pub fn answer_confirm(approved: bool) {
    let to = if approved { Confirm::Approved } else { Confirm::Rejected };
    let _ = CONFIRM.compare_exchange(Confirm::Waiting as u8, to as u8, Ordering::SeqCst, Ordering::SeqCst);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillKind {
    Info,
    Confirm,
    Block,
}

/// What the pill says; `version` changes with every update.
#[derive(Debug, Clone)]
pub struct Pill {
    pub text: Option<String>,
    pub kind: PillKind,
    pub version: u64,
}

static PILL: Mutex<Pill> = Mutex::new(Pill {
    text: None,
    kind: PillKind::Info,
    version: 0,
});

pub fn pill() -> Pill {
    PILL.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// Show `text` on the pill (None: the default "Yui is in control" text).
pub fn set_pill(text: Option<String>, kind: PillKind) {
    let mut p = PILL.lock().unwrap_or_else(|p| p.into_inner());
    p.text = text;
    p.kind = kind;
    p.version += 1;
}

/// Drawings stay up for the user after a run (Guide mode); Esc ends it.
static SHOWING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_showing(on: bool) {
    SHOWING.store(on, std::sync::atomic::Ordering::SeqCst);
}

pub fn showing() -> bool {
    SHOWING.load(std::sync::atomic::Ordering::SeqCst)
}
