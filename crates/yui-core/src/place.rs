//! Where a window can be put (`window "Bảng vẽ" aside`). One command for
//! every window, the drawing board included: Yui asks Windows to move it
//! instead of dragging its title bar with the mouse, which needs a point to
//! grab and fails on whatever covers it. Pure: the names of the places and
//! the rectangle each one means.

use crate::coords::Rect;
use crate::fastpath::fold;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Out of the way: against the side where it covers the window being
    /// worked on the least, no wider than it has to be.
    Aside,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    /// Middle of the screen, size kept.
    Center,
    /// The next monitor, same spot on it.
    Other,
    Max,
    Min,
    /// Back from maximised or minimised.
    Restore,
    /// In front of the others, where it is.
    Front,
    /// The top-left corner at this image pixel, size kept.
    At {
        x: u32,
        y: u32,
    },
}

const NAMES: [(&str, Place); 15] = [
    ("aside", Place::Aside),
    ("left", Place::Left),
    ("right", Place::Right),
    ("top", Place::Top),
    ("bottom", Place::Bottom),
    ("top-left", Place::TopLeft),
    ("top-right", Place::TopRight),
    ("bottom-left", Place::BottomLeft),
    ("bottom-right", Place::BottomRight),
    ("center", Place::Center),
    ("other", Place::Other),
    ("max", Place::Max),
    ("min", Place::Min),
    ("restore", Place::Restore),
    ("front", Place::Front),
];

/// Other ways to say the same places (folded, words joined by "-").
const ALSO: [(&str, Place); 24] = [
    ("side", Place::Aside),
    ("sang-mot-ben", Place::Aside),
    ("mot-ben", Place::Aside),
    ("trai", Place::Left),
    ("left-half", Place::Left),
    ("phai", Place::Right),
    ("right-half", Place::Right),
    ("tren", Place::Top),
    ("duoi", Place::Bottom),
    ("topleft", Place::TopLeft),
    ("topright", Place::TopRight),
    ("bottomleft", Place::BottomLeft),
    ("bottomright", Place::BottomRight),
    ("middle", Place::Center),
    ("centre", Place::Center),
    ("giua", Place::Center),
    ("other-screen", Place::Other),
    ("next", Place::Other),
    ("maximize", Place::Max),
    ("full", Place::Max),
    ("minimize", Place::Min),
    ("hide", Place::Min),
    ("normal", Place::Restore),
    ("show", Place::Front),
];

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Place::At { x, y } = self {
            return write!(f, "{x},{y}");
        }
        let n = NAMES.iter().find(|(_, p)| p == self).map_or("", |(n, _)| n);
        f.write_str(n)
    }
}

/// The words after the window's name.
pub fn parse(words: &[&str]) -> Result<Place, String> {
    let nums: Vec<&str> = words
        .iter()
        .flat_map(|w| w.split(','))
        .filter(|w| !w.is_empty())
        .collect();
    if let [x, y] = nums[..]
        && let (Ok(x), Ok(y)) = (x.parse(), y.parse())
    {
        return Ok(Place::At { x, y });
    }
    let w = fold(&words.join("-")).replace('_', "-");
    NAMES
        .iter()
        .chain(ALSO.iter())
        .find(|(n, _)| *n == w)
        .map(|(_, p)| *p)
        .ok_or_else(|| {
            format!(
                "window: không hiểu chỗ \"{}\" (aside, left, right, top, bottom, top-left, top-right, bottom-left, \
                 bottom-right, center, other, max, min, restore, front hoặc X,Y)",
                words.join(" ")
            )
        })
}

fn overlap(a: Rect, b: Rect) -> i64 {
    let w = (a.right().min(b.right()) - a.x.max(b.x)).max(0) as i64;
    let h = (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0) as i64;
    w * h
}

/// `r` moved (and shrunk if it must) so it lies inside `area`.
pub fn fit(r: Rect, area: Rect) -> Rect {
    let (w, h) = (r.w.min(area.w), r.h.min(area.h));
    Rect {
        x: r.x.clamp(area.x, area.right() - w),
        y: r.y.clamp(area.y, area.bottom() - h),
        w,
        h,
    }
}

