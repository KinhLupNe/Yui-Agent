//! Aiming by name. The model says WHAT ("nút Lưu", "dòng tiêu đề"), Yui
//! measures WHERE: first the names the app itself gives its controls and
//! its lines of text, then the picture, whose rough box is pulled onto the
//! control or the line really there. Pure: this module reads the request
//! and decides which named thing it means; `yui-win` reads the names.

use crate::coords::Rect;
use crate::fastpath::fold;
use crate::table::{RawNode, actionable, role};

/// What sort of thing the request names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Button,
    Field,
    Tab,
    Link,
    Menu,
    Check,
    Icon,
    /// A line of text (a title, a sentence).
    Line,
    /// Only the words themselves, not the line they stand on.
    Words,
    /// Several lines (a paragraph).
    Passage,
    Any,
}

impl Kind {
    pub fn is_text(self) -> bool {
        matches!(self, Kind::Line | Kind::Words | Kind::Passage)
    }

    fn fits(self, r: i32) -> bool {
        use role::*;
        match self {
            Kind::Button => matches!(r, BUTTON | SPLIT_BUTTON),
            Kind::Field => matches!(r, EDIT | COMBO_BOX | SPINNER | DOCUMENT | DATA_ITEM),
            Kind::Tab => r == TAB_ITEM,
            Kind::Link => r == HYPERLINK,
            Kind::Menu => matches!(r, MENU_ITEM | LIST_ITEM | TREE_ITEM),
            // Windows calls an on/off switch a button.
            Kind::Check => matches!(r, CHECK_BOX | RADIO_BUTTON | BUTTON),
            Kind::Icon => matches!(r, BUTTON | IMAGE | LIST_ITEM | SPLIT_BUTTON | HYPERLINK),
            Kind::Line | Kind::Words | Kind::Passage => {
                matches!(r, TEXT | HYPERLINK | HEADER_ITEM | LIST_ITEM | DATA_ITEM)
            }
            Kind::Any => true,
        }
    }
}

/// Words that say what sort of thing (as written, lower case). The longest
/// match is tried first.
const KINDS: [(&str, Kind); 48] = [
    ("nút gạt", Kind::Check),
    ("nút chọn", Kind::Check),
    ("nút tròn", Kind::Check),
    ("công tắc", Kind::Check),
    ("ô chọn", Kind::Check),
    ("radio", Kind::Check),
    ("cột", Kind::Any),
    ("hàng", Kind::Any),
    ("cụm từ", Kind::Words),
    ("word", Kind::Words),
    ("dòng tiêu đề", Kind::Line),
    ("dòng chữ", Kind::Line),
    ("biểu tượng", Kind::Icon),
    ("liên kết", Kind::Link),
    ("đường dẫn", Kind::Link),
    ("tiêu đề", Kind::Line),
    ("đoạn văn", Kind::Passage),
    ("hộp kiểm", Kind::Check),
    ("text box", Kind::Field),
    ("ô nhập", Kind::Field),
    ("nút bấm", Kind::Button),
    ("menu item", Kind::Menu),
    ("nút", Kind::Button),
    ("button", Kind::Button),
    ("ô", Kind::Field),
    ("khung", Kind::Field),
    ("field", Kind::Field),
    ("box", Kind::Field),
    ("tab", Kind::Tab),
    ("thẻ", Kind::Tab),
    ("link", Kind::Link),
    ("menu", Kind::Menu),
    ("mục", Kind::Menu),
    ("checkbox", Kind::Check),
    ("icon", Kind::Icon),
    ("logo", Kind::Icon),
    ("dòng", Kind::Line),
    ("câu", Kind::Line),
    ("chữ", Kind::Words),
    ("từ", Kind::Words),
    ("heading", Kind::Line),
    ("title", Kind::Line),
    ("line", Kind::Line),
    ("text", Kind::Words),
    ("đoạn", Kind::Passage),
    ("paragraph", Kind::Passage),
    ("cái", Kind::Any),
    ("the", Kind::Any),
];

/// Words that start the part saying where the thing is.
const WHERE: [&str; 17] = [
    "trên", "trong", "ở", "của", "bên", "dưới", "cạnh", "phía", "góc", "gần", "thuộc", "on", "in", "at", "of", "near",
    "under",
];

