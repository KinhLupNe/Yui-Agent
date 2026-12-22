//! Harmless ways a model writes a line, put right before it is read:
//! `click 58, 260`, `click (58,260)`, `open excel`, `double click @"x"`.
//! Nothing here guesses at a meaning; what is still wrong is told.

/// Words before `word` in a line, outside quotes.
fn rest_after<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    let head = line.get(..word.len())?;
    let rest = &line[word.len()..];
    (head.eq_ignore_ascii_case(word) && rest.chars().next().is_none_or(|c| c.is_whitespace() || c == '@'))
        .then(|| rest.trim_start())
}

/// Spaces around the comma of `X , Y` go, brackets and `x=` around numbers
/// too. Only outside quotes.
fn numbers(part: &str) -> String {
    let mut c: Vec<char> = part.chars().collect();
    // `x=58, y=260`
    while let Some(i) = (0..c.len().saturating_sub(1))
        .find(|&i| matches!(c[i], 'x' | 'y' | 'X' | 'Y') && c[i + 1] == '=' && (i == 0 || !c[i - 1].is_alphanumeric()))
    {
        c.drain(i..i + 2);
    }
    let mut out = String::with_capacity(part.len());
    let digit = |c: Option<&char>| c.is_some_and(|c| c.is_ascii_digit());
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '(' | ')' | '[' | ']' => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            ' ' | ',' => {
                let from = i;
                while i < c.len() && matches!(c[i], ' ' | ',') {
                    i += 1;
                }
                let gap = &c[from..i];
                let commas = gap.iter().filter(|c| **c == ',').count();
                let next = c.get(i);
                let signed = matches!(next, Some('+' | '-')) && digit(c.get(i + 1));
                let between = from > 0 && digit(c.get(from - 1)) && (digit(next) || signed);
                if commas == 1 && between {
                    out.push(',');
                } else if commas > 0 && !between {
                    // A comma after a name: `drag @"a", @"b"`.
                    out.push(' ');
                } else if commas > 0 || !out.ends_with(' ') {
                    out.extend(gap);
                }
                continue;
            }
            o => out.push(o),
        }
        i += 1;
    }
    out
}

/// One line of the model, ready to be read. Err: it holds something that is
/// not a command at all.
pub fn tidy(line: &str) -> Result<String, String> {
    if line.contains("<ctrl") || line.contains("```") {
        return Err("dòng này lẫn chữ không phải lệnh; gọi lại chỉ với các dòng lệnh".into());
    }
    let mut l = line.trim().trim_matches('`').trim();
    // "1. click ...", "- click ...".
    let numbered = l.trim_start_matches(|c: char| c.is_ascii_digit());
    if numbered.len() < l.len()
        && let Some(r) = numbered.strip_prefix(['.', ')'])
    {
        l = r.trim_start();
    }
    if let Some(r) = l.strip_prefix("- ") {
        l = r.trim_start();
    }
    // "double click T" -> "click T double".
    for (say, how) in [
        ("double click", "double"),
        ("doubleclick", "double"),
        ("double-click", "double"),
        ("right click", "right"),
        ("rightclick", "right"),
        ("right-click", "right"),
    ] {
        if let Some(r) = rest_after(l, say) {
            return tidy(&format!("click {r} {how}"));
        }
    }
    // Text without its quotes: the whole rest of the line is the text.
    if !l.contains('"') {
        for verb in ["open", "type", "say", "confirm"] {
            if let Some(r) = rest_after(l, verb)
                && !r.is_empty()
                && !r.starts_with(['#', '@', '\''])
            {
                return Ok(format!("{verb} \"{}\"", r.replace('\\', "\\\\")));
            }
        }
        if let Some(r) = rest_after(l, "window")
            && let Some((name, place)) = r.rsplit_once(' ')
            && crate::place::parse(&[place]).is_ok()
            && crate::place::parse(&r.split(' ').collect::<Vec<_>>()).is_err()
        {
            return Ok(format!("window \"{}\" {place}", name.trim()));
        }
    }
    if let Some(r) = rest_after(l, "press")
        && r.contains('+')
        && !r.contains('"')
    {
        return Ok(format!("press {}", r.split_whitespace().collect::<String>()));
    }
    // Numbers, outside quoted text.
    let mut out = String::with_capacity(l.len());
    let (mut quoted, mut escaped) = (false, false);
    let mut plain = String::new();
    for c in l.chars() {
        if quoted {
            out.push(c);
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => quoted = false,
                _ => {}
            }
        } else if c == '"' {
            out.push_str(&numbers(&plain));
            plain.clear();
            out.push(c);
            quoted = true;
        } else {
            plain.push(c);
        }
    }
    out.push_str(&numbers(&plain));
    Ok(out.trim().to_string())
}

/// Whether some line of an act points or types without saying at what: with
/// bare numbers, or into whatever has the focus. Such a line is only good
/// for the picture it was written from.
pub fn blind(lines: &str) -> bool {
    lines.lines().any(|l| {
        let verb = l.split_whitespace().next().unwrap_or("").to_lowercase();
        matches!(
            verb.as_str(),
            "click" | "double" | "right" | "move" | "drag" | "scroll" | "press" | "type" | "fill" | "down" | "up"
        ) && !l.contains("@\"")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harmless_ways_to_write_are_read() {
        for (said, meant) in [
            ("click 58, 260", "click 58,260"),
            ("click (58, 260)", "click 58,260"),
            ("click x=58, y=260", "click 58,260"),
            ("click 58 ,260 right", "click 58,260 right"),
            ("click 58 260", "click 58 260"),
            ("drag 1, 2 3, 4", "drag 1,2 3,4"),
            ("move +3, -2", "move +3,-2"),
            ("drag @\"a, b\", @\"c\"", "drag @\"a, b\" @\"c\""),
            ("open excel", "open \"excel\""),
            ("type Số lượng, đơn giá", "type \"Số lượng, đơn giá\""),
            ("type @\"ô Tên\" \"a, b\"", "type @\"ô Tên\" \"a, b\""),
            ("window Opera front", "window \"Opera\" front"),
            ("window left", "window left"),
            ("press Ctrl + L", "press Ctrl+L"),
            ("double click @\"tệp a\"", "click @\"tệp a\" double"),
            ("right-click 5,6", "click 5,6 right"),
            ("1. click @\"nút 3, 4\"", "click @\"nút 3, 4\""),
            ("`press Enter`", "press Enter"),
            ("label 10, 20 \"1, 2\"", "label 10,20 \"1, 2\""),
            ("scroll 500, 400 -3", "scroll 500,400 -3"),
            ("scroll -3", "scroll -3"),
        ] {
            assert_eq!(tidy(said).unwrap(), meant.trim(), "{said}");
        }
        assert!(tidy("window \"Book<ctrl94>thought").is_err());
    }

    #[test]
    fn lines_that_point_at_nothing_named_are_blind() {
        assert!(blind("click 58,260"));
        assert!(blind("open \"Excel\"\npress Enter"));
        assert!(blind("type \"abc\""));
        assert!(!blind("click @\"nút Lưu\"\ntype @\"ô Tên\" \"abc\""));
        assert!(!blind("open \"Excel\"\nwindow \"Excel\" left"));
    }
}
