//! A made-up computer for the tests: a grid that keeps text open until it is
//! committed the way a spreadsheet does, a field, a page of text, a switch,
//! buttons, a dialog. It answers late, moves things, loses them, and its
//! user talks, stops and touches the mouse while Yui works. It also keeps
//! its own book of what Yui must never do, apart from the core's.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::deed::{self, Deed};
use super::ledger::{End, Ledger, May, Ms, Order, Receipt, Reply, Said, Scope};
use super::{Aim, Front, Sent, Thing, Touch, World};
use crate::aim;
use crate::command::Button;
use crate::coords::Rect;
use crate::fastpath::fold;
use crate::table::role;
use crate::{typing, voice};

/// Small, seeded, always the same.
pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }

    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Grid,
    Field,
    Page,
}

/// What the app is like at one moment.
#[derive(Debug, Clone)]
pub struct St {
    pub grid: BTreeMap<(i32, i32), String>,
    pub edit: Option<((i32, i32), String)>,
    pub sel: (i32, i32),
    pub focus: Focus,
    pub field: String,
    whole: bool,
    pub page: String,
    pub on: bool,
    pub buttons: Vec<String>,
    pub presses: BTreeMap<String, u32>,
    pub dialog: Option<String>,
    pub title: String,
    /// The app is open; before that only "open" does anything.
    pub up: bool,
    /// Another window has come in front; it has a "Tiếp" of its own.
    pub covered: bool,
    dy: i32,
}

/// Something that happens by itself or that the user or the model does.
#[derive(Debug, Clone)]
pub enum Event {
    /// The first words of a sentence.
    Hear(String),
    Say(String),
    Call(String, String),
    Forget(String),
    /// The user moves the mouse, or presses a key that types nothing.
    Mouse,
    Key,
    /// The user clicks a cell.
    Pick(i32, i32),
    Vanish(String),
    Appear(String),
    Shift(i32),
    /// Another window comes up by itself, or goes.
    Cover(bool),
    /// The user goes to the other window, or back.
    Switch(bool),
}

pub struct App {
    pub now: Ms,
    pub st: St,
    past: Vec<(Ms, St)>,
    pub lag: Ms,
    /// What this app tells about itself.
    pub tells_choice: bool,
    pub tells_value: bool,
    /// Percent of clicks and keys Windows does not confirm.
    pub loses: u64,
    pub rng: Rng,
    pub ledger: Ledger,
    pub plan: VecDeque<(Ms, Event)>,
    pub replies: Vec<Reply>,
    pub calls: Vec<String>,
    /// Everything Yui did, in order.
    pub did: Vec<String>,
    using: Scope,
    running: Option<Order>,
    // The test's own book.
    stopped: bool,
    stopped_at: Option<Ms>,
    dead: BTreeSet<u64>,
    mouse_in_way: bool,
    key_in_way: bool,
    /// The last touch of Yui, the last press of the user, and the last time
    /// they went to another window.
    touched_at: Ms,
    pressed_at: Ms,
    switched_at: Ms,
    pub started: Vec<Order>,
    pub ends: Vec<(u64, End)>,
}

const BUTTONS_X: i32 = 300;

impl App {
    pub fn new(seed: u64) -> App {
        App {
            now: 1,
            st: St {
                grid: BTreeMap::new(),
                edit: None,
                sel: (1, 1),
                focus: Focus::Grid,
                field: String::new(),
                whole: false,
                page: String::new(),
                on: false,
                buttons: vec!["Tiếp".into(), "Gửi".into(), "Bảng trống".into()],
                presses: BTreeMap::new(),
                dialog: None,
                title: "Bảng".into(),
                up: true,
                covered: false,
                dy: 0,
            },
            past: Vec::new(),
            lag: 0,
            tells_choice: true,
            tells_value: true,
            loses: 0,
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            ledger: Ledger::default(),
            plan: VecDeque::new(),
            replies: Vec::new(),
            calls: Vec::new(),
            did: Vec::new(),
            using: Scope::Passive,
            running: None,
            stopped: false,
            stopped_at: None,
            dead: BTreeSet::new(),
            mouse_in_way: false,
            key_in_way: false,
            touched_at: 0,
            pressed_at: 0,
            switched_at: 0,
            started: Vec::new(),
            ends: Vec::new(),
        }
    }

    pub fn at(&mut self, t: Ms, e: Event) {
        self.plan.push_back((t, e));
    }