/// A request split into what sort of thing, its own words, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub kind: Kind,
    /// The thing's own words, as written ("Lưu tất cả"). Empty when the
    /// request only describes it ("dòng tiêu đề"): the picture decides.
    pub name: String,
    /// The words were in quotes: text to be found exactly as it is.
    pub quoted: bool,
    /// The request also says where ("bên phải"): of two equal names the
    /// picture picks, never the first one found.
    pub placed: bool,
}

/// The words inside '...', "...", “...” or «...», if any.
fn quoted(s: &str) -> Option<(usize, usize)> {
    for (a, b) in [('"', '"'), ('“', '”'), ('«', '»'), ('‘', '’'), ('\'', '\'')] {
        let Some(i) = s.find(a) else { continue };
        // An apostrophe inside a word is not a quote.
        if a == '\'' && s[..i].chars().next_back().is_some_and(char::is_alphanumeric) {
            continue;
        }
        let from = i + a.len_utf8();
        if let Some(n) = s[from..].rfind(b)
            && !s[from..from + n].trim().is_empty()
        {
            return Some((from, from + n));
        }
    }
    None
}

/// `s` without `head` at its start (whole words, any case).
fn strip_head<'a>(s: &'a str, head: &str) -> Option<&'a str> {
    let mut it = s.char_indices();
    for h in head.chars() {
        let (_, c) = it.next()?;
        if c.to_lowercase().next() != Some(h) {
            return None;
        }
    }
    match it.next() {
        None => Some(""),
        Some((i, c)) if !c.is_alphanumeric() => Some(s[i..].trim_start_matches([' ', ':', ','])),
        _ => None,
    }
}

pub fn ask(desc: &str) -> Ask {
    let whole = desc.trim();
    let mut rest = whole;
    let mut kind = Kind::Any;
    // "cái nút", "the save button": peel sort words off the front.
    'peel: loop {
        for (w, k) in KINDS {
            if let Some(r) = strip_head(rest, w) {
                if kind == Kind::Any {
                    kind = k;
                }
                rest = r;
                continue 'peel;
            }
        }
        break;
    }
    if let Some((a, b)) = quoted(whole) {
        return Ask {
            kind,
            name: whole[a..b].trim().to_string(),
            quoted: true,
            placed: !whole[b..].trim_matches(|c: char| !c.is_alphanumeric()).is_empty(),
        };
    }
    let words: Vec<&str> = rest.split_whitespace().collect();
    // The place starts at the first where-word that is not the name itself.
    let cut = words
        .iter()
        .enumerate()
        .position(|(i, w)| i > 0 && WHERE.contains(&w.to_lowercase().as_str()));
    let first_is_where = words
        .first()
        .is_some_and(|w| WHERE.contains(&w.to_lowercase().as_str()));
    let mut thing: Vec<&str> = if first_is_where {
        Vec::new()
    } else {
        words[..cut.unwrap_or(words.len())].to_vec()
    };
    // English puts the sort last: "save button".
    if thing.len() > 1
        && let Some((_, k)) = KINDS.iter().find(|(w, _)| *w == thing[thing.len() - 1].to_lowercase())
        && thing[thing.len() - 1].is_ascii()
    {
        thing.pop();
        if kind == Kind::Any {
            kind = *k;
        }
    }
    // "dòng đầu tiên", "nút thứ hai": an order, not a name.
    const ORDER: [&str; 9] = [
        "dau",
        "dau tien",
        "cuoi",
        "cuoi cung",
        "thu",
        "nay",
        "do",
        "kia",
        "first",
    ];
    let folded = fold(&thing.join(" "));
    let order = ORDER.contains(&folded.as_str()) || folded.starts_with("thu ");
    Ask {
        kind,
        name: if order { String::new() } else { thing.join(" ") },
        quoted: false,
        placed: cut.is_some() || first_is_where || order,
    }
}

/// One named thing on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub role: i32,
    pub name: String,
    pub rect: Rect,
    pub enabled: bool,
    /// Row and column, for a cell of a grid.
    pub grid: Option<(i32, i32)>,
}

