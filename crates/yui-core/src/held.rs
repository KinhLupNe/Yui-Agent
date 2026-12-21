//! What Yui holds down right now: keys and mouse buttons. The single
//! clean-up function (`yui-win`'s `cleanup`) lets all of it go, in reverse
//! order, on every error, interruption, timeout and panic.

use crate::command::Button;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Held {
    keys: Vec<u16>,
    buttons: Vec<Button>,
    /// Where the pointer was when a button went down, and whether it moved
    /// since (a drag in progress).
    pub drag_from: Option<(i32, i32)>,
    pub dragged: bool,
}

/// One release to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    Key(u16),
    Button(Button),
    /// Esc before a held button goes up mid-drag, so most apps cancel the
    /// drop instead of dropping where the user's hand happens to be.
    CancelDrag,
}

impl Held {
    pub const fn new() -> Held {
        Held {
            keys: Vec::new(),
            buttons: Vec::new(),
            drag_from: None,
            dragged: false,
        }
    }

    pub fn key_down(&mut self, vk: u16) {
        if !self.keys.contains(&vk) {
            self.keys.push(vk);
        }
    }

    pub fn key_up(&mut self, vk: u16) {
        self.keys.retain(|k| *k != vk);
    }

    pub fn button_down(&mut self, b: Button, at: (i32, i32)) {
        if !self.buttons.contains(&b) {
            self.buttons.push(b);
        }
        self.drag_from.get_or_insert(at);
    }

    pub fn button_up(&mut self, b: Button) {
        self.buttons.retain(|x| *x != b);
        if self.buttons.is_empty() {
            self.drag_from = None;
            self.dragged = false;
        }
    }

    pub fn moved_to(&mut self, at: (i32, i32)) {
        if let Some(from) = self.drag_from
            && from != at
        {
            self.dragged = true;
        }
    }

    pub fn keys(&self) -> &[u16] {
        &self.keys
    }

    pub fn buttons(&self) -> &[Button] {
        &self.buttons
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.buttons.is_empty()
    }

    /// Everything to let go, in order. `interrupted` is true when the user
    /// took over (then a drag in progress is cancelled first).
    pub fn release_plan(&self, interrupted: bool) -> Vec<Release> {
        let mut out = Vec::new();
        if interrupted && self.dragged && !self.buttons.is_empty() {
            out.push(Release::CancelDrag);
        }
        out.extend(self.buttons.iter().rev().map(|b| Release::Button(*b)));
        out.extend(self.keys.iter().rev().map(|k| Release::Key(*k)));
        out
    }

    pub fn clear(&mut self) {
        *self = Held::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_everything_in_reverse() {
        let mut h = Held::default();
        h.key_down(0x11);
        h.key_down(0x10);
        h.key_down(0x11);
        h.button_down(Button::Left, (5, 5));
        assert_eq!(
            h.release_plan(false),
            vec![Release::Button(Button::Left), Release::Key(0x10), Release::Key(0x11)]
        );
        h.key_up(0x10);
        assert_eq!(h.keys(), &[0x11]);
        h.clear();
        assert!(h.is_empty() && h.release_plan(true).is_empty());
    }

    #[test]
    fn an_interrupted_drag_is_cancelled_before_the_button_goes_up() {
        let mut h = Held::default();
        h.button_down(Button::Left, (5, 5));
        h.moved_to((5, 5));
        assert_eq!(h.release_plan(true), vec![Release::Button(Button::Left)], "no drag yet");
        h.moved_to((50, 5));
        assert_eq!(
            h.release_plan(true),
            vec![Release::CancelDrag, Release::Button(Button::Left)]
        );
        assert_eq!(h.release_plan(false), vec![Release::Button(Button::Left)]);
        h.button_up(Button::Left);
        assert!(h.drag_from.is_none() && !h.dragged);
    }
}
