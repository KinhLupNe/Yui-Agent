//! The check after every action (design 4.6). Before acting, take a
//! fingerprint; after, look again at 50, 140, 290, 510, 850, 1350 and
//! 2100 ms. Done only when the state **changed and read the same twice in a
//! row**. Otherwise the answer is "not sure", and nothing is clicked again.

use serde::Serialize;

pub const SCHEDULE_MS: [u64; 7] = [50, 140, 290, 510, 850, 1350, 2100];

/// What is compared. Hashes keep it small; `focus_value` is the focused
/// field's value (None for a password field or when there is none).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Fingerprint {
    pub window: u64,
    pub title: u64,
    pub tree: u64,
    pub focus: u64,
    pub focus_value: Option<u64>,
}

/// Which change counts, by kind of action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// Anything changed: window, title, tree or focus (click, press, scroll, drag).
    AnyChange,
    /// The focused field's value changed (type).
    ValueChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Changed and stable.
    Confirmed,
    /// No stable change seen by the last look.
    Unsure,
}

impl Verdict {
    pub fn text(self) -> &'static str {
        match self {
            Verdict::Confirmed => "đã đổi và ổn định",
            Verdict::Unsure => "chưa chắc đã thành công",
        }
    }
}

pub struct Verifier {
    baseline: Fingerprint,
    expect: Expect,
    last: Option<Fingerprint>,
    looks: usize,
}

impl Verifier {
    pub fn new(baseline: Fingerprint, expect: Expect) -> Verifier {
        Verifier {
            baseline,
            expect,
            last: None,
            looks: 0,
        }
    }

    fn changed(&self, fp: &Fingerprint) -> bool {
        match self.expect {
            Expect::AnyChange => *fp != self.baseline,
            Expect::ValueChange => fp.focus_value != self.baseline.focus_value,
        }
    }

    /// One look. `Some` once decided; `None` means look again at the next
    /// time in [`SCHEDULE_MS`].
    pub fn observe(&mut self, fp: Fingerprint) -> Option<Verdict> {
        self.looks += 1;
        let decided = self.changed(&fp) && self.last.as_ref() == Some(&fp);
        self.last = Some(fp);
        if decided {
            Some(Verdict::Confirmed)
        } else if self.looks >= SCHEDULE_MS.len() {
            Some(Verdict::Unsure)
        } else {
            None
        }
    }
}

/// FNV-1a, stable across runs and platforms (std's hasher is not).
pub fn hash_str(s: &str) -> u64 {
    let mut h = Fnv::new();
    h.write(s.as_bytes());
    h.finish()
}

pub struct Fnv(u64);

impl Fnv {
    pub fn new() -> Fnv {
        Fnv(0xcbf29ce484222325)
    }

    pub fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= *b as u64;
            self.0 = self.0.wrapping_mul(0x100000001b3);
        }
    }

    pub fn write_i32(&mut self, v: i32) {
        self.write(&v.to_le_bytes());
    }

    pub fn finish(&self) -> u64 {
        self.0
    }
}

impl Default for Fnv {
    fn default() -> Self {
        Fnv::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(tree: u64) -> Fingerprint {
        Fingerprint {
            tree,
            ..Default::default()
        }
    }

    #[test]
    fn confirmed_after_two_equal_changed_looks() {
        let mut v = Verifier::new(fp(1), Expect::AnyChange);
        assert_eq!(v.observe(fp(1)), None);
        assert_eq!(v.observe(fp(2)), None, "changed once is not stable yet");
        assert_eq!(v.observe(fp(3)), None, "still moving");
        assert_eq!(v.observe(fp(3)), Some(Verdict::Confirmed));
    }

    #[test]
    fn unsure_when_nothing_settles() {
        let mut v = Verifier::new(fp(1), Expect::AnyChange);
        let mut out = None;
        for i in 0..SCHEDULE_MS.len() {
            assert!(out.is_none());
            out = v.observe(fp(if i % 2 == 0 { 1 } else { 2 }));
        }
        assert_eq!(out, Some(Verdict::Unsure));
        let mut v = Verifier::new(fp(1), Expect::AnyChange);
        let r: Vec<_> = (0..7).map(|_| v.observe(fp(1))).collect();
        assert_eq!(r.last().unwrap(), &Some(Verdict::Unsure));
    }

    #[test]
    fn typing_only_counts_the_field_value() {
        let base = Fingerprint {
            focus_value: Some(1),
            ..Default::default()
        };
        let mut v = Verifier::new(base.clone(), Expect::ValueChange);
        let other = Fingerprint {
            tree: 9,
            ..base.clone()
        };
        assert_eq!(v.observe(other.clone()), None);
        assert_eq!(v.observe(other), None, "tree changes do not confirm typing");
        let typed = Fingerprint {
            focus_value: Some(2),
            ..base
        };
        assert_eq!(v.observe(typed.clone()), None);
        assert_eq!(v.observe(typed), Some(Verdict::Confirmed));
    }

    #[test]
    fn schedule_is_increasing() {
        assert!(SCHEDULE_MS.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(hash_str("a"), hash_str("a"));
        assert_ne!(hash_str("a"), hash_str("b"));
        assert_eq!(hash_str(""), 0xcbf29ce484222325);
    }
}
