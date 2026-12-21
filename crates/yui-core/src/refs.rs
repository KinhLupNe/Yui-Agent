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
const KIND_WORDS: [&str; 22] = [
    "nút", "ô", "button", "the", "a", "của", "trên", "menu", "mục", "tab", "link", "liên", "kết", "chữ", "cái", "biểu",
    "tượng", "icon", "field", "box", "thanh", "trong",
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
        let have = words(name);
        if have.is_empty() {
            continue;
        }
        let role_w = words(role);
        let hit = want.iter().filter(|w| have.contains(w) || role_w.contains(w)).count();
        if hit < want.len() {
            continue;
        }
        // Prefer the name that says the least besides the description.
        let extra = have.iter().filter(|w| !want.contains(w)).count();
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