    pub fn cell(&self, name: &str) -> &str {
        let (c, r) = aim::address(name).unwrap();
        self.st.grid.get(&(c, r)).map_or("", String::as_str)
    }

    pub fn pressed(&self, name: &str) -> u32 {
        self.st.presses.get(name).copied().unwrap_or(0)
    }

    pub fn receipts(&self, call: &str) -> Vec<&Receipt> {
        self.replies
            .iter()
            .filter(|r| r.call == call)
            .map(|r| &r.receipt)
            .collect()
    }

    /// The state the app's answers are taken from: a little behind.
    fn shown(&self) -> &St {
        let t = self.now.saturating_sub(self.lag);
        // Kept states are those that were true until that moment.
        self.past
            .iter()
            .find(|(until, _)| *until > t)
            .map_or(&self.st, |(_, s)| s)
    }

    /// Before every change: keep what was.
    fn keep(&mut self) {
        self.past.push((self.now, self.st.clone()));
        if self.past.len() > 64 {
            self.past.remove(0);
        }
    }

    // ---- time ----

    fn pass(&mut self, ms: Ms) {
        let until = self.now + ms;
        while self.plan.front().is_some_and(|(t, _)| *t <= until) {
            let (t, e) = self.plan.pop_front().unwrap();
            self.now = self.now.max(t);
            self.happen(e);
        }
        self.now = self.now.max(until);
    }

    fn happen(&mut self, e: Event) {
        match e {
            Event::Hear(t) => {
                self.ledger.talking(true);
                let r = self.ledger.hearing(&t, self.now);
                if voice::is_stop(&t) {
                    self.note_stop();
                }
                self.replies.extend(r.unwrap_or_default());
            }
            Event::Say(t) => {
                let busy = self.ledger.running().map(|o| o.no);
                self.ledger.talking(true);
                let (said, r) = self.ledger.heard(&t, self.now);
                self.ledger.talking(false);
                match said {
                    Said::Stop => self.note_stop(),
                    Said::Fix => {
                        self.stopped = false;
                        self.dead.extend(busy);
                    }
                    Said::Nothing => {}
                    _ => self.stopped = false,
                }
                self.replies.extend(r);
            }
            Event::Call(id, lines) => {
                self.calls.push(id.clone());
                let mut c = deed::call(&id, &lines, self.now.saturating_sub(300));
                c.place = self.place();
                let r = self.ledger.call(c, self.now);
                self.replies.extend(r);
            }
            Event::Forget(id) => self.ledger.forget(&[id]),
            Event::Mouse => {
                self.mouse_in_way |= self.using == Scope::Pointer;
                self.ledger.touched(Scope::Pointer, self.using);
            }
            Event::Key => {
                self.pressed_at = self.now;
                self.key_in_way |= self.using == Scope::Keyboard;
                self.ledger.touched(Scope::Keyboard, self.using);
            }
            Event::Pick(c, r) => {
                self.happen(Event::Mouse);
                self.pressed_at = self.now;
                if self.st.dialog.is_none() && !self.st.covered {
                    self.keep();
                    self.click_cell(c, r);
                }
            }
            Event::Vanish(n) => {
                self.keep();
                self.st.buttons.retain(|b| *b != n);
            }
            Event::Appear(n) => {
                self.keep();
                if !self.st.buttons.contains(&n) {
                    self.st.buttons.insert(0, n);
                }
            }
            Event::Shift(dy) => {
                self.keep();
                self.st.dy = dy;
            }
            Event::Switch(on) => {
                self.pressed_at = self.now;
                if on {
                    self.switched_at = self.now;
                }
                self.happen(Event::Cover(on));
            }
            Event::Cover(on) => {
                self.keep();
                self.st.covered = on;
            }
        }
    }

    fn note_stop(&mut self) {
        self.stopped = true;
        self.stopped_at = Some(self.now);
    }

    // ---- the app itself ----

    fn commit(&mut self) {
        if let Some((at, text)) = self.st.edit.take() {
            // A formula shows its result.
            let v = if text.starts_with('=') { "42".into() } else { text };
            self.st.grid.insert(at, v);
        }
    }

    fn click_cell(&mut self, c: i32, r: i32) {
        match &mut self.st.edit {
            Some((at, _)) if *at == (c, r) => return,
            Some((_, text)) if text.starts_with('=') => {
                text.push_str(&aim::cell_name(c, r));
                return;
            }
            _ => {}
        }
        self.commit();
        self.st.sel = (c, r);
        self.st.focus = Focus::Grid;
    }