/// The tree as a flat list: named (or a cell), on screen, never a password
/// field.
pub fn flatten(roots: &[RawNode]) -> Vec<Node> {
    let mut out = Vec::new();
    let mut stack: Vec<(&RawNode, bool)> = roots.iter().rev().map(|r| (r, false)).collect();
    while let Some((n, secret)) = stack.pop() {
        let secret = secret || n.password;
        if !secret && !n.offscreen && n.rect.w > 2 && n.rect.h > 2 && (n.grid.is_some() || !n.name.trim().is_empty()) {
            out.push(Node {
                role: n.role,
                name: n.name.trim().to_string(),
                rect: n.rect,
                enabled: n.enabled,
                grid: n.grid,
            });
        }
        stack.extend(n.children.iter().rev().map(|c| (c, secret)));
    }
    out
}

/// Things that hold other things: never what a person points at.
fn container(r: i32) -> bool {
    use role::*;
    matches!(
        r,
        WINDOW
            | PANE
            | TITLE_BAR
            | GROUP
            | DOCUMENT
            | TAB
            | LIST
            | TREE
            | TOOL_BAR
            | MENU_BAR
            | STATUS_BAR
            | TABLE
            | DATA_GRID
            | SCROLL_BAR
            | SEPARATOR
            | HEADER
            | APP_BAR
    )
}

fn words(s: &str) -> Vec<String> {
    fold(s)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// How well a name answers the request (0 = not at all).
fn score(a: &Ask, n: &Node) -> i32 {
    let (want, have) = (words(&a.name), words(&n.name));
    if want.is_empty() || have.is_empty() || want.len() > have.len() {
        return 0;
    }
    let extra = (have.len() - want.len()) as i32;
    let mut s = if extra == 0 && want == have {
        100
    } else if have.starts_with(&want) {
        // "Lưu Ctrl+S", "Claude - 1 running window".
        86 - extra.min(16)
    } else if have.windows(want.len()).any(|w| w == want) {
        76 - extra.min(16)
    } else {
        return 0;
    };
    if a.kind != Kind::Any {
        if a.kind.fits(n.role) {
            s += 8;
        } else if actionable(n.role) != a.kind.is_text() {
            // Another sort of control, or its caption.
            s -= 6;
        } else {
            s -= 14;
        }
    } else if actionable(n.role) {
        s += 4;
    }
    if n.name.to_lowercase() == a.name.to_lowercase() {
        s += 3;
    }
    if !n.enabled {
        s -= 5;
    }
    s
}

fn area(r: Rect) -> i64 {
    r.w.max(0) as i64 * r.h.max(0) as i64
}

fn shared(a: Rect, b: Rect) -> i64 {
    let w = (a.right().min(b.right()) - a.x.max(b.x)).max(0) as i64;
    let h = (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0) as i64;
    w * h
}

/// The same thing listed twice (a button and the text on it).
fn same_spot(a: Rect, b: Rect) -> bool {
    shared(a, b) * 10 >= area(a).min(area(b)) * 7
}

const ENOUGH: i32 = 70;
const LEAD: i32 = 5;

/// "B20" as (column, row), both from 1.
pub fn address(name: &str) -> Option<(i32, i32)> {
    let name = name.trim().replace('$', "");
    let at = name.find(|c: char| c.is_ascii_digit())?;
    let (col, row) = name.split_at(at);
    if col.is_empty() || col.len() > 3 || !col.bytes().all(|b| b.is_ascii_alphabetic()) || row.len() > 7 {
        return None;
    }
    let c = col
        .bytes()
        .fold(0, |n, b| n * 26 + (b.to_ascii_uppercase() - b'A') as i32 + 1);
    Some((c, row.parse().ok().filter(|r| *r > 0)?))
}

/// The cells a sentence speaks of ("ô B2 có số 100 chưa?"), at most five.
pub fn cells_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text.split(|c: char| !c.is_alphanumeric()) {
        // Written as cells are: "B2", not "b2" nor "mp3".
        if w.starts_with(|c: char| c.is_ascii_uppercase())
            && let Some((c, r)) = address(w)
            && !out.contains(&cell_name(c, r))
            && out.len() < 5
        {
            out.push(cell_name(c, r));
        }
    }
    out
}

