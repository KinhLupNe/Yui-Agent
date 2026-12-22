//! Windows as the control core sees it (docs/loi-dieu-khien.md): where a
//! named thing is, what the app says of it now, and one touch at a time.
//! Everything that decides lives in `yui_core::work`.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use yui_core::aim;
use yui_core::anchor::{How, Spot};
use yui_core::command::{Button, Command, Line, Target, parse_line};
use yui_core::coords::Rect;
use yui_core::dialog;
use yui_core::keys;
use yui_core::ruler::Ruler;
use yui_core::table::role;
use yui_core::trace::{self, Lane as L};
use yui_core::work::ledger::{May, Ms, Order, Scope};
use yui_core::work::{Aim, Front, Sent, Thing, Touch, World};
use yui_win::exec::{Session, Step};
use yui_win::focus::{self, Win};
use yui_win::state::{self, Control};
use yui_win::uia::Reading;
use yui_win::{desktop, dialog as front_dialog, hook};

use crate::hands::{AT_WAIT, FromHands, Hands, MEASURE_WAIT, not_a_target, own_window, patch_changed, ruler};

/// The one clock of the ledger and of everything written into it.
pub fn clock() -> Ms {
    static START: OnceLock<Instant> = OnceLock::new();
    // Never 0: that is "not yet".
    START.get_or_init(Instant::now).elapsed().as_millis() as Ms + 1
}

/// The longest wait for the user to finish a sentence.
const HOLD_MOST: Duration = Duration::from_secs(10);

/// What Yui's own hand left behind, for the next touch to know.
#[derive(Default)]
pub struct Left {
    /// The cell clicked last, with the user's presses and the window then:
    /// an app that does not say what has the keyboard is believed to have
    /// left it there.
    at: Option<(Thing, u64, Win)>,
    /// Text was typed into that cell and not committed.
    open: bool,
    /// The last text and what it went into: typed there again, it did not
    /// arrive as it was written (an IME), so it goes through the clipboard.
    text: Option<(String, String)>,
    /// The dialog described last.
    dialog: Option<(Win, String)>,
    /// The last touch: when it ended, and the user's presses until then.
    touch: Option<(Ms, u64)>,
}

impl Left {
    fn cell(&self) -> Option<&Thing> {
        let (t, presses, w) = self.at.as_ref()?;
        (hook::presses() == *presses && focus::foreground() == *w).then_some(t)
    }
}

/// The window whose work it is; 0 for Yui's own and the shell's.
pub fn place() -> u64 {
    let w = focus::foreground();
    if w.is_null() || not_a_target(w) {
        return 0;
    }
    focus::root_of(w).0 as u64
}

pub struct Real<'a> {
    pub h: &'a mut Hands,
    pub order: &'a Order,
    /// The user approved the next step just now.
    pub asked: bool,
    /// When the first touch was made.
    pub first: Option<Ms>,
}

fn is_line(r: i32, rect: &Rect) -> bool {
    matches!(r, role::EDIT | role::COMBO_BOX | role::SPINNER) && rect.h < 64
}

fn close(a: &Rect, b: &Rect) -> bool {
    (a.x - b.x).abs() + (a.y - b.y).abs() + (a.right() - b.right()).abs() + (a.bottom() - b.bottom()).abs() <= 8
}