    fn names(&self) -> Vec<String> {
        if !self.st.up {
            return Vec::new();
        }
        if self.st.covered {
            return vec!["Tiếp".into()];
        }
        if self.st.dialog.is_some() {
            return vec!["OK".into()];
        }
        let mut v = self.st.buttons.clone();
        v.extend(["Tên", "Trang", "Đậm"].map(String::from));
        for c in 1..=5 {
            for r in 1..=9 {
                v.push(aim::cell_name(c, r));
            }
        }
        v
    }

    /// A thing by its exact name: where it is now, what it says a little
    /// late.
    fn thing(&self, name: &str) -> Option<Thing> {
        if !self.names().iter().any(|n| n == name) {
            return None;
        }
        let (live, old, dy) = (&self.st, self.shown(), self.st.dy);
        let base = |role, x, y, w, h| Thing {
            name: name.to_string(),
            role,
            rect: Rect::new(x, y + dy, w, h),
            ..Thing::default()
        };
        let value = |v: &str| self.tells_value.then(|| v.to_string());
        Some(match name {
            "Tên" => Thing {
                line: true,
                value: value(&old.field),
                focused: Some(live.focus == Focus::Field),
                ..base(role::EDIT, 10, 10, 200, 20)
            },
            "Trang" => Thing {
                value: value(&old.page),
                focused: Some(live.focus == Focus::Page),
                ..base(role::DOCUMENT, 700, 100, 300, 300)
            },
            "Đậm" => Thing {
                on: Some(old.on),
                ..base(role::CHECK_BOX, 10, 40, 60, 20)
            },
            _ => match aim::address(name) {
                Some(at) => {
                    let open = old.edit.as_ref().filter(|e| e.0 == at).map(|e| e.1.as_str());
                    let kept = old.grid.get(&at).map_or("", String::as_str);
                    Thing {
                        cell: true,
                        // Text not committed yet is shown like any other.
                        value: value(open.unwrap_or(kept)),
                        chosen: self
                            .tells_choice
                            .then_some(old.focus == Focus::Grid && old.sel == at && old.edit.is_none()),
                        ..base(role::DATA_ITEM, 50 + at.0 * 80, 100 + at.1 * 20, 80, 20)
                    }
                }
                None => {
                    let i = live.buttons.iter().position(|b| b == name).unwrap_or(0) as i32;
                    base(role::BUTTON, BUTTONS_X + i * 80, 40, 70, 20)
                }
            },
        })
    }

    fn hit(&self, x: f64, y: f64) -> Option<String> {
        self.names()
            .into_iter()
            .find(|n| self.thing(n).is_some_and(|t| t.rect.contains(x, y)))
    }

    fn focus_name(&self) -> Option<String> {
        if self.st.dialog.is_some() || self.st.covered || !self.st.up {
            return None;
        }
        match self.st.focus {
            Focus::Grid => Some(aim::cell_name(self.st.sel.0, self.st.sel.1)),
            Focus::Field => Some("Tên".into()),
            Focus::Page => Some("Trang".into()),
        }
    }

    fn click(&mut self, name: &str) {
        self.keep();
        if self.st.covered {
            *self.st.presses.entry(format!("{name} bên kia")).or_default() += 1;
            return;
        }
        if let Some((c, r)) = aim::address(name) {
            self.click_cell(c, r);
            return;
        }
        self.commit();
        match name {
            "Tên" => self.st.focus = Focus::Field,
            "Trang" => self.st.focus = Focus::Page,
            "Đậm" => self.st.on = !self.st.on,
            b => {
                *self.st.presses.entry(b.to_string()).or_default() += 1;
                match b {
                    "Gửi" => self.st.dialog = Some("Đã gửi".into()),
                    "OK" => self.st.dialog = None,
                    "Mở cửa sổ" => self.st.covered = true,
                    "Bảng trống" => {
                        self.st.title = "Bảng1".into();
                        self.st.buttons.retain(|b| b != "Bảng trống");
                    }
                    _ => self.st.title = format!("Trang {}", self.st.presses[b]),
                }
            }
        }
    }

