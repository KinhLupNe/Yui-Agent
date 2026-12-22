//! How text is typed (design 6.2). Each character goes out as its own
//! `SendInput` call of KEYEVENTF_UNICODE records (a surrogate pair stays in
//! one call). Pacing comes from Freefall's measurements on
//! Windows 11 Notepad: one burst dropped and repeated characters, one
//! character per call with about 15 ms between was exact in 30 of 30 runs.
//!
//! On top of that: a slightly longer pause at word boundaries, a longer gap
//! when the target window answers slowly, and a focus check every
//! [`CHECK_EVERY`] characters.
//!
//! A Vietnamese IME (UniKey, EVKey, OpenKey) running in the background
//! rewrites KEYEVENTF_UNICODE characters that follow a letter: on a real
//! machine with UniKey on, "gõ" arrived as "go", a space vanished and an
//! emoji lost half its surrogate pair, with plain SendInput as well as with
//! Yui. So non-ASCII text goes through the clipboard while such an IME runs,
//! and every typed line is checked against the text expected ([`landed`]).

/// The pause between characters.
pub const BASE_GAP_MS: u64 = 15;
/// Extra pause after a space or punctuation.
pub const WORD_GAP_MS: u64 = 10;
/// The longest pause pacing ever picks.
pub const MAX_GAP_MS: u64 = 80;
/// Check focus and the target field after this many characters.
pub const CHECK_EVERY: usize = 16;
/// Longer text goes through the clipboard (and the clipboard is restored).
pub const PASTE_ABOVE_CHARS: usize = 300;

/// One character to send: its UTF-16 units (1, or 2 for a surrogate pair).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub units: Vec<u16>,
    /// Pause before this character (0 for the first).
    pub gap_ms: u64,
    /// Check focus before this character.
    pub check: bool,
}

fn word_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | ')' | '"')
}

/// The steps for `text`, with the base gap. A tab is typed as a Unicode tab
/// unit like any other character.
pub fn plan(text: &str) -> Vec<Step> {
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    let mut buf = [0u16; 2];
    for (i, c) in text.chars().enumerate() {
        let gap_ms = match prev {
            None => 0,
            Some(p) if word_end(p) => BASE_GAP_MS + WORD_GAP_MS,
            Some(_) => BASE_GAP_MS,
        };
        out.push(Step {
            units: c.encode_utf16(&mut buf).to_vec(),
            gap_ms,
            check: i > 0 && i % CHECK_EVERY == 0,
        });
        prev = Some(c);
    }
    out
}

/// The gap once the target window's response time is known: a window that
/// takes `latency_ms` to answer a no-op message gets that much more time.
pub fn paced_gap(gap_ms: u64, latency_ms: u64) -> u64 {
    if gap_ms == 0 {
        return 0;
    }
    let extra = latency_ms.saturating_sub(5);
    (gap_ms + extra).min(MAX_GAP_MS)
}

/// How a `type` line is carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// `#N` with a writable, non-password ValuePattern: set the value.
    SetValue,
    /// Long text: through the clipboard, then the clipboard is restored.
    Paste,
    /// Character by character.
    Keys,
}

/// How to type `text`. `settable`: the target field takes SetValue.
/// `ime`: a Vietnamese IME is running (it would rewrite non-ASCII keys).
pub fn method(text: &str, settable: bool, ime: bool) -> Method {
    if settable {
        Method::SetValue
    } else if text.chars().count() > PASTE_ABOVE_CHARS || (ime && !text.is_ascii()) {
        Method::Paste
    } else {
        Method::Keys
    }
}

/// Executables of Vietnamese IMEs that rewrite injected keys.
pub const VIETNAMESE_IMES: [&str; 8] = [
    "unikeynt.exe",
    "unikey.exe",
    "evkey64.exe",
    "evkey32.exe",
    "evkey.exe",
    "openkey64.exe",
    "openkey.exe",
    "gotiengviet.exe",
];

pub fn is_vietnamese_ime(exe: &str) -> bool {
    VIETNAMESE_IMES.contains(&exe.to_ascii_lowercase().as_str())
}