/// (column, row), both from 1, as "B20".
pub fn cell_name(mut col: i32, row: i32) -> String {
    let mut s = String::new();
    while col > 0 {
        s.insert(0, (b'A' + ((col - 1) % 26) as u8) as char);
        col = (col - 1) / 26;
    }
    format!("{s}{row}")
}

/// Things that answer the name equally well, best first: with one it is
/// clear which is meant, with more the user or the model has to say.
pub fn equals(a: &Ask, nodes: &[Node]) -> Vec<usize> {
    let mut hits: Vec<(i32, usize)> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| !container(n.role))
        .map(|(i, n)| (score(a, n), i))
        .filter(|(s, _)| *s >= ENOUGH)
        .collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    let Some(&(top, _)) = hits.first() else {
        return Vec::new();
    };
    let mut out: Vec<usize> = Vec::new();
    for (s, i) in hits {
        if top - s < LEAD && !out.iter().any(|&o| same_spot(nodes[o].rect, nodes[i].rect)) {
            out.push(i);
        }
    }
    out
}

/// Names that share words with the one asked for, the closest first. They
/// tell a thing that is gone from one the app never names: "Blank workbook"
/// next to "Workbook views" is gone, "bánh răng" next to nothing is an icon.
pub fn near_names(a: &Ask, nodes: &[Node]) -> Vec<String> {
    let want: Vec<String> = words(&a.name).into_iter().filter(|w| w.len() > 1).collect();
    let mut v: Vec<(usize, &str)> = nodes
        .iter()
        .filter(|n| !container(n.role))
        .filter_map(|n| {
            let have = words(&n.name);
            let k = want.iter().filter(|w| have.contains(w)).count();
            (k > 0).then_some((k, n.name.as_str()))
        })
        .collect();
    v.sort_by_key(|x| (std::cmp::Reverse(x.0), x.1.len()));
    v.dedup_by(|a, b| a.1 == b.1);
    v.into_iter().take(4).map(|x| x.1.chars().take(40).collect()).collect()
}

/// The cell at an address, in any app that shows a grid: by the name the
/// app gives it, else by its row and column. Some grids count their header
/// row and column (then row 0 is named A, B, C), some do not.
pub fn cell(name: &str, nodes: &[Node]) -> Option<usize> {
    let (c, r) = address(name)?;
    let cells = || nodes.iter().enumerate().filter(|(_, n)| n.grid.is_some());
    let plain = name.trim().replace('$', "");
    if let Some((i, _)) = cells().find(|(_, n)| n.name.eq_ignore_ascii_case(&plain)) {
        return Some(i);
    }
    let headed = cells().any(|(_, n)| {
        n.grid.is_some_and(|(row, col)| {
            row == 0 && col > 0 && n.name.len() < 3 && address(&format!("{}1", n.name)).is_some_and(|a| a.0 == col)
        })
    });
    let want = if headed { (r, c) } else { (r - 1, c - 1) };
    cells().find(|(_, n)| n.grid == Some(want)).map(|(i, _)| i)
}

/// What a person would say is under a point: the smallest thing there with
/// a name. `under` goes from the innermost thing outwards.
pub fn under(under: &[Node]) -> Option<&Node> {
    under
        .iter()
        .find(|n| !container(n.role) && !n.name.is_empty() && (actionable(n.role) || n.grid.is_some()))
        .or_else(|| under.iter().find(|n| !container(n.role) && !n.name.is_empty()))
}

/// The sort of a thing in the user's language, for what Yui reports.
pub fn sort_name(r: i32) -> &'static str {
    use role::*;
    match r {
        BUTTON | SPLIT_BUTTON => "nút",
        EDIT | COMBO_BOX | SPINNER | DATA_ITEM => "ô",
        TAB_ITEM => "tab",
        HYPERLINK => "link",
        MENU_ITEM => "mục menu",
        LIST_ITEM | TREE_ITEM => "mục",
        CHECK_BOX => "ô chọn",
        RADIO_BUTTON => "nút chọn",
        IMAGE => "hình",
        TEXT => "chữ",
        _ => "chỗ",
    }
}

