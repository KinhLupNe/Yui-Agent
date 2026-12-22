//! Runs parsed lines on the real machine, one after another (design 5.1):
//! one failed line cancels the rest, and every way out (error, user
//! takeover, Esc twice, Ctrl+C, panic) goes through `input::cleanup`.
//!
//! For each line: the pointer starts flying at once; the Frame Fence checks
//! (design 4.5) run while it flies; the action happens only when the pointer
//! has landed and the checks passed; then the result is verified (4.6).

use std::time::{Duration, Instant};

use windows::Win32::Foundation::TRUE;
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::core::BOOL;

use crate::capture::Eyes;
use crate::clipboard;
use crate::desktop;
use crate::focus::{self, Win};
use crate::hook;
use crate::input;
use crate::layer1;
use crate::mover::{self, FlyError};
use crate::overlay;
use crate::shell;
use crate::state::{self, Control, Halt, PillKind};
use crate::uia::{self, Uia};
use yui_core::aim;
use yui_core::command::{Button, Command, Line, Target};
use yui_core::coords::{Desktop, Frame, IMAGE_LONG_SIDE, Rect};
use yui_core::draw::Shape;
use yui_core::gate::{self, Risk};
use yui_core::log::{Event, Log, Space, Stage};
use yui_core::motion::{Flight, Speed};
use yui_core::place::Place;
use yui_core::table::{self, Element};
use yui_core::trace::{self, Lane};
use yui_core::typing::{self, Method};
use yui_core::verify::{Expect, SCHEDULE_MS, Verdict, Verifier};

/// Before an action, the user must have left mouse and keyboard alone this
/// long, or Yui pauses instead of fighting them for the computer.
const TOUCH_QUIET_MS: u64 = 1500;

/// Once per process: DPI awareness, COM on this thread, the user-takeover
/// hooks, the pointer layer, and the guards that let go of everything on
/// Ctrl+C or a panic.
pub fn init() -> Result<(), String> {
    desktop::init_dpi();
    uia::init_com()?;
    install_guards();
    crate::signal::watch_stop();
    hook::start()?;
    overlay::start()?;
    Ok(())
}

unsafe extern "system" fn on_ctrl(_ctrl: u32) -> BOOL {
    state::stop();
    input::cleanup(true);
    TRUE
}

fn install_guards() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        state::stop();
        input::cleanup(true);
        overlay::show(false);
        previous(info);
    }));
    // SAFETY: registers a handler that only touches atomics and SendInput.
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(on_ctrl), true);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub speed: Speed,
    pub verify: bool,
    /// `X,Y` are physical pixels of the monitor (1:1) instead of the
    /// 1280-px image the model will see.
    pub native_frame: bool,
    /// Read the window's UI Automation table. Off: targets are pixels only
    /// (Live mode, button_plan 1).
    pub table: bool,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Done,
    /// The user took over at line index `index`. `redo` is true when that
    /// line had not changed anything yet (so it can run again).
    Paused {
        index: usize,
        redo: bool,
    },
    /// Esc twice or Ctrl+C.
    Stopped {
        index: usize,
    },
    /// The line failed; the rest were cancelled.
    Failed {
        index: usize,
        error: String,
    },
}

/// What one line reports.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub verdict: Option<Verdict>,
    pub note: Option<String>,
}

enum Fail {
    Halt(Halt),
    Error(String),
}

impl From<String> for Fail {
    fn from(e: String) -> Fail {
        Fail::Error(e)
    }
}

impl From<FlyError> for Fail {
    fn from(e: FlyError) -> Fail {
        match e {
            FlyError::Halted(h) => Fail::Halt(h),
            FlyError::Failed(s) => Fail::Error(s),
        }
    }
}

fn halt_check() -> Result<(), Fail> {
    match state::halted() {
        Some(h) => Err(Fail::Halt(h)),
        None => Ok(()),
    }
}

/// Sleep, but wake within a few milliseconds of a takeover.
fn sleep_checked(ms: u64) -> Result<(), Fail> {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        halt_check()?;
        let now = Instant::now();
        if now >= end {
            return Ok(());
        }
        std::thread::sleep((end - now).min(Duration::from_millis(4)));
    }
}

pub struct Session {
    pub desk: Desktop,
    pub frame: Frame,
    pub target: Win,
    pub table: Vec<Element>,
    uia: Uia,
    opts: Options,
    log: Log,
    run_id: String,
    t0: Instant,
    line_no: usize,
    cmd_text: String,
    /// The current line already clicked, pressed or typed something.
    effect: bool,
    /// A Vietnamese IME (UniKey, EVKey...) runs: non-ASCII text is pasted.
    ime: bool,
    /// Approval to ask before the next action with an effect.
    pending_confirm: Option<String>,
    /// Screen frames of the target's monitor (None if capture failed).
    eyes: Option<Eyes>,
    /// Why there are no eyes.
    pub eyes_error: Option<String>,
    /// When the last action with an effect was sent.
    last_action: Option<Instant>,
    /// The element an `X,Y` target was pulled onto, for the report.
    snapped: Option<u32>,
    /// What the next pointer line is meant for, checked once the pointer
    /// is there and nothing is pressed yet.
    meant: Option<Meant>,
    /// The last click: when and where.
    clicked: Option<(Instant, (i32, i32))>,
    /// The last flight, for the press marks.
    arrived: Option<Arrived>,
}

/// A flight that is over: where it was sent, where it ended.
struct Arrived {
    to: (i32, i32),
    at: (i32, i32),
    took: Duration,
}

/// A thing chosen by its name: how to know it again under the pointer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Meant {
    pub name: String,
    /// Its frame when it was found (physical pixels).
    pub rect: Rect,
    /// A cell of a grid: what is typed takes the place of what it held, is
    /// committed, and read back.
    pub cell: bool,
    /// A field of one line: typing takes the place of what it held.
    pub field: bool,
    /// For `fill`: the frame of every cell, row by row.
    pub cells: Vec<Vec<Rect>>,
}

/// The thing was no longer where it was found: worth finding once more.
pub const MOVED: &str = "không còn ở chỗ vừa tìm";
/// How long the app gets to show what a press did.
const SHOWN: [u64; 5] = [30, 40, 60, 80, 90];

/// How one line ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Ok(Report),
    /// The user took over. `redo`: the line changed nothing yet.
    Paused {
        redo: bool,
    },
    Stopped,
    Failed(String),
}