/// Does a field or a cell hold what was typed? What an app makes of it
/// counts as the same: "20000" shown as "20,000 ₫", a formula as its result.
pub fn holds(value: &str, typed: &str) -> bool {
    let (v, t) = (value.trim(), typed.trim());
    if v == t || t.starts_with('=') && !v.is_empty() {
        return true;
    }
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let number = |s: &str| !digits(s).is_empty() && s.chars().all(|c| c.is_ascii_digit() || " .,-+%$₫đ€()".contains(c));
    number(t) && number(v) && digits(v) == digits(t)
}

/// Did `text` arrive whole? Compares the field before and after typing:
/// the text must appear more times after than before. `None` when the
/// field cannot be read (then only the generic change check applies).
pub fn landed(before: Option<&str>, after: Option<&str>, text: &str) -> Option<bool> {
    let after = after?;
    let before_n = before.map_or(0, |b| b.matches(text).count());
    Some(after.matches(text).count() > before_n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_holds_what_the_app_made_of_it() {
        for (v, t) in [
            ("100", "100"),
            ("20,000", "20000"),
            ("20.000 ₫", "20000"),
            ("3", "=1+2"),
            (" Táo ", "Táo"),
        ] {
            assert!(holds(v, t), "{v} {t}");
        }
        for (v, t) in [
            ("100100", "100"),
            ("", "100"),
            ("Tao", "Táo"),
            ("Táo đỏ", "Táo"),
            ("", "=1+2"),
            ("12", "Táo"),
        ] {
            assert!(!holds(v, t), "{v} {t}");
        }
    }

    #[test]
    fn vietnamese_and_surrogates_stay_whole() {
        let s = plan("Xin chào 😀 Hà Nội");
        let text: String = s.iter().map(|st| String::from_utf16(&st.units).unwrap()).collect();
        assert_eq!(text, "Xin chào 😀 Hà Nội");
        let emoji = s.iter().find(|st| st.units.len() == 2).unwrap();
        assert_eq!(emoji.units, vec![0xD83D, 0xDE00]);
        assert_eq!(s.len(), "Xin chào 😀 Hà Nội".chars().count());
        // Precomposed and combining forms are sent as given.
        assert_eq!(plan("a\u{0301}").len(), 2);
        assert_eq!(plan("á")[0].units, vec![0x00E1]);
    }

    #[test]
    fn pauses_and_checks() {
        let s = plan("ab cd");
        assert_eq!(s.iter().map(|x| x.gap_ms).collect::<Vec<_>>(), vec![0, 15, 15, 25, 15]);
        let long = plan(&"x".repeat(40));
        let checks: Vec<usize> = long
            .iter()
            .enumerate()
            .filter(|(_, s)| s.check)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(checks, vec![16, 32]);
    }

    #[test]
    fn pacing_slows_down_for_slow_windows() {
        assert_eq!(paced_gap(15, 0), 15);
        assert_eq!(paced_gap(15, 25), 35);
        assert_eq!(paced_gap(15, 1000), MAX_GAP_MS);
        assert_eq!(paced_gap(0, 1000), 0);
    }

    #[test]
    fn methods() {
        assert_eq!(method("gõ", true, true), Method::SetValue);
        assert_eq!(method("gõ", false, false), Method::Keys);
        assert_eq!(method("gõ", false, true), Method::Paste, "an IME would rewrite it");
        assert_eq!(method("go", false, true), Method::Keys, "ASCII is safe");
        assert_eq!(method(&"x".repeat(PASTE_ABOVE_CHARS + 1), false, false), Method::Paste);
    }

    #[test]
    fn landed_checks_the_text_arrived_whole() {
        assert_eq!(landed(Some("ab"), Some("ab Xin chào"), "Xin chào"), Some(true));
        assert_eq!(landed(Some(""), Some("Xin chao"), "Xin chào"), Some(false));
        assert_eq!(landed(Some(""), Some("go x"), "gõ 🎉"), Some(false));
        assert_eq!(landed(None, None, "x"), None, "unreadable field: unknown");
        // The text was already there and nothing new arrived.
        assert_eq!(landed(Some("abc"), Some("abc"), "abc"), Some(false));
        assert_eq!(landed(Some("abc"), Some("abcabc"), "abc"), Some(true));
    }

    #[test]
    fn ime_names() {
        assert!(is_vietnamese_ime("UniKeyNT.exe"));
        assert!(is_vietnamese_ime("EVKey64.exe"));
        assert!(!is_vietnamese_ime("notepad.exe"));
    }
}
