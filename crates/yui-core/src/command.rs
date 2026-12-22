//! The command grammar, one command per line (design 5.1, phase 1 subset):
//!
//! ```text
//! click [#N | X,Y | +dx,-dy] [right|middle] [double]
//! move  #N | X,Y | +dx,-dy
//! down [right|middle]   up [right|middle]
//! drag  <target> <target>
//! scroll [<target>] -3          (negative scrolls down, one notch each)
//! type  [#N] "one line of text"
//! press Ctrl+L
//! wait  500                     (milliseconds)
//! point #N | X,Y ["nhãn"]       (Guide: Yui's pointer shows the spot, the mouse stays)
//! box, circle, line, arrow, step, label, card, pen, erase @id, clear   (drawing, see draw.rs)
//! ```
//!
//! Three kinds of target: `#N` is an element of the `#N` table (UI
//! Automation), `X,Y` without signs is a pixel of the image the model saw,
//! `+dx,-dy` with signs moves from where the pointer is, in physical pixels.
//!
//! Blank lines and lines starting with `//` are skipped. A script is checked
//! whole before anything runs: one bad line and nothing runs.

use crate::draw::{self, Shape};
use crate::keys::{self, Chord};
use crate::place::{self, Place};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    /// `#N`: an element of the table.
    Element(u32),
    /// `X,Y`: a pixel of the image frame.
    Image { x: u32, y: u32 },
    /// `+dx,-dy`: physical pixels from the pointer.
    Relative { dx: i32, dy: i32 },
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Target::Element(n) => write!(f, "#{n}"),
            Target::Image { x, y } => write!(f, "{x},{y}"),
            Target::Relative { dx, dy } => write!(f, "{dx:+},{dy:+}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Click {
        target: Option<Target>,
        button: Button,
        double: bool,
    },
    Move {
        target: Target,
    },
    Down {
        button: Button,
    },
    Up {
        button: Button,
    },
    Drag {
        from: Target,
        to: Target,
    },
    Scroll {
        target: Option<Target>,
        notches: i32,
    },
    Type {
        target: Option<u32>,
        text: String,
    },
    /// Cells from the pointer's cell on: one text per cell, row by row.
    Fill {
        rows: Vec<Vec<String>>,
    },
    Press {
        chord: Chord,
    },
    Wait {
        ms: u32,
    },
    /// Guide mode: keep the shapes up and wait for the user to do the step
    /// (`wait "Bấm File"`); the next turn sees the new screen.
    WaitUser {
        hint: String,
    },
    /// Open an app, a URL or a folder (ShellExecute, design 4.1 step A).
    Open {
        what: String,
    },
    /// Put a window somewhere: `window "Bảng vẽ" aside`. None = the window
    /// being worked on. Asks Windows directly: no mouse, any window.
    Window {
        name: Option<String>,
        to: Place,
    },
    /// Say something to the user (printed now, spoken in phase 4).
    Say {
        text: String,
    },
    /// The task is done; a short summary.
    Done {
        summary: String,
    },
    /// Ask the user to approve what comes next (the approval pill).
    Confirm {
        what: String,
    },
    /// Guide mode: Yui's pointer flies to the spot, the real mouse stays.
    Point {
        target: Target,
        label: Option<String>,
    },
    /// Draw an annotation on layer 1.
    Draw(Shape),
    /// Remove drawn shape `@id`.
    Erase {
        id: u32,
    },
    /// Remove every drawn shape.
    Clear,
    /// Erase by sweeping, lasso, copy, cut, paste (design 7.3).
    Edit(draw::Edit),
}