impl Session {
    /// A session on window `target`: checks Yui can reach it, picks the
    /// frame (the monitor the window is on) and reads the `#N` table.
    pub fn new(target: Win, opts: Options, log: Log) -> Result<Session, String> {
        focus::check_access(target)?;
        let desk = desktop::desktop();
        let r = focus::window_rect(target);
        let (cx, cy) = r.center();
        let monitor = desk.nearest(cx, cy).ok_or("không tìm thấy màn hình nào")?.rect;
        let frame = if opts.native_frame {
            Frame::native(monitor)
        } else {
            Frame::scaled(monitor, IMAGE_LONG_SIDE)
        };
        let mut uia = Uia::new()?;
        let table = uia.table(target, &desk)?;
        let run_id = format!(
            "{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        Ok(Session {
            desk,
            frame,
            target,
            table,
            uia,
            opts,
            log,
            run_id,
            t0: Instant::now(),
            line_no: 0,
            cmd_text: String::new(),
            effect: false,
            ime: focus::vietnamese_ime_running(),
            pending_confirm: None,
            eyes: None,
            eyes_error: None,
            last_action: None,
            snapped: None,
            meant: None,
            clicked: None,
            arrived: None,
        })
        .map(|mut s| {
            s.watch();
            s
        })
    }

    /// Start (or move) the eyes to the frame's monitor and tell layer 1
    /// where things are.
    fn watch(&mut self) {
        if self.eyes.as_ref().is_none_or(|e| e.frame != self.frame) {
            self.eyes = None;
            match Eyes::start(self.frame) {
                Ok(e) => {
                    self.eyes_error = None;
                    self.eyes = Some(e);
                }
                Err(e) => self.eyes_error = Some(e),
            }
        }
        let scale = self
            .desk
            .nearest(self.frame.region.center().0, self.frame.region.center().1)
            .map_or(1.0, |m| m.scale);
        layer1::set_screen(self.eyes.as_ref().map(|e| e.frames()));
        layer1::set_view(layer1::View {
            frame: self.frame,
            scale,
            elements: self.table.iter().map(|e| (e.id, e.rect)).collect(),
        });
    }

    /// How frames are taken: "DXGI" or "GDI (why DXGI was refused)".
    pub fn eyes_source(&self) -> Option<String> {
        self.eyes.as_ref().map(|e| match &e.via_gdi {
            None => "DXGI".to_string(),
            Some(why) => format!("GDI, vì DXGI lỗi: {why}"),
        })
    }

    /// The kept screen frames (for the Live session's video).
    pub fn frames(&self) -> Option<std::sync::Arc<yui_core::frame::Ring<std::sync::Arc<yui_core::frame::Rgb>>>> {
        self.eyes.as_ref().map(|e| e.frames())
    }

    /// The newest screen frame as JPEG (waits up to `wait` for the first).
    pub fn screenshot(&self, wait: Duration) -> Option<Vec<u8>> {
        self.eyes.as_ref()?.latest_jpeg(wait).map(|(j, _)| j)
    }

    /// The newest frame with Yui's own drawings on it, as the user sees the
    /// screen (the drawings are hidden from capture).
    pub fn as_seen(&self, wait: Duration) -> Option<Vec<u8>> {
        self.screenshot(wait)?;
        let k = self.eyes.as_ref()?.frames().latest()?;
        match layer1::onto(&k.frame) {
            Some(f) => yui_core::frame::jpeg(&f, yui_core::frame::JPEG_QUALITY).ok(),
            None => yui_core::frame::jpeg(&k.frame, yui_core::frame::JPEG_QUALITY).ok(),
        }
    }

    /// Wait until the screen shows a change made after the last action
    /// (design 3.4), at most `timeout`. True if it changed, or if there is
    /// nothing to wait for.
    pub fn wait_screen_after_action(&self, timeout: Duration) -> bool {
        match (&self.eyes, self.last_action) {
            (Some(e), Some(t)) => e.changed_after(t, timeout),
            _ => true,
        }
    }

    /// The shapes on screen, for the model.
    pub fn shapes(&self) -> Vec<String> {
        layer1::describe()
    }

    /// After a run that drew something: keep the drawings up for the user
    /// until Esc, a click elsewhere in time, or `max`, then fade them out.
    pub fn linger(&mut self, max: Duration) {
        if !layer1::busy() {
            return;
        }
        let captions_only = layer1::only_captions();
        let t0 = Instant::now();
        // The user is free to use the mouse now.
        if state::control() == Control::Driving {
            state::set_control(Control::Idle);
        }
        overlay::show(true);
        if !captions_only {
            state::set_pill(Some("Yui đang chỉ cho bạn · Esc để tắt hình".into()), PillKind::Info);
        }
        state::set_showing(true);
        // A caption goes by itself; drawings stay until Esc or `max`.
        while t0.elapsed() < max && state::showing() && layer1::busy() {
            std::thread::sleep(Duration::from_millis(50));
        }
        state::set_showing(false);
        state::set_pill(None, PillKind::Info);
        layer1::clear();
        std::thread::sleep(Duration::from_millis(yui_core::draw::FADE_OUT_MS as u64 + 60));
    }

    /// Guide mode, between steps: keep the shapes up and wait for the user
    /// to do the step (a click or a key, then the screen settles). Returns
    /// false when the user closed the guide (Esc) or `max` passed.
    pub fn wait_user(&mut self, hint: &str, max: Duration) -> bool {
        let t0 = Instant::now();
        let was = state::control();
        if was == Control::Driving {
            state::set_control(Control::Idle);
        }
        overlay::show(true);
        state::set_pill(Some(format!("{hint} · Esc để tắt hướng dẫn")), PillKind::Info);
        state::set_showing(true);
        let before = hook::presses();
        let mut acted = false;
        while t0.elapsed() < max && state::showing() {
            if hook::presses() != before {
                acted = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        state::set_showing(false);
        state::set_pill(None, PillKind::Info);
        if acted {
            // Let the menu or dialog open before the next look.
            let pressed = Instant::now() - Duration::from_millis(hook::ms_since_press().min(1000));
            if let Some(e) = &self.eyes {
                e.changed_after(pressed, Duration::from_millis(1500));
            }
            std::thread::sleep(Duration::from_millis(350));
            layer1::clear();
            if was == Control::Driving && state::control() == Control::Idle {
                state::set_control(Control::Driving);
            }
        } else {
            layer1::clear();
            std::thread::sleep(Duration::from_millis(yui_core::draw::FADE_OUT_MS as u64 + 60));
        }
        acted
    }

    /// Show what Yui says as a caption on the screen.
    pub fn say(&mut self, text: &str) {
        layer1::say(text);
        self.log_note(Stage::Acted, format!("say {text:?}"));
    }

    /// Whether anything of Yui's (drawing or caption) is on screen.
    pub fn on_screen(&self) -> bool {
        layer1::busy()
    }

    /// Log a model call or another note for the run.
    pub fn log_note(&mut self, stage: Stage, detail: String) {
        self.line_no = 0;
        self.cmd_text = String::new();
        self.emit(stage, None, None, Some(detail));
    }

    /// The pointer in image pixels of the frame, if it is on that monitor.
    pub fn pointer_in_frame(&self) -> Option<(u32, u32)> {
        let (x, y) = desktop::cursor();
        self.frame
            .region
            .contains(x as f64, y as f64)
            .then(|| self.frame.to_image(x as f64, y as f64))
    }

    /// The table as the model reads it.
    pub fn table_lines(&self) -> Vec<String> {
        self.table.iter().map(|e| table::format_line(e, &self.frame)).collect()
    }

    fn emit(&mut self, stage: Stage, at: Option<(f64, f64)>, space: Option<Space>, detail: Option<String>) {
        let e = Event {
            t_ms: self.t0.elapsed().as_secs_f64() * 1000.0,
            run: self.run_id.clone(),
            line: self.line_no,
            cmd: self.cmd_text.clone(),
            stage,
            at,
            space,
            detail,
        };
        self.log.emit(&e);
    }

    /// Take the controls: bring the target to the front, show the layer.
    pub fn begin(&mut self) -> Result<(), String> {
        if state::control() == Control::Stopped {
            return Err("đã dừng hẳn".into());
        }
        focus::focus(self.target)?;
        self.begin_quiet()
    }

    /// The same without bringing the target forward: for drawing and for
    /// moving windows, which leave the apps where they are.
    pub fn begin_quiet(&mut self) -> Result<(), String> {
        if state::control() == Control::Stopped {
            return Err("đã dừng hẳn".into());
        }
        state::set_control(Control::Driving);
        overlay::show(true);
        if let Some(e) = &self.eyes {
            e.set_active(true);
        }
        Ok(())
    }

    /// Give the controls back. A pause or stop stays set for the caller.
    pub fn end(&mut self) {
        if let Some(e) = &self.eyes {
            e.set_active(false);
        }
        overlay::show(false);
        state::set_pill(None, PillKind::Info);
        if state::control() == Control::Driving {
            state::set_control(Control::Idle);
        }
    }

    /// Work on another window from now on (after `open`, or a new turn):
    /// new frame, new table.
    pub fn retarget(&mut self, target: Win) -> Result<(), String> {
        focus::check_access(target)?;
        self.desk = desktop::desktop();
        let (cx, cy) = focus::window_rect(target).center();
        let monitor = self.desk.nearest(cx, cy).ok_or("không tìm thấy màn hình nào")?.rect;
        self.frame = if self.opts.native_frame {
            Frame::native(monitor)
        } else {
            Frame::scaled(monitor, IMAGE_LONG_SIDE)
        };
        self.target = target;
        self.table = if self.opts.table {
            self.uia.table(target, &self.desk)?
        } else {
            Vec::new()
        };
        self.watch();
        Ok(())
    }

    /// Read the target's table again.
    pub fn refresh(&mut self) -> Result<(), String> {
        self.retarget(self.target)
    }

    /// Ask for approval before the next action with an effect (the decider
    /// found the whole request risky).
    pub fn confirm_next(&mut self, what: String) {
        self.pending_confirm = Some(what);
    }

    /// Say what the next pointer line is meant for.
    pub fn mean(&mut self, what: Option<Meant>) {
        self.meant = what;
    }

    /// The screen can change while the pointer flies: just before a press,
    /// the thing under it must still be the one that was chosen.
    fn still_there(&self, at: (i32, i32)) -> Result<(), String> {
        let Some(m) = &self.meant else { return Ok(()) };
        let under = self.uia.at(at.0, at.1);
        let close = |a: &Rect, b: &Rect| {
            (a.x - b.x).abs() + (a.y - b.y).abs() + (a.right() - b.right()).abs() + (a.bottom() - b.bottom()).abs() <= 8
        };
        let name = aim::plain(&m.name);
        if under.is_empty()
            || name.is_empty()
            || under
                .iter()
                .any(|n| close(&n.rect, &m.rect) || aim::plain(&n.name).contains(&name))
        {
            return Ok(());
        }
        let now = aim::under(&under)
            .map(|n| format!("{} \"{}\"", aim::sort_name(n.role), n.name))
            .unwrap_or_else(|| "thứ khác".into());
        Err(format!(
            "\"{}\" {MOVED}: dưới chuột giờ là {now}, nên chưa bấm. Nhìn hình mới rồi gọi tên lại",
            m.name
        ))
    }

    /// Run one line, with the safety gate.
    pub fn step(&mut self, line: &Line) -> Step {
        self.line_no = line.number;
        self.cmd_text = line.source.clone();
        self.effect = false;
        self.emit(Stage::Received, None, None, None);
        let r = self.ready(&line.command).and_then(|_| {
            state::set_using(state::Using::Both);
            let r = self.gate(&line.command).and_then(|_| self.line(&line.command));
            state::set_using(state::Using::Nothing);
            r
        });
        match r {
            Ok(r) => Step::Ok(r),
            Err(Fail::Halt(Halt::Paused)) => {
                let released = input::cleanup(true);
                self.emit(
                    Stage::Interrupted,
                    None,
                    None,
                    Some(format!("tạm dừng; nhả: {released:?}")),
                );
                Step::Paused { redo: !self.effect }
            }
            Err(Fail::Halt(Halt::Stopped)) => {
                let released = input::cleanup(true);
                self.emit(
                    Stage::Interrupted,
                    None,
                    None,
                    Some(format!("dừng hẳn; nhả: {released:?}")),
                );
                Step::Stopped
            }
            Err(Fail::Error(e)) => {
                let released = input::cleanup(false);
                self.emit(Stage::Error, None, None, Some(format!("{e}; nhả: {released:?}")));
                Step::Failed(e)
            }
        }
    }

    /// Run `lines` from index `from`. `report` hears about each finished line.
    pub fn run(&mut self, lines: &[Line], from: usize, report: &mut dyn FnMut(&Line, &Report)) -> Outcome {
        if state::control() == Control::Stopped {
            return Outcome::Stopped { index: from };
        }
        if let Err(e) = self.begin() {
            return Outcome::Failed { index: from, error: e };
        }
        let mut outcome = Outcome::Done;
        for (i, line) in lines.iter().enumerate().skip(from) {
            match self.step(line) {
                Step::Ok(r) => report(line, &r),
                Step::Paused { redo } => {
                    outcome = Outcome::Paused { index: i, redo };
                    break;
                }
                Step::Stopped => {
                    outcome = Outcome::Stopped { index: i };
                    break;
                }
                Step::Failed(error) => {
                    outcome = Outcome::Failed { index: i, error };
                    break;
                }
            }
        }
        self.end();
        outcome
    }

    /// The safety gate (design 5.4) before a command: local rules, plus a
    /// pending approval asked for by the decider.
    fn gate(&mut self, cmd: &Command) -> Result<(), Fail> {
        if !cmd.has_effect() {
            return Ok(());
        }
        let element = match cmd {
            Command::Click {
                target: Some(Target::Element(n)),
                ..
            }
            | Command::Move {
                target: Target::Element(n),
            }
            | Command::Scroll {
                target: Some(Target::Element(n)),
                ..
            }
            | Command::Drag {
                to: Target::Element(n), ..
            }
            | Command::Type { target: Some(n), .. } => self.element(*n).ok(),
            _ => None,
        };
        let fg = focus::foreground();
        let title = focus::title(fg);
        let exe = focus::exe_name(focus::pid_of(fg)).unwrap_or_default();
        let ctx = gate::Context {
            window_title: &title,
            exe: &exe,
            element: element.as_ref(),
        };
        let mut risk = gate::assess(cmd, &ctx);
        if let Some(what) = self.pending_confirm.take() {
            risk = risk.max(Risk::Confirm(what));
        }
        match risk {
            Risk::Allow => Ok(()),
            Risk::Block(why) => {
                self.emit(Stage::Error, None, None, Some(format!("bị chặn: {why}")));
                state::set_pill(Some(format!("Đã chặn: {why}")), PillKind::Block);
                std::thread::sleep(Duration::from_millis(2500));
                state::set_pill(None, PillKind::Info);
                Err(Fail::Error(format!("bị chặn: {why}")))
            }
            Risk::Confirm(what) => {
                // The pointer waits on the target while the user decides.
                let target = match cmd {
                    Command::Click { target: Some(t), .. } | Command::Drag { from: t, .. } => Some(*t),
                    Command::Type { target: Some(n), .. } => Some(Target::Element(*n)),
                    _ => None,
                };
                if let Some(t) = target {
                    self.fly_to(t, self.opts.speed)?;
                }
                self.approval(&what)
            }
        }
    }

    /// The approval pill: Tab approves; any other input, or time running
    /// out, cancels. Never approves by itself.
    fn approval(&mut self, what: &str) -> Result<(), Fail> {
        state::set_confirm(state::Confirm::Waiting);
        let t0 = Instant::now();
        let total = Duration::from_secs(gate::CONFIRM_SECONDS);
        let mut shown = u64::MAX;
        let result = loop {
            let left = total.saturating_sub(t0.elapsed()).as_secs() + 1;
            if left != shown {
                state::set_pill(
                    Some(format!(
                        "Yui sắp: {what} · Tab để đồng ý, chạm phím khác để hủy · {left}s"
                    )),
                    PillKind::Confirm,
                );
                shown = left;
            }
            match state::confirm() {
                state::Confirm::Approved => break Ok(()),
                state::Confirm::Rejected => break Err(Fail::Error(format!("bạn không duyệt: {what}"))),
                _ => {}
            }
            if state::control() == Control::Stopped {
                break Err(Fail::Halt(Halt::Stopped));
            }
            if t0.elapsed() >= total {
                break Err(Fail::Error(format!("hết giờ chờ duyệt, đã hủy: {what}")));
            }
            std::thread::sleep(Duration::from_millis(30));
        };
        state::set_confirm(state::Confirm::None);
        state::set_pill(None, PillKind::Info);
        self.emit(
            Stage::Acted,
            None,
            None,
            Some(match &result {
                Ok(()) => format!("được duyệt: {what}"),
                Err(_) => format!("không duyệt: {what}"),
            }),
        );
        result
    }

    /// Before a line with an effect: the user may have used the computer
    /// while the model was thinking. Still busy with it (input in the last
    /// TOUCH_QUIET_MS) means pause; otherwise bring the target back in front.
    fn ready(&mut self, cmd: &Command) -> Result<(), Fail> {
        // Moving a window uses neither the mouse nor the focus.
        if !cmd.has_effect() || matches!(cmd, Command::Window { .. }) {
            return Ok(());
        }
        if hook::ms_since(state::Using::Both) < TOUCH_QUIET_MS {
            state::pause();
            return Err(Fail::Halt(Halt::Paused));
        }
        if focus::foreground() != self.target {
            focus::focus(self.target).map_err(Fail::Error)?;
        }
        Ok(())
    }

    /// Let a paused session drive again (the user said so).
    pub fn resume(&mut self) {
        if state::control() == Control::Paused {
            state::set_control(Control::Idle);
        }
    }

    fn element(&self, n: u32) -> Result<Element, String> {
        self.table
            .iter()
            .find(|e| e.id == n)
            .cloned()
            .ok_or_else(|| format!("không có #{n} trong bảng (bảng có {} phần tử)", self.table.len()))
    }

    /// Where a target is, in physical pixels, and the element if it is one.
    fn resolve(&self, t: Target) -> Result<((i32, i32), Option<Element>), String> {
        let (p, e) = match t {
            Target::Element(n) => {
                let e = self.element(n)?;
                (e.rect.center(), Some(e))
            }
            Target::Image { x, y } => {
                // Locate by image, then pull onto the control under the
                // point (design 4.1 step D).
                let p = self.frame.to_physical(x, y)?;
                let scale = self.desk.scale_at(p.0, p.1);
                match table::snap(&self.table, p.0, p.1, table::snap_limit(scale)) {
                    Some(e) => (e.rect.center(), Some(e.clone())),
                    None => (p, None),
                }
            }
            Target::Relative { dx, dy } => {
                let (cx, cy) = desktop::cursor();
                ((cx as f64 + dx as f64, cy as f64 + dy as f64), None)
            }
        };
        if !self.desk.on_screen(p.0, p.1) {
            return Err(format!(
                "{t} ở {:.0},{:.0} nằm ngoài mọi màn hình; chỉ lại trong khung hình đang thấy",
                p.0, p.1
            ));
        }
        Ok(((p.0.round() as i32, p.1.round() as i32), e))
    }

    /// The Frame Fence (design 4.5), checked before every action.
    fn fence(&self, element: Option<&Element>) -> Result<(), String> {
        if desktop::desktop() != self.desk {
            return Err("màn hình vừa đổi bố cục, độ phân giải hoặc tỉ lệ; nhìn hình mới rồi chỉ lại".into());
        }
        let fg = focus::foreground();
        if fg != self.target && focus::pid_of(fg) != focus::pid_of(self.target) {
            return Err(format!(
                "cửa sổ ở trên cùng đã đổi sang \"{0}\". Làm trong cửa sổ đó, hoặc đưa cửa sổ cũ lên lại: window \"{1}\" front",
                focus::title(fg),
                focus::title(self.target)
            ));
        }
        if fg != self.target {
            focus::check_access(fg)?;
        }
        if let Some(e) = element {
            table::check_stale(e, &self.uia.recheck(e)?)?;
        }
        Ok(())
    }

    /// Fly to a target with the fence checked during the flight.
    fn fly_to(&mut self, t: Target, speed: Speed) -> Result<((i32, i32), Option<Element>), Fail> {
        halt_check()?;
        let (to, e) = self.resolve(t)?;
        if matches!(t, Target::Image { .. }) {
            self.snapped = e.as_ref().map(|e| e.id);
        }
        let t0 = Instant::now();
        let job = mover::launch(&self.desk, to, speed, input::left_held());
        self.emit(
            Stage::FlightStart,
            Some((to.0 as f64, to.1 as f64)),
            Some(Space::Physical),
            Some(format!("{:.0} ms", job.flight.duration_ms)),
        );
        let fenced = self.fence(e.as_ref());
        job.wait()?;
        let at = mover::settle(&self.desk, to)?;
        self.emit(
            Stage::Arrived,
            Some((at.0 as f64, at.1 as f64)),
            Some(Space::Physical),
            None,
        );
        fenced?;
        self.arrived = Some(Arrived {
            to,
            at,
            took: t0.elapsed(),
        });
        Ok((at, e))
    }

    fn click_here(&mut self, button: Button, double: bool) -> Result<(), Fail> {
        input::modifier_guard()?;
        let at = desktop::cursor();
        // Two clicks on one spot are two clicks, never a double one.
        // SAFETY: reads a system setting.
        let double_ms = unsafe { GetDoubleClickTime() } as u64;
        if let Some((t, p)) = self.clicked
            && (p.0 - at.0).abs() < 8
            && (p.1 - at.1).abs() < 8
        {
            let gone = t.elapsed().as_millis() as u64;
            sleep_checked((double_ms + 60).saturating_sub(gone))?;
        }
        self.clicked = Some((Instant::now(), at));
        for k in 0..if double { 2 } else { 1 } {
            if k > 0 {
                sleep_checked(70)?;
            }
            halt_check()?;
            self.effect = true;
            input::button(button, true, at)?;
            std::thread::sleep(Duration::from_millis(35));
            input::button(button, false, at)?;
            overlay::clicked();
        }
        Ok(())
    }

    /// The stages of a press in the flow log: a miss shows where it was.
    fn marks(&mut self, what: &str, looked: Duration, pressed: Duration) {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let way = match self.arrived.take() {
            Some(Arrived { to, at, took }) => format!(
                "muốn tới {},{}; tới {},{} sau {:.0} ms; ",
                to.0,
                to.1,
                at.0,
                at.1,
                ms(took)
            ),
            None => String::new(),
        };
        trace::hop(
            Lane::Input,
            Lane::Input,
            what,
            Some(ms(looked) + ms(pressed)),
            None,
            &format!(
                "{way}kiểm lại thứ dưới chuột {:.0} ms; nhấn và nhả {:.0} ms",
                ms(looked),
                ms(pressed)
            ),
        );
    }

    /// Whether the cell `m` is the one chosen now, as far as the app says.
    fn chosen(&self, m: &Meant) -> Option<bool> {
        let (x, y) = m.rect.center();
        let r = self.uia.read_at(x as i32, y as i32)?;
        if r.selected == Some(true) || r.focused {
            return Some(true);
        }
        // Another cell has the keyboard: surely not this one.
        let f = self.uia.focused()?;
        if f.grid.is_some() && !f.name.is_empty() {
            return Some(f.name == m.name);
        }
        None
    }

    /// Click the thing `meant` (or what is under the pointer) and say what
    /// the app shows of it afterwards, within about 300 ms.
    fn click_and_read(&mut self, button: Button, double: bool) -> Result<String, Fail> {
        let at = desktop::cursor();
        let m = self.meant.clone();
        let cell = m.as_ref().filter(|m| m.cell && button == Button::Left && !double);
        if let Some(m) = cell
            && self.chosen(m) == Some(true)
        {
            return Ok(format!("ô \"{}\" đã được chọn sẵn, không bấm lại", m.name));
        }
        let front = || (focus::foreground().0, focus::title(focus::foreground()));
        let (win, had) = (front(), self.uia.read_at(at.0, at.1));
        self.click_here(button, double)?;
        for ms in SHOWN {
            sleep_checked(ms)?;
            let now = front();
            if now != win {
                return Ok(format!("cửa sổ ở trên giờ là \"{}\"", now.1));
            }
            if let Some(m) = cell {
                if self.chosen(m) == Some(true) {
                    return Ok(format!("ô \"{}\" đang được chọn", m.name));
                }
                continue;
            }
            let r = self.uia.read_at(at.0, at.1);
            match (&had, &r) {
                (Some(a), Some(b)) if a.name != b.name || a.state() != b.state() || a.value != b.value => {
                    return Ok(b.text());
                }
                (Some(a), None) => return Ok(format!("\"{}\" không còn ở đó nữa", a.name)),
                _ => {}
            }
        }
        if let Some(m) = cell
            && self.chosen(m) == Some(false)
        {
            // Once more, then the truth.
            trace::note(Lane::Input, Lane::Input, "ô chọn chưa đúng, bấm lại một lần", &m.name);
            self.click_here(button, false)?;
            sleep_checked(120)?;
            if self.chosen(m) == Some(false) {
                let on = self.uia.focused().map(|f| f.name).unwrap_or_default();
                return Err(Fail::Error(format!(
                    "đã bấm hai lần nhưng app báo ô đang chọn là \"{on}\", không phải \"{}\"",
                    m.name
                )));
            }
            return Ok(format!("ô \"{}\" đang được chọn (bấm lần hai)", m.name));
        }
        Ok(match self.uia.read_at(at.0, at.1) {
            Some(r) => format!("{}; app chưa báo có gì đổi, nhìn hình mới", r.text()),
            None => "app không cho đọc lại; nhìn hình mới".into(),
        })
    }

    fn press_key(&mut self, vk: u16) -> Result<(), Fail> {
        halt_check()?;
        self.effect = true;
        input::key(vk, true)?;
        std::thread::sleep(Duration::from_millis(8));
        input::key(vk, false)?;
        Ok(())
    }

    /// What the cell with this frame holds; None when the app does not say.
    fn held(&self, r: &Rect) -> Option<String> {
        let (x, y) = r.center();
        self.uia.read_at(x as i32, y as i32)?.value
    }

    /// Wait until the cell holds the text (at most ~400 ms).
    fn holds(&self, r: &Rect, text: &str) -> Result<Option<String>, Fail> {
        let mut last = None;
        for ms in [40, 60, 100, 200] {
            sleep_checked(ms)?;
            last = self.held(r);
            if last.as_deref().is_some_and(|v| typing::holds(v, text)) {
                break;
            }
        }
        Ok(last)
    }

    fn go_to(&mut self, r: &Rect) -> Result<(), Fail> {
        let (x, y) = r.center();
        let to = (x as i32, y as i32);
        mover::launch(&self.desk, to, Speed::Fast, false).wait()?;
        mover::settle(&self.desk, to)?;
        self.click_here(Button::Left, false)
    }

    /// Text into the chosen cell, then Enter or Tab: an app keeps what is
    /// typed only once it is committed (typed twice, 100 became 100100).
    fn commit(&mut self, text: &str, vk: u16, paste: bool) -> Result<(), Fail> {
        if paste {
            // In the cell's own editor, so it is text and not cells.
            self.press_key(0x71)?;
            sleep_checked(40)?;
            input::key(0x11, true)?;
            let a = self.press_key(0x41);
            input::key(0x11, false)?;
            a?;
            if !clipboard::paste(text)? {
                return Err(Fail::Error("không mượn được clipboard để dán chữ có dấu".into()));
            }
        } else {
            self.type_keys(text)?;
        }
        sleep_checked(25)?;
        self.press_key(vk)
    }

    /// Text into the cell `m`, which is chosen already; what it holds then.
    fn write_cell(&mut self, m: &Meant, text: &str) -> Result<String, Fail> {
        if self.held(&m.rect).is_some_and(|v| v.trim() == text.trim()) {
            return Ok(format!("ô \"{}\" đã có sẵn \"{text}\", không gõ lại", m.name));
        }
        self.commit(text, 0x0D, false)?;
        let mut now = self.holds(&m.rect, text)?;
        if now.as_deref().is_some_and(|v| !typing::holds(v, text)) {
            // An IME can rewrite keys: once more, through the clipboard.
            self.go_to(&m.rect)?;
            self.commit(text, 0x0D, true)?;
            now = self.holds(&m.rect, text)?;
        }
        match now {
            Some(v) if typing::holds(&v, text) => Ok(format!("đọc lại: ô \"{}\" có \"{v}\"", m.name)),
            Some(v) => Err(Fail::Error(format!(
                "ô \"{}\" đang có \"{v}\", không phải \"{text}\" (đã thử hai cách). Gõ lại cả ô: type @\"ô {}\" \"...\"",
                m.name, m.name
            ))),
            None => Ok(format!(
                "đã gõ vào ô \"{}\" và Enter; app không cho đọc lại, nhìn hình mới",
                m.name
            )),
        }
    }

    /// Rows of text into the cells from the chosen one on, every one read
    /// back and a wrong one written again.
    fn fill(&mut self, m: &Meant, rows: &[Vec<String>]) -> Result<String, Fail> {
        if m.cells.is_empty() {
            return Err(Fail::Error(
                "fill cần ô bắt đầu, ví dụ fill @\"ô A1\" \"Tên | Giá\"".into(),
            ));
        }
        for (r, row) in rows.iter().enumerate() {
            if r > 0 {
                self.go_to(&m.cells[r][0])?;
                sleep_checked(30)?;
            }
            for (c, text) in row.iter().enumerate() {
                halt_check()?;
                if focus::foreground() != self.target {
                    return Err(Fail::Error(format!(
                        "cửa sổ khác vừa lên trước nên dừng ở hàng {} cột {}",
                        r + 1,
                        c + 1
                    )));
                }
                let last = c + 1 == row.len();
                let vk = if last { 0x0D } else { 0x09 };
                if text.is_empty() {
                    self.press_key(vk)?;
                } else {
                    self.commit(text, vk, false)?;
                }
                sleep_checked(15)?;
            }
        }
        sleep_checked(150)?;
        let (mut good, mut blind, mut bad) = (0, 0, Vec::new());
        for (r, row) in rows.iter().enumerate() {
            for (c, text) in row.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
                let at = m.cells[r][c];
                match self.held(&at) {
                    None => blind += 1,
                    Some(v) if typing::holds(&v, text) => good += 1,
                    Some(_) => {
                        self.go_to(&at)?;
                        self.commit(text, 0x0D, true)?;
                        match self.holds(&at, text)? {
                            Some(v) if typing::holds(&v, text) => good += 1,
                            v => bad.push(format!(
                                "hàng {} cột {} có \"{}\" thay vì \"{text}\"",
                                r + 1,
                                c + 1,
                                v.unwrap_or_default()
                            )),
                        }
                    }
                }
            }
        }
        if !bad.is_empty() {
            return Err(Fail::Error(format!(
                "điền đúng {good} ô, còn sai: {}. Chỉ gõ lại các ô sai",
                bad.join("; ")
            )));
        }
        Ok(if blind > 0 {
            format!("đã gõ xong; app không cho đọc lại {blind} ô, nhìn hình mới")
        } else {
            format!("đọc lại từ app: đúng cả {good} ô")
        })
    }

    /// A line of text into the field that was just clicked.
    fn write_field(&mut self, m: &Meant, text: &str) -> Result<String, Fail> {
        let had = self.held(&m.rect);
        if had.as_deref().is_some_and(|v| v.trim() == text.trim()) {
            return Ok(format!("ô \"{}\" đã có sẵn chữ này, không gõ lại", m.name));
        }
        if had.as_deref().is_none_or(|v| !v.is_empty()) {
            input::key(0x11, true)?;
            let a = self.press_key(0x41);
            input::key(0x11, false)?;
            a?;
        }
        self.type_text(text)?;
        let mut now = None;
        for ms in [40, 60, 100, 200] {
            sleep_checked(ms)?;
            now = self.held(&m.rect);
            // A field may complete what is typed: it has to be in there.
            if now.as_deref().is_some_and(|v| v.contains(text.trim())) {
                return Ok(format!("đọc lại: ô \"{}\" có \"{}\"", m.name, now.unwrap_or_default()));
            }
        }
        match now {
            Some(v) => Err(Fail::Error(format!(
                "ô \"{}\" đang có \"{v}\", không phải \"{text}\". Gõ lại cả ô: type @\"ô {}\" \"...\"",
                m.name, m.name
            ))),
            None => Ok("đã gõ; app không cho đọc lại, nhìn hình mới".into()),
        }
    }

    fn line(&mut self, cmd: &Command) -> Result<Report, Fail> {
        let speed = self.opts.speed;
        let mut field: Option<Element> = None;
        let mut expect = Expect::AnyChange;
        // The baseline is taken just before the first effect.
        let mut verifier: Option<Verifier> = None;
        // Without a table the app is asked about the thing itself: quick,
        // and it says what is so, not only that something changed.
        let verify = self.opts.verify
            && self.opts.table
            && cmd.has_effect()
            && !matches!(cmd, Command::Open { .. } | Command::Window { .. });
        let mut baseline = |s: &mut Session, field: Option<&Element>, expect: Expect| {
            if verify {
                let fp = s.uia.fingerprint(s.target, field);
                // A field that shows no value (a rich text document) is
                // checked by any change instead (title, tree, focus).
                let expect = if expect == Expect::ValueChange && fp.focus_value.is_none() {
                    Expect::AnyChange
                } else {
                    expect
                };
                verifier = Some(Verifier::new(fp, expect));
            }
        };
        let mut note = None;
        // (field text before, text typed) for a `type` line.
        let mut typed: Option<(Option<String>, String)> = None;
        match cmd {
            Command::Click { target, button, double } => {
                if let Some(t) = target {
                    self.fly_to(*t, speed)?;
                } else {
                    self.fence(None)?;
                }
                baseline(self, None, expect);
                // Last look, after everything that takes time.
                let t0 = Instant::now();
                self.still_there(desktop::cursor())?;
                let looked = t0.elapsed();
                let t0 = Instant::now();
                if self.opts.table {
                    self.click_here(*button, *double)?;
                } else {
                    note = Some(self.click_and_read(*button, *double)?);
                }
                self.marks("cú bấm", looked, t0.elapsed());
            }
            Command::Move { target } => {
                self.fly_to(*target, speed)?;
            }
            Command::Down { button } => {
                self.fence(None)?;
                input::modifier_guard()?;
                self.effect = true;
                input::button(*button, true, desktop::cursor())?;
            }
            Command::Up { button } => {
                baseline(self, None, expect);
                self.effect = true;
                input::button(*button, false, desktop::cursor())?;
            }
            Command::Drag { from, to } => {
                self.fly_to(*from, speed)?;
                let (dest, _) = self.resolve(*to)?;
                if let Some(clip) = focus::clip_rect()
                    && !clip.contains(dest.0 as f64, dest.1 as f64)
                {
                    return Err(Fail::Error(
                        "chỗ thả nằm ngoài vùng một app đang giam chuột; thoát chế độ đó của app hoặc thả trong cửa sổ của nó".into(),
                    ));
                }
                if focus::mouse_captured() {
                    return Err(Fail::Error(
                        "một cửa sổ đang giữ chuột nên chưa kéo; đợi nó nhả (đóng menu đang mở, hoặc press Esc) rồi kéo lại".into(),
                    ));
                }
                input::modifier_guard()?;
                baseline(self, None, expect);
                let t0 = Instant::now();
                self.still_there(desktop::cursor())?;
                let looked = t0.elapsed();
                self.marks("bắt đầu kéo", looked, Duration::ZERO);
                self.effect = true;
                input::button(Button::Left, true, desktop::cursor())?;
                sleep_checked(60)?;
                // Dragging flies no faster than the balanced speed.
                let drag_speed = if speed == Speed::Fast { Speed::Balanced } else { speed };
                self.fly_to(*to, drag_speed)?;
                sleep_checked(60)?;
                input::button(Button::Left, false, desktop::cursor())?;
                overlay::clicked();
            }
            Command::Scroll { target, notches } => {
                if let Some(t) = target {
                    self.fly_to(*t, speed)?;
                } else {
                    self.fence(None)?;
                }
                baseline(self, None, expect);
                for k in 0..notches.unsigned_abs() {
                    if k > 0 {
                        sleep_checked(40)?;
                    }
                    halt_check()?;
                    self.effect = true;
                    input::wheel_notch(*notches > 0)?;
                }
            }
            Command::Fill { rows } => {
                self.fence(None)?;
                let m = self.meant.clone().unwrap_or_default();
                note = Some(self.fill(&m, rows)?);
            }
            Command::Type { target: None, text }
                if !self.opts.table && self.meant.as_ref().is_some_and(|m| m.cell || m.field) =>
            {
                self.fence(None)?;
                let m = self.meant.clone().unwrap_or_default();
                note = Some(if m.cell {
                    self.write_cell(&m, text)?
                } else {
                    self.write_field(&m, text)?
                });
            }
            Command::Type { target, text } => {
                expect = Expect::ValueChange;
                let before: Option<String>;
                if let Some(n) = target {
                    let (_, e) = self.fly_to(Target::Element(*n), speed)?;
                    let e = e.expect("element target");
                    if e.password {
                        return Err(Fail::Error(format!("#{n} là ô mật khẩu, Yui không gõ vào đó")));
                    }
                    if typing::method(text, self.uia.settable(&e), self.ime) == Method::SetValue {
                        before = self.uia.text(Some(&e));
                        baseline(self, Some(&e), expect);
                        halt_check()?;
                        self.effect = true;
                        self.uia.set_value(&e, text)?;
                        note = Some("SetValue".into());
                        field = Some(e);
                    } else {
                        // Click to put the caret in the field, then type.
                        self.click_here(Button::Left, false)?;
                        sleep_checked(60)?;
                        before = self.uia.text(Some(&e));
                        baseline(self, Some(&e), expect);
                        note = Some(self.type_text(text)?);
                        field = Some(e);
                    }
                } else {
                    self.fence(None)?;
                    before = self.uia.text(None);
                    baseline(self, None, expect);
                    note = Some(self.type_text(text)?);
                }
                typed = Some((before, text.clone()));
            }
            Command::Press { chord } => {
                self.fence(None)?;
                input::modifier_guard()?;
                baseline(self, None, expect);
                self.effect = true;
                let vks = chord.vks();
                for vk in &vks {
                    halt_check()?;
                    input::key(*vk, true)?;
                    std::thread::sleep(Duration::from_millis(8));
                }
                for vk in vks.iter().rev() {
                    input::key(*vk, false)?;
                    std::thread::sleep(Duration::from_millis(8));
                }
                if !self.opts.table {
                    sleep_checked(120)?;
                    note = self.uia.focused().filter(|f| !f.name.is_empty()).map(|f| {
                        let name: String = f.name.chars().take(60).collect();
                        format!("con trỏ đang ở {} \"{name}\"", aim::sort_name(f.role))
                    });
                }
            }
            Command::Wait { ms } => {
                sleep_checked(*ms as u64)?;
            }
            Command::Open { what } => {
                halt_check()?;
                self.effect = true;
                let (label, window) = shell::open(what)?;
                match window {
                    Some(w) => {
                        // The new window is the target from now on.
                        if self.retarget(w).is_ok() {
                            note = Some(format!("{label}; cửa sổ mới \"{}\"", focus::title(w)));
                        } else {
                            note = Some(label);
                        }
                    }
                    None => note = Some(format!("{label}; chưa thấy cửa sổ mới")),
                }
            }
            Command::Window { name, to } => {
                halt_check()?;
                let w = match name {
                    Some(n) => crate::place::find(n)?,
                    None => self.target,
                };
                let at = match to {
                    Place::At { x, y } => {
                        let p = self.frame.to_physical(*x, *y)?;
                        Some((p.0.round() as i32, p.1.round() as i32))
                    }
                    _ => None,
                };
                // Out of the way of the window being worked on.
                let avoid =
                    (w != self.target && focus::visible(self.target)).then(|| crate::place::seen_rect(self.target));
                self.effect = true;
                note = Some(crate::place::put(w, *to, avoid, at)?);
            }
            Command::Say { text } => layer1::say(text),
            Command::Done { .. } => {}
            Command::Confirm { what } => {
                self.approval(what)?;
            }
            Command::Point { target, label } => {
                note = Some(self.point(*target, label.clone())?);
            }
            Command::Draw(shape) => {
                let id = layer1::add(shape.clone())?;
                note = Some(format!("@{id}"));
            }
            Command::Erase { id } => layer1::erase(*id)?,
            Command::Clear => layer1::clear(),
            Command::Edit(e) => note = Some(layer1::edit(e)?),
            Command::WaitUser { hint } => {
                let hint = hint.clone();
                note = Some(if self.wait_user(&hint, Duration::from_secs(90)) {
                    "người dùng đã làm".into()
                } else {
                    "người dùng tắt hướng dẫn".into()
                });
            }
        }
        if self.effect {
            self.last_action = Some(Instant::now());
        }
        if let Some(n) = self.snapped.take() {
            let s = format!("hút về #{n}");
            note = Some(match note {
                Some(o) => format!("{o}; {s}"),
                None => s,
            });
        }
        self.emit(Stage::Acted, None, None, note.clone());
        let verdict = match verifier {
            Some(v) => Some(self.verify(v, field.as_ref())?),
            None => None,
        };
        if let Some(v) = verdict {
            self.emit(Stage::Verified, None, None, Some(v.text().into()));
        }
        // The text itself must have arrived whole (an IME can rewrite it).
        if let Some((before, text)) = typed {
            let after = self.uia.text(field.as_ref());
            if typing::landed(before.as_deref(), after.as_deref(), &text) == Some(false) {
                let tail: String = {
                    let a = after.unwrap_or_default();
                    let n = a.chars().count();
                    a.chars().skip(n.saturating_sub(text.chars().count() + 10)).collect()
                };
                return Err(Fail::Error(format!(
                    "chữ gõ ra không khớp. Mong muốn \"{text}\", ô đang có \"...{tail}\"{}. Xem lại chữ trong ô, sửa phần sai rồi mới làm tiếp",
                    if self.ime {
                        " (bộ gõ tiếng Việt đang chạy, có thể nó đã sửa chữ)"
                    } else {
                        ""
                    }
                )));
            }
        }
        Ok(Report { verdict, note })
    }

    /// Guide mode (design 7.1): Yui's pointer flies to the spot while the
    /// real mouse stays put, then a ring (and label) marks it.
    fn point(&mut self, t: Target, label: Option<String>) -> Result<String, Fail> {
        halt_check()?;
        let (to, e) = self.resolve(t)?;
        let from = {
            let p = state::pointer();
            p.pos
        };
        let target = (to.0 as f64, to.1 as f64);
        let scale = self.desk.scale_at(target.0, target.1);
        let flight = Flight::new(from, target, scale, self.opts.speed);
        state::pointer().flight = Some((flight, Instant::now()));
        let r = sleep_checked(flight.duration_ms.ceil() as u64);
        {
            let mut p = state::pointer();
            p.flight = None;
            p.pos = target;
        }
        r?;
        overlay::clicked();
        let (ix, iy) = self.frame.to_image(target.0, target.1);
        let ring = match &e {
            Some(e) => Shape::Box {
                at: yui_core::draw::Anchor::Element(e.id),
                label: label.clone(),
                color: None,
            },
            None => Shape::Circle {
                x: ix as i32,
                y: iy as i32,
                r: 18,
                color: None,
            },
        };
        let id = layer1::add(ring)?;
        if e.is_none()
            && let Some(l) = label
        {
            layer1::add(Shape::Label {
                x: ix as i32 + 24,
                y: iy as i32 - 12,
                text: l,
                color: None,
            })?;
        }
        Ok(format!("chỉ vào {ix},{iy} (@{id})"))
    }

    /// Type one line of text at the caret (design 6.2).
    fn type_text(&mut self, text: &str) -> Result<String, Fail> {
        input::modifier_guard()?;
        if typing::method(text, false, self.ime) == Method::Paste {
            halt_check()?;
            self.effect = true;
            if clipboard::paste(text)? {
                return Ok("dán qua clipboard".into());
            }
            if self.ime && !text.is_ascii() {
                // Typing key by key would let the IME mangle the text.
                return Err(Fail::Error(
                    "không mượn được clipboard để dán (đang chứa hình hoặc bị app khác giữ), mà gõ từng phím thì bộ gõ tiếng Việt sẽ làm hỏng chữ. Hãy tắt bộ gõ hoặc copy một chữ bất kỳ rồi thử lại".into(),
                ));
            }
        }
        let latency = self.type_keys(text)?;
        Ok(format!("gõ từng ký tự, cửa sổ phản hồi {latency} ms"))
    }

    /// Key by key into whatever has the keyboard; the window's response time.
    fn type_keys(&mut self, text: &str) -> Result<u64, Fail> {
        input::modifier_guard()?;
        let window = focus::foreground();
        let mut latency = focus::latency_ms(window);
        for step in typing::plan(text) {
            if step.check {
                if focus::foreground() != window {
                    return Err(Fail::Error("ô đang gõ mất focus giữa chừng nên Yui dừng; chữ có thể mới gõ được một phần. Nhìn lại trong ô có gì rồi gõ tiếp phần thiếu: type @\"ô ...\" \"...\"".into()));
                }
                input::modifier_guard()?;
                latency = focus::latency_ms(window);
            }
            sleep_checked(typing::paced_gap(step.gap_ms, latency))?;
            self.effect = true;
            input::unicode(&step.units)?;
        }
        Ok(latency)
    }

    /// Look again on the schedule until changed and stable, or give up.
    fn verify(&mut self, mut v: Verifier, field: Option<&Element>) -> Result<Verdict, Fail> {
        let acted = Instant::now();
        for t in SCHEDULE_MS {
            let due = acted + Duration::from_millis(t);
            let now = Instant::now();
            if due > now {
                sleep_checked((due - now).as_millis() as u64)?;
            }
            if let Some(verdict) = v.observe(self.uia.fingerprint(self.target, field)) {
                return Ok(verdict);
            }
        }
        Ok(Verdict::Unsure)
    }
}
