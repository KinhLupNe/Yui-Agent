//! Fast-path (design 3.1, step 1): familiar requests in Vietnamese or English
//! become commands by rule, in microseconds, without a model. "cuộn xuống",
//! "tab tiếp", "mở Chrome", "tăng âm lượng", "gõ ...", "lần nữa".
//!
//! Matching is on the whole request after folding diacritics and case, so
//! "cuon xuong 3" works as well as "Cuộn xuống 3". Anything not matched goes
//! to the model.

use crate::command::Command;
use crate::keys::parse_chord;

#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    /// Run these commands.
    Commands(Vec<Command>),
    /// Run the previous request again ("lần nữa").
    Repeat,
}

/// Fold Vietnamese diacritics and case: "Cuộn Xuống" -> "cuon xuong".
/// One output char per input char, so positions map back to the original.
pub fn fold_char(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    const GROUPS: [(&str, char); 7] = [
        ("àáảãạăằắẳẵặâầấẩẫậ", 'a'),
        ("èéẻẽẹêềếểễệ", 'e'),
        ("ìíỉĩị", 'i'),
        ("òóỏõọôồốổỗộơờớởỡợ", 'o'),
        ("ùúủũụưừứửữự", 'u'),
        ("ỳýỷỹỵ", 'y'),
        ("đ", 'd'),
    ];
    for (set, base) in GROUPS {
        if set.contains(lower) {
            return base;
        }
    }
    lower
}

pub fn fold(s: &str) -> String {
    s.chars().filter(|c| !is_combining(*c)).map(fold_char).collect()
}

/// Combining marks (a request typed in decomposed form).
fn is_combining(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F)
}

const PREFIXES: [&str; 9] = [
    "yui oi ",
    "yui ",
    "hay ",
    "lam on ",
    "giup toi ",
    "giup minh ",
    "please ",
    "can you ",
    "ban ",
];
const SUFFIXES: [&str; 9] = [
    " giup toi",
    " giup minh",
    " giup",
    " gium",
    " di",
    " nhe",
    " nha",
    " please",
    " a",
];

/// The request with politeness and punctuation trimmed, as (folded, original)
/// char vectors of equal length.
fn trim(req: &str) -> (Vec<char>, Vec<char>) {
    let orig: Vec<char> = req.chars().filter(|c| !is_combining(*c)).collect();
    let mut folded: Vec<char> = orig.iter().map(|c| fold_char(*c)).collect();
    let mut orig = orig;
    // Collapse whitespace.
    let mut f2 = Vec::new();
    let mut o2 = Vec::new();
    for (f, o) in folded.iter().zip(orig.iter()) {
        if f.is_whitespace() {
            if f2.last().is_some_and(|c: &char| *c != ' ') {
                f2.push(' ');
                o2.push(' ');
            }
        } else {
            f2.push(*f);
            o2.push(*o);
        }
    }
    folded = f2;
    orig = o2;
    loop {
        let before = folded.len();
        while folded.last().is_some_and(|c| matches!(c, ' ' | '.' | '!' | '?' | ',')) {
            folded.pop();
            orig.pop();
        }
        while folded.first().is_some_and(|c| matches!(c, ' ' | ',')) {
            folded.remove(0);
            orig.remove(0);
        }
        let s: String = folded.iter().collect();
        for p in PREFIXES {
            if s.starts_with(p) && s.len() > p.len() {
                let n = p.chars().count();
                folded.drain(..n);
                orig.drain(..n);
                break;
            }
        }
        let s: String = folded.iter().collect();
        for x in SUFFIXES {
            if s.ends_with(x) && s.len() > x.len() {
                let n = x.chars().count();
                let keep = folded.len() - n;
                folded.truncate(keep);
                orig.truncate(keep);
                break;
            }
        }
        if folded.len() == before {
            return (folded, orig);
        }
    }
}

fn press(chord: &str) -> Command {
    Command::Press {
        chord: parse_chord(chord).expect("built-in chord"),
    }
}

fn repeat(cmd: Command, n: u32) -> Vec<Command> {
    (0..n).map(|_| cmd.clone()).collect()
}