impl Command {
    /// The verb, for logs.
    pub fn verb(&self) -> &'static str {
        match self {
            Command::Click { .. } => "click",
            Command::Move { .. } => "move",
            Command::Down { .. } => "down",
            Command::Up { .. } => "up",
            Command::Drag { .. } => "drag",
            Command::Scroll { .. } => "scroll",
            Command::Type { .. } => "type",
            Command::Fill { .. } => "fill",
            Command::Press { .. } => "press",
            Command::Wait { .. } | Command::WaitUser { .. } => "wait",
            Command::Open { .. } => "open",
            Command::Window { .. } => "window",
            Command::Say { .. } => "say",
            Command::Done { .. } => "done",
            Command::Confirm { .. } => "confirm",
            Command::Point { .. } => "point",
            Command::Draw(s) => s.verb(),
            Command::Erase { .. } => "erase",
            Command::Clear => "clear",
            Command::Edit(e) => match e {
                draw::Edit::Sweep(_) => "eraser",
                draw::Edit::Select(_) => "select",
                draw::Edit::Copy => "copy",
                draw::Edit::Cut => "cut",
                draw::Edit::Paste { .. } => "paste",
                draw::Edit::Group(_) => "group",
                draw::Edit::Paper(_) => "paper",
            },
        }
    }

    /// Whether the command changes the app (and so is verified afterwards).
    pub fn has_effect(&self) -> bool {
        !matches!(
            self,
            Command::Move { .. }
                | Command::Wait { .. }
                | Command::WaitUser { .. }
                | Command::Down { .. }
                | Command::Say { .. }
                | Command::Done { .. }
                | Command::Confirm { .. }
                | Command::Point { .. }
                | Command::Draw(_)
                | Command::Erase { .. }
                | Command::Clear
                | Command::Edit(_)
        )
    }

    /// Drawing and pointing: shown to the user, never touches an app.
    pub fn is_overlay(&self) -> bool {
        matches!(
            self,
            Command::Point { .. } | Command::Draw(_) | Command::Erase { .. } | Command::Clear | Command::Edit(_)
        )
    }
}

fn quote(s: &str) -> String {
    format!(
        "\"{}\"",
        s.replace('\\', "\\\\").replace('"', "\\\"").replace('\t', "\\t")
    )
}

fn button_word(b: Button) -> &'static str {
    match b {
        Button::Left => "",
        Button::Right => " right",
        Button::Middle => " middle",
    }
}

/// Back to the grammar: `parse_line(&cmd.to_string()) == cmd`.
impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Command::Click { target, button, double } => {
                write!(f, "click")?;
                if let Some(t) = target {
                    write!(f, " {t}")?;
                }
                write!(f, "{}{}", button_word(*button), if *double { " double" } else { "" })
            }
            Command::Move { target } => write!(f, "move {target}"),
            Command::Down { button } => write!(f, "down{}", button_word(*button)),
            Command::Up { button } => write!(f, "up{}", button_word(*button)),
            Command::Drag { from, to } => write!(f, "drag {from} {to}"),
            Command::Scroll { target, notches } => match target {
                Some(t) => write!(f, "scroll {t} {notches}"),
                None => write!(f, "scroll {notches}"),
            },
            Command::Fill { rows } => {
                write!(f, "fill")?;
                for r in rows {
                    write!(f, " {}", quote(&r.join(" | ")))?;
                }
                Ok(())
            }
            Command::Type { target, text } => match target {
                Some(n) => write!(f, "type #{n} {}", quote(text)),
                None => write!(f, "type {}", quote(text)),
            },
            Command::Press { chord } => write!(f, "press {chord}"),
            Command::Wait { ms } => write!(f, "wait {ms}"),
            Command::WaitUser { hint } => write!(f, "wait {}", quote(hint)),
            Command::Open { what } => write!(f, "open {}", quote(what)),
            Command::Window { name, to } => match name {
                Some(n) => write!(f, "window {} {to}", quote(n)),
                None => write!(f, "window {to}"),
            },
            Command::Say { text } => write!(f, "say {}", quote(text)),
            Command::Done { summary } => write!(f, "done {}", quote(summary)),
            Command::Confirm { what } => write!(f, "confirm {}", quote(what)),
            Command::Point { target, label } => match label {
                Some(l) => write!(f, "point {target} {}", quote(l)),
                None => write!(f, "point {target}"),
            },
            Command::Draw(s) => write!(f, "{s}"),
            Command::Erase { id } => write!(f, "erase @{id}"),
            Command::Clear => write!(f, "clear"),
            Command::Edit(e) => write!(f, "{e}"),
        }
    }
}