impl Real<'_> {
    fn s(&self) -> Result<&Session, String> {
        self.h.s.as_ref().ok_or_else(|| "chưa có cửa sổ đích".to_string())
    }

    /// A thing with everything the app said of it.
    fn thing(&self, r: Reading) -> Thing {
        // Only a "yes" is sure of a cell: a grid may forget to say it. That
        // another one has the keyboard is a sure "no".
        let chosen = if r.selected == Some(true) || r.focused {
            Some(true)
        } else if r.cell {
            let f = self.h.s.as_ref().and_then(|s| s.focus_reading());
            f.filter(|f| f.cell && !f.name.is_empty()).map(|f| f.name == r.name)
        } else {
            r.selected
        };
        Thing {
            line: is_line(r.role, &r.rect),
            name: r.name,
            role: r.role,
            rect: r.rect,
            cell: r.cell,
            secret: r.secret,
            value: r.value,
            chosen,
            on: r.on,
            open: r.open,
            focused: Some(r.focused),
            picture: false,
        }
    }

    /// What was found, as the app describes it; what no app describes keeps
    /// the picture it was found on.
    fn known(&mut self, spot: &Spot) -> Result<Thing, String> {
        let s = self.s()?;
        let reg = s.frame.region;
        let rect = Rect {
            x: reg.x + spot.rect.0,
            y: reg.y + spot.rect.1,
            w: spot.rect.2,
            h: spot.rect.3,
        };
        let (x, y) = rect.center();
        if matches!(spot.how, How::Name | How::Measured)
            && let Some(r) = s.reading(x as i32, y as i32)
            && (aim::plain(&r.name) == aim::plain(&spot.name) || close(&r.rect, &rect))
        {
            return Ok(self.thing(r));
        }
        self.h.found_on = s.frames().and_then(|f| f.latest()).map(|k| k.frame.clone());
        Ok(Thing {
            name: spot.name.clone(),
            role: spot.role,
            rect,
            cell: spot.cell,
            picture: true,
            ..Thing::default()
        })
    }

    /// A bare place: what is really there, moved to the middle of a
    /// button-like thing.
    fn grounded(&mut self, x: u32, y: u32) -> Result<Thing, String> {
        let pic = ruler(self.s()?);
        let (px, py) = pic.at(x as f64, y as f64)?;
        let reg = self.s()?.frame.region;
        let (gx, gy) = (reg.x + px as i32, reg.y + py as i32);
        if focus::taskbar_rect().is_some_and(|t| t.contains(gx as f64, gy as f64)) {
            return Err(
                "điểm này nằm trên thanh taskbar (sẽ mở một chương trình khác). Đúng là muốn bấm nút ở đó thì gọi tên nó, ví dụ click @\"icon Chrome trên taskbar\"; còn không thì nhìn hình mới rồi chỉ vào cửa sổ ứng dụng"
                    .into(),
            );
        }
        // The numbers were read off a picture: the screen there must still
        // look as it did in it.
        let seen = self.h.seen.lock().unwrap().clone();
        if let (Some(seen), Some(now)) = (seen, self.s()?.frames().and_then(|f| f.latest()))
            && patch_changed(&seen, &now.frame, px as usize, py as usize)
        {
            return Err(format!(
                "quanh điểm {x},{y} màn hình đã đổi so với hình bạn vừa thấy; nhìn hình mới rồi chỉ lại"
            ));
        }
        self.h.names.free(AT_WAIT);
        let nodes = self.h.names.at(gx, gy, AT_WAIT).unwrap_or_default();
        let point = Rect::new(gx, gy, 1, 1);
        let bare = |name: String| Thing {
            name,
            rect: point,
            picture: true,
            ..Thing::default()
        };
        let Some(n) = aim::under(&nodes) else {
            self.h.found_on = self.s()?.frames().and_then(|f| f.latest()).map(|k| k.frame.clone());
            return Ok(bare(format!("điểm {x},{y}")));
        };
        let does = yui_core::table::actionable(n.role) || n.grid.is_some();
        let name: String = n.name.chars().take(60).collect();
        if does && pic.too_small(n.rect.w, n.rect.h) {
            let sort = aim::sort_name(n.role);
            return Err(format!(
                "ở {x},{y} là {sort} \"{name}\", nhỏ quá để bấm bằng số. Đúng là nó thì click @\"{sort} {name}\"; không phải thì gọi tên thứ cần bấm, hoặc inspect quanh đó rồi click @\"i1 X,Y\" (số trên ảnh cận cảnh i1)"
            ));
        }
        let whole = reg.w as i64 * reg.h as i64;
        let big = n.rect.w as i64 * n.rect.h as i64 * 8 > whole;
        if does
            && !big
            && !matches!(n.role, role::EDIT | role::SLIDER | role::DOCUMENT)
            && let Some(r) = self.s()?.reading(gx, gy)
            && (r.name == n.name || close(&r.rect, &n.rect))
        {
            return Ok(self.thing(r));
        }
        // A text or a big area keeps the point: the caret goes there.
        self.h.found_on = self.s()?.frames().and_then(|f| f.latest()).map(|k| k.frame.clone());
        Ok(bare(name))
    }

    /// Nothing is pressed on Yui's own windows, nor where Windows would not
    /// let it.
    fn clear(&self, at: (i32, i32)) -> Result<(), String> {
        let under = focus::window_at(at.0, at.1);
        if under.0 == self.h.bar {
            return Err("chỗ này nằm dưới thanh của Yui; chọn chỗ khác".into());
        }
        if own_window(under) {
            let t = focus::title(under);
            return Err(format!(
                "chỗ này nằm dưới cửa sổ \"{t}\" của Yui. Muốn dời nó: window \"{t}\" aside; muốn vẽ lên bảng: board draw"
            ));
        }
        focus::check_access(under)
    }

    /// A line run by the session itself; the places in it are image pixels.
    fn step(&mut self, command: Command, said: &str) -> Step {
        let line = Line {
            number: 1,
            source: said.to_string(),
            command,
        };
        match self.h.s.as_mut() {
            Some(s) => s.step(&line),
            None => Step::Failed("chưa có cửa sổ đích".into()),
        }
    }

    fn on_image(&self, t: &Thing) -> Result<Target, String> {
        let reg = self.s()?.frame.region;
        let (x, y) = t.rect.center();
        let at = (x as i32 - reg.x, y as i32 - reg.y);
        if at.0 < 0 || at.1 < 0 {
            return Err(format!("\"{}\" nằm ngoài màn hình đang làm việc", t.name));
        }
        Ok(Target::Image {
            x: at.0 as u32,
            y: at.1 as u32,
        })
    }

    /// Yui's hands were stopped from outside the ledger (Esc, the user's own
    /// hand): the ledger has to know.
    fn note_halt(&mut self, scope: Scope) {
        let c = state::control();
        if c != Control::Paused && c != Control::Stopped {
            return;
        }
        let mut l = self.h.ledger.lock().unwrap();
        if matches!(l.may(self.order.no), May::No(_)) {
            return;
        }
        if c == Control::Stopped {
            let replies = l.stop("người dùng bấm Esc hai lần", clock());
            let _ = self.h.tx.send(FromHands::Replies(replies));
        } else {
            l.touched(scope, scope);
        }
    }
}

