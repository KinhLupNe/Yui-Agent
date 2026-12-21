//! Key names for `press`, as Windows virtual-key codes. The codes are fixed
//! by Windows, so they live here and are tested on any OS. Punctuation keys
//! are the US layout's OEM keys.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Modifier {
    Ctrl,
    Shift,
    Alt,
    Win,
}

impl Modifier {
    pub fn vk(self) -> u16 {
        match self {
            Modifier::Ctrl => 0x11,  // VK_CONTROL
            Modifier::Shift => 0x10, // VK_SHIFT
            Modifier::Alt => 0x12,   // VK_MENU
            Modifier::Win => 0x5B,   // VK_LWIN
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Modifier::Ctrl => "Ctrl",
            Modifier::Shift => "Shift",
            Modifier::Alt => "Alt",
            Modifier::Win => "Win",
        }
    }

    fn parse(s: &str) -> Option<Modifier> {
        Some(match s.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Modifier::Ctrl,
            "shift" => Modifier::Shift,
            "alt" => Modifier::Alt,
            "win" | "windows" | "meta" | "super" => Modifier::Win,
            _ => return None,
        })
    }
}

/// Every virtual key a user holding it would change what Yui sends.
/// Left, right and generic codes.
pub const MODIFIER_VKS: [u16; 9] = [0x10, 0x11, 0x12, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3];

/// A non-modifier key: its display name and virtual-key code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub name: &'static str,
    pub vk: u16,
}

/// Named keys. Letters, digits and F1..F24 are handled in [`key`].
const NAMED: &[(&str, &[&str], u16)] = &[
    ("Enter", &["enter", "return"], 0x0D),
    ("Tab", &["tab"], 0x09),
    ("Esc", &["esc", "escape"], 0x1B),
    ("Backspace", &["backspace", "back"], 0x08),
    ("Delete", &["delete", "del"], 0x2E),
    ("Insert", &["insert", "ins"], 0x2D),
    ("Home", &["home"], 0x24),
    ("End", &["end"], 0x23),
    ("PageUp", &["pageup", "pgup"], 0x21),
    ("PageDown", &["pagedown", "pgdn"], 0x22),
    ("Left", &["left"], 0x25),
    ("Up", &["up"], 0x26),
    ("Right", &["right"], 0x27),
    ("Down", &["down"], 0x28),
    ("Space", &["space"], 0x20),
    ("PrintScreen", &["printscreen", "prtsc"], 0x2C),
    ("Apps", &["apps", "menu", "contextmenu"], 0x5D),
    ("VolumeMute", &["volumemute", "mute"], 0xAD),
    ("VolumeDown", &["volumedown"], 0xAE),
    ("VolumeUp", &["volumeup"], 0xAF),
    ("MediaNext", &["medianext"], 0xB0),
    ("MediaPrev", &["mediaprev"], 0xB1),
    ("MediaPlayPause", &["mediaplaypause", "playpause"], 0xB3),
    ("Plus", &["plus", "="], 0xBB),
    ("Minus", &["minus", "-"], 0xBD),
    ("Comma", &["comma", ","], 0xBC),
    ("Period", &["period", "."], 0xBE),
    ("Slash", &["slash", "/"], 0xBF),
    ("Semicolon", &["semicolon", ";"], 0xBA),
    ("Quote", &["quote", "'"], 0xDE),
    ("BracketLeft", &["bracketleft", "["], 0xDB),
    ("BracketRight", &["bracketright", "]"], 0xDD),
    ("Backslash", &["backslash", "\\"], 0xDC),
    ("Backquote", &["backquote", "`"], 0xC0),
];

const LETTERS: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W",
    "X", "Y", "Z",
];
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
const FKEYS: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15", "F16", "F17",
    "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

/// A key by name, case-insensitive.
pub fn key(s: &str) -> Option<Key> {
    let lower = s.to_ascii_lowercase();
    if lower.len() == 1 {
        let c = lower.as_bytes()[0];
        if c.is_ascii_lowercase() {
            let i = (c - b'a') as usize;
            return Some(Key {
                name: LETTERS[i],
                vk: 0x41 + i as u16,
            });
        }
        if c.is_ascii_digit() {
            let i = (c - b'0') as usize;
            return Some(Key {
                name: DIGITS[i],
                vk: 0x30 + i as u16,
            });
        }
    }
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<usize>().ok())
        && (1..=24).contains(&n)
    {
        return Some(Key {
            name: FKEYS[n - 1],
            vk: 0x70 + (n - 1) as u16,
        });
    }
    NAMED
        .iter()
        .find(|(_, aliases, _)| aliases.contains(&lower.as_str()))
        .map(|&(name, _, vk)| Key { name, vk })
}