/// The longest `wait`, so a typo cannot hang a run.
pub const MAX_WAIT_MS: u32 = 60_000;
/// The most notches one `scroll` sends.
pub const MAX_SCROLL: i32 = 50;
/// The longest `type` text, in characters.
pub const MAX_TYPE_CHARS: usize = 5_000;
/// Most cells one `fill` may write.
pub const MAX_FILL_CELLS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// 1-based line number in the script (1 for a single line).
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "dòng {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

/// One parsed line of a script, with its line number and source text.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub number: usize,
    pub source: String,
    pub command: Command,
}

/// Parse a whole script. Any bad line fails the whole script.
pub fn parse_script(text: &str) -> Result<Vec<Line>, ParseError> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let number = i + 1;
        let src = raw.trim();
        if src.is_empty() || src.starts_with("//") {
            continue;
        }
        let command = parse_line(src).map_err(|message| ParseError { line: number, message })?;
        out.push(Line {
            number,
            source: src.to_string(),
            command,
        });
    }
    Ok(out)
}

/// Parse one command line.
pub fn parse_line(line: &str) -> Result<Command, String> {
    if line.contains(['\n', '\r']) {
        return Err("mỗi dòng chỉ một lệnh".into());
    }
    // Pictures have a language of their own inside the quotes.
    match line
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "path" | "body" | "many" => {
            return crate::pic::parse(line).map(|p| Command::Draw(draw::Shape::Path(Box::new(p))));
        }
        "group" => return crate::pic::parse_group(line).map(|g| Command::Edit(draw::Edit::Group(g))),
        "paper" => {
            let c = line.split_whitespace().nth(1).unwrap_or("");
            return draw::parse_color(c)
                .map(|_| Command::Edit(draw::Edit::Paper(c.to_string())))
                .ok_or_else(|| "paper: cần một màu, ví dụ paper #FFF8EC".into());
        }
        _ => {}
    }
    let tokens = tokenize(line)?;
    let Some((verb, args)) = tokens.split_first() else {
        return Err("dòng trống".into());
    };
    let Tok::Word(verb) = verb else {
        return Err("dòng phải bắt đầu bằng tên lệnh".into());
    };
    let verb = verb.to_ascii_lowercase();
    let mut a = Args { toks: args, pos: 0 };
    let cmd = match verb.as_str() {
        "click" => {
            let target = a.opt_target()?;
            let mut button = Button::Left;
            let mut double = false;
            while let Some(w) = a.opt_word() {
                match w.to_ascii_lowercase().as_str() {
                    "right" => button = Button::Right,
                    "middle" => button = Button::Middle,
                    "left" => button = Button::Left,
                    "double" => double = true,
                    other => return Err(format!("click: không hiểu \"{other}\"")),
                }
            }
            Command::Click { target, button, double }
        }
        "move" => Command::Move {
            target: a.target("move")?,
        },
        "down" | "up" => {
            let button = match a.opt_word().map(|w| w.to_ascii_lowercase()) {
                None => Button::Left,
                Some(w) if w == "left" => Button::Left,
                Some(w) if w == "right" => Button::Right,
                Some(w) if w == "middle" => Button::Middle,
                Some(w) => return Err(format!("{verb}: không hiểu \"{w}\"")),
            };
            if verb == "down" {
                Command::Down { button }
            } else {
                Command::Up { button }
            }
        }
        "drag" => Command::Drag {
            from: a.target("drag")?,
            to: a.target("drag")?,
        },
        "scroll" => {
            let target = a.opt_target_before_number()?;
            let n = a.int("scroll")?;
            if n == 0 || n.abs() > MAX_SCROLL {
                return Err(format!("scroll: số nấc phải khác 0 và không quá {MAX_SCROLL}"));
            }
            Command::Scroll { target, notches: n }
        }
        "type" => {
            let target = match a.peek() {
                Some(Tok::Word(w)) if w.starts_with('#') => match parse_target(w)? {
                    Target::Element(n) => {
                        a.pos += 1;
                        Some(n)
                    }
                    _ => unreachable!(),
                },
                Some(Tok::Word(w)) => return Err(format!("type: chỉ nhận #N làm đích, không nhận \"{w}\"")),
                _ => None,
            };
            let text = a.string("type")?;
            check_type_text(&text)?;
            Command::Type { target, text }
        }
        "fill" => {
            let mut rows: Vec<Vec<String>> = Vec::new();
            while let Some(Tok::Str(r)) = a.peek() {
                rows.push(r.split('|').map(|c| c.trim().to_string()).collect());
                a.pos += 1;
            }
            if rows.is_empty() {
                return Err("fill: thiếu dữ liệu; mỗi hàng một chuỗi, các ô cách nhau bằng |".into());
            }
            let cells: usize = rows.iter().map(Vec::len).sum();
            if cells > MAX_FILL_CELLS {
                return Err(format!("fill: tối đa {MAX_FILL_CELLS} ô mỗi lần, chia ra nhiều lần"));
            }
            for c in rows.iter().flatten().filter(|c| !c.is_empty()) {
                check_type_text(c)?;
            }
            Command::Fill { rows }
        }
        "press" => {
            let Some(w) = a.opt_word() else {
                return Err("press: thiếu phím, ví dụ press Ctrl+L".into());
            };
            Command::Press {
                chord: keys::parse_chord(w)?,
            }
        }
        "wait" if matches!(a.peek(), Some(Tok::Str(_))) => Command::WaitUser {
            hint: a.string("wait")?,
        },
        "wait" => {
            let ms = a.int("wait")?;
            if ms < 0 || ms as u32 > MAX_WAIT_MS {
                return Err(format!("wait: từ 0 tới {MAX_WAIT_MS} ms"));
            }
            Command::Wait { ms: ms as u32 }
        }
        "open" => {
            let what = a.string("open")?;
            if what.trim().is_empty() {
                return Err("open: thiếu tên app, địa chỉ web hoặc thư mục".into());
            }
            if what.contains(['\n', '\r']) {
                return Err("open: chỉ một dòng".into());
            }
            Command::Open {
                what: what.trim().to_string(),
            }
        }
        "window" => {
            let name = match a.peek() {
                Some(Tok::Str(_)) => Some(a.string("window")?.trim().to_string()).filter(|s| !s.is_empty()),
                _ => None,
            };
            let mut words = Vec::new();
            while let Some(w) = a.opt_word() {
                words.push(w);
            }
            Command::Window {
                name,
                to: place::parse(&words)?,
            }
        }
        "say" => Command::Say { text: a.string("say")? },
        "done" => Command::Done {
            summary: a.string("done")?,
        },
        "confirm" => Command::Confirm {
            what: a.string("confirm")?,
        },
        "point" => {
            let target = a.target("point")?;
            if matches!(target, Target::Relative { .. }) {
                return Err("point: chỉ nhận #N hoặc X,Y".into());
            }
            let label = match a.peek() {
                Some(Tok::Str(_)) => Some(a.string("point")?),
                _ => None,
            };
            Command::Point { target, label }
        }
        v if draw::VERBS.contains(&v) => {
            // "727,95" is read as two numbers, the way models often write
            // a point.
            let args: Vec<draw::Arg> = args
                .iter()
                .flat_map(|t| match t {
                    Tok::Word(w) => match w.split_once(',') {
                        Some((x, y)) if x.parse::<i32>().is_ok() && y.parse::<i32>().is_ok() => {
                            vec![draw::Arg::Word(x.into()), draw::Arg::Word(y.into())]
                        }
                        _ => vec![draw::Arg::Word(w.clone())],
                    },
                    Tok::Str(s) => vec![draw::Arg::Str(s.clone())],
                })
                .collect();
            return draw::parse(v, &args).map(Command::Draw);
        }
        "erase" => {
            let Some(w) = a.opt_word() else {
                return Err("erase: thiếu @id, ví dụ erase @2".into());
            };
            let id: u32 = w
                .strip_prefix('@')
                .and_then(|n| n.parse().ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("erase: \"{w}\" không phải @id"))?;
            Command::Erase { id }
        }
        "clear" => Command::Clear,
        v if draw::EDIT_VERBS.contains(&v) => {
            // Numbers only; "X,Y" splits like in drawing.
            let mut nums: Vec<String> = Vec::new();
            for t in args {
                match t {
                    Tok::Word(w) => nums.extend(w.split(',').filter(|p| !p.is_empty()).map(String::from)),
                    Tok::Str(_) => return Err(format!("{v}: không nhận chữ")),
                }
            }
            let refs: Vec<&str> = nums.iter().map(String::as_str).collect();
            return draw::parse_edit(v, &refs).map(Command::Edit);
        }
        _ => return Err(format!("không biết lệnh \"{verb}\"")),
    };
    if let Some(extra) = a.peek() {
        return Err(format!("{verb}: thừa \"{}\"", extra.show()));
    }
    Ok(cmd)
}