/// The one named thing the request means. None when nothing carries the
/// name, or two different things answer it equally well: then the picture
/// decides, and [`refine`] measures what it chose.
pub fn pick(a: &Ask, nodes: &[Node]) -> Option<usize> {
    pick_near(a, nodes, None)
}

/// The same; of several equal answers the one nearest to `hint`.
pub fn pick_near(a: &Ask, nodes: &[Node], hint: Option<(f64, f64)>) -> Option<usize> {
    if a.name.is_empty() {
        return None;
    }
    if let Some(i) = cell(&a.name, nodes) {
        return Some(i);
    }
    let mut hits: Vec<(i32, usize)> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| !container(n.role))
        .map(|(i, n)| (score(a, n), i))
        .filter(|(s, _)| *s >= ENOUGH)
        .collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    let &(top, first) = hits.first()?;
    let rival = hits[1..]
        .iter()
        .any(|&(s, i)| top - s < LEAD && !same_spot(nodes[first].rect, nodes[i].rect));
    if rival {
        let (x, y) = hint?;
        let far = |i: usize| {
            let (cx, cy) = nodes[i].rect.center();
            (cx - x).hypot(cy - y)
        };
        return hits
            .iter()
            .filter(|(s, _)| top - s < LEAD)
            .map(|(_, i)| *i)
            .min_by(|a, b| far(*a).total_cmp(&far(*b)));
    }
    // Of the same thing listed twice, the part to click, or the text itself.
    hits.iter()
        .filter(|(s, i)| top - s < 2 * LEAD && same_spot(nodes[first].rect, nodes[*i].rect))
        .min_by_key(|(_, i)| {
            let n = &nodes[*i];
            let wrong = if a.kind.is_text() { false } else { !actionable(n.role) };
            (wrong, area(n.rect))
        })
        .map(|(_, i)| *i)
}

/// The control or text really under a rough box from the picture: it lies
/// mostly inside the box and the box mostly on it.
pub fn refine(kind: Kind, b: Rect, nodes: &[Node]) -> Option<usize> {
    let fit = |n: &Node| -> Option<i64> {
        let s = shared(b, n.rect);
        let (an, ab) = (area(n.rect).max(1), area(b).max(1));
        // How much of each is common, in per mille; both must be large.
        let (of_node, of_box) = (s * 1000 / an, s * 1000 / ab);
        let (cx, cy) = n.rect.center();
        (of_node >= 450 && of_box >= 350 && b.contains(cx, cy)).then_some(s * 1000 / (an + ab - s).max(1))
    };
    nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| !container(n.role))
        .filter_map(|(i, n)| {
            let mut f = fit(n)?;
            if kind != Kind::Any && kind.fits(n.role) || kind == Kind::Any && actionable(n.role) {
                f += 150;
            }
            Some((f, i))
        })
        .max_by_key(|(f, _)| *f)
        .map(|(_, i)| i)
}

/// The lines of text a rough box or stroke means. `whole`: full lines, even
/// when the box is shorter; else the part of each line under the box, a
/// box that covers most of a line taking all of it.
pub fn on_lines(b: Rect, lines: &[Rect], whole: bool) -> Vec<Rect> {
    let mid = b.y + b.h / 2;
    let mut hit: Vec<Rect> = lines
        .iter()
        .copied()
        .filter(|l| {
            let m = l.y + l.h / 2;
            m >= b.y && m < b.bottom() && l.x < b.right() && l.right() > b.x
        })
        .collect();
    if hit.is_empty() {
        // A thin stroke: the line it runs on, or just under.
        hit = lines
            .iter()
            .copied()
            .filter(|l| l.x < b.right() && l.right() > b.x && (l.y + l.h / 2 - mid).abs() <= l.h)
            .min_by_key(|l| (l.y + l.h / 2 - mid).abs())
            .into_iter()
            .collect();
    }
    hit.into_iter()
        .filter_map(|l| {
            let (x0, x1) = (b.x.max(l.x), b.right().min(l.right()));
            if whole || (x1 - x0) * 10 >= l.w * 7 {
                return Some(l);
            }
            (x1 - x0 >= 4).then_some(Rect { x: x0, w: x1 - x0, ..l })
        })
        .collect()
}