/// Keys Windows wants flagged KEYEVENTF_EXTENDEDKEY when injected.
pub fn is_extended(vk: u16) -> bool {
    matches!(
        vk,
        0x21..=0x28 // PageUp, PageDown, End, Home, arrows
            | 0x2C | 0x2D | 0x2E // PrintScreen, Insert, Delete
            | 0x5B | 0x5C | 0x5D // Win keys, Apps
            | 0xA3 | 0xA5 // right Ctrl, right Alt
            | 0x6F | 0x90 // numpad divide, NumLock
    )
}

/// A key combination: modifiers (sorted, no repeats) and at most one key.
/// A chord of modifiers only (`press Win`) has no key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub mods: Vec<Modifier>,
    pub key: Option<Key>,
}

impl Chord {
    /// Virtual keys in press order (modifiers first). Released in reverse.
    pub fn vks(&self) -> Vec<u16> {
        let mut v: Vec<u16> = self.mods.iter().map(|m| m.vk()).collect();
        if let Some(k) = self.key {
            v.push(k.vk);
        }
        v
    }

    pub fn has(&self, m: Modifier) -> bool {
        self.mods.contains(&m)
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<&str> = self.mods.iter().map(|m| m.name()).collect();
        if let Some(k) = self.key {
            parts.push(k.name);
        }
        f.write_str(&parts.join("+"))
    }
}

/// Parse `Ctrl+Shift+T`, `Enter`, `Alt+F4`, `Win`.
pub fn parse_chord(s: &str) -> Result<Chord, String> {
    if s.is_empty() {
        return Err("thiếu tên phím".into());
    }
    let parts: Vec<&str> = s.split('+').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return Err(format!("tổ hợp phím sai: \"{s}\" (phím + viết là Plus)"));
    }
    let mut mods = Vec::new();
    let mut key_part = None;
    for (i, p) in parts.iter().enumerate() {
        if let Some(m) = Modifier::parse(p) {
            if mods.contains(&m) {
                return Err(format!("phím {} lặp lại", m.name()));
            }
            mods.push(m);
        } else if i == parts.len() - 1 {
            key_part = Some(key(p).ok_or_else(|| format!("không biết phím \"{p}\""))?);
        } else {
            return Err(format!("\"{p}\" không phải Ctrl, Shift, Alt hay Win"));
        }
    }
    mods.sort();
    let chord = Chord { mods, key: key_part };
    if let Some(why) = reserved(&chord) {
        return Err(why.into());
    }
    Ok(chord)
}

/// Chords Yui must never press. Yui's own summon hotkey goes here once it is
/// chosen (phase 2), so the model cannot call Yui up again.
pub fn reserved(c: &Chord) -> Option<&'static str> {
    let k = c.key.map(|k| k.vk);
    if c.has(Modifier::Win) && k == Some(0x4C) {
        return Some("không được bấm Win+L (khóa máy)");
    }
    if c.has(Modifier::Ctrl) && c.has(Modifier::Alt) && k == Some(0x2E) {
        return Some("không được bấm Ctrl+Alt+Delete");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_parse_in_any_case_and_order() {
        let c = parse_chord("shift+ctrl+t").unwrap();
        assert_eq!(c.mods, vec![Modifier::Ctrl, Modifier::Shift]);
        assert_eq!(c.key.unwrap().vk, 0x54);
        assert_eq!(c.to_string(), "Ctrl+Shift+T");
        assert_eq!(c.vks(), vec![0x11, 0x10, 0x54]);
        assert_eq!(parse_chord("Enter").unwrap().key.unwrap().vk, 0x0D);
        assert_eq!(parse_chord("Alt+F4").unwrap().key.unwrap().vk, 0x73);
        assert_eq!(parse_chord("F24").unwrap().key.unwrap().vk, 0x87);
        assert_eq!(parse_chord("ctrl+plus").unwrap().key.unwrap().vk, 0xBB);
        assert_eq!(parse_chord("Ctrl+/").unwrap().key.unwrap().vk, 0xBF);
        let w = parse_chord("Win").unwrap();
        assert!(w.key.is_none() && w.has(Modifier::Win));
    }

    #[test]
    fn bad_chords_are_refused() {
        assert!(parse_chord("").is_err());
        assert!(parse_chord("Ctrl+").is_err());
        assert!(parse_chord("Ctrl++").is_err());
        assert!(parse_chord("Ctrl+Ctrl+A").is_err());
        assert!(parse_chord("A+Ctrl").is_err());
        assert!(parse_chord("Ctrl+Foo").is_err());
        assert!(parse_chord("F25").is_err());
        assert!(parse_chord("Win+L").is_err());
        assert!(parse_chord("Ctrl+Alt+Del").is_err());
    }

    #[test]
    fn extended_keys() {
        assert!(is_extended(key("Left").unwrap().vk));
        assert!(is_extended(key("Delete").unwrap().vk));
        assert!(!is_extended(key("A").unwrap().vk));
        assert!(!is_extended(key("Enter").unwrap().vk));
    }
}