/// The rectangle `to` means for a window now at `win`, on a screen whose
/// free area (no taskbar) is `area`. `avoid` is the window being worked on.
/// None for a place that is a state, not a rectangle.
pub fn rect(to: Place, win: Rect, area: Rect, avoid: Option<Rect>) -> Option<Rect> {
    let (hw, hh) = (area.w / 2, area.h / 2);
    let r = |x: i32, y: i32, w: i32, h: i32| Some(Rect { x, y, w, h });
    match to {
        Place::Left => r(area.x, area.y, hw, area.h),
        Place::Right => r(area.x + area.w - hw, area.y, hw, area.h),
        Place::Top => r(area.x, area.y, area.w, hh),
        Place::Bottom => r(area.x, area.y + area.h - hh, area.w, hh),
        Place::TopLeft => r(area.x, area.y, hw, hh),
        Place::TopRight => r(area.x + area.w - hw, area.y, hw, hh),
        Place::BottomLeft => r(area.x, area.y + area.h - hh, hw, hh),
        Place::BottomRight => r(area.x + area.w - hw, area.y + area.h - hh, hw, hh),
        Place::Center => {
            let (w, h) = (win.w.min(area.w), win.h.min(area.h));
            r(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h)
        }
        Place::Aside => {
            // At most 45% of the width, its own shape kept.
            let w = win.w.min(area.w * 45 / 100);
            let h = (win.h as i64 * w as i64 / win.w.max(1) as i64) as i32;
            let base = fit(
                Rect {
                    x: win.x,
                    y: win.y,
                    w,
                    h: h.max(area.h / 4),
                },
                area,
            );
            let right = Rect {
                x: area.right() - base.w,
                ..base
            };
            let left = Rect { x: area.x, ..base };
            // Equal (a maximised window is behind): the right side, where
            // text rarely starts.
            let hide = |c: Rect| avoid.map_or(0, |a| overlap(c, a));
            Some(if hide(left) < hide(right) { left } else { right })
        }
        Place::Other | Place::Max | Place::Min | Place::Restore | Place::Front | Place::At { .. } => None,
    }
}

/// Words that say "a window", not which one.
const WINDOW_WORDS: [&str; 8] = [
    "cua so",
    "ung dung",
    "chuong trinh",
    "app",
    "window",
    "trang",
    "cai",
    "the",
];

/// Other names people use for a window, and what is in its title.
const CALLED: [(&str, &str); 5] = [
    ("bang trang", "bang ve"),
    ("board", "bang ve"),
    ("whiteboard", "bang ve"),
    ("drawing board", "bang ve"),
    ("yui board", "bang ve"),
];

