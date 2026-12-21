//! How text is typed (design 6.2). Each character goes out as its own
//! `SendInput` call of KEYEVENTF_UNICODE records (a surrogate pair stays in
//! one call), so Vietnamese with diacritics arrives exactly whatever the IME
//! (Unikey, EVKey) is doing. Pacing comes from Freefall's measurements on
//! Windows 11 Notepad: one burst dropped and repeated characters, one
//! character per call with about 15 ms between was exact in 30 of 30 runs.
//!
//! On top of that: a slightly longer pause at word boundaries, a longer gap
//! when the target window answers slowly, and a focus check every
//! [`CHECK_EVERY`] characters.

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

pub fn method(chars: usize, settable: bool) -> Method {
    if settable {
        Method::SetValue
    } else if chars > PASTE_ABOVE_CHARS {
        Method::Paste
    } else {
        Method::Keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(method(10, true), Method::SetValue);
        assert_eq!(method(10, false), Method::Keys);
        assert_eq!(method(PASTE_ABOVE_CHARS + 1, false), Method::Paste);
    }
}