impl World for Real<'_> {
    fn now(&self) -> Ms {
        clock()
    }

    fn rest(&mut self, ms: Ms) {
        let end = Instant::now() + Duration::from_millis(ms);
        while state::halted().is_none() {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(4)));
        }
    }

    fn may(&mut self, _: Scope) -> May {
        self.note_halt(Scope::Pointer);
        self.h.ledger.lock().unwrap().may(self.order.no)
    }

    fn allowed(&mut self, on: Option<&Thing>, line: &str) -> Result<(), String> {
        let verb = line.split_whitespace().next().unwrap_or("");
        let cmd = match verb {
            "click" | "set" | "drag" => Command::Click {
                target: None,
                button: Button::Left,
                double: false,
            },
            "type" | "fill" => Command::Type {
                target: None,
                text: String::new(),
            },
            _ => match parse_line(line) {
                Ok(c) => c,
                Err(_) => return Ok(()),
            },
        };
        let asked = std::mem::take(&mut self.asked);
        let (ledger, no) = (self.h.ledger.clone(), self.order.no);
        let may = may_go(&ledger, no);
        let s = self.h.s.as_mut().ok_or("chưa có cửa sổ đích")?;
        let r = s.permit(&cmd, on.map(|t| (t.name.as_str(), t.secret, t.rect)), asked, &may);
        self.note_halt(Scope::Pointer);
        r
    }

    fn front(&mut self) -> Front {
        self.h.follow_front();
        let w = focus::foreground();
        let dialog = front_dialog::in_front().filter(|d| !own_window(*d)).map(|d| {
            if let Some((_, note)) = self.h.left.dialog.as_ref().filter(|(was, _)| *was == d) {
                return note.clone();
            }
            self.h.names.free(MEASURE_WAIT);
            let n = self.h.names.ask(d, None, None, MEASURE_WAIT).unwrap_or_default();
            let note = dialog::read(&focus::title(d), &n.nodes).note();
            self.h.left.dialog = Some((d, note.clone()));
            note
        });
        if dialog.is_none() {
            self.h.left.dialog = None;
        }
        let r = self.h.s.as_ref().and_then(|s| s.focus_reading());
        let mut focus = r
            .filter(|r| !matches!(r.role, role::WINDOW | role::PANE) || r.value.is_some())
            .map(|r| self.thing(r));
        // While a cell is open an app may call its little editor the thing
        // with the keyboard, or nothing at all.
        if let Some(c) = self.h.left.cell()
            && (self.h.left.open || focus.as_ref().is_none_or(|f| !f.cell && f.name.is_empty()))
        {
            focus = Some(c.clone());
        }
        let editing = self.h.left.cell().filter(|_| self.h.left.open).map(|c| c.name.clone());
        Front {
            window: w.0 as u64,
            title: focus::title(w),
            dialog,
            focus,
            editing,
        }
    }

    fn place(&mut self) -> u64 {
        place()
    }

    fn mine(&mut self, since: Ms) -> bool {
        let touch = self.h.left.touch;
        touch.is_some_and(|(at, presses)| at >= since && presses == hook::presses())
    }

    fn find(&mut self, what: &Aim) -> Result<Thing, String> {
        self.h.follow_front();
        match what {
            Aim::Name { name, near } => {
                let hint = match near {
                    Some((x, y)) => Some(ruler(self.s()?).at(*x as f64, *y as f64)?),
                    None => None,
                };
                let spot = self.h.resolve_place(name, hint, true)?;
                self.known(&spot)
            }
            Aim::At { x, y } => self.grounded(*x, *y),
            Aim::Here => {
                let (x, y) = desktop::cursor();
                match self.s()?.reading(x, y) {
                    Some(r) => Ok(Thing {
                        rect: Rect::new(x, y, 1, 1),
                        ..self.thing(r)
                    }),
                    None => Ok(Thing {
                        name: "chỗ con trỏ chuột".into(),
                        rect: Rect::new(x, y, 1, 1),
                        picture: true,
                        ..Thing::default()
                    }),
                }
            }
        }
    }

    fn cells(&mut self, names: &[String]) -> Result<Vec<Thing>, String> {
        self.h.cells(names)
    }

    fn read(&mut self, t: &Thing) -> Option<Thing> {
        let (x, y) = t.rect.center();
        if t.picture {
            // No app knows it: the screen there still looks the same.
            let s = self.h.s.as_ref()?;
            let reg = s.frame.region;
            let now = s.frames()?.latest()?;
            let at = ((x as i32 - reg.x).max(0) as usize, (y as i32 - reg.y).max(0) as usize);
            let same = self
                .h
                .found_on
                .as_ref()
                .is_none_or(|was| !patch_changed(was, &now.frame, at.0, at.1));
            return same.then(|| t.clone());
        }
        let r = self.h.s.as_ref()?.reading(x as i32, y as i32)?;
        if r.name != t.name && (t.cell || !close(&r.rect, &t.rect)) {
            return None;
        }
        Some(self.thing(r))
    }

    fn touch(&mut self, t: Touch) -> Sent {
        let scope = t.scope();
        let (ledger, no) = (self.h.ledger.clone(), self.order.no);
        let may = may_go(&ledger, no);
        let at = |t: &Thing| {
            let (x, y) = t.rect.center();
            (x.round() as i32, y.round() as i32)
        };
        let _ = self.h.tx.send(FromHands::Line(match &t {
            Touch::Click { on, .. } => format!("bấm \"{}\"", on.name),
            Touch::Move { to } => format!("tới \"{}\"", to.name),
            Touch::Drag { from, .. } => format!("kéo \"{}\"", from.name),
            Touch::Scroll { .. } => "cuộn".into(),
            Touch::Keys { chord, .. } => format!("phím {chord}"),
            Touch::Text { text, .. } => format!("gõ \"{text}\""),
        }));
        let sent = match &t {
            Touch::Click { on, button, double } => {
                let at = at(on);
                if let Err(e) = self.clear(at) {
                    return Sent::No(e);
                }
                self.h.left.at = None;
                self.h.left.open = false;
                let is = (!on.picture).then_some((on.name.as_str(), on.rect));
                let Some(s) = self.h.s.as_mut() else {
                    return Sent::No("chưa có cửa sổ đích".into());
                };
                let sent = s.press_at(at, is, *button, *double, &may);
                if on.cell && *button == Button::Left && matches!(sent, Sent::Yes | Sent::Unknown) {
                    self.h.left.at = Some(((*on).clone(), hook::presses(), focus::foreground()));
                    self.h.left.open = *double;
                }
                sent
            }
            Touch::Keys { chord, into } => {
                let c = match keys::parse_chord(chord) {
                    Ok(c) => c,
                    Err(e) => return Sent::No(e),
                };
                let Some(s) = self.h.s.as_mut() else {
                    return Sent::No("chưa có cửa sổ đích".into());
                };
                let sent = s.chord(&c, &|s| into.is_none_or(|t| has_keys(s, t, false)), &may);
                if !matches!(sent, Sent::No(_)) {
                    match *chord {
                        "F2" => self.h.left.open = self.h.left.at.is_some(),
                        // The cell is still there, its text is not open.
                        "Escape" | "Esc" => self.h.left.open = false,
                        // Enter and Tab commit and move on; anything else
                        // may have moved the cursor too.
                        _ => {
                            self.h.left.at = None;
                            self.h.left.open = false;
                        }
                    }
                }
                sent
            }
            Touch::Text { text, into, window } => {
                let key = (into.map(|t| t.name.clone()).unwrap_or_default(), text.to_string());
                let paste = into.is_some_and(|t| t.cell || t.line) && self.h.left.text.as_ref() == Some(&key);
                self.h.left.text = Some(key);
                let cell = into.is_some_and(|t| t.cell);
                let holds = |s: &Session, typed: usize| {
                    if window.is_some_and(|w| w != focus::foreground().0 as u64) {
                        return false;
                    }
                    // Asking the app costs: at the start, then now and then.
                    // A cell being written has an editor of its own.
                    match into {
                        Some(_) if typed > 0 && (cell || !typed.is_multiple_of(16)) => true,
                        Some(t) => has_keys(s, t, typed > 0),
                        None => true,
                    }
                };
                let Some(s) = self.h.s.as_mut() else {
                    return Sent::No("chưa có cửa sổ đích".into());
                };
                let sent = s.write(text, paste, &holds, &may);
                if cell && !matches!(sent, Sent::Cut { typed: 0, .. }) {
                    if self.h.left.at.is_none()
                        && let Some(t) = into
                    {
                        self.h.left.at = Some(((*t).clone(), hook::presses(), focus::foreground()));
                    }
                    self.h.left.open = true;
                }
                sent
            }
            Touch::Move { .. } | Touch::Drag { .. } | Touch::Scroll { .. } => {
                let made = || -> Result<Command, String> {
                    Ok(match &t {
                        Touch::Move { to } => Command::Move {
                            target: self.on_image(to)?,
                        },
                        Touch::Drag { from, to } => {
                            self.clear(at(from))?;
                            Command::Drag {
                                from: self.on_image(from)?,
                                to: self.on_image(to)?,
                            }
                        }
                        // The wheel turns what is under the pointer.
                        Touch::Scroll { on: None, .. }
                            if focus::root_of(focus::window_at(desktop::cursor().0, desktop::cursor().1))
                                != focus::root_of(self.s()?.target) =>
                        {
                            return Err("chuột không nằm trên cửa sổ đang làm; nói rõ chỗ cần cuộn, ví dụ scroll @\"danh sách\" -3".into());
                        }
                        Touch::Scroll { on, notches } => Command::Scroll {
                            target: on.map(|t| self.on_image(t)).transpose()?,
                            notches: *notches,
                        },
                        _ => unreachable!(),
                    })
                };
                let cmd = match made() {
                    Ok(c) => c,
                    Err(e) => return Sent::No(e),
                };
                let said = cmd.to_string();
                match self.step(cmd, &said) {
                    Step::Ok(_) => Sent::Yes,
                    Step::Paused { redo: true } => Sent::No("người dùng đang dùng chuột".into()),
                    Step::Paused { redo: false } | Step::Stopped => Sent::Unknown,
                    Step::Failed(e) => Sent::No(e),
                }
            }
        };
        if !matches!(sent, Sent::No(_) | Sent::Moved(_)) {
            self.first.get_or_insert_with(clock);
            self.h.left.touch = Some((clock(), hook::presses()));
        }
        self.note_halt(scope);
        sent
    }

    fn other(&mut self, line: &str) -> Result<String, String> {
        let _ = self.h.tx.send(FromHands::Line(line.to_string()));
        let pic: Ruler = ruler(self.s()?);
        let cmd = parse_line(&pic.line(line, false)?)?;
        // A `wait` counts from the end of the last act: what the answer took
        // on its way is part of it.
        if let Command::Wait { ms } = cmd {
            let gone = self.h.ended.take().map_or(0, |e| e.elapsed().as_millis() as Ms);
            self.rest((ms as Ms).saturating_sub(gone));
            return Ok("đã đợi".into());
        }
        let confirm = matches!(cmd, Command::Confirm { .. });
        let moves = matches!(cmd, Command::Open { .. } | Command::Window { .. });
        if moves {
            self.first.get_or_insert_with(clock);
        }
        let r = match self.step(cmd, line) {
            Step::Ok(r) => Ok(r.note.unwrap_or_else(|| "xong".into())),
            Step::Paused { .. } => Err("người dùng vừa chạm chuột hoặc phím".into()),
            Step::Stopped => Err("người dùng bảo dừng".into()),
            Step::Failed(e) => Err(e),
        };
        self.asked = confirm && r.is_ok();
        if moves {
            self.h.left.touch = Some((clock(), hook::presses()));
        }
        self.note_halt(Scope::Pointer);
        self.h.follow_front();
        r
    }
}

