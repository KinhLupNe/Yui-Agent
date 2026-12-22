//! Targets the Live model writes (design 8.3): it never writes pixel
//! coordinates, only `#N`, `@"a short description"` or `@"t1"` (an id
//! from `find`). Yui turns each `@"..."` into `#N` when one row of the
//! table fits the description, else into a point found on the screen
//! image, in the form the command needs.

/// One `@"..."` in a line: byte range of the whole token and its text.
#[derive(Debug, Clone, PartialEq)]
pub struct Ref {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

/// The `@"..."` tokens of a line (outside other quoted text).
pub fn refs(line: &str) -> Vec<Ref> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut in_quote = false;
    while i < b.len() {
        match b[i] {
            b'\\' if in_quote => i += 1,
            b'"' => in_quote = !in_quote,
            b'@' if !in_quote && b.get(i + 1) == Some(&b'"') => {
                let start = i;
                let mut j = i + 2;
                let mut text = String::new();
                let mut closed = false;
                while j < b.len() {
                    if b[j] == b'\\' && j + 1 < b.len() {
                        j += 1;
                    } else if b[j] == b'"' {
                        closed = true;
                        break;
                    }
                    j += 1;
                }
                if closed {
                    text.push_str(&line[i + 2..j]);
                    out.push(Ref {
                        start,
                        end: j + 1,
                        text: text.replace("\\\"", "\""),
                    });
                    i = j + 1;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// Words that say what kind of control, not which one.
const KIND_WORDS: [&str; 26] = [
    "nút", "ô", "button", "the", "a", "của", "trên", "menu", "mục", "tab", "link", "liên", "kết", "chữ", "cái", "biểu",
    "tượng", "icon", "field", "box", "thanh", "trong", "app", "ứng", "dụng", "phần",
];

/// Roles that hold other controls (a window, its title, a pane). A word
/// match on one of them is how "app Claude" became the whole window: like
/// Freefall's resolver, only controls a person would point at are matched.
pub const CONTAINER_ROLES: [&str; 15] = [
    "window",
    "pane",
    "titlebar",
    "group",
    "document",
    "tabs",
    "list",
    "tree",
    "toolbar",
    "menubar",
    "statusbar",
    "table",
    "grid",
    "scrollbar",
    "separator",
];

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// The table row a description names: every meaningful word of the
/// description is in the row's name (or role), and only one row fits best.
/// Rows are (id, role, name).
pub fn match_row(desc: &str, rows: &[(u32, &str, &str)]) -> Option<u32> {
    // Words as written first; then words that sound alike, because speech
    // gets names wrong ("cloud" for "Claude").
    pick_row(desc, rows, |a, b| a == b).or_else(|| pick_row(desc, rows, sounds_like))
}

/// The consonants of a word after its first letter, doubled ones once:
/// "claude" and "cloud" both give "cld".
fn skeleton(w: &str) -> String {
    let mut out = String::new();
    for (i, c) in w.chars().enumerate() {
        let vowel = "aeiouyàáảãạăằắẳẵặâầấẩẫậèéẻẽẹêềếểễệìíỉĩịòóỏõọôồốổỗộơờớởỡợùúủũụưừứửữựỳýỷỹỵ".contains(c);
        if (i == 0 || !vowel) && !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// Edits (insert, delete, change) from one word to the other.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cur = row[j];
            row[j] = (prev + usize::from(a[i - 1] != b[j - 1]))
                .min(row[j] + 1)
                .min(row[j - 1] + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

/// Two words that a listener could take for each other. Short words must
/// be written the same.
fn sounds_like(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (la, lb) = (a.chars().count(), b.chars().count());
    if la < 4 || lb < 4 || a.chars().next() != b.chars().next() {
        return false;
    }
    let sa = skeleton(a);
    (sa.chars().count() >= 3 && sa == skeleton(b)) || distance(a, b) <= 1
}

fn pick_row(desc: &str, rows: &[(u32, &str, &str)], same: impl Fn(&str, &str) -> bool) -> Option<u32> {
    let want: Vec<String> = words(desc)
        .into_iter()
        .filter(|w| !KIND_WORDS.contains(&w.as_str()))
        .collect();
    if want.is_empty() {
        return None;
    }
    let mut best: Option<(u32, f32, usize)> = None;
    let mut tie = false;
    for &(id, role, name) in rows {
        if CONTAINER_ROLES.contains(&role) {
            continue;
        }
        let have = words(name);
        if have.is_empty() {
            continue;
        }
        let role_w = words(role);
        let has = |list: &[String], w: &str| list.iter().any(|h| same(w, h));
        let hit = want.iter().filter(|w| has(&have, w) || has(&role_w, w)).count();
        if hit < want.len() {
            continue;
        }
        // Prefer the name that says the least besides the description.
        let extra = have.iter().filter(|h| !want.iter().any(|w| same(w, h))).count();
        let score = 1.0 / (1.0 + extra as f32);
        match best {
            Some((_, s, _)) if (score - s).abs() < 1e-6 => tie = true,
            Some((_, s, _)) if score < s => {}
            _ => {
                best = Some((id, score, extra));
                tie = false;
            }
        }
    }
    if tie { None } else { best.map(|b| b.0) }
}

/// The text that replaces `@"..."` when the place was found as a point on
/// the screen image, for the line's command.
pub fn point_for(verb: &str, x: u32, y: u32) -> String {
    match verb {
        "step" | "label" | "card" | "text" => format!("{x} {y}"),
        "box" => format!("{} {} 120 44", x.saturating_sub(60), y.saturating_sub(22)),
        _ => format!("{x},{y}"),
    }
}

/// `click @"nút Mở" 512,300`: the line without the numbers after its one
/// name, and the numbers, which only say which of several things with that
/// name is meant. A drag keeps them: there they are where to let go.
pub fn hint(line: &str) -> (String, Option<(f64, f64)>) {
    let same = || (line.to_string(), None);
    let verb = line.split_whitespace().next().unwrap_or("").to_lowercase();
    let rs = refs(line);
    let [r] = &rs[..] else { return same() };
    if !matches!(verb.as_str(), "click" | "move" | "type" | "fill" | "set" | "scroll") {
        return same();
    }
    let after = line[r.end..].trim_start();
    let word = after.split_whitespace().next().unwrap_or("");
    let Some((x, y)) = word.split_once(',') else {
        return same();
    };
    if word.starts_with(['+', '-', '"']) {
        return same();
    }
    match (x.parse::<f64>(), y.parse::<f64>()) {
        (Ok(x), Ok(y)) => {
            let rest = after[word.len()..].trim_start();
            let l = format!("{} {rest}", &line[..r.end]);
            (l.trim_end().to_string(), Some((x, y)))
        }
        _ => same(),
    }
}

/// Replace the refs of a line (each with its resolved text).
pub fn substitute(line: &str, refs: &[Ref], with: &[String]) -> String {
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    for (r, w) in refs.iter().zip(with) {
        out.push_str(&line[at..r.start]);
        out.push_str(w);
        at = r.end;
    }
    out.push_str(&line[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_after_a_name_only_choose_among_equals() {
        let h = |l: &str| hint(l);
        assert_eq!(
            h("click @\"nút Mở\" 512,300 right"),
            ("click @\"nút Mở\" right".into(), Some((512.0, 300.0)))
        );
        assert_eq!(
            h("type @\"ô Tên\" 10,20 \"a, b\""),
            ("type @\"ô Tên\" \"a, b\"".into(), Some((10.0, 20.0)))
        );
        for l in [
            "click @\"nút Mở\" double",
            "drag @\"a\" 5,6",
            "scroll @\"a\" -3",
            "click 5,6",
            "type @\"a\" \"1,2\"",
        ] {
            assert_eq!(h(l), (l.to_string(), None));
        }
    }

    #[test]
    fn misheard_names_still_match() {
        let rows = [(1, "button", "Claude"), (2, "button", "Chrome"), (3, "tab", "Cài đặt")];
        assert_eq!(match_row("cloud", &rows), Some(1));
        assert_eq!(match_row("nút cloud", &rows), Some(1));
        assert_eq!(match_row("chrome", &rows), Some(2));
        // Short words are not guessed.
        assert_eq!(match_row("tab", &[(1, "x", "tap"), (2, "x", "tip")]), None);
        assert!(!sounds_like("chrome", "claude"));
        assert_eq!(skeleton("claude"), "cld");
        // The window itself is never the match for "app Claude".
        let win = [(1, "window", "Yui Agent — Claude"), (2, "titlebar", "Claude")];
        assert_eq!(match_row("app Claude", &win), None);
    }

    #[test]
    fn finds_refs_outside_quotes() {
        let r = refs(r#"type @"ô tìm kiếm" "gõ @"không phải" nhé""#);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].text, "ô tìm kiếm");
        let r = refs(r#"drag @"tệp A" @"thư mục \"B\"""#);
        assert_eq!(r.len(), 2);
        assert_eq!(r[1].text, "thư mục \"B\"");
        assert!(refs("erase @3").is_empty());
        let line = r#"click @"nút Lưu" double"#;
        let r = refs(line);
        assert_eq!(substitute(line, &r, &["#12".into()]), "click #12 double");
    }

    #[test]
    fn matches_rows() {
        let rows = [
            (1, "button", "Lưu"),
            (2, "button", "Lưu thành..."),
            (3, "edit", "Tìm kiếm"),
            (4, "button", "Hủy"),
        ];
        assert_eq!(match_row("nút Lưu", &rows), Some(1));
        assert_eq!(match_row("ô tìm kiếm", &rows), Some(3));
        assert_eq!(match_row("nút Gửi", &rows), None);
        assert_eq!(match_row("nút", &rows), None);
        let twins = [(1, "button", "OK"), (2, "button", "OK")];
        assert_eq!(match_row("nút OK", &twins), None);
    }

    #[test]
    fn points_by_verb() {
        assert_eq!(point_for("click", 10, 20), "10,20");
        assert_eq!(point_for("step", 10, 20), "10 20");
        assert_eq!(point_for("box", 100, 50), "40 28 120 44");
    }
}