/// Which of the windows (title, exe), front first, a name means.
pub fn which(name: &str, windows: &[(&str, &str)]) -> Option<usize> {
    let split = |s: &str| -> Vec<String> {
        fold(s)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(String::from)
            .collect()
    };
    let mut want = split(name).join(" ");
    while let Some(r) = WINDOW_WORDS.iter().find_map(|w| want.strip_prefix(&format!("{w} "))) {
        want = r.to_string();
    }
    if let Some((_, w)) = CALLED.iter().find(|(c, _)| *c == want) {
        want = w.to_string();
    }
    let want = split(&want);
    if want.is_empty() {
        return None;
    }
    let mut best: Option<(i32, usize)> = None;
    for (i, (title, exe)) in windows.iter().enumerate() {
        let (t, e) = (split(title), split(exe.to_lowercase().trim_end_matches(".exe")));
        let s = if t == want {
            5
        } else if e == want {
            4
        } else if t.windows(want.len()).any(|w| w == want) {
            3
        } else if want.iter().all(|w| t.contains(w) || e.contains(w)) {
            2
        } else if want.concat().len() >= 4 && (t.concat().contains(&want.concat()) || e.concat() == want.concat()) {
            1
        } else {
            continue;
        };
        if best.is_none_or(|(b, _)| s > b) {
            best = Some((s, i));
        }
    }
    best.map(|(_, i)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1032,
    };

    #[test]
    fn places_parse_and_print_back() {
        for (n, p) in NAMES {
            assert_eq!(parse(&[n]), Ok(p));
            assert_eq!(p.to_string(), n);
        }
        assert_eq!(parse(&["top", "left"]), Ok(Place::TopLeft));
        assert_eq!(parse(&["sang", "một", "bên"]), Ok(Place::Aside));
        assert_eq!(parse(&["phải"]), Ok(Place::Right));
        assert_eq!(parse(&["100,50"]), Ok(Place::At { x: 100, y: 50 }));
        assert_eq!(parse(&["100", "50"]), Ok(Place::At { x: 100, y: 50 }));
        assert!(parse(&["đâu", "đó"]).is_err());
        assert!(parse(&[]).is_err());
    }

    #[test]
    fn halves_and_quarters_fill_the_free_area() {
        let win = Rect {
            x: 300,
            y: 200,
            w: 800,
            h: 600,
        };
        let l = rect(Place::Left, win, AREA, None).unwrap();
        let r = rect(Place::Right, win, AREA, None).unwrap();
        assert_eq!((l.x, l.right(), r.x, r.right()), (0, 960, 960, 1920));
        assert_eq!((l.h, r.h), (1032, 1032));
        let q = rect(Place::BottomRight, win, AREA, None).unwrap();
        assert_eq!((q.right(), q.bottom()), (1920, 1032));
        assert_eq!(rect(Place::Max, win, AREA, None), None);
    }

    #[test]
    fn aside_takes_the_side_that_hides_less() {
        let board = Rect {
            x: 360,
            y: 100,
            w: 1200,
            h: 820,
        };
        // A document on the left half: the board goes right.
        let doc = Rect {
            x: 0,
            y: 0,
            w: 960,
            h: 1032,
        };
        let r = rect(Place::Aside, board, AREA, Some(doc)).unwrap();
        assert_eq!(r.right(), 1920);
        assert!(r.w <= 864 && r.x >= 960, "{r:?}");
        // The same document on the right half: it goes left.
        let doc = Rect { x: 960, ..doc };
        assert_eq!(rect(Place::Aside, board, AREA, Some(doc)).unwrap().x, 0);
        // A maximised one behind: right, and still on the screen.
        let r = rect(Place::Aside, board, AREA, Some(AREA)).unwrap();
        assert_eq!(r.right(), 1920);
        assert!(r.y >= 0 && r.bottom() <= 1032);
    }

    #[test]
    fn center_and_fit_never_leave_the_screen() {
        let huge = Rect {
            x: -50,
            y: -50,
            w: 3000,
            h: 2000,
        };
        assert_eq!(rect(Place::Center, huge, AREA, None), Some(AREA));
        assert_eq!(fit(huge, AREA), AREA);
        let off = Rect {
            x: 1800,
            y: 900,
            w: 400,
            h: 300,
        };
        let f = fit(off, AREA);
        assert_eq!((f.right(), f.bottom()), (1920, 1032));
    }

    #[test]
    fn a_window_is_found_by_the_name_people_use() {
        let w = [
            ("Báo cáo.docx - Word", "WINWORD.EXE"),
            ("YouTube - Google Chrome", "chrome.exe"),
            ("Yui: bảng vẽ", "yui-bar.exe"),
            ("Word là gì? - Google Chrome", "chrome.exe"),
        ];
        assert_eq!(which("bảng vẽ", &w), Some(2));
        assert_eq!(which("Bảng trắng", &w), Some(2));
        assert_eq!(which("cửa sổ Chrome", &w), Some(1));
        assert_eq!(which("Word", &w), Some(0));
        assert_eq!(which("bao cao", &w), Some(0));
        assert_eq!(which("You Tube", &w), Some(1));
        assert_eq!(which("Zalo", &w), None);
        assert_eq!(which("", &w), None);
    }
}