/// Whether this thing still has the keyboard, as far as the app says.
/// `within`: typing is under way, so a growing frame is still the same.
fn has_keys(s: &Session, t: &Thing, within: bool) -> bool {
    let Some(f) = s.focus_reading() else { return true };
    if t.cell {
        return !f.cell || f.name.is_empty() || f.name == t.name;
    }
    if f.name.is_empty() && matches!(f.role, role::WINDOW | role::PANE) {
        return true;
    }
    let (x, y) = f.rect.center();
    let (tx, ty) = t.rect.center();
    f.name == t.name && (within || f.role == t.role) || t.rect.contains(x, y) || f.rect.contains(tx, ty)
}

/// The ledger's word, waited for while the user is in the middle of a
/// sentence.
fn may_go(ledger: &crate::hands::Shared, no: u64) -> impl Fn() -> Result<(), String> + '_ {
    move || {
        let t0 = Instant::now();
        loop {
            match ledger.lock().unwrap().may(no) {
                May::Go => return Ok(()),
                May::No(why) => return Err(why),
                May::Hold if t0.elapsed() > HOLD_MOST || state::halted().is_some() => return Ok(()),
                May::Hold => {}
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// How long an order took, in the two numbers that matter: from the picture
/// it was written from to the first touch, and from the call to the proof.
pub fn measured(o: &Order, first: Option<Ms>) {
    let now = clock();
    trace::note(
        L::Hands,
        L::Core,
        "đo",
        &format!(
            "từ hình tới lúc bấm {}; từ lời gọi tới xác nhận {} ms",
            first.map_or("không bấm".into(), |f| format!(
                "{} ms",
                f.saturating_sub(o.call.seen)
            )),
            now.saturating_sub(o.written)
        ),
    );
}
