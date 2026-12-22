//! What a line of an order means: not "send these keys" but "make this
//! so". A deed knows where its goal can be read. Reached already: nothing is
//! done. Done twice: the same result as once. A press that cannot be read
//! back is never repeated by itself.

use super::ledger::{Call, End, May, Ms, Order, Scope, Tried};
use super::{Aim, Front, Sent, Thing, Touch, World};
use crate::aim;
use crate::command::{Button, Command, Target, parse_line};
use crate::table::role;
use crate::{gate, manual, refs, tidy, typing};

/// How long an app gets to show what was done to it.
const SHOW: [Ms; 6] = [30, 40, 60, 80, 100, 200];
/// The same for a press whose effect may be a new window or page.
const SHOW_PRESS: [Ms; 7] = [30, 40, 60, 80, 100, 150, 240];
/// How long a thing named after a line that changed the screen may take to
/// come up.
const COME_UP: Ms = 2000;
/// How far behind an app may be with what it says of itself.
const SETTLE: Ms = 1000;
/// The longest wait for the user to finish a sentence.
const HOLD_MOST: Ms = 10_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Deed {
    Click {
        what: Aim,
        button: Button,
        double: bool,
    },
    Set {
        what: Aim,
        on: bool,
    },
    Write {
        what: Aim,
        text: String,
        /// Behind what is there, instead of in its place.
        add: bool,
    },
    /// Into whatever has the keyboard.
    TypeHere {
        text: String,
    },
    Fill {
        first: String,
        rows: Vec<Vec<String>>,
    },
    Keys(String),
    Scroll {
        what: Option<Aim>,
        notches: i32,
    },
    Drag {
        from: Aim,
        to: Aim,
    },
    Move(Aim),
    /// The pointer by real pixels, windows, opening, saying, waiting.
    Other(String),
}

/// How one line or a whole order ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub end: End,
    pub text: String,
    /// Something was done to the computer.
    pub touched: bool,
    pub tried: Tried,
}

/// Numbers with decimals, outside quotes, as whole ones.
fn whole(line: &str) -> String {
    let mut quoted = false;
    line.split_inclusive(' ')
        .map(|w| {
            let was = quoted;
            quoted ^= w.matches('"').count() % 2 == 1;
            if was || w.contains('"') || !w.contains('.') {
                return w.to_string();
            }
            let sp = if w.ends_with(' ') { " " } else { "" };
            let n: Option<Vec<String>> = w
                .trim_end()
                .split(',')
                .map(|p| p.parse::<f64>().ok().map(|v| format!("{v:.0}")))
                .collect();
            n.map_or(w.to_string(), |n| format!("{}{sp}", n.join(",")))
        })
        .collect()
}

/// One line of the model as a deed.
pub fn parse(said: &str) -> Result<Deed, String> {
    let line = tidy::tidy(said)?;
    if let Some(e) = manual::wrong_tool(&line, false) {
        return Err(e);
    }
    let wrong = |e: String| format!("lỗi cú pháp: {e}. {}", manual::right_way(&line, false));
    let verb = line.split_whitespace().next().unwrap_or("").to_lowercase();
    let (l, near) = refs::hint(&line);
    let rs = refs::refs(&l);
    let near = near.map(|(x, y)| (x.round() as u32, y.round() as u32));
    let named = |i: usize| Aim::Name {
        name: rs[i].text.trim().to_string(),
        near,
    };
    match (verb.as_str(), rs.len()) {
        ("set", 1) => {
            let on = match l[rs[0].end..].trim().to_lowercase().as_str() {
                "on" | "bật" | "true" => true,
                "off" | "tắt" | "false" => false,
                o => return Err(wrong(format!("set: \"{o}\" không phải on hay off"))),
            };
            return Ok(Deed::Set { what: named(0), on });
        }
        ("fill", 1) => {
            return match parse_line(&format!("fill {}", &l[rs[0].end..])).map_err(wrong)? {
                Command::Fill { rows } => Ok(Deed::Fill {
                    first: aim::ask(&rs[0].text).name,
                    rows,
                }),
                _ => Err(wrong("fill".into())),
            };
        }
        ("set" | "fill", _) => return Err(wrong(format!("{verb}: cần đúng một @\"tên\""))),
        _ => {}
    }
    // Names stand as #1, #2 for the parser of commands.
    let mut plain = String::new();
    let mut at = 0;
    for (i, r) in rs.iter().enumerate() {
        plain.push_str(&l[at..r.start]);
        plain.push_str(&format!("#{}", i + 1));
        at = r.end;
    }
    plain.push_str(&l[at..]);
    let mut add = false;
    if verb == "type"
        && rs.len() == 1
        && let Some(rest) = plain.strip_prefix("type #1 add ")
    {
        add = true;
        plain = format!("type #1 {}", rest.trim_start());
    }
    let to = |t: Target| -> Result<Aim, String> {
        match t {
            Target::Element(n) => (n as usize)
                .checked_sub(1)
                .filter(|i| *i < rs.len())
                .map(named)
                .ok_or_else(|| wrong(format!("không có #{n}; gọi bằng @\"tên\""))),
            Target::Image { x, y } => Ok(Aim::At { x, y }),
            Target::Relative { .. } => Err(wrong("+dx,-dy chỉ dùng cho move".into())),
        }
    };
    Ok(match parse_line(&whole(&plain)).map_err(wrong)? {
        Command::Click { target, button, double } => Deed::Click {
            what: target.map_or(Ok(Aim::Here), to)?,
            button,
            double,
        },
        Command::Type { target: Some(n), text } => Deed::Write {
            what: to(Target::Element(n))?,
            text,
            add,
        },
        Command::Type { target: None, text } => Deed::TypeHere { text },
        Command::Press { chord } => Deed::Keys(chord.to_string()),
        Command::Scroll { target, notches } => Deed::Scroll {
            what: target.map(to).transpose()?,
            notches,
        },
        Command::Drag { from, to: t } => Deed::Drag {
            from: to(from)?,
            to: to(t)?,
        },
        Command::Move {
            target: t @ (Target::Element(_) | Target::Image { .. }),
        } => Deed::Move(to(t)?),
        _ => Deed::Other(line.clone()),
    })
}