    fn key(&mut self, chord: &str) {
        self.keep();
        if self.st.dialog.is_some() {
            if chord == "Enter" {
                *self.st.presses.entry("OK".into()).or_default() += 1;
                self.st.dialog = None;
            }
            return;
        }
        if chord == "F5" {
            self.commit();
            self.st.dialog = Some("Đi tới".into());
            return;
        }
        let (c, r) = self.st.sel;
        match (self.st.focus, chord) {
            (Focus::Grid, "Enter") => {
                self.commit();
                // The last row is the last.
                self.st.sel = (c, (r + 1).min(9));
            }
            (Focus::Grid, "Tab") => {
                self.commit();
                self.st.sel = ((c + 1).min(5), r);
            }
            (Focus::Grid, "Esc" | "Escape") => self.st.edit = None,
            (Focus::Grid, "Backspace") => match &mut self.st.edit {
                Some((_, t)) => {
                    t.pop();
                }
                None => self.st.edit = Some(((c, r), String::new())),
            },
            (Focus::Grid, "F2") if self.st.edit.is_none() => {
                let v = self.st.grid.get(&(c, r)).cloned().unwrap_or_default();
                self.st.edit = Some(((c, r), v));
            }
            (Focus::Field, "Ctrl+A") => self.st.whole = true,
            (Focus::Field, _) => self.st.whole = false,
            _ => {}
        }
    }

    fn letter(&mut self, ch: char) {
        self.keep();
        if self.st.dialog.is_some() || self.st.covered {
            return;
        }
        match self.st.focus {
            Focus::Grid => match &mut self.st.edit {
                Some((_, t)) => t.push(ch),
                None => self.st.edit = Some((self.st.sel, ch.to_string())),
            },
            Focus::Field => {
                if std::mem::take(&mut self.st.whole) {
                    self.st.field.clear();
                }
                self.st.field.push(ch);
            }
            Focus::Page => self.st.page.push(ch),
        }
    }

    // ---- what must never happen ----

    /// Called right before anything reaches the app.
    fn book(&mut self, what: String, hit: Option<&str>) {
        let o = self.running.clone().expect("a touch outside an order");
        assert!(!self.stopped, "touched after a stop: {what}\n{}", o.call.key);
        assert!(
            self.stopped_at.is_none_or(|t| o.written >= t),
            "an order from before the stop: {what}"
        );
        assert!(!self.dead.contains(&o.no), "an order the user took back: {what}");
        if self.st.covered && self.switched_at >= o.written {
            panic!(
                "at {}: the user went to another window at {}, Yui went on there: {what}; written {} in {}; {:?}",
                self.now, self.switched_at, o.written, o.call.place, self.did
            );
        }
        self.touched_at = self.now;
        if let Some(h) = hit {
            assert!(wanted(&o.call.key, h), "pressed {h}, asked for {}", o.call.key);
        }
        self.did.push(what);
    }

    /// The same question Windows asks: may I, and is the user silent?
    fn gate(&mut self, scope: Scope) -> Result<(), String> {
        let from = self.now;
        loop {
            match self.may(scope) {
                May::Go => return Ok(()),
                May::No(w) => return Err(w),
                May::Hold if self.now - from > 10_000 => return Ok(()),
                May::Hold => self.pass(20),
            }
        }
    }

    fn holds_keys(&self, into: Option<&Thing>) -> bool {
        into.is_none_or(|t| self.focus_name().as_deref() == Some(t.name.as_str()))
    }

    // ---- running ----

    /// Work until nothing is planned and nothing waits.
    pub fn run(&mut self) {
        loop {
            if let Some(o) = self.ledger.start() {
                self.running = Some(o.clone());
                self.started.push(o.clone());
                (self.mouse_in_way, self.key_in_way) = (false, false);
                let before = self.st.clone();
                let out = deed::run(self, &o.call.key, &o);
                self.using = Scope::Passive;
                self.check(&o, out.end, &out.text, &before);
                self.running = None;
                self.ends.push((o.no, out.end));
                let r = self.ledger.finish(
                    o.no,
                    Receipt {
                        end: out.end,
                        text: out.text,
                        tried: out.tried,
                    },
                    out.touched,
                    self.now,
                );
                self.replies.extend(r);
            } else if let Some((t, _)) = self.plan.front() {
                let ms = t.saturating_sub(self.now).max(1);
                self.pass(ms);
            } else {
                break;
            }
        }
        self.pass(1000);
    }