fn check_type_text(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Err("type: chữ rỗng".into());
    }
    if text.contains(['\n', '\r']) {
        return Err("type: chỉ gõ một dòng; muốn xuống dòng hãy dùng lệnh press Enter riêng".into());
    }
    if let Some(c) = text.chars().find(|c| c.is_control() && *c != '\t') {
        return Err(format!("type: có ký tự điều khiển U+{:04X}", c as u32));
    }
    if text.chars().count() > MAX_TYPE_CHARS {
        return Err(format!("type: dài quá {MAX_TYPE_CHARS} ký tự"));
    }
    Ok(())
}

/// Parse `#N`, `X,Y` or `+dx,-dy`.
pub fn parse_target(s: &str) -> Result<Target, String> {
    if let Some(n) = s.strip_prefix('#') {
        let n: u32 = n.parse().map_err(|_| format!("\"{s}\" không phải #N"))?;
        if n == 0 {
            return Err("#N bắt đầu từ #1".into());
        }
        return Ok(Target::Element(n));
    }
    let Some((x, y)) = s.split_once(',') else {
        return Err(format!("\"{s}\" không phải #N, X,Y hay +dx,-dy"));
    };
    let signed = |p: &str| p.starts_with(['+', '-']);
    match (signed(x), signed(y)) {
        (true, true) => {
            let dx: i32 = x.parse().map_err(|_| format!("dx sai: \"{x}\""))?;
            let dy: i32 = y.parse().map_err(|_| format!("dy sai: \"{y}\""))?;
            Ok(Target::Relative { dx, dy })
        }
        (false, false) => {
            let px: u32 = x.parse().map_err(|_| format!("X sai: \"{x}\""))?;
            let py: u32 = y.parse().map_err(|_| format!("Y sai: \"{y}\""))?;
            Ok(Target::Image { x: px, y: py })
        }
        _ => Err(format!(
            "\"{s}\": dịch tương đối phải có dấu ở cả hai số, ví dụ +10,-5 hoặc +0,+20"
        )),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
}

impl Tok {
    fn show(&self) -> String {
        match self {
            Tok::Word(w) => w.clone(),
            Tok::Str(s) => format!("\"{s}\""),
        }
    }
}

fn tokenize(line: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        if c == '"' {
            chars.next();
            let mut s = String::new();
            let mut closed = false;
            while let Some(c) = chars.next() {
                match c {
                    '"' => {
                        closed = true;
                        break;
                    }
                    '\\' => match chars.next() {
                        Some('"') => s.push('"'),
                        Some('\\') => s.push('\\'),
                        Some('t') => s.push('\t'),
                        Some('n') | Some('r') => {
                            return Err("type: chỉ gõ một dòng; muốn xuống dòng hãy dùng lệnh press Enter riêng".into());
                        }
                        // Any other backslash stays as written: Windows paths
                        // like "C:\Users\An" need no escaping.
                        Some(o) => {
                            s.push('\\');
                            s.push(o);
                        }
                        None => return Err("chuỗi chưa đóng ngoặc kép".into()),
                    },
                    c => s.push(c),
                }
            }
            if !closed {
                return Err("chuỗi chưa đóng ngoặc kép".into());
            }
            if chars.peek().is_some_and(|c| !c.is_whitespace()) {
                return Err("thiếu khoảng trắng sau chuỗi".into());
            }
            out.push(Tok::Str(s));
        } else if c == '\'' {
            // 'text': no escapes. Handy from PowerShell, where a double
            // quote inside a command-line argument is hard to pass.
            chars.next();
            let mut s = String::new();
            let mut closed = false;
            for c in chars.by_ref() {
                if c == '\'' {
                    closed = true;
                    break;
                }
                s.push(c);
            }
            if !closed {
                return Err("chuỗi chưa đóng ngoặc đơn".into());
            }
            if chars.peek().is_some_and(|c| !c.is_whitespace()) {
                return Err("thiếu khoảng trắng sau chuỗi".into());
            }
            out.push(Tok::Str(s));
        } else {
            let mut w = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                if c == '"' {
                    return Err("dấu ngoặc kép nằm giữa một từ".into());
                }
                w.push(c);
                chars.next();
            }
            out.push(Tok::Word(w));
        }
    }
    Ok(out)
}