/// An order in one spelling: the same key asks for the same thing.
pub fn key(lines: &str) -> String {
    lines
        .lines()
        .filter_map(|l| {
            let l = tidy::tidy(l).unwrap_or_else(|_| l.trim().to_string());
            // One space between words, whatever is in quotes as it is.
            let l: String = l
                .split('"')
                .enumerate()
                .map(|(i, p)| {
                    if i % 2 == 1 {
                        return p.to_string();
                    }
                    let edge = |b: bool| if b && !p.trim().is_empty() { " " } else { "" };
                    let words = p.split_whitespace().collect::<Vec<_>>().join(" ");
                    if words.is_empty() && !p.is_empty() {
                        return " ".into();
                    }
                    format!("{}{words}{}", edge(p.starts_with(' ')), edge(p.ends_with(' ')))
                })
                .collect::<Vec<_>>()
                .join("\"")
                .trim()
                .to_string();
            (!l.is_empty()).then_some(l)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What the ledger has to know of an `act`: its key, and what doing it
/// twice, late or after a failure would mean.
pub fn call(id: &str, lines: &str, seen: Ms) -> Call {
    let deeds: Vec<Deed> = lines
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| parse(l).ok())
        .collect();
    let cell = |a: &Aim| matches!(a, Aim::Name { name, .. } if aim::address(&aim::ask(name).name).is_some());
    let at = |a: &Aim| !matches!(a, Aim::Name { .. });
    // Pressing "Gửi" again is never what a repeated call means.
    let grave = |a: &Aim| matches!(a, Aim::Name { name, .. } if gate::sensitive(name).is_some());
    let every = |f: &dyn Fn(&Deed) -> bool| !deeds.is_empty() && deeds.iter().all(f);
    Call {
        id: id.to_string(),
        tool: "act".into(),
        body: lines.to_string(),
        key: key(lines),
        blind: deeds.iter().any(|d| match d {
            Deed::Click { what, .. } | Deed::Set { what, .. } | Deed::Write { what, .. } | Deed::Move(what) => at(what),
            Deed::Scroll { what, .. } => what.as_ref().is_some_and(at),
            Deed::Drag { from, to } => at(from) || at(to),
            _ => false,
        }),
        repeats: every(&|d| match d {
            Deed::Click { what, .. } => !cell(what) && !grave(what),
            Deed::Scroll { .. } | Deed::Keys(_) | Deed::Move(_) | Deed::Drag { .. } => true,
            Deed::Other(l) => l.starts_with("wait") || l.starts_with("move"),
            _ => false,
        }),
        safe: every(&|d| match d {
            Deed::Click {
                what,
                button: Button::Left,
                double: false,
            } => cell(what),
            Deed::Write { what, add, .. } => cell(what) && !add,
            Deed::Set { .. } | Deed::Fill { .. } => true,
            _ => false,
        }),
        leans: matches!(deeds.first(), Some(Deed::TypeHere { .. } | Deed::Keys(_))),
        looks: false,
        seen,
        place: 0,
    }
}

/// Why a deed ends early.
enum Out {
    Failed(String),
    Unclear(String),
}

type Step = Result<String, Out>;

fn failed<T>(why: impl Into<String>) -> Result<T, Out> {
    Err(Out::Failed(why.into()))
}

fn unclear<T>(why: impl Into<String>) -> Result<T, Out> {
    Err(Out::Unclear(why.into()))
}

struct Doer<'a, W: World> {
    w: &'a mut W,
    touched: bool,
    /// This very line was cut off before.
    resume: bool,
    /// When something was done whose effect was not seen.
    unsure: Option<Ms>,
    /// A line before this one changed the screen.
    changing: bool,
    /// The window this is done in, and when that was last sure.
    place: u64,
    placed: Ms,
}

/// `ô "B2"`.
fn call_it(t: &Thing) -> String {
    let name: String = t.name.chars().take(60).collect();
    format!("{} \"{name}\"", aim::sort_name(t.role))
}

fn has(t: &Thing, text: &str) -> Option<bool> {
    t.value.as_deref().map(|v| typing::holds(v, text))
}

impl<W: World> Doer<'_, W> {
    /// The gate before every touch.
    fn go(&mut self, scope: Scope) -> Result<(), Out> {
        let from = self.w.now();
        loop {
            match self.w.may(scope) {
                May::Go => return Ok(()),
                May::No(why) => return failed(format!("dừng vì {why}")),
                May::Hold if self.w.now().saturating_sub(from) > HOLD_MOST => return Ok(()),
                May::Hold => self.w.rest(20),
            }
        }
    }

    /// Still in the window the order is for. It follows Yui's own steps to
    /// another one, never the user's: a button of the same name there is
    /// not the one meant.
    fn stay(&mut self) -> Result<(), Out> {
        let now = self.w.place();
        if now != 0 && self.place != 0 && now != self.place && !self.w.mine(self.placed) {
            return failed(
                "cửa sổ ở trước vừa đổi sang cái khác mà không phải do Yui; nhìn hình mới, rồi làm trong cửa sổ đó hoặc đưa cửa sổ cũ lên lại bằng window \"...\" front",
            );
        }
        if now != 0 {
            (self.place, self.placed) = (now, self.w.now());
        }
        Ok(())
    }

    /// Keys for whatever has the keyboard are only for the very window they
    /// were written for, unless this order went elsewhere itself.
    fn at_home(&mut self) -> Result<(), Out> {
        let now = self.w.place();
        if !self.changing && now != 0 && self.place != 0 && now != self.place {
            return failed("cửa sổ ở trước không còn là cái lúc viết lệnh; nhìn hình mới, rồi gõ vào thứ được gọi tên");
        }
        Ok(())
    }

    /// One touch, through the gate; what it left open is told by its end.
    fn touch(&mut self, t: Touch) -> Result<(), Out> {
        self.go(t.scope())?;
        self.stay()?;
        let text = matches!(t, Touch::Text { .. });
        match self.w.touch(t) {
            // An IME takes keys and sends its own: what is in the app then,
            // read back, says more than what Windows passed on.
            Sent::Unknown if text => self.sent(Sent::Yes),
            sent => self.sent(sent),
        }
    }

    fn sent(&mut self, sent: Sent) -> Result<(), Out> {
        match sent {
            Sent::Yes => {
                self.touched = true;
                Ok(())
            }
            Sent::No(why) | Sent::Moved(why) => failed(why),
            Sent::Unknown => {
                self.touched = true;
                unclear(
                    "đã gửi phím chuột nhưng Windows không xác nhận đã nhận; có thể đã có hiệu lực, đừng gọi lại ngay, nhìn hình mới",
                )
            }
            Sent::Cut { typed, why } => {
                self.touched |= typed > 0;
                failed(if typed > 0 {
                    format!("dừng vì {why}, đã gõ {typed} ký tự")
                } else {
                    format!("dừng vì {why}")
                })
            }
        }
    }

    /// Click a thing where it is. It moved while the hand was on its way:
    /// looked for once more; gone: told.
    fn click(&mut self, what: &Aim, on: Thing, button: Button, double: bool) -> Result<Thing, Out> {
        self.go(Scope::Pointer)?;
        self.stay()?;
        let t = Touch::Click {
            on: &on,
            button,
            double,
        };
        match self.w.touch(t) {
            Sent::Moved(_) => {
                let on = self.fresh(what, &on)?;
                self.touch(Touch::Click {
                    on: &on,
                    button,
                    double,
                })?;
                Ok(on)
            }
            sent => self.sent(sent).map(|()| on),
        }
    }

    fn find(&mut self, what: &Aim) -> Result<Thing, Out> {
        let from = self.w.now();
        loop {
            self.stay()?;
            match self.w.find(what) {
                Ok(t) => return Ok(t),
                // A menu or a page may still be coming up.
                Err(_) if self.changing && self.w.now().saturating_sub(from) < COME_UP => {
                    self.go(Scope::Passive)?;
                    self.w.rest(150);
                }
                Err(e) => return failed(e),
            }
        }
    }

    /// Before "it is so already" is believed, or a switch is turned by what
    /// it says: an app may be behind with what was last done to it.
    fn sure(&mut self) -> Result<bool, Out> {
        let Some(left) = self.unsure.and_then(|t| (t + SETTLE).checked_sub(self.w.now())) else {
            return Ok(false);
        };
        self.go(Scope::Passive)?;
        self.w.rest(left + 1);
        self.unsure = None;
        Ok(true)
    }

    /// The thing right before it is touched: where it is now. Gone: looked
    /// for once more, never guessed.
    fn fresh(&mut self, what: &Aim, t: &Thing) -> Result<Thing, Out> {
        if let Some(now) = self.w.read(t).filter(|now| now.name == t.name) {
            return Ok(now);
        }
        match self.w.find(what) {
            Ok(t) => Ok(self.w.read(&t).unwrap_or(t)),
            Err(e) => failed(format!("{} vừa biến mất: {e}", call_it(t))),
        }
    }

    /// Make the app say this is the chosen one.
    fn choose(&mut self, what: &Aim, t: &Thing) -> Step {
        for round in 0..2 {
            let mut now = self.fresh(what, t)?;
            if now.chosen == Some(true) {
                return Ok(format!("{} đã được chọn sẵn", call_it(&now)));
            }
            now = self.click(what, now, Button::Left, false)?;
            let mut last = None;
            for (i, ms) in SHOW.into_iter().enumerate() {
                self.w.rest(ms);
                last = self.w.read(&now).and_then(|t| t.chosen);
                // An app that has said nothing by now will not.
                if last.is_none() && i >= 2 {
                    break;
                }
                if last == Some(true) {
                    return Ok(format!(
                        "app báo {} đang được chọn{}",
                        call_it(&now),
                        if round > 0 { " (bấm lần hai)" } else { "" }
                    ));
                }
            }
            if last.is_none() {
                return unclear(format!(
                    "đã bấm vào {}; app không nói nó có được chọn không",
                    call_it(&now)
                ));
            }
        }
        let on = self
            .w
            .front()
            .focus
            .map(|f| call_it(&f))
            .unwrap_or_else(|| "thứ khác".into());
        failed(format!(
            "đã bấm hai lần nhưng app báo thứ đang chọn là {on}, không phải {}",
            call_it(t)
        ))
    }

    /// What changed in front, in the app's words. The keyboard moving to
    /// the thing pressed says nothing about what the press did.
    fn news(before: &Front, now: &Front, pressed: Option<&Thing>) -> Option<String> {
        if now.dialog != before.dialog {
            return Some(match &now.dialog {
                Some(d) => format!("có hộp thoại: {d}"),
                None => "hộp thoại đã đóng".into(),
            });
        }
        if now.window != before.window || now.title != before.title {
            return Some(format!("cửa sổ ở trước giờ là \"{}\"", now.title));
        }
        let (a, b) = (before.focus.as_ref(), now.focus.as_ref());
        match (a, b) {
            (_, Some(b)) if pressed.is_some_and(|p| p.name == b.name) => None,
            (a, Some(b)) if a.is_none_or(|a| a.name != b.name || a.value != b.value) => {
                Some(format!("con trỏ giờ ở {}", call_it(b)))
            }
            _ => None,
        }
    }

    /// Press once, whatever comes of it.
    fn press(&mut self, what: &Aim, t: &Thing, button: Button, double: bool) -> Step {
        let mut now = self.fresh(what, t)?;
        let before = self.w.front();
        now = self.click(what, now, button, double)?;
        for ms in SHOW_PRESS {
            self.w.rest(ms);
            if let Some(n) = Self::news(&before, &self.w.front(), Some(&now)) {
                return Ok(n);
            }
            if now.picture {
                continue;
            }
            match self.w.read(&now) {
                None => return Ok(format!("{} không còn ở đó nữa", call_it(&now))),
                Some(t) if t.name != now.name => {
                    return Ok(format!("chỗ của {} giờ là {}", call_it(&now), call_it(&t)));
                }
                Some(t) if (t.on, t.open, t.chosen, &t.value) != (now.on, now.open, now.chosen, &now.value) => {
                    return Ok(format!("{} đã đổi{}", call_it(&t), state(&t)));
                }
                _ => {}
            }
        }
        unclear(format!(
            "đã bấm đúng vào {} một lần; app chưa báo có gì đổi",
            call_it(&now)
        ))
    }

    fn set(&mut self, what: &Aim, on: bool) -> Step {
        self.sure()?;
        let t = self.find(what)?;
        self.permit(Some(&t), "set")?;
        let mut now = self.fresh(what, &t)?;
        let word = if on { "bật" } else { "tắt" };
        match now.on {
            None => {
                return failed(format!(
                    "app không cho biết {} đang bật hay tắt; nhìn hình rồi dùng click nếu cần",
                    call_it(&now)
                ));
            }
            Some(o) if o == on => return Ok(format!("{} đang {word} sẵn", call_it(&now))),
            _ => {}
        }
        now = self.click(what, now, Button::Left, false)?;
        for ms in SHOW_PRESS {
            self.w.rest(ms);
            if self.w.read(&now).and_then(|t| t.on) == Some(on) {
                return Ok(format!("app báo {} đang {word}", call_it(&now)));
            }
        }
        // It may be slow: another press could turn it back.
        unclear(format!("đã bấm {} một lần, app chưa báo đã {word}", call_it(&now)))
    }

    fn permit(&mut self, on: Option<&Thing>, line: &str) -> Result<(), Out> {
        if on.is_some_and(|t| t.secret) {
            return failed("đây là ô mật khẩu, Yui không gõ vào; nhờ người dùng tự gõ");
        }
        self.w.allowed(on, line).or_else(failed)
    }

    /// Text left uncommitted in a cell must not get in the way: typed
    /// behind it 10 becomes 10100, and with a formula open a click on
    /// another cell writes that cell into the formula.
    fn settle(&mut self, t: &Thing, text: &str) -> Result<(), Out> {
        let front = self.w.front();
        let (Some(open), Some(f)) = (front.editing, front.focus) else {
            return Ok(());
        };
        if f.name != open {
            return Ok(());
        }
        let same = open == t.name;
        let good = same
            && self
                .w
                .read(t)
                .and_then(|t| t.value)
                .is_some_and(|v| v.trim() == text.trim());
        let chord = if same && !good { "Escape" } else { "Enter" };
        self.touch(Touch::Keys { chord, into: Some(&f) })?;
        self.w.rest(40);
        Ok(())
    }

    /// Whether a cell shows what was typed. The result of a formula says so
    /// only when it was not there before.
    fn shows(r: &Thing, text: &str, before: Option<&str>) -> Option<bool> {
        let v = r.value.as_deref()?;
        if text.starts_with('=') && Some(v) == before && v.trim() != text.trim() {
            return None;
        }
        has(r, text)
    }

    /// Text into a cell, committed, and read back.
    fn write_cell(&mut self, what: &Aim, t: &Thing, text: &str) -> Step {
        let mut left = String::new();
        self.settle(t, text)?;
        let same = |t: &Thing| t.value.as_deref().is_some_and(|v| v.trim() == text.trim());
        let mut first = self.fresh(what, t)?;
        // The result of a formula is only known by what it was before.
        if (same(&first) || text.starts_with('=')) && self.sure()? {
            first = self.fresh(what, t)?;
        }
        if same(&first) {
            return Ok(format!("{} đã có sẵn \"{text}\"", call_it(&first)));
        }
        let before = first.value.clone();
        for _ in 0..2 {
            match self.choose(what, t) {
                Ok(_) => {}
                // Where it went shows when it is read back.
                Err(Out::Unclear(_)) => {}
                Err(e) => return Err(e),
            }
            let now = self.fresh(what, t)?;
            self.touch(Touch::Text {
                text,
                into: Some(&now),
                window: None,
            })?;
            // Until it is committed an app may show text it does not keep.
            self.touch(Touch::Keys {
                chord: "Enter",
                into: Some(&now),
            })?;
            let mut last = None;
            for ms in SHOW {
                self.w.rest(ms);
                last = self.w.read(&now);
                if let Some(r) = &last
                    && Self::shows(r, text, before.as_deref()) == Some(true)
                {
                    let v = r.value.as_deref().unwrap_or_default();
                    return Ok(format!("đọc lại từ app: {} có \"{v}\"", call_it(r)));
                }
            }
            match last {
                Some(r) if Self::shows(&r, text, before.as_deref()) == Some(false) => {
                    left = r.value.unwrap_or_default();
                }
                _ => return unclear(format!("đã gõ vào {} và Enter; app không cho đọc lại", call_it(&now))),
            }
        }
        failed(format!(
            "{} đang có \"{left}\", không phải \"{text}\", dù đã gõ lại một lần",
            call_it(t)
        ))
    }

    /// All of a one-line field.
    fn write_line(&mut self, what: &Aim, t: &Thing, text: &str) -> Step {
        let mut left = String::new();
        for _ in 0..2 {
            let same = |t: &Thing| t.value.as_deref().is_some_and(|v| v.trim() == text.trim());
            let mut now = self.fresh(what, t)?;
            if same(&now) && self.sure()? {
                now = self.fresh(what, t)?;
            }
            if same(&now) {
                return Ok(format!("{} đã có sẵn chữ này", call_it(&now)));
            }
            if now.focused != Some(true) {
                now = self.click(what, now, Button::Left, false)?;
                self.w.rest(40);
            }
            self.touch(Touch::Keys {
                chord: "Ctrl+A",
                into: Some(&now),
            })?;
            self.touch(Touch::Text {
                text,
                into: Some(&now),
                window: None,
            })?;
            let mut last = None;
            for ms in SHOW {
                self.w.rest(ms);
                last = self.w.read(&now).and_then(|t| t.value);
                // A field may complete what is typed; it has to begin so.
                if last.as_deref().is_some_and(|v| v.trim_start().starts_with(text.trim())) {
                    return Ok(format!(
                        "đọc lại từ app: {} có \"{}\"",
                        call_it(&now),
                        last.unwrap_or_default()
                    ));
                }
            }
            match last {
                None => return unclear(format!("đã gõ vào {}; app không cho đọc lại", call_it(&now))),
                Some(v) => left = v,
            }
        }
        failed(format!("{} đang có \"{left}\", không phải \"{text}\"", call_it(t)))
    }

    /// Text behind what is there. Cut off before: only what is missing.
    /// `into`: the thing named for it, else whatever has the keyboard now.
    fn add_here(&mut self, text: &str, into: Option<&Thing>) -> Step {
        if self.resume {
            self.sure()?;
        }
        let lock = self.w.front();
        let had = lock.focus.as_ref().and_then(|f| f.value.clone());
        let mut rest = text;
        if self.resume
            && let Some(v) = &had
        {
            let cut = (0..=text.len())
                .rev()
                .filter(|i| text.is_char_boundary(*i))
                .find(|&i| v.ends_with(&text[..i]))
                .unwrap_or(0);
            rest = &text[cut..];
            if rest.is_empty() {
                return Ok("đoạn này đã có đủ, không gõ lại".into());
            }
        }
        self.touch(Touch::Text {
            text: rest,
            into: into.or(lock.focus.as_ref()),
            window: Some(lock.window),
        })?;
        let count = |v: &str| v.matches(text).count();
        let before = had.as_deref().map(count).unwrap_or(0);
        let mut last = None;
        for ms in SHOW {
            self.w.rest(ms);
            let f = self.w.front();
            if f.window != lock.window {
                return unclear(format!(
                    "đã gõ hết nhưng cửa sổ khác vừa lên trước: \"{}\"; xem lại chữ trong cửa sổ cũ",
                    f.title
                ));
            }
            last = f.focus.and_then(|f| f.value);
            if last.as_deref().is_some_and(|v| count(v) > before) {
                return Ok("đọc lại từ app: đã có đúng đoạn vừa gõ".into());
            }
        }
        match last {
            None => unclear("đã gõ hết; app không cho đọc lại"),
            Some(v) => {
                let n = v.chars().count();
                let tail: String = v.chars().skip(n.saturating_sub(40)).collect();
                // Every letter was sent: typing it once more would double it.
                unclear(format!(
                    "đã gõ hết, app đang cho thấy \"...{tail}\", chưa thấy đúng đoạn vừa gõ"
                ))
            }
        }
    }

    fn type_here(&mut self, text: &str) -> Step {
        self.at_home()?;
        let f = self.w.front().focus;
        self.permit(f.as_ref(), "type")?;
        match f {
            Some(t) if t.cell => {
                let what = Aim::Name {
                    name: format!("ô {}", t.name),
                    near: None,
                };
                self.write_cell(&what, &t, text)
            }
            _ => self.add_here(text, None),
        }
    }

    fn write(&mut self, what: &Aim, text: &str, add: bool) -> Step {
        let t = self.find(what)?;
        self.permit(Some(&t), "type")?;
        if !add && t.cell {
            return self.write_cell(what, &t, text);
        }
        if !add && t.line {
            return self.write_line(what, &t, text);
        }
        let mut now = self.fresh(what, &t)?;
        if now.focused != Some(true) {
            now = self.click(what, now, Button::Left, false)?;
            self.w.rest(60);
        }
        if t.line || t.cell {
            self.touch(Touch::Keys {
                chord: if t.cell { "F2" } else { "End" },
                into: Some(&now),
            })?;
        }
        let said = self.add_here(text, Some(&now))?;
        if t.cell {
            self.touch(Touch::Keys {
                chord: "Enter",
                into: Some(&now),
            })?;
        }
        Ok(said)
    }

    /// A table: every cell as asked, only the wrong ones written.
    fn fill(&mut self, first: &str, rows: &[Vec<String>]) -> Step {
        let Some((col, row)) = aim::address(first) else {
            return failed(format!(
                "fill bắt đầu từ một ô có địa chỉ, ví dụ fill @\"ô A1\"; \"{first}\" không phải"
            ));
        };
        let mut want: Vec<(String, &str, bool)> = Vec::new();
        for (r, cells) in rows.iter().enumerate() {
            for (c, text) in cells.iter().enumerate() {
                if !text.is_empty() {
                    let last = cells[c + 1..].iter().all(String::is_empty);
                    want.push((aim::cell_name(col + c as i32, row + r as i32), text, last));
                }
            }
        }
        let names: Vec<String> = want.iter().map(|w| w.0.clone()).collect();
        self.stay()?;
        let cells = self.w.cells(&names).or_else(failed)?;
        self.permit(cells.first(), "fill")?;
        let as_aim = |n: &str| Aim::Name {
            name: format!("ô {n}"),
            near: None,
        };
        let mut before: Vec<Option<String>> = Vec::new();
        if let (Some(t), Some(w)) = (cells.first(), want.first()) {
            self.settle(t, w.1)?;
        }
        let mut skipped = false;
        // Where Tab went from the cell before, unless the app says other.
        let mut next: Option<&str> = None;
        for (at, (t, (name, text, last))) in cells.iter().zip(&want).enumerate() {
            let now = self.fresh(&as_aim(name), t)?;
            before.push(now.value.clone());
            if now.value.as_deref().is_some_and(|v| v.trim() == text.trim()) {
                skipped = true;
                next = None;
                continue;
            }
            let there = now.chosen == Some(true) || now.chosen.is_none() && next == Some(name.as_str());
            if !there && let Err(e @ Out::Failed(_)) = self.choose(&as_aim(name), &now) {
                return Err(e);
            }
            self.touch(Touch::Text {
                text,
                into: Some(&now),
                window: None,
            })?;
            self.touch(Touch::Keys {
                chord: if *last { "Enter" } else { "Tab" },
                into: Some(&now),
            })?;
            // The cell to the right, when that is the next one asked for.
            next = want
                .get(at + 1)
                .filter(|w| !last && aim::address(&w.0) == aim::address(name).map(|(c, r)| (c + 1, r)))
                .map(|w| w.0.as_str());
            self.w.rest(20);
        }
        if skipped {
            self.sure()?;
        }
        self.w.rest(120);
        let (mut good, mut silent) = (0, 0);
        let mut bad: Vec<String> = Vec::new();
        for ((t, (name, text, _)), before) in cells.iter().zip(&want).zip(&before) {
            let now = self.w.read(t).unwrap_or_else(|| t.clone());
            match Self::shows(&now, text, before.as_deref()) {
                Some(true) => good += 1,
                None => silent += 1,
                Some(false) => match self.write_cell(&as_aim(name), t, text) {
                    Ok(_) => good += 1,
                    Err(Out::Unclear(_)) => silent += 1,
                    Err(Out::Failed(e)) => {
                        self.go(Scope::Passive)?;
                        bad.push(e);
                    }
                },
            }
        }
        if !bad.is_empty() {
            return failed(format!("đúng {good} ô, còn sai {}: {}", bad.len(), bad.join("; ")));
        }
        if silent > 0 {
            return unclear(format!(
                "đã điền xong; app không cho đọc lại {silent} ô, {good} ô đã khớp"
            ));
        }
        Ok(format!("đọc lại từ app: đúng cả {good} ô"))
    }

    fn keys(&mut self, chord: &str) -> Step {
        self.at_home()?;
        self.permit(None, &format!("press {chord}"))?;
        let before = self.w.front();
        self.touch(Touch::Keys { chord, into: None })?;
        for ms in SHOW_PRESS {
            self.w.rest(ms);
            if let Some(n) = Self::news(&before, &self.w.front(), None) {
                return Ok(n);
            }
        }
        unclear("đã bấm phím; app chưa báo có gì đổi")
    }

    fn run(&mut self, d: &Deed) -> Step {
        match d {
            Deed::Click { what, button, double } => {
                let t = self.find(what)?;
                self.permit(Some(&t), "click")?;
                let plain = *button == Button::Left && !double;
                // A file in a list is chosen by the same press that opens it:
                // only what is nothing but a choice counts as one.
                let choice = t.cell || t.chosen.is_some() && matches!(t.role, role::TAB_ITEM | role::RADIO_BUTTON);
                if plain && choice {
                    if t.chosen == Some(true) {
                        self.sure()?;
                    }
                    self.choose(what, &t)
                } else {
                    self.press(what, &t, *button, *double)
                }
            }
            Deed::Set { what, on } => self.set(what, *on),
            Deed::Write { what, text, add } => self.write(what, text, *add),
            Deed::TypeHere { text } => self.type_here(text),
            Deed::Fill { first, rows } => self.fill(first, rows),
            Deed::Keys(c) => self.keys(c),
            Deed::Scroll { what, notches } => {
                let t = what.as_ref().map(|w| self.find(w)).transpose()?;
                self.touch(Touch::Scroll {
                    on: t.as_ref(),
                    notches: *notches,
                })?;
                unclear("đã cuộn; nhìn hình mới xem tới đâu")
            }
            Deed::Drag { from, to } => {
                let (a, b) = (self.find(from)?, self.find(to)?);
                self.permit(Some(&a), "drag")?;
                let (a, b) = (self.fresh(from, &a)?, self.fresh(to, &b)?);
                self.touch(Touch::Drag { from: &a, to: &b })?;
                unclear(format!(
                    "đã kéo {} tới {}; nhìn hình mới xem kết quả",
                    call_it(&a),
                    call_it(&b)
                ))
            }
            Deed::Move(what) => {
                let t = self.find(what)?;
                self.touch(Touch::Move { to: &t })?;
                Ok(format!("chuột đang ở {}", call_it(&t)))
            }
            Deed::Other(line) => {
                self.go(Scope::Passive)?;
                self.permit(None, line)?;
                let quiet = ["wait", "say", "done"].iter().any(|v| line.starts_with(v));
                match self.w.other(line) {
                    Ok(t) => {
                        self.touched |= !quiet;
                        // Opening and moving windows is asking for another.
                        if !quiet {
                            (self.place, self.placed) = (self.w.place(), self.w.now());
                        }
                        Ok(t)
                    }
                    Err(e) => failed(e),
                }
            }
        }
    }
}