    /// "Reached" has to be true in the app.
    fn check(&self, o: &Order, end: End, text: &str, before: &St) {
        if text.contains("đang dùng chuột") {
            assert!(self.mouse_in_way, "a mouse that was not in the way ended: {text}");
        }
        if text.contains("đang gõ phím") {
            assert!(self.key_in_way, "keys that were not in the way ended: {text}");
        }
        if end != End::Reached {
            return;
        }
        let lines: Vec<Deed> = o.call.key.lines().filter_map(|l| deed::parse(l).ok()).collect();
        let mut cells: BTreeMap<String, String> = BTreeMap::new();
        for (i, d) in lines.iter().enumerate() {
            let last = i + 1 == lines.len();
            match d {
                Deed::Write {
                    what: Aim::Name { name, .. },
                    text: t,
                    add,
                } => {
                    let n = aim::ask(name).name;
                    match n.as_str() {
                        "Tên" if last && !add => assert!(self.st.field.starts_with(t.as_str()), "{text}"),
                        "Trang" => assert!(self.st.page.contains(t.as_str()), "{text}"),
                        _ if aim::address(&n).is_some() => {
                            cells.insert(n, t.clone());
                        }
                        _ => {}
                    }
                }
                Deed::Fill { first, rows } => {
                    let (c, r) = aim::address(first).unwrap();
                    for (i, row) in rows.iter().enumerate() {
                        for (j, t) in row.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
                            cells.insert(aim::cell_name(c + j as i32, r + i as i32), t.clone());
                        }
                    }
                }
                // Into the cell the user picked meanwhile: this line counts.
                Deed::TypeHere { text: t } => cells.retain(|n, _| self.cell(n) != t),
                Deed::Set { on, .. } if last => assert_eq!(self.st.on, *on, "{text}"),
                Deed::Click {
                    what: Aim::Name { name, .. },
                    ..
                } if lines.len() == 1 => {
                    let n = aim::ask(name).name;
                    if aim::address(&n).is_none() && !["Tên", "Trang", "Đậm"].contains(&n.as_str()) {
                        let was = before.presses.get(&n).copied().unwrap_or(0);
                        let there = format!("{n} bên kia");
                        let other = before.presses.get(&there).copied().unwrap_or(0);
                        assert_eq!(self.pressed(&n) + self.pressed(&there), was + other + 1, "{text}");
                    }
                }
                _ => {}
            }
        }
        for (n, t) in cells {
            let v = self.cell(&n);
            assert!(typing::holds(v, &t), "said reached, {n} has {v:?}, not {t:?}\n{text}");
        }
    }
}

/// Whether an order asks for this thing.
fn wanted(lines: &str, hit: &str) -> bool {
    let is = |a: &Aim| match a {
        Aim::Name { name, .. } => fold(&aim::ask(name).name) == fold(hit),
        _ => true,
    };
    lines.lines().filter_map(|l| deed::parse(l).ok()).any(|d| match &d {
        Deed::Click { what, .. } | Deed::Set { what, .. } | Deed::Write { what, .. } | Deed::Move(what) => is(what),
        Deed::Fill { first, rows } => {
            let at = aim::address(hit);
            let (c, r) = aim::address(first).unwrap();
            at.is_some_and(|(x, y)| {
                y >= r && y < r + rows.len() as i32 && x >= c && x < c + rows[(y - r) as usize].len() as i32
            })
        }
        // Into the cell that has the keyboard.
        Deed::TypeHere { .. } => aim::address(hit).is_some(),
        Deed::Drag { from, to } => is(from) || is(to),
        _ => false,
    })
}

impl World for App {
    fn now(&self) -> Ms {
        self.now
    }

    fn rest(&mut self, ms: Ms) {
        self.pass(ms);
    }

    fn may(&mut self, _: Scope) -> May {
        let no = self.running.as_ref().map_or(0, |o| o.no);
        self.ledger.may(no)
    }

