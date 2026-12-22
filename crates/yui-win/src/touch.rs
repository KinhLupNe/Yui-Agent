//! Single touches of the mouse and the keyboard for the control core
//! (docs/loi-dieu-khien.md, C): each one looks again right before it does
//! anything, and says whether Windows passed it on.

use std::time::{Duration, Instant};

use yui_core::aim;
use yui_core::command::{Button, Command};
use yui_core::coords::Rect;
use yui_core::gate;
use yui_core::keys::Chord;
use yui_core::motion::Speed;
use yui_core::table::Element;
use yui_core::trace::{self, Lane};
use yui_core::typing::{self, Method};
use yui_core::work::Sent;

use crate::exec::{Fail, Session};
use crate::focus;
use crate::hook;
use crate::state::{self, Using};
use crate::uia::Reading;
use crate::{clipboard, desktop, input, mover};

/// The user's hand has to be off the same device this long.
const QUIET_MS: u64 = 400;
/// How long Yui waits for that before it says so.
const QUIET_WAIT: Duration = Duration::from_secs(3);
/// How long Windows may take to show Yui its own events.
const ARRIVE: Duration = Duration::from_millis(120);

/// Asked along the way: may this go on? Waits while the user speaks.
pub type MayGo<'a> = dyn Fn() -> Result<(), String> + 'a;

enum Stop {
    No(String),
    Moved(String),
}

impl From<String> for Stop {
    fn from(e: String) -> Stop {
        Stop::No(e)
    }
}

/// Why it stopped, in the ledger's words when it has any.
fn halted(may: &MayGo, by: Using) -> String {
    match may() {
        Err(why) => why,
        Ok(()) if by == Using::Keys => "người dùng đang gõ phím hoặc vừa bấm Esc".into(),
        Ok(()) => "người dùng đang dùng chuột hoặc vừa bấm Esc".into(),
    }
}