fn state(t: &Thing) -> String {
    let word = |v: Option<bool>, yes: &str, no: &str| v.map(|v| if v { yes.to_string() } else { no.to_string() });
    let all: Vec<String> = [
        word(t.on, "đang bật", "đang tắt"),
        word(t.open, "đang mở ra", "đang đóng"),
        word(t.chosen, "đang được chọn", "không được chọn"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if all.is_empty() {
        String::new()
    } else {
        format!(": {}", all.join(", "))
    }
}

/// Done once and seen to be done, it must not be done again when the order
/// is written again because a later line failed.
fn once(d: &Deed) -> bool {
    match d {
        Deed::TypeHere { .. } | Deed::Keys(_) | Deed::Drag { .. } | Deed::Scroll { .. } => true,
        Deed::Write { what, add, .. } => {
            *add || !matches!(what, Aim::Name { name, .. } if aim::address(&aim::ask(name).name).is_some())
        }
        Deed::Click {
            what: Aim::Name { name, .. },
            ..
        } => gate::sensitive(name).is_some(),
        Deed::Other(l) => ["open", "window", "down", "up", "confirm"]
            .iter()
            .any(|v| l.starts_with(v)),
        _ => false,
    }
}

/// Run an order: its lines in turn, the rest dropped when one fails. The
/// text is what the model reads. `lines` are those of the order `o`.
pub fn run<W: World>(w: &mut W, lines: &str, o: &Order) -> Outcome {
    let resume = o.resume;
    let said: Vec<&str> = lines.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut deeds = Vec::new();
    for (i, l) in said.iter().enumerate() {
        match parse(l) {
            Ok(d) => deeds.push(d),
            // A mistake in the third line is told before the first one runs.
            Err(e) => {
                return Outcome {
                    end: End::Failed,
                    text: format!("KHÔNG LÀM ĐƯỢC, chưa chạm gì. Dòng {} ({l}): {e}", i + 1),
                    touched: false,
                    tried: Tried::default(),
                };
            }
        }
    }
    if deeds.is_empty() {
        return Outcome {
            end: End::Failed,
            text: "KHÔNG LÀM ĐƯỢC, chưa chạm gì: không có dòng lệnh nào".into(),
            touched: false,
            tried: Tried::default(),
        };
    }
    let mut d = Doer {
        w,
        touched: false,
        resume: false,
        unsure: o.unsure,
        changing: false,
        place: o.call.place,
        placed: o.written,
    };
    let mut out: Vec<String> = Vec::new();
    let mut end = End::Reached;
    let mut tried = resume.unwrap_or_default();
    for (i, (deed, l)) in deeds.iter().zip(&said).enumerate() {
        if resume.is_some_and(|r| i < r.done) && once(deed) {
            let how = if tried.vague {
                end = End::Unclear;
                "KHÔNG RÕ từ lần trước, có thể đã có hiệu lực"
            } else {
                "ĐÃ LÀM TỪ TRƯỚC"
            };
            out.push(format!("{how} dòng {} ({l}): không làm lại", i + 1));
            continue;
        }
        d.resume = resume.is_some_and(|r| r.done == i);
        let before = std::mem::take(&mut d.touched);
        let ran = d.run(deed);
        let now = std::mem::replace(&mut d.touched, before);
        d.touched |= now;
        if now && ran.is_err() {
            d.unsure = Some(d.w.now());
        }
        match ran {
            Ok(proof) => out.push(format!("ĐẠT dòng {} ({l}): {proof}", i + 1)),
            Err(Out::Unclear(why)) => {
                end = End::Unclear;
                tried.vague |= once(deed);
                out.push(format!("KHÔNG RÕ dòng {} ({l}): {why}", i + 1));
            }
            Err(Out::Failed(why)) => {
                end = End::Failed;
                let what = if now {
                    "đã chạm máy"
                } else {
                    "dòng này chưa chạm gì"
                };
                out.push(format!("KHÔNG LÀM ĐƯỢC dòng {} ({l}), {what}: {why}", i + 1));
                if i + 1 < deeds.len() {
                    out.push(format!("CHƯA LÀM dòng {} tới {}", i + 2, deeds.len()));
                }
                break;
            }
        }
        tried.done = tried.done.max(i + 1);
        d.changing = d.touched;
    }
    let touched = d.touched;
    if end == End::Unclear {
        out.push("Chỗ KHÔNG RÕ: nhìn hình mới rồi tự quyết định, đừng gọi lại y như cũ.".into());
    }
    let front = d.w.front();
    if let Some(dialog) = front.dialog {
        out.push(dialog);
    }
    out.push(format!("Cửa sổ ở trước: \"{}\"", front.title));
    if let Some(f) = front.focus.filter(|f| !f.name.is_empty()) {
        out.push(format!("Con trỏ ở {}", call_it(&f)));
    }
    Outcome {
        end,
        text: out.join("\n"),
        touched,
        tried,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_as_what_it_is_for() {
        let name = |n: &str, near| Aim::Name { name: n.into(), near };
        let click = |what, button, double| Deed::Click { what, button, double };
        for (line, deed) in [
            (
                "click @\"nút Mở\" 820,300 right",
                click(name("nút Mở", Some((820, 300))), Button::Right, false),
            ),
            (
                "double click @\"tệp a\"",
                click(name("tệp a", None), Button::Left, true),
            ),
            ("click 41.6,300", click(Aim::At { x: 42, y: 300 }, Button::Left, false)),
            (
                "set @\"ô chọn In đậm\" off",
                Deed::Set {
                    what: name("ô chọn In đậm", None),
                    on: false,
                },
            ),
            (
                "type @\"ô B2\" \"1,5\"",
                Deed::Write {
                    what: name("ô B2", None),
                    text: "1,5".into(),
                    add: false,
                },
            ),
            (
                "type @\"Trang\" add \"x\"",
                Deed::Write {
                    what: name("Trang", None),
                    text: "x".into(),
                    add: true,
                },
            ),
            ("press Ctrl + S", Deed::Keys("Ctrl+S".into())),
            (
                "scroll @\"danh sách\" -3",
                Deed::Scroll {
                    what: Some(name("danh sách", None)),
                    notches: -3,
                },
            ),
            (
                "drag @\"a\" 5,6",
                Deed::Drag {
                    from: name("a", None),
                    to: Aim::At { x: 5, y: 6 },
                },
            ),
            ("move +3,-2", Deed::Other("move +3,-2".into())),
            ("window \"Excel\" left", Deed::Other("window \"Excel\" left".into())),
        ] {
            assert_eq!(parse(line), Ok(deed), "{line}");
        }
        for line in ["circle @\"a\"", "set @\"a\" maybe", "click #3", "nhảy"] {
            assert!(parse(line).is_err(), "{line}");
        }
    }

    #[test]
    fn what_a_repeated_call_means() {
        let c = |l: &str| call("1", l, 0);
        assert!(c("click @\"nút Tiếp\"").repeats && !c("click @\"nút Gửi\"").repeats);
        assert!(c("click @\"ô B2\"").safe && !c("click @\"ô B2\"").repeats);
        assert!(!c("type \"a\"").safe && c("type \"a\"").leans);
        assert!(c("click 5,6").blind && !c("click @\"a\" 5,6").blind);
        assert_eq!(c("click  @\"a\" ").key, c("- click @\"a\"").key);
    }
}