struct Args<'a> {
    toks: &'a [Tok],
    pos: usize,
}

impl<'a> Args<'a> {
    fn peek(&self) -> Option<&'a Tok> {
        self.toks.get(self.pos)
    }

    fn opt_word(&mut self) -> Option<&'a str> {
        match self.peek() {
            Some(Tok::Word(w)) => {
                self.pos += 1;
                Some(w)
            }
            _ => None,
        }
    }

    fn looks_like_target(w: &str) -> bool {
        w.starts_with('#') || w.contains(',')
    }

    fn target(&mut self, verb: &str) -> Result<Target, String> {
        match self.peek() {
            Some(Tok::Word(w)) => {
                self.pos += 1;
                parse_target(w)
            }
            _ => Err(format!("{verb}: thiếu đích (#N, X,Y hoặc +dx,-dy)")),
        }
    }

    fn opt_target(&mut self) -> Result<Option<Target>, String> {
        match self.peek() {
            Some(Tok::Word(w)) if Self::looks_like_target(w) => {
                self.pos += 1;
                parse_target(w).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// `scroll -3` has no target; `scroll #2 -3` and `scroll 10,20 -3` do.
    fn opt_target_before_number(&mut self) -> Result<Option<Target>, String> {
        if self.toks.len() - self.pos >= 2 {
            self.opt_target()
        } else {
            Ok(None)
        }
    }

    fn int(&mut self, verb: &str) -> Result<i32, String> {
        match self.peek() {
            Some(Tok::Word(w)) => {
                self.pos += 1;
                w.parse().map_err(|_| format!("{verb}: \"{w}\" không phải số nguyên"))
            }
            _ => Err(format!("{verb}: thiếu số")),
        }
    }

    fn string(&mut self, verb: &str) -> Result<String, String> {
        match self.peek() {
            Some(Tok::Str(s)) => {
                self.pos += 1;
                Ok(s.clone())
            }
            _ => Err(format!("{verb}: thiếu chuỗi trong ngoặc kép")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> Command {
        parse_line(s).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    fn bad(s: &str) -> String {
        parse_line(s).expect_err(s)
    }

    #[test]
    fn fill_reads_rows_of_cells() {
        let c = parse_line("fill \"Tên | Giá\" \"Táo | 20000\" \"Cam | \"").unwrap();
        let Command::Fill { rows } = &c else { panic!("{c}") };
        assert_eq!(rows[1], ["Táo", "20000"]);
        assert_eq!(rows[2], ["Cam", ""]);
        assert_eq!(parse_line(&c.to_string()).unwrap(), c);
        assert!(parse_line("fill").is_err());
        assert!(c.has_effect());
    }

    #[test]
    fn targets() {
        assert_eq!(parse_target("#12").unwrap(), Target::Element(12));
        assert_eq!(parse_target("640,360").unwrap(), Target::Image { x: 640, y: 360 });
        assert_eq!(parse_target("+10,-5").unwrap(), Target::Relative { dx: 10, dy: -5 });
        assert_eq!(parse_target("-0,+0").unwrap(), Target::Relative { dx: 0, dy: 0 });
        assert!(parse_target("#0").is_err());
        assert!(parse_target("#x").is_err());
        assert!(parse_target("+10,5").is_err(), "mixed signs are ambiguous");
        assert!(parse_target("10,-5").is_err());
        assert!(parse_target("10").is_err());
        assert!(parse_target("1.5,2").is_err());
    }

    #[test]
    fn every_verb() {
        assert_eq!(
            ok("click #3"),
            Command::Click {
                target: Some(Target::Element(3)),
                button: Button::Left,
                double: false
            }
        );
        assert_eq!(
            ok("click"),
            Command::Click {
                target: None,
                button: Button::Left,
                double: false
            }
        );
        assert_eq!(
            ok("CLICK 10,20 right double"),
            Command::Click {
                target: Some(Target::Image { x: 10, y: 20 }),
                button: Button::Right,
                double: true
            }
        );
        assert_eq!(
            ok("move +5,-5"),
            Command::Move {
                target: Target::Relative { dx: 5, dy: -5 }
            }
        );
        assert_eq!(ok("down"), Command::Down { button: Button::Left });
        assert_eq!(ok("up right"), Command::Up { button: Button::Right });
        assert_eq!(
            ok("drag #1 #2"),
            Command::Drag {
                from: Target::Element(1),
                to: Target::Element(2)
            }
        );
        assert_eq!(
            ok("scroll -3"),
            Command::Scroll {
                target: None,
                notches: -3
            }
        );
        assert_eq!(
            ok("scroll #4 -3"),
            Command::Scroll {
                target: Some(Target::Element(4)),
                notches: -3
            }
        );
        assert_eq!(
            ok("type \"xin chào\""),
            Command::Type {
                target: None,
                text: "xin chào".into()
            }
        );
        assert_eq!(
            ok("type #7 \"Hà Nội\""),
            Command::Type {
                target: Some(7),
                text: "Hà Nội".into()
            }
        );
        assert_eq!(
            ok(r#"type "nói \"chào\" \\ ok""#),
            Command::Type {
                target: None,
                text: r#"nói "chào" \ ok"#.into()
            }
        );
        assert!(matches!(ok("press Ctrl+L"), Command::Press { .. }));
        assert_eq!(ok("wait 500"), Command::Wait { ms: 500 });
        assert_eq!(ok("step 1 727,95 \"File\""), ok("step 1 727 95 \"File\""));
        assert_eq!(
            ok("wait \"Bấm File\""),
            Command::WaitUser {
                hint: "Bấm File".into()
            }
        );
        assert_eq!(ok("wait 'Bấm File'").to_string(), "wait \"Bấm File\"");
        assert!(!ok("wait 'x'").has_effect());
        assert_eq!(ok("open \"Chrome\""), Command::Open { what: "Chrome".into() });
        assert_eq!(
            ok("say \"Đang mở\""),
            Command::Say {
                text: "Đang mở".into()
            }
        );
        assert_eq!(
            ok("done \"Đã lưu\""),
            Command::Done {
                summary: "Đã lưu".into()
            }
        );
        assert_eq!(
            ok("confirm \"Gửi email\""),
            Command::Confirm {
                what: "Gửi email".into()
            }
        );
        assert!(!ok("say \"x\"").has_effect() && ok("open \"x\"").has_effect());
        assert_eq!(ok("type 'chào bạn'"), ok("type \"chào bạn\""));
        assert!(bad("type 'chào").contains("ngoặc đơn"));
    }

    #[test]
    fn type_refuses_line_breaks() {
        assert!(bad(r#"type "a\nb""#).contains("press Enter"));
        assert!(bad(r#"type "a\rb""#).contains("press Enter"));
        assert!(bad("type \"a\u{7}b\"").contains("điều khiển"));
        assert!(bad(r#"type """#).contains("rỗng"));
        assert!(bad("type 10,10 \"x\"").contains("#N"));
        assert!(bad("type xin").contains("#N"));
        assert!(bad("type #2").contains("chuỗi"));
        assert!(bad(r#"type "unterminated"#).contains("chưa đóng"));
        assert!(bad(r#"type "a"b"#).contains("khoảng trắng"));
        assert_eq!(
            ok(r#"open "C:\Users\An""#),
            Command::Open {
                what: r"C:\Users\An".into()
            }
        );
    }

    #[test]
    fn refusals() {
        assert!(bad("jump #1").contains("không biết"));
        assert!(bad("move").contains("thiếu đích"));
        assert!(bad("click #1 sideways").contains("không hiểu"));
        assert!(bad("drag #1").contains("thiếu đích"));
        assert!(bad("scroll 0").contains("khác 0"));
        assert!(bad("scroll 99").contains("không quá"));
        assert!(bad("wait -1").contains("wait"));
        assert!(bad("wait 600000").contains("wait"));
        assert!(bad("wait soon").contains("số nguyên"));
        assert!(bad("press").contains("thiếu phím"));
        assert!(bad("press Win+L").contains("Win+L"));
        assert!(bad("move #1 #2").contains("thừa"));
        assert!(bad("point \"nút Gửi\"").contains("thiếu đích"));
        assert_eq!(
            ok("point #4 \"đây\""),
            Command::Point {
                target: Target::Element(4),
                label: Some("đây".into())
            }
        );
        assert!(bad("point +1,+2").contains("#N hoặc X,Y"));
        assert!(matches!(ok("box #2 \"Gửi\""), Command::Draw(Shape::Box { .. })));
        assert_eq!(ok("erase @3"), Command::Erase { id: 3 });
        assert_eq!(ok("clear"), Command::Clear);
        assert!(bad("erase 3").contains("@id"));
        assert!(bad("clear now").contains("thừa"));
        assert!(bad("open").contains("chuỗi"));
        assert!(bad("open \"  \"").contains("thiếu"));
    }

    #[test]
    fn one_bad_line_fails_the_whole_script() {
        let script = "// demo\nmove 10,10\n\nclick #2\ntype \"a\"\nfly #3\npress Enter\n";
        let e = parse_script(script).unwrap_err();
        assert_eq!(e.line, 6);
        let good = "move 10,10\n  // note\nclick #2\n";
        let lines = parse_script(good).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].number, 3);
        assert_eq!(lines[1].source, "click #2");
    }

    #[test]
    fn display_round_trips() {
        for l in [
            "click",
            "click #3",
            "click 10,20 right double",
            "click +5,-5 middle",
            "move #1",
            "down right",
            "up",
            "drag #1 640,360",
            "scroll -3",
            "scroll #2 4",
            r#"type "nói \"chào\" \\ ok""#,
            "type #7 \"Hà Nội\"",
            "press Ctrl+Shift+T",
            "wait 250",
            r#"open "C:\\Users\\An""#,
            "say \"xin chào\"",
            "done \"xong\"",
            "confirm \"gửi\"",
            "point 10,20 \"đây\"",
            "point #2",
            "box #3 \"Gửi\" red",
            "arrow 1 2 300 400",
            "erase @4",
            "clear",
        ] {
            let c = ok(l);
            assert_eq!(ok(&c.to_string()), c, "{l} -> {c}");
        }
        assert_eq!(ok("click #3 right").to_string(), "click #3 right");
    }

    #[test]
    fn effects() {
        assert!(ok("click").has_effect());
        assert!(!ok("move +1,+1").has_effect());
        assert!(!ok("wait 1").has_effect());
        assert!(ok("press Enter").has_effect());
    }
}