/// `phrase`, `phrase N` or `phrase N lần`: Some(N, or the default).
fn with_count(s: &str, phrases: &[&str], default: u32, max: u32) -> Option<u32> {
    for p in phrases {
        if s == *p {
            return Some(default);
        }
        if let Some(rest) = s.strip_prefix(p).and_then(|r| r.strip_prefix(' ')) {
            let mut words = rest.split_whitespace();
            if let Some(Ok(n)) = words.next().map(str::parse::<u32>)
                && words.all(|w| ["lan", "cai", "nac", "buoc", "times", "x"].contains(&w))
            {
                return Some(n.clamp(1, max));
            }
        }
    }
    None
}

/// Route a request, or None to send it to the model.
pub fn route(req: &str) -> Option<Route> {
    let (folded, orig) = trim(req);
    if folded.is_empty() {
        return None;
    }
    let s: String = folded.iter().collect();
    let original = |from: usize| -> String { orig[from..].iter().collect::<String>().trim().to_string() };

    // Repeat.
    if ["lan nua", "lam lai", "lai lan nua", "again", "do it again", "repeat"].contains(&s.as_str()) {
        return Some(Route::Repeat);
    }

    // Typing: the rest is typed as written (case and diacritics kept).
    for p in ["go chu ", "go ", "nhap ", "type "] {
        if s.starts_with(p) {
            let n = p.chars().count();
            let mut text = original(n);
            if text.len() >= 2
                && ((text.starts_with('"') && text.ends_with('"')) || (text.starts_with('“') && text.ends_with('”')))
            {
                text = text.chars().skip(1).take(text.chars().count() - 2).collect();
            }
            if text.is_empty() || text.contains(['\n', '\r']) {
                return None;
            }
            return Some(Route::Commands(vec![Command::Type { target: None, text }]));
        }
    }

    // Several steps ("mở file rồi in ra") need the planner.
    let padded = format!(" {s} ");
    if [" roi ", " sau do ", " xong ", " va ", " then ", " and "]
        .iter()
        .any(|c| padded.contains(c))
    {
        return None;
    }

    // Scrolling.
    if ["cuon xuong nhieu", "keo xuong nhieu", "cuon xuong that nhieu"].contains(&s.as_str()) {
        return Some(Route::Commands(vec![Command::Scroll {
            target: None,
            notches: -15,
        }]));
    }
    if ["cuon len nhieu", "keo len nhieu"].contains(&s.as_str()) {
        return Some(Route::Commands(vec![Command::Scroll {
            target: None,
            notches: 15,
        }]));
    }
    if let Some(n) = with_count(&s, &["cuon xuong", "keo xuong", "scroll down", "luot xuong"], 5, 50) {
        return Some(Route::Commands(vec![Command::Scroll {
            target: None,
            notches: -(n as i32),
        }]));
    }
    if let Some(n) = with_count(&s, &["cuon len", "keo len", "scroll up", "luot len"], 5, 50) {
        return Some(Route::Commands(vec![Command::Scroll {
            target: None,
            notches: n as i32,
        }]));
    }

    // Volume: one key step is 2%.
    if let Some(n) = with_count(
        &s,
        &["tang am luong", "to len", "volume up", "tang tieng", "mo to len"],
        5,
        50,
    ) {
        return Some(Route::Commands(repeat(press("VolumeUp"), n)));
    }
    if let Some(n) = with_count(
        &s,
        &["giam am luong", "nho lai", "volume down", "giam tieng", "van nho"],
        5,
        50,
    ) {
        return Some(Route::Commands(repeat(press("VolumeDown"), n)));
    }

    // Fixed shortcuts.
    let fixed: &[(&[&str], &str)] = &[
        (&["tab tiep", "tab sau", "tab tiep theo", "next tab"], "Ctrl+Tab"),
        (&["tab truoc", "previous tab", "prev tab"], "Ctrl+Shift+Tab"),
        (&["tab moi", "mo tab moi", "new tab", "open new tab"], "Ctrl+T"),
        (&["dong tab", "close tab"], "Ctrl+W"),
        (&["mo lai tab", "reopen tab"], "Ctrl+Shift+T"),
        (&["quay lai", "tro lai", "back", "go back"], "Alt+Left"),
        (&["tien toi", "di toi", "forward", "go forward"], "Alt+Right"),
        (
            &[
                "tai lai",
                "tai lai trang",
                "lam moi",
                "lam moi trang",
                "reload",
                "refresh",
            ],
            "F5",
        ),
        (&["trang sau", "page down", "xuong trang"], "PageDown"),
        (&["trang truoc", "page up", "len trang"], "PageUp"),
        (&["len dau", "ve dau trang", "top"], "Ctrl+Home"),
        (&["xuong cuoi", "ve cuoi trang", "bottom"], "Ctrl+End"),
        (&["tat tieng", "mute", "bat tieng", "unmute"], "VolumeMute"),
        (&["sao chep", "copy", "chep"], "Ctrl+C"),
        (&["dan", "paste"], "Ctrl+V"),
        (&["cat", "cut"], "Ctrl+X"),
        (&["hoan tac", "undo"], "Ctrl+Z"),
        (&["lam lai buoc vua hoan tac", "redo"], "Ctrl+Y"),
        (&["chon het", "chon tat ca", "select all"], "Ctrl+A"),
        (&["luu", "luu lai", "save"], "Ctrl+S"),
        (&["tim", "tim kiem", "find"], "Ctrl+F"),
        (&["xuong dong", "enter", "nhan enter", "bam enter"], "Enter"),
        (&["phong to", "zoom in"], "Ctrl+Plus"),
        (&["thu nho", "zoom out"], "Ctrl+Minus"),
        (&["chuyen cua so", "switch window"], "Alt+Tab"),
        (&["ra man hinh chinh", "hien desktop", "show desktop"], "Win+D"),
        (&["thanh dia chi", "address bar"], "Ctrl+L"),
    ];
    for (phrases, chord) in fixed {
        if phrases.contains(&s.as_str()) {
            return Some(Route::Commands(vec![press(chord)]));
        }
    }

    // "bấm Ctrl+S", "nhấn F5", "press Alt+F4": any valid chord.
    for p in ["bam ", "nhan ", "an ", "press "] {
        if let Some(rest) = s.strip_prefix(p) {
            let key = original(p.chars().count()).replace(' ', "");
            if let Ok(chord) = parse_chord(&key) {
                return Some(Route::Commands(vec![Command::Press { chord }]));
            }
            let _ = rest;
        }
    }

    // Opening an app, a site or a folder.
    for p in [
        "mo ung dung ",
        "mo app ",
        "mo trang ",
        "mo ",
        "khoi dong ",
        "chay ",
        "open ",
        "launch ",
        "start ",
    ] {
        if s.starts_with(p) {
            let what = original(p.chars().count());
            let mut what = what.trim_matches(['"', '“', '”']).trim().to_string();
            // "mở thư mục Downloads": the folder's name is what to open.
            for f in ["thu muc ", "folder "] {
                if fold(&what).starts_with(f) && what.chars().count() > f.len() {
                    what = what.chars().skip(f.len()).collect::<String>().trim().to_string();
                    break;
                }
            }
            if what.is_empty() || what.contains(['\n', '\r']) {
                return None;
            }
            return Some(Route::Commands(vec![Command::Open { what }]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmds(s: &str) -> Vec<Command> {
        match route(s) {
            Some(Route::Commands(c)) => c,
            other => panic!("{s}: {other:?}"),
        }
    }

    fn chord(s: &str) -> String {
        match &cmds(s)[..] {
            [Command::Press { chord }] => chord.to_string(),
            other => panic!("{s}: {other:?}"),
        }
    }

    #[test]
    fn folding() {
        assert_eq!(fold("Cuộn XUỐNG"), "cuon xuong");
        assert_eq!(fold("Đường"), "duong");
        assert_eq!(fold("a\u{0301}"), "a", "decomposed marks are dropped");
        assert_eq!(fold("Tiếng Việt").chars().count(), "Tiếng Việt".chars().count());
    }

    #[test]
    fn scrolling_with_and_without_accents_and_counts() {
        assert_eq!(
            cmds("cuộn xuống"),
            vec![Command::Scroll {
                target: None,
                notches: -5
            }]
        );
        assert_eq!(
            cmds("Cuon xuong 3"),
            vec![Command::Scroll {
                target: None,
                notches: -3
            }]
        );
        assert_eq!(
            cmds("cuộn xuống 3 lần nhé"),
            vec![Command::Scroll {
                target: None,
                notches: -3
            }]
        );
        assert_eq!(
            cmds("Yui ơi cuộn lên đi!"),
            vec![Command::Scroll {
                target: None,
                notches: 5
            }]
        );
        assert_eq!(
            cmds("scroll down 999"),
            vec![Command::Scroll {
                target: None,
                notches: -50
            }]
        );
    }

    #[test]
    fn shortcuts() {
        assert_eq!(chord("tab tiếp"), "Ctrl+Tab");
        assert_eq!(chord("Tab trước"), "Ctrl+Shift+Tab");
        assert_eq!(chord("mở tab mới"), "Ctrl+T", "not opening an app called 'tab mới'");
        assert_eq!(chord("quay lại"), "Alt+Left");
        assert_eq!(chord("tải lại"), "F5");
        assert_eq!(chord("lưu lại giúp tôi"), "Ctrl+S");
        assert_eq!(chord("bấm Ctrl + Shift + T"), "Ctrl+Shift+T");
        assert_eq!(chord("nhấn F5"), "F5");
        assert_eq!(chord("tắt tiếng"), "VolumeMute");
    }

    #[test]
    fn volume_repeats_the_key() {
        let c = cmds("tăng âm lượng");
        assert_eq!(c.len(), 5);
        assert_eq!(cmds("giảm âm lượng 10").len(), 10);
    }

    #[test]
    fn typing_keeps_the_original_text() {
        assert_eq!(
            cmds("gõ Xin chào Hà Nội"),
            vec![Command::Type {
                target: None,
                text: "Xin chào Hà Nội".into()
            }]
        );
        assert_eq!(
            cmds("type \"Hello World\""),
            vec![Command::Type {
                target: None,
                text: "Hello World".into()
            }]
        );
        assert_eq!(
            cmds("Gõ chữ  ĐẸP"),
            vec![Command::Type {
                target: None,
                text: "ĐẸP".into()
            }]
        );
    }

    #[test]
    fn opening() {
        assert_eq!(cmds("mở Chrome"), vec![Command::Open { what: "Chrome".into() }]);
        assert_eq!(cmds("Mở Zalo giúp tôi"), vec![Command::Open { what: "Zalo".into() }]);
        assert_eq!(
            cmds("open https://vnexpress.net"),
            vec![Command::Open {
                what: "https://vnexpress.net".into()
            }]
        );
        assert_eq!(
            cmds("mở \"Máy tính\""),
            vec![Command::Open {
                what: "Máy tính".into()
            }]
        );
    }

    #[test]
    fn repeat_and_misses() {
        assert_eq!(route("lần nữa"), Some(Route::Repeat));
        assert_eq!(route("again"), Some(Route::Repeat));
        assert_eq!(route("gửi email cho sếp báo nghỉ ốm"), None);
        assert_eq!(route("tìm vé máy bay rẻ nhất đi Đà Nẵng"), None);
        assert_eq!(route(""), None);
        assert_eq!(route("  ...  "), None);
    }
}

#[cfg(test)]
mod samples {
    //! `examples/requests.txt`: sample requests and where each must go,
    //! checked offline in milliseconds.

    use super::{Route, route};

    fn routed(req: &str) -> String {
        match route(req) {
            None => "model".into(),
            Some(Route::Repeat) => "repeat".into(),
            Some(Route::Commands(c)) => c.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" ; "),
        }
    }

    #[test]
    fn sample_requests_route_as_expected() {
        let mut wrong = Vec::new();
        let mut n = 0;
        for line in include_str!("../../../examples/requests.txt").lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (req, want) = line
                .split_once(" => ")
                .unwrap_or_else(|| panic!("no \" => \" in: {line}"));
            n += 1;
            let got = routed(req.trim());
            if got != want.trim() {
                wrong.push(format!("{req}\n    muốn: {want}\n    ra:   {got}"));
            }
        }
        assert!(n >= 50, "only {n} samples");
        assert!(wrong.is_empty(), "{} / {n} sai:\n{}", wrong.len(), wrong.join("\n"));
    }
}