/// Wait until the user's hand is off the mouse (or the keyboard).
fn quiet(by: Using) -> Result<(), String> {
    let t0 = Instant::now();
    while hook::ms_since(by) < QUIET_MS {
        if t0.elapsed() > QUIET_WAIT {
            return Err(match by {
                Using::Keys => "người dùng đang gõ phím; đợi họ gõ xong".into(),
                _ => "người dùng đang dùng chuột; đợi họ xong".into(),
            });
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Every event sent since `before` was seen to come through.
fn arrived(before: u64, events: u64) -> bool {
    let t0 = Instant::now();
    while hook::ours() < before + events {
        if t0.elapsed() > ARRIVE {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

impl Session {
    /// The thing at a point, as the app has it now.
    pub fn reading(&self, x: i32, y: i32) -> Option<Reading> {
        self.uia.read_at(x, y)
    }

    /// What has the keyboard, as the app has it now.
    pub fn focus_reading(&self) -> Option<Reading> {
        let mut r = self.uia.focused_reading()?;
        if r.value.is_none() && !r.cell && !r.secret {
            r.value = self.uia.text(None);
        }
        Some(r)
    }

    /// The first door: the rules of the machine, and the user when they
    /// have to be asked. `on`: the name of the thing and whether it is a
    /// password field; `asked`: the user approved it just now.
    pub fn permit(
        &mut self,
        cmd: &Command,
        on: Option<(&str, bool, Rect)>,
        asked: bool,
        may: &MayGo,
    ) -> Result<(), String> {
        let e = on.map(|(name, password, rect)| Element {
            id: 0,
            role: "",
            role_id: 0,
            name: name.to_string(),
            automation_id: String::new(),
            value: None,
            rect,
            ancestor: None,
            dialog: None,
            password,
            handle: 0,
        });
        let fg = focus::foreground();
        let ctx = gate::Context {
            window_title: &focus::title(fg),
            exe: &focus::exe_name(focus::pid_of(fg)).unwrap_or_default(),
            element: e.as_ref(),
        };
        match gate::assess(cmd, &ctx) {
            gate::Risk::Confirm(_) if asked => Ok(()),
            // The pointer waits on the thing while the user decides.
            gate::Risk::Confirm(what) => {
                if let Some((x, y)) = on.map(|o| o.2.center()) {
                    let _ = mover::launch(&self.desk, (x as i32, y as i32), Speed::Balanced, false).wait();
                }
                self.approval(&what).map_err(|e| match e {
                    Fail::Error(e) => e,
                    Fail::Halt(_) => halted(may, Using::Keys),
                })
            }
            gate::Risk::Block(why) => Err(format!("bị chặn: {why}")),
            gate::Risk::Allow => Ok(()),
        }
    }

    /// The window worked on in front, its layout as it was.
    fn in_front(&self) -> Result<(), String> {
        // The taskbar or the Start menu may be left in front; a window the
        // user went to is theirs, and the fence says so.
        if focus::is_shell_surface(focus::foreground()) {
            focus::focus(self.target)?;
        }
        self.fence(None)
    }

    /// Before a press: the thing under the pointer is still the one meant.
    fn still(&self, at: (i32, i32), name: &str, rect: Rect) -> Result<(), String> {
        let under = self.uia.at(at.0, at.1);
        let close = |a: &Rect, b: &Rect| {
            (a.x - b.x).abs() + (a.y - b.y).abs() + (a.right() - b.right()).abs() + (a.bottom() - b.bottom()).abs() <= 8
        };
        let plain = aim::plain(name);
        // An address is all of the name: A1 is in "A10" too.
        let whole = aim::address(name).is_some();
        let same = |n: &aim::Node| {
            let now = aim::plain(&n.name);
            if whole {
                now == plain
            } else {
                now.contains(&plain) || close(&n.rect, &rect)
            }
        };
        if under.is_empty() || plain.is_empty() || under.iter().any(same) {
            return Ok(());
        }
        let now = aim::under(&under)
            .map(|n| format!("{} \"{}\"", aim::sort_name(n.role), n.name))
            .unwrap_or_else(|| "thứ khác".into());
        Err(format!("chỗ đó giờ là {now}, không còn là \"{name}\""))
    }

    /// Click at `at`. `is`: what must be under the pointer, by the name and
    /// the frame the app gave it.
    pub fn press_at(
        &mut self,
        at: (i32, i32),
        is: Option<(&str, Rect)>,
        button: Button,
        double: bool,
        may: &MayGo,
    ) -> Sent {
        let t0 = Instant::now();
        let mut seen = true;
        let mut looked = Duration::ZERO;
        let r = (|s: &mut Session| -> Result<(), Stop> {
            quiet(Using::Mouse)?;
            may()?;
            s.in_front()?;
            let place = focus::root_of(focus::foreground());
            state::set_using(Using::Mouse);
            let fail = |e: Fail| match e {
                Fail::Error(e) => Stop::No(e),
                Fail::Halt(_) => Stop::No(halted(may, Using::Mouse)),
            };
            mover::launch(&s.desk, at, s.speed(), input::left_held())
                .wait()
                .map_err(|e| fail(e.into()))?;
            mover::settle(&s.desk, at).map_err(|e| fail(e.into()))?;
            // Last look, after everything that takes time.
            s.fence(None)?;
            if focus::root_of(focus::foreground()) != place {
                return Err(Stop::No(
                    "cửa sổ ở trước đổi ngay khi chuột đang tới, nên chưa bấm; nhìn hình mới".into(),
                ));
            }
            may()?;
            let t1 = Instant::now();
            if let Some((name, rect)) = is {
                s.still(at, name, rect).map_err(Stop::Moved)?;
            }
            looked = t1.elapsed();
            let before = hook::ours();
            s.click_here(button, double).map_err(fail)?;
            seen = arrived(before, if double { 4 } else { 2 });
            Ok(())
        })(self);
        state::set_using(Using::Nothing);
        self.acted();
        trace::hop(
            Lane::Input,
            Lane::Input,
            "cú bấm",
            Some(t0.elapsed().as_secs_f64() * 1000.0),
            None,
            &format!(
                "tới {},{}; nhìn lại dưới chuột {:.0} ms; {}",
                at.0,
                at.1,
                looked.as_secs_f64() * 1000.0,
                match &r {
                    Ok(()) if seen => "Windows đã nhận".to_string(),
                    Ok(()) => "chưa thấy Windows nhận".to_string(),
                    Err(Stop::No(e) | Stop::Moved(e)) => format!("chưa bấm: {e}"),
                }
            ),
        );
        match r {
            Ok(()) if seen => Sent::Yes,
            Ok(()) => Sent::Unknown,
            Err(e) => {
                input::cleanup(true);
                match e {
                    Stop::No(e) => Sent::No(e),
                    Stop::Moved(e) => Sent::Moved(e),
                }
            }
        }
    }

    /// Press a chord, if what it is for still has the keyboard.
    pub fn chord(&mut self, chord: &Chord, holds: &dyn Fn(&Session) -> bool, may: &MayGo) -> Sent {
        let vks = chord.vks();
        let mut some = false;
        let r = (|s: &mut Session| -> Result<bool, String> {
            quiet(Using::Keys)?;
            may()?;
            s.in_front()?;
            if !holds(s) {
                return Err("con trỏ đã chuyển sang chỗ khác".into());
            }
            state::set_using(Using::Keys);
            input::modifier_guard()?;
            let before = hook::ours();
            for vk in &vks {
                if state::halted().is_some() {
                    return Err(halted(may, Using::Keys));
                }
                some = true;
                input::key(*vk, true)?;
                std::thread::sleep(Duration::from_millis(8));
            }
            for vk in vks.iter().rev() {
                input::key(*vk, false)?;
                std::thread::sleep(Duration::from_millis(4));
            }
            Ok(arrived(before, vks.len() as u64 * 2))
        })(self);
        state::set_using(Using::Nothing);
        self.acted();
        match r {
            Ok(true) => Sent::Yes,
            Ok(false) => Sent::Unknown,
            Err(e) => {
                input::cleanup(true);
                // Half a chord may have done something already.
                if some { Sent::Unknown } else { Sent::No(e) }
            }
        }
    }

    /// Type one line into whatever has the keyboard, as long as `holds`
    /// says it is still the right thing. `paste`: through the clipboard,
    /// after an IME rewrote the keys once.
    pub fn write(&mut self, text: &str, paste: bool, holds: &dyn Fn(&Session, usize) -> bool, may: &MayGo) -> Sent {
        let mut typed = 0;
        let r = self.write_in(text, paste, holds, may, &mut typed);
        state::set_using(Using::Nothing);
        self.acted();
        match r {
            Ok(true) => Sent::Yes,
            Ok(false) => Sent::Unknown,
            Err(why) => {
                input::cleanup(true);
                Sent::Cut { typed, why }
            }
        }
    }

    fn write_in(
        &mut self,
        text: &str,
        paste: bool,
        holds: &dyn Fn(&Session, usize) -> bool,
        may: &MayGo,
        typed: &mut usize,
    ) -> Result<bool, String> {
        let gone = || "con trỏ đã chuyển sang chỗ khác".to_string();
        quiet(Using::Keys)?;
        may()?;
        self.in_front()?;
        if !holds(self, 0) {
            return Err(gone());
        }
        if !state::held().is_empty() {
            return Err("Yui còn giữ phím hoặc nút chuột từ lệnh trước; nhả ra (up) rồi mới gõ".into());
        }
        state::set_using(Using::Keys);
        input::modifier_guard()?;
        let before = hook::ours();
        if paste || typing::method(text, false, self.ime) == Method::Paste {
            if clipboard::paste(text)? {
                *typed = text.chars().count();
                return Ok(arrived(before, 4));
            }
            if self.ime && !text.is_ascii() {
                return Err("không mượn được clipboard để dán (đang chứa hình hoặc bị app khác giữ), mà gõ từng phím thì bộ gõ tiếng Việt sẽ làm hỏng chữ; nhờ người dùng tắt bộ gõ hoặc copy một chữ bất kỳ rồi thử lại".into());
            }
        }
        let window = focus::foreground();
        let mut latency = focus::latency_ms(window);
        let mut events = 0;
        for step in typing::plan(text) {
            if step.check {
                input::modifier_guard()?;
                latency = focus::latency_ms(window);
            }
            let until = Instant::now() + Duration::from_millis(typing::paced_gap(step.gap_ms, latency));
            loop {
                if state::halted().is_some() {
                    return Err(halted(may, Using::Keys));
                }
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                std::thread::sleep(left.min(Duration::from_millis(4)));
            }
            may()?;
            if focus::foreground() != window || !holds(self, *typed) {
                return Err(gone());
            }
            input::unicode(&step.units)?;
            events += step.units.len() as u64 * 2;
            *typed += 1;
        }
        Ok(arrived(before, events))
    }
}

/// The pointer, if it is on the monitor worked on.
pub fn pointer() -> (i32, i32) {
    desktop::cursor()
}