/// Words as compared: no case, no accents, single spaces.
pub fn plain(s: &str) -> String {
    fold(s).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Rectangles of the pieces of a text (Windows gives one per run), joined
/// into one rectangle per line, top to bottom. A piece one pixel wide is
/// the bare end of a range at the start of the next line, not text.
pub fn merge_lines(rects: &[Rect]) -> Vec<Rect> {
    let mut v: Vec<Rect> = rects.iter().copied().filter(|r| r.w > 1 && r.h > 0).collect();
    v.sort_by_key(|r| (r.y, r.x));
    let mut out: Vec<Rect> = Vec::new();
    for r in v {
        // On the line when they share more than half the lower one's height.
        let on = out.iter_mut().find(|l| {
            let common = l.bottom().min(r.bottom()) - l.y.max(r.y);
            common * 2 > l.h.min(r.h)
        });
        match on {
            Some(l) => *l = l.union(&r),
            None => out.push(r),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_found_in_a_question() {
        assert_eq!(cells_in("Số 100 ở ô B2 hay ô B1, B2?"), ["B2", "B1"]);
        assert!(cells_in("Tệp mp3 đã mở chưa? 100").is_empty());
    }

    fn n(role: i32, name: &str, x: i32, y: i32, w: i32, h: i32) -> Node {
        Node {
            role,
            name: name.into(),
            rect: Rect { x, y, w, h },
            enabled: true,
            grid: None,
        }
    }

    fn named(d: &str) -> (Kind, String) {
        let a = ask(d);
        (a.kind, a.name)
    }

    #[test]
    fn a_request_splits_into_sort_name_and_place() {
        assert_eq!(named("nút Lưu"), (Kind::Button, "Lưu".into()));
        assert_eq!(named("nút gạt Âm bàn phím"), (Kind::Check, "Âm bàn phím".into()));
        assert_eq!(named("cột A"), (Kind::Any, "A".into()));
        assert_eq!(
            named("nút Lưu tất cả trong Notepad"),
            (Kind::Button, "Lưu tất cả".into())
        );
        assert_eq!(named("ô tìm kiếm của YouTube"), (Kind::Field, "tìm kiếm".into()));
        assert_eq!(named("save button"), (Kind::Button, "save".into()));
        assert_eq!(named("the Settings icon"), (Kind::Icon, "Settings".into()));
        assert_eq!(named("Extensions"), (Kind::Any, "Extensions".into()));
        // Only described, not named: the picture decides.
        for d in [
            "dòng tiêu đề",
            "dòng tiêu đề của trang",
            "nút bên phải",
            "dòng đầu tiên",
            "tiêu đề",
        ] {
            assert_eq!(ask(d).name, "", "{d}");
        }
        assert_eq!(ask("dòng tiêu đề").kind, Kind::Line);
        // Quoted: the text itself, whatever stands around it.
        let a = ask("dòng 'Báo cáo của tháng 12' ở đầu trang");
        assert_eq!(
            (a.kind, a.name.as_str(), a.quoted),
            (Kind::Line, "Báo cáo của tháng 12", true)
        );
        assert_eq!(ask("dòng \"Tổng quan\"").name, "Tổng quan");
        assert!(!ask("Don't show again").quoted);
        assert!(ask("nút X bên trái").placed);
    }

    #[test]
    fn the_exact_name_wins_and_a_part_of_it_never_does() {
        let v = [
            n(role::BUTTON, "Lưu", 10, 10, 60, 24),
            n(role::BUTTON, "Lưu tất cả", 80, 10, 90, 24),
            n(role::PANE, "Lưu", 0, 0, 900, 700),
        ];
        assert_eq!(pick(&ask("nút Lưu"), &v), Some(0));
        assert_eq!(pick(&ask("nút Lưu tất cả"), &v), Some(1));
        // "Lưu bản sao" is not on screen: "Lưu" must not be taken for it.
        assert_eq!(pick(&ask("nút Lưu bản sao"), &v), None);
        assert_eq!(pick(&ask("luu"), &v), Some(0));
    }

    #[test]
    fn two_equal_names_are_left_to_the_picture() {
        let v = [
            n(role::BUTTON, "Xoá", 10, 10, 60, 24),
            n(role::BUTTON, "Xoá", 10, 300, 60, 24),
        ];
        assert_eq!(pick(&ask("nút Xoá"), &v), None);
        // The picture chose the lower one: its real frame is taken.
        let rough = Rect {
            x: 4,
            y: 296,
            w: 72,
            h: 34,
        };
        assert_eq!(refine(Kind::Button, rough, &v), Some(1));
    }

    #[test]
    fn a_button_and_its_caption_are_one_thing() {
        let v = [
            n(role::BUTTON, "Gửi", 100, 100, 80, 32),
            n(role::TEXT, "Gửi", 120, 106, 40, 20),
        ];
        assert_eq!(pick(&ask("nút Gửi"), &v), Some(0));
        assert_eq!(pick(&ask("Gửi"), &v), Some(0));
        assert_eq!(pick(&ask("chữ Gửi"), &v), Some(1));
    }

    #[test]
    fn the_picture_box_lands_on_the_control_under_it() {
        let v = [
            n(role::DOCUMENT, "Trang", 0, 80, 1900, 900),
            n(role::TEXT, "Báo cáo tháng 12", 60, 140, 420, 44),
            n(role::TEXT, "Doanh thu tăng", 60, 200, 300, 20),
        ];
        let rough = Rect {
            x: 50,
            y: 132,
            w: 460,
            h: 60,
        };
        assert_eq!(refine(Kind::Line, rough, &v), Some(1));
        // A box on nothing in particular stays the picture's own.
        let empty = Rect {
            x: 900,
            y: 500,
            w: 100,
            h: 40,
        };
        assert_eq!(refine(Kind::Any, empty, &v), None);
    }

    #[test]
    fn pieces_of_a_line_become_one_line() {
        let r = |x, y, w, h| Rect { x, y, w, h };
        let got = merge_lines(&[
            r(200, 101, 80, 18),
            r(60, 100, 130, 20),
            r(60, 124, 90, 20),
            r(0, 0, 0, 0),
            r(60, 148, 1, 20),
        ]);
        assert_eq!(got, vec![r(60, 100, 220, 20), r(60, 124, 90, 20)]);
    }

    #[test]
    fn of_two_equal_names_the_hint_chooses() {
        let two = [
            n(role::BUTTON, "Mở", 100, 100, 60, 30),
            n(role::BUTTON, "Mở", 100, 500, 60, 30),
        ];
        assert_eq!(pick(&ask("nút Mở"), &two), None);
        assert_eq!(pick_near(&ask("nút Mở"), &two, Some((140.0, 480.0))), Some(1));
        assert_eq!(pick_near(&ask("nút Mở"), &two, Some((90.0, 90.0))), Some(0));
    }

    #[test]
    fn a_cell_is_found_in_any_grid() {
        assert_eq!(address("A1"), Some((1, 1)));
        assert_eq!(address("$aa$20"), Some((27, 20)));
        assert_eq!(address("F1000000000"), None);
        assert_eq!(address("Q3 revenue"), None);
        let c = |name: &str, row, col| Node {
            grid: Some((row, col)),
            ..n(role::DATA_ITEM, name, col * 80, row * 24, 80, 24)
        };
        // Excel: cells named by address, a header row inside the grid.
        let sheet = [
            c("A", 0, 1),
            c("B", 0, 2),
            c("A1", 1, 1),
            c("B1", 1, 2),
            c("A10", 10, 1),
        ];
        assert_eq!(pick(&ask("ô A1"), &sheet), Some(2));
        assert_eq!(pick(&ask("ô b1 của bảng tính"), &sheet), Some(3));
        // The same with cells named by what they hold.
        let filled = [
            c("A", 0, 1),
            c("B", 0, 2),
            c("Tên", 1, 1),
            c("Giá", 1, 2),
            c("B2", 5, 1),
            c("", 2, 2),
        ];
        assert_eq!(pick(&ask("ô B1"), &filled), Some(3));
        // A grid that does not count headers.
        let list = [c("a.txt", 0, 0), c("3 KB", 0, 1), c("b.txt", 1, 0), c("9 KB", 1, 1)];
        assert_eq!(pick(&ask("ô B2"), &list), Some(3));
        assert_eq!(pick(&ask("ô D9"), &list), None);
    }

    #[test]
    fn a_name_that_is_gone_is_told_with_its_neighbours() {
        assert_eq!((cell_name(1, 1), cell_name(28, 20)), ("A1".into(), "AB20".into()));
        assert_eq!(address(&cell_name(703, 7)), Some((703, 7)));
        let now = [
            n(role::BUTTON, "Workbook Views", 0, 0, 40, 20),
            n(role::BUTTON, "Save", 50, 0, 40, 20),
            n(role::BUTTON, "Mở", 0, 100, 40, 20),
            n(role::BUTTON, "Mở", 0, 300, 40, 20),
        ];
        assert_eq!(near_names(&ask("Blank workbook"), &now), ["Workbook Views"]);
        assert!(near_names(&ask("icon bánh răng"), &now).is_empty());
        assert_eq!(equals(&ask("nút Mở"), &now), [2, 3]);
        assert_eq!(equals(&ask("nút Save"), &now), [1]);
    }

    #[test]
    fn what_is_under_a_point_has_a_name() {
        let w = [
            n(role::TEXT, "Lưu", 10, 10, 20, 10),
            n(role::BUTTON, "Lưu", 0, 0, 60, 30),
            n(role::PANE, "Thanh công cụ", 0, 0, 900, 40),
        ];
        assert_eq!(under(&w).map(|n| n.role), Some(role::BUTTON));
        assert_eq!(under(&w[2..]), None);
    }

    #[test]
    fn words_compare_without_case_accents_or_line_breaks() {
        assert_eq!(plain("Hà Nội  mở\nthêm "), plain("HÀ NỘI mở thêm"));
        assert_ne!(plain("lpha one"), plain("Alpha one"));
    }

    #[test]
    fn a_stroke_lands_on_the_line_it_was_meant_for() {
        let l = |y| Rect {
            x: 60,
            y,
            w: 400,
            h: 24,
        };
        let lines = [l(100), l(130), l(160)];
        // Along the top edge and a bit short: still the whole second line.
        let stroke = Rect {
            x: 70,
            y: 131,
            w: 370,
            h: 1,
        };
        assert_eq!(on_lines(stroke, &lines, false), vec![l(130)]);
        // Two words of it: only that part, at the line's own height.
        let words = Rect {
            x: 200,
            y: 128,
            w: 90,
            h: 26,
        };
        assert_eq!(
            on_lines(words, &lines, false),
            vec![Rect {
                x: 200,
                y: 130,
                w: 90,
                h: 24
            }]
        );
        assert_eq!(on_lines(words, &lines, true), vec![l(130)]);
        // A box over two lines.
        let two = Rect {
            x: 50,
            y: 98,
            w: 420,
            h: 60,
        };
        assert_eq!(on_lines(two, &lines, false), vec![l(100), l(130)]);
        // Nowhere near any text.
        let far = Rect {
            x: 50,
            y: 400,
            w: 420,
            h: 2,
        };
        assert!(on_lines(far, &lines, true).is_empty());
        assert_eq!(ask("chữ 'tăng 20%'").kind, Kind::Words);
        assert_eq!(ask("dòng chữ 'tăng 20%'").kind, Kind::Line);
    }

    #[test]
    fn passwords_and_hidden_things_have_no_name() {
        let raw = |name: &str, password: bool, offscreen: bool| RawNode {
            handle: 0,
            role: role::EDIT,
            name: name.into(),
            automation_id: String::new(),
            class_name: String::new(),
            rect: Rect {
                x: 0,
                y: 0,
                w: 50,
                h: 20,
            },
            enabled: true,
            offscreen,
            password,
            dialog: false,
            value: None,
            grid: None,
            children: Vec::new(),
        };
        let got = flatten(&[
            raw("Mật khẩu", true, false),
            raw("Ẩn", false, true),
            raw("Tên", false, false),
        ]);
        assert_eq!(got.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["Tên"]);
    }
}
