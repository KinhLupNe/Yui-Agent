//! The control core (docs/loi-dieu-khien.md): what may be done, how it is
//! done so that doing it twice changes nothing, and what is said of it.
//! Pure: Windows is one [`World`], the made-up app of the tests another.

pub mod deed;
pub mod ledger;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod replay;

use crate::command::Button;
use crate::coords::Rect;
use ledger::{May, Ms, Scope};

/// One thing of an app, as the app describes it at one moment. None is
/// "the app does not say", never "no".
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Thing {
    pub name: String,
    pub role: i32,
    pub rect: Rect,
    /// A cell of a grid: what is typed is kept only once it is committed.
    pub cell: bool,
    /// A field of one line: what is typed into it is all of it.
    pub line: bool,
    pub secret: bool,
    pub value: Option<String>,
    pub chosen: Option<bool>,
    pub on: Option<bool>,
    pub open: Option<bool>,
    pub focused: Option<bool>,
    /// Only seen on the picture; the app does not know it.
    pub picture: bool,
}

/// The light part of the scene, read at every step.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Front {
    pub window: u64,
    pub title: String,
    /// The dialog in front: what it says and its buttons.
    pub dialog: Option<String>,
    pub focus: Option<Thing>,
    /// The cell whose text is typed but not committed yet.
    pub editing: Option<String>,
}

/// What an order points at.
#[derive(Debug, Clone, PartialEq)]
pub enum Aim {
    /// By name; the numbers only choose among things of the same name.
    Name { name: String, near: Option<(u32, u32)> },
    /// A bare place on the ruler.
    At { x: u32, y: u32 },
    /// Where the pointer is.
    Here,
}

/// Something done with the mouse or the keyboard.
#[derive(Debug, Clone, PartialEq)]
pub enum Touch<'a> {
    Click {
        on: &'a Thing,
        button: Button,
        double: bool,
    },
    Move {
        to: &'a Thing,
    },
    Drag {
        from: &'a Thing,
        to: &'a Thing,
    },
    Scroll {
        on: Option<&'a Thing>,
        notches: i32,
    },
    /// `into`: only while that thing still has the keyboard, checked by the
    /// world right before and, for text, all the way through.
    Keys {
        chord: &'a str,
        into: Option<&'a Thing>,
    },
    Text {
        text: &'a str,
        into: Option<&'a Thing>,
        /// The window it is for, when no app says what has the keyboard.
        window: Option<u64>,
    },
}

impl Touch<'_> {
    pub fn scope(&self) -> Scope {
        match self {
            Touch::Keys { .. } | Touch::Text { .. } => Scope::Keyboard,
            _ => Scope::Pointer,
        }
    }
}

/// What became of a touch.
#[derive(Debug, Clone, PartialEq)]
pub enum Sent {
    /// Windows passed on every event of it.
    Yes,
    /// Nothing was sent.
    No(String),
    /// Nothing was sent: the thing is not at that place any more.
    Moved(String),
    /// Sent, but not seen to arrive: it may have taken effect.
    Unknown,
    /// Cut off half way, after so many characters.
    Cut { typed: usize, why: String },
}

/// The computer, as the core needs it.
pub trait World {
    fn now(&self) -> Ms;
    fn rest(&mut self, ms: Ms);
    /// Whether the order being run may still touch anything.
    fn may(&mut self, scope: Scope) -> May;
    /// The first door: is this allowed at all, by the rules and the user?
    fn allowed(&mut self, on: Option<&Thing>, line: &str) -> Result<(), String>;
    fn front(&mut self) -> Front;
    /// The window in front, a dialog counting as the window it belongs to.
    /// 0: Yui's own, or the taskbar: nobody's work.
    fn place(&mut self) -> u64;
    /// Yui touched something after `since` and the user has pressed nothing
    /// after that: what changed on the screen is Yui's doing.
    fn mine(&mut self, since: Ms) -> bool;
    /// Look for a thing: the app first, the picture only for what no app
    /// names. Err says why it is not there and what is.
    fn find(&mut self, what: &Aim) -> Result<Thing, String>;
    /// Cells by their address, all of them or none.
    fn cells(&mut self, names: &[String]) -> Result<Vec<Thing>, String>;
    /// The same thing as it is now; None when it is gone.
    fn read(&mut self, t: &Thing) -> Option<Thing>;
    /// Do it. The world refuses when what is under the pointer, or has the
    /// keyboard, is not the thing meant any more, or another window came in
    /// front on the way, and asks [`World::may`]
    /// along the way of anything long.
    fn touch(&mut self, t: Touch) -> Sent;
    /// Lines that need no goal: windows, opening, saying, waiting.
    fn other(&mut self, line: &str) -> Result<String, String>;
}