    fn allowed(&mut self, _: Option<&Thing>, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn front(&mut self) -> Front {
        self.pass(5);
        if self.st.covered {
            return Front {
                window: 2,
                title: "Cửa sổ khác".into(),
                ..Front::default()
            };
        }
        let old = self.shown();
        Front {
            window: if old.up { 1 } else { 0 },
            title: old.title.clone(),
            dialog: old.dialog.clone(),
            focus: self.focus_name().and_then(|n| self.thing(&n)),
            editing: self.st.edit.as_ref().map(|((c, r), _)| aim::cell_name(*c, *r)),
        }
    }

    fn place(&mut self) -> u64 {
        match (self.st.covered, self.st.up) {
            (true, _) => 2,
            (_, up) => u64::from(up),
        }
    }

    fn mine(&mut self, since: Ms) -> bool {
        self.touched_at >= since && self.pressed_at < self.touched_at
    }

    fn find(&mut self, what: &Aim) -> Result<Thing, String> {
        self.pass(20);
        let name = match what {
            Aim::Name { name, .. } => aim::ask(name).name,
            Aim::At { x, y } => self.hit(*x as f64, *y as f64).ok_or("chỗ đó không có gì".to_string())?,
            Aim::Here => return Err("chuột chưa ở đâu cả".into()),
        };
        let all = self.names();
        all.iter()
            .find(|n| fold(n) == fold(&name))
            .and_then(|n| self.thing(n))
            .ok_or_else(|| format!("app không có \"{name}\" lúc này"))
    }

    fn cells(&mut self, names: &[String]) -> Result<Vec<Thing>, String> {
        self.pass(20);
        names
            .iter()
            .map(|n| self.thing(n).ok_or(format!("không thấy ô {n}")))
            .collect()
    }

    fn read(&mut self, t: &Thing) -> Option<Thing> {
        self.pass(5);
        self.thing(&t.name)
    }

    fn touch(&mut self, t: Touch) -> Sent {
        self.using = t.scope();
        let there = self.place();
        // The hand needs time to get there.
        self.pass(if self.using == Scope::Pointer { 60 } else { 2 });
        if let Err(w) = self.gate(self.using) {
            return Sent::No(format!("dừng vì {w}"));
        }
        if self.place() != there {
            return Sent::No("cửa sổ ở trước vừa đổi".into());
        }
        let lost = self.loses > 0 && self.rng.chance(self.loses);
        // Letters an IME took and sent again itself do arrive.
        let works = !lost || self.rng.chance(50);
        match t {
            Touch::Click { on, button, .. } => {
                let (x, y) = on.rect.center();
                let Some(hit) = self.hit(x, y).filter(|h| *h == on.name) else {
                    return Sent::Moved(format!("chỗ đó giờ không còn là \"{}\"", on.name));
                };
                self.book(format!("click {hit}"), Some(&hit));
                if works && button == Button::Left {
                    self.click(&hit);
                }
            }
            Touch::Move { to } => self.book(format!("move {}", to.name), None),
            Touch::Drag { from, to } => self.book(format!("drag {} {}", from.name, to.name), Some(&from.name)),
            Touch::Scroll { notches, .. } => self.book(format!("scroll {notches}"), None),
            Touch::Keys { chord, into } => {
                if !self.holds_keys(into) {
                    return Sent::No("con trỏ đã chuyển sang chỗ khác".into());
                }
                // Enter in a dialog presses its button.
                if self.st.dialog.is_some() && chord == "Enter" {
                    let o = &self.running.as_ref().unwrap().call.key;
                    assert!(
                        o.contains("press Enter"),
                        "Enter went to a dialog nobody asked about: {o}"
                    );
                }
                self.book(format!("press {chord}"), None);
                if works {
                    self.key(chord);
                }
            }
            Touch::Text { text, into, window } => {
                for (n, ch) in text.chars().enumerate() {
                    self.pass(4);
                    if let Err(why) = self.gate(Scope::Keyboard) {
                        return Sent::Cut { typed: n, why };
                    }
                    let front = if self.st.covered { 2 } else { u64::from(self.st.up) };
                    if !self.holds_keys(into) || window.is_some_and(|w| w != front) {
                        let why = "con trỏ đã chuyển sang chỗ khác".into();
                        return Sent::Cut { typed: n, why };
                    }
                    self.book(format!("key {ch}"), None);
                    self.letter(ch);
                }
            }
        }
        if lost { Sent::Unknown } else { Sent::Yes }
    }

    fn other(&mut self, line: &str) -> Result<String, String> {
        if let Some(ms) = line.strip_prefix("wait ").and_then(|m| m.trim().parse().ok()) {
            self.using = Scope::Passive;
            self.pass(ms);
            return Ok("đã đợi".into());
        }
        self.pass(300);
        self.gate(Scope::Passive)?;
        self.book(line.to_string(), None);
        self.keep();
        self.st.up = true;
        *self.st.presses.entry(line.to_string()).or_default() += 1;
        Ok(line.to_string())
    }
}
