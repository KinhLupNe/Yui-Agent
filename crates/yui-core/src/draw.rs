//! Layer 1: annotations Yui draws over the screen (design 7.1, 7.2).
//!
//! ```text
//! box #N ["nhãn"] | box X Y W H ["nhãn"]    frame a target (prefer #N)
//! circle X Y R                              a circle
//! circle X Y W H ["nhãn"]                   an oval around that box
//! highlight X Y W H                         highlighter over exactly that box
//! line X1 Y1 X2 Y2                          a straight line
//! arrow X1 Y1 X2 Y2 ["nhãn"]                a curved arrow to the second point
//! step K X Y ["nhãn"]                       numbered step badge
//! label X Y "chữ"                           a short label
//! card X Y "chữ"                            a glass card with text
//! pen X Y DX DY DX DY ...                   a hand-drawn stroke (relative steps)
//! erase @id | clear                         remove one shape, or all
//! ```
//!
//! The extended group (design 7.3, phase 6):
//!
//! ```text
//! marker X Y DX DY ...                      a highlighter stroke (wide, see-through)
//! pin X Y "chữ"                             a quick label tied to a point
//! eraser X Y DX DY ...                      erase what the swept path touches
//! select X Y DX DY ...                      lasso: pick what lies inside the loop
//! copy | cut | paste X Y                    copy or cut the picked shapes, paste at X Y
//! ```
//!
//! Every shape takes an optional colour last: accent, red, green, blue,
//! yellow, white or `#RRGGBB`. Units are pixels of the image the model saw,
//! like click targets; the conversion to physical pixels happens only when
//! drawing. Pure: parsing, the scene (ids, limit, fades) and the software
//! rendering are tested on any OS. Text comes in as coverage masks from the
//! platform (GDI on Windows).

use std::fmt;

use crate::art::{Canvas, Rgba};
use crate::note::{self, Area, Lay};
use crate::pic;

/// Most shapes on screen at once (design 7.2, `draw_limit`).
pub const MAX_SHAPES: usize = 24;
/// Fade in and out (design 7.2, after Freefall).
pub const FADE_IN_MS: f64 = 150.0;
pub const FADE_OUT_MS: f64 = 800.0;
/// Largest coordinate accepted, in image pixels.
pub const MAX_COORD: i32 = 10_000;
/// Longest text on a shape.
pub const MAX_TEXT: usize = 200;
/// Most points in one pen stroke.
pub const MAX_PEN_POINTS: usize = 400;

/// Stroke width at 100% scale, in physical pixels (design 7.2).
const STROKE: f64 = 3.0;
/// A highlighter stroke's width at 100% scale (image pixels).
const MARKER_WIDTH: f64 = 16.0;
/// How see-through a highlighter is.
const MARKER_ALPHA: f32 = 0.38;
/// How near (image pixels) a sweep must pass to erase a shape.
pub const SWEEP_TOL: f64 = 8.0;

/// Text sizes (design UI 2.2), in points at 100 % scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Level {
    LargeTitle,
    Title1,
    Title2,
    Title3,
    Headline,
    #[default]
    Callout,
    Subheadline,
    Footnote,
    Caption1,
    Caption2,
}

impl Level {
    pub const ALL: [(&'static str, Level); 10] = [
        ("largetitle", Level::LargeTitle),
        ("title1", Level::Title1),
        ("title2", Level::Title2),
        ("title3", Level::Title3),
        ("headline", Level::Headline),
        ("callout", Level::Callout),
        ("subheadline", Level::Subheadline),
        ("footnote", Level::Footnote),
        ("caption1", Level::Caption1),
        ("caption2", Level::Caption2),
    ];

    pub fn parse(w: &str) -> Option<Level> {
        let w = w.to_ascii_lowercase();
        Level::ALL.iter().find(|(n, _)| *n == w).map(|(_, l)| *l)
    }

    pub fn name(self) -> &'static str {
        Level::ALL
            .iter()
            .find(|(_, l)| *l == self)
            .map_or("callout", |(n, _)| n)
    }

    /// (points, bold by default)
    pub fn metrics(self) -> (f64, bool) {
        match self {
            Level::LargeTitle => (34.0, true),
            Level::Title1 => (28.0, true),
            Level::Title2 => (22.0, true),
            Level::Title3 => (20.0, false),
            Level::Headline => (17.0, true),
            Level::Callout => (16.0, false),
            Level::Subheadline => (15.0, false),
            Level::Footnote => (13.0, false),
            Level::Caption1 => (12.0, false),
            Level::Caption2 => (11.0, false),
        }
    }
}

/// A text size and whether it is emphasized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub level: Level,
    pub bold: bool,
}

impl Style {
    /// (points, bold)
    pub fn font(self) -> (f64, bool) {
        let (pt, b) = self.level.metrics();
        (pt, b || self.bold)
    }

    fn words(self) -> String {
        let mut w = String::new();
        if self.level != Level::Callout {
            w.push(' ');
            w.push_str(self.level.name());
        }
        if self.bold {
            w.push_str(" bold");
        }
        w
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Anchor {
    /// `#N`: follows the element of the table.
    Element(u32),
    /// `X Y W H` in image pixels.
    Rect { x: i32, y: i32, w: i32, h: i32 },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Box {
        at: Anchor,
        label: Option<String>,
        color: Option<String>,
    },
    Circle {
        x: i32,
        y: i32,
        r: i32,
        color: Option<String>,
    },
    /// `circle #N`: a hand-drawn oval around the element, following it.
    Oval {
        on: u32,
        label: Option<String>,
        color: Option<String>,
    },
    /// `circle X Y W H`: a hand-drawn oval around a box on the image (the
    /// real frame of a thing found by name: a wide title, a button).
    Ring {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        label: Option<String>,
        color: Option<String>,
    },
    /// `highlight X Y W H`: highlighter ink over exactly that box, so a line
    /// of text is covered top to bottom whatever its size.
    Highlight {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        color: Option<String>,
    },
    Line {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        color: Option<String>,
    },
    Arrow {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        label: Option<String>,
        color: Option<String>,
    },
    Step {
        k: u32,
        x: i32,
        y: i32,
        /// `step K #N`: on the element's top-left corner (x, y unused).
        on: Option<u32>,
        label: Option<String>,
        color: Option<String>,
    },
    Label {
        x: i32,
        y: i32,
        text: String,
        color: Option<String>,
    },
    Card {
        x: i32,
        y: i32,
        /// Wrap width in image pixels (one line when None).
        w: Option<i32>,
        text: String,
        style: Style,
    },
    Pen {
        x: i32,
        y: i32,
        steps: Vec<(i32, i32)>,
        color: Option<String>,
    },
    /// Text on the screen, with a soft shadow; wrapped at `w` when given.
    Text {
        x: i32,
        y: i32,
        w: Option<i32>,
        text: String,
        style: Style,
        color: Option<String>,
    },
    /// A frosted glass panel, to put text on or group notes.
    Platter {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        color: Option<String>,
    },
    /// What Yui says, as a caption at the bottom of the screen, typed out.
    Caption { text: String },
    /// A highlighter stroke: wide and see-through, yellow unless told.
    Marker {
        x: i32,
        y: i32,
        steps: Vec<(i32, i32)>,
        color: Option<String>,
    },
    /// A quick label tied to a point: a dot on the point, the text beside it.
    Pin {
        x: i32,
        y: i32,
        text: String,
        color: Option<String>,
    },
    /// `note X Y W H ["text"]`: words about the thing with that frame, set
    /// where they hide nothing, and a curved line to its edge
    /// ([`crate::note`]).
    Note {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        text: Option<String>,
        color: Option<String>,
        /// Where it was put; chosen when it goes on the screen.
        lay: Option<Lay>,
    },
    /// Curves with a colour inside and ink on them: a named part of a
    /// picture ([`crate::pic`]).
    Path(Box<pic::Path>),
}

/// Editing what is drawn (design 7.3): erase by sweeping, pick with a
/// lasso, copy, cut and paste.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// Erase every shape the path passes over.
    Sweep(Vec<(i32, i32)>),
    /// Pick every shape inside the closed loop.
    Select(Vec<(i32, i32)>),
    Copy,
    Cut,
    /// Paste what was copied so its box's top-left corner lands on X Y.
    Paste {
        x: i32,
        y: i32,
    },
    /// Move, scale, turn or drop every part of a named thing.
    Group(pic::Group),
    /// The colour of the paper (a board has one, the screen does not).
    Paper(String),
}

impl fmt::Display for Edit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = |f: &mut fmt::Formatter<'_>, verb: &str, pts: &[(i32, i32)]| -> fmt::Result {
            write!(f, "{verb}")?;
            for (i, (x, y)) in pts.iter().enumerate() {
                if i == 0 {
                    write!(f, " {x} {y}")?;
                } else {
                    let (px, py) = pts[i - 1];
                    write!(f, " {} {}", x - px, y - py)?;
                }
            }
            Ok(())
        };
        match self {
            Edit::Sweep(p) => path(f, "eraser", p),
            Edit::Select(p) => path(f, "select", p),
            Edit::Copy => write!(f, "copy"),
            Edit::Cut => write!(f, "cut"),
            Edit::Paste { x, y } => write!(f, "paste {x} {y}"),
            Edit::Group(g) => write!(f, "{g}"),
            Edit::Paper(c) => write!(f, "paper {c}"),
        }
    }
}

impl Edit {
    /// The same edit in other coordinates (see [`Shape::mapped`]).
    pub fn mapped(&self, f: &dyn Fn(f64, f64) -> (f64, f64)) -> Edit {
        let p = |(x, y): (i32, i32)| {
            let (a, b) = f(x as f64, y as f64);
            (a.round() as i32, b.round() as i32)
        };
        match self {
            Edit::Sweep(v) => Edit::Sweep(v.iter().copied().map(p).collect()),
            Edit::Select(v) => Edit::Select(v.iter().copied().map(p).collect()),
            Edit::Paste { x, y } => {
                let (x, y) = p((*x, *y));
                Edit::Paste { x, y }
            }
            Edit::Group(pic::Group {
                name,
                op: pic::Op::Move(x, y),
            }) => {
                let ((ox, oy), (tx, ty)) = (f(0.0, 0.0), f(*x, *y));
                Edit::Group(pic::Group {
                    name: name.clone(),
                    op: pic::Op::Move(tx - ox, ty - oy),
                })
            }
            e => e.clone(),
        }
    }
}

/// Verbs that edit what is drawn.
pub const EDIT_VERBS: [&str; 5] = ["eraser", "select", "copy", "cut", "paste"];

/// `X Y DX DY ...` as absolute points.
fn walk(x: i32, y: i32, steps: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut pts = vec![(x, y)];
    for (dx, dy) in steps {
        let (lx, ly) = *pts.last().unwrap_or(&(x, y));
        pts.push((lx + dx, ly + dy));
    }
    pts
}

/// Parse an edit: `eraser`/`select` take X Y then DX DY pairs, `paste`
/// takes X Y, `copy` and `cut` take nothing.
pub fn parse_edit(verb: &str, nums: &[&str]) -> Result<Edit, String> {
    let v: Vec<i32> = nums.iter().map(|n| coord(n, verb)).collect::<Result<_, _>>()?;
    match verb {
        "eraser" | "select" => {
            let least = if verb == "select" { 8 } else { 4 };
            if v.len() < least || !v.len().is_multiple_of(2) {
                return Err(if verb == "select" {
                    "select: cần X Y rồi ít nhất 3 cặp DX DY (một vòng khép kín)".into()
                } else {
                    "eraser: cần X Y rồi từng cặp DX DY".into()
                });
            }
            if v.len() / 2 > MAX_PEN_POINTS {
                return Err(format!("{verb}: quá {MAX_PEN_POINTS} điểm"));
            }
            let steps: Vec<(i32, i32)> = v[2..].chunks(2).map(|c| (c[0], c[1])).collect();
            let pts = walk(v[0], v[1], &steps);
            Ok(if verb == "select" {
                Edit::Select(pts)
            } else {
                Edit::Sweep(pts)
            })
        }
        "paste" => match v.as_slice() {
            [x, y] => Ok(Edit::Paste { x: *x, y: *y }),
            _ => Err("paste: cần X Y".into()),
        },
        "copy" | "cut" if v.is_empty() => Ok(if verb == "copy" { Edit::Copy } else { Edit::Cut }),
        "copy" | "cut" => Err(format!("{verb}: không nhận số; chọn trước bằng select")),
        _ => Err(format!("không biết lệnh sửa \"{verb}\"")),
    }
}

fn dist_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let len2 = (vx * vx + vy * vy).max(1e-9);
    let t = (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / len2).clamp(0.0, 1.0);
    ((a.0 + vx * t - p.0).powi(2) + (a.1 + vy * t - p.1).powi(2)).sqrt()
}

fn segments_cross(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let o = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    let (d1, d2, d3, d4) = (o(c, d, a), o(c, d, b), o(a, b, c), o(a, b, d));
    (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0)
}

/// Whether point `p` is inside the closed polygon (even-odd rule).
fn inside(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut on = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            on = !on;
        }
    }
    on
}

impl Shape {
    pub fn verb(&self) -> &'static str {
        match self {
            Shape::Box { .. } => "box",
            Shape::Circle { .. } | Shape::Oval { .. } | Shape::Ring { .. } => "circle",
            Shape::Highlight { .. } => "highlight",
            Shape::Line { .. } => "line",
            Shape::Arrow { .. } => "arrow",
            Shape::Step { .. } => "step",
            Shape::Label { .. } => "label",
            Shape::Card { .. } => "card",
            Shape::Pen { .. } => "pen",
            Shape::Text { .. } => "text",
            Shape::Platter { .. } => "platter",
            Shape::Caption { .. } => "caption",
            Shape::Marker { .. } => "marker",
            Shape::Pin { .. } => "pin",
            Shape::Note { .. } => "note",
            Shape::Path(_) => "path",
        }
    }

    /// The points the shape is drawn through, in image pixels (None for a
    /// shape tied to an element or a caption: they have no fixed place).
    pub fn outline(&self) -> Option<Vec<(f64, f64)>> {
        let f = |v: Vec<(i32, i32)>| v.into_iter().map(|(x, y)| (x as f64, y as f64)).collect();
        Some(match self {
            Shape::Path(p) => p.outline(),
            Shape::Box {
                at: Anchor::Rect { x, y, w, h },
                ..
            }
            | Shape::Highlight { x, y, w, h, .. } => {
                f(vec![(*x, *y), (x + w, *y), (x + w, y + h), (*x, y + h), (*x, *y)])
            }
            Shape::Circle { x, y, r, .. } => (0..=24)
                .map(|i| {
                    let a = i as f64 / 24.0 * std::f64::consts::TAU;
                    (*x as f64 + *r as f64 * a.cos(), *y as f64 + *r as f64 * a.sin())
                })
                .collect(),
            Shape::Ring { x, y, w, h, .. } => {
                let (cx, cy) = (*x as f64 + *w as f64 / 2.0, *y as f64 + *h as f64 / 2.0);
                (0..=24)
                    .map(|i| {
                        let a = i as f64 / 24.0 * std::f64::consts::TAU;
                        (cx + *w as f64 / 2.0 * a.cos(), cy + *h as f64 / 2.0 * a.sin())
                    })
                    .collect()
            }
            Shape::Line { x1, y1, x2, y2, .. } | Shape::Arrow { x1, y1, x2, y2, .. } => f(vec![(*x1, *y1), (*x2, *y2)]),
            Shape::Platter { x1, y1, x2, y2, .. } => {
                f(vec![(*x1, *y1), (*x2, *y1), (*x2, *y2), (*x1, *y2), (*x1, *y1)])
            }
            Shape::Pen { x, y, steps, .. } | Shape::Marker { x, y, steps, .. } => f(walk(*x, *y, steps)),
            Shape::Step { on: None, x, y, .. } | Shape::Pin { x, y, .. } => f(vec![(*x, *y)]),
            Shape::Label { x, y, text, .. } => {
                let w = (text.chars().count() as i32 * 8).max(16);
                f(vec![(*x, *y), (x + w, *y), (x + w, y + 22), (*x, y + 22), (*x, *y)])
            }
            Shape::Card { x, y, w, text, .. } | Shape::Text { x, y, w, text, .. } => {
                let w = w.unwrap_or((text.chars().count() as i32 * 9).max(40));
                f(vec![(*x, *y), (x + w, *y), (x + w, y + 40), (*x, y + 40), (*x, *y)])
            }
            // The words and the line, not the thing they are about.
            Shape::Note { x, y, w, h, lay, .. } => match lay {
                Some(l) => {
                    let b = l.words;
                    let mut v = vec![
                        (b.x, b.y),
                        (b.x + b.w, b.y),
                        (b.x + b.w, b.y + b.h),
                        (b.x, b.y + b.h),
                        (b.x, b.y),
                    ];
                    v.extend(note::along(&l.line, 12));
                    v
                }
                None => f(vec![(*x, *y), (x + w, *y), (x + w, y + h), (*x, y + h), (*x, *y)]),
            },
            Shape::Box { .. } | Shape::Oval { .. } | Shape::Step { .. } | Shape::Caption { .. } => return None,
        })
    }

    /// The same shape moved by (dx, dy) image pixels; None for one that
    /// cannot move (tied to an element, or a caption).
    pub fn moved(&self, dx: i32, dy: i32) -> Option<Shape> {
        let mut s = self.clone();
        match &mut s {
            Shape::Box {
                at: Anchor::Rect { x, y, .. },
                ..
            }
            | Shape::Circle { x, y, .. }
            | Shape::Ring { x, y, .. }
            | Shape::Highlight { x, y, .. }
            | Shape::Step { on: None, x, y, .. }
            | Shape::Label { x, y, .. }
            | Shape::Card { x, y, .. }
            | Shape::Text { x, y, .. }
            | Shape::Pen { x, y, .. }
            | Shape::Marker { x, y, .. }
            | Shape::Pin { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Shape::Line { x1, y1, x2, y2, .. }
            | Shape::Arrow { x1, y1, x2, y2, .. }
            | Shape::Platter { x1, y1, x2, y2, .. } => {
                *x1 += dx;
                *y1 += dy;
                *x2 += dx;
                *y2 += dy;
            }
            Shape::Note { x, y, lay, .. } => {
                *x += dx;
                *y += dy;
                *lay = lay.map(|l| l.moved(dx as f64, dy as f64));
            }
            Shape::Path(p) => {
                let a = kurbo::Affine::translate((dx as f64, dy as f64));
                **p = p.mapped(a, 1.0);
            }
            Shape::Box { .. } | Shape::Oval { .. } | Shape::Step { .. } | Shape::Caption { .. } => return None,
        }
        Some(s)
    }

    /// Whether a sweep along `path` touches the shape (within `tol` px).
    pub fn swept_by(&self, path: &[(f64, f64)], tol: f64) -> bool {
        let Some(pts) = self.outline() else { return false };
        let segs: Vec<((f64, f64), (f64, f64))> = if pts.len() == 1 {
            vec![(pts[0], pts[0])]
        } else {
            pts.windows(2).map(|w| (w[0], w[1])).collect()
        };
        let reach = tol
            + if let Shape::Marker { .. } = self {
                MARKER_WIDTH / 2.0
            } else {
                0.0
            };
        let path_segs: Vec<((f64, f64), (f64, f64))> = if path.len() == 1 {
            vec![(path[0], path[0])]
        } else {
            path.windows(2).map(|w| (w[0], w[1])).collect()
        };
        path_segs.iter().any(|&(a, b)| {
            segs.iter().any(|&(c, d)| {
                segments_cross(a, b, c, d)
                    || dist_to_segment(a, c, d) <= reach
                    || dist_to_segment(b, c, d) <= reach
                    || dist_to_segment(c, a, b) <= reach
                    || dist_to_segment(d, a, b) <= reach
            })
        })
    }

    /// Whether the shape lies inside the loop (most of its points do).
    pub fn inside(&self, poly: &[(f64, f64)]) -> bool {
        let Some(pts) = self.outline() else { return false };
        let n = pts.iter().filter(|p| inside(**p, poly)).count();
        n * 2 > pts.len()
    }

    /// The same shape in other coordinates: places go through `f`, lengths
    /// (radius, width, pen steps) are multiplied by `k`. None for a shape
    /// tied to an element or a caption.
    pub fn mapped(&self, f: &dyn Fn(f64, f64) -> (f64, f64), k: f64) -> Option<Shape> {
        let p = |x: &mut i32, y: &mut i32| {
            let (a, b) = f(*x as f64, *y as f64);
            *x = a.round() as i32;
            *y = b.round() as i32;
        };
        let l = |v: &mut i32| *v = (*v as f64 * k).round() as i32;
        let mut s = self.clone();
        match &mut s {
            Shape::Box {
                at: Anchor::Rect { x, y, w, h },
                ..
            }
            | Shape::Ring { x, y, w, h, .. }
            | Shape::Highlight { x, y, w, h, .. } => {
                p(x, y);
                l(w);
                l(h);
            }
            // Another surface: a place is chosen again there.
            Shape::Note { x, y, w, h, lay, .. } => {
                p(x, y);
                l(w);
                l(h);
                *lay = None;
            }
            Shape::Circle { x, y, r, .. } => {
                p(x, y);
                l(r);
            }
            Shape::Line { x1, y1, x2, y2, .. }
            | Shape::Arrow { x1, y1, x2, y2, .. }
            | Shape::Platter { x1, y1, x2, y2, .. } => {
                p(x1, y1);
                p(x2, y2);
            }
            Shape::Step { on: None, x, y, .. } | Shape::Label { x, y, .. } | Shape::Pin { x, y, .. } => p(x, y),
            Shape::Card { x, y, w, .. } | Shape::Text { x, y, w, .. } => {
                p(x, y);
                if let Some(w) = w {
                    l(w);
                }
            }
            Shape::Pen { x, y, steps, .. } | Shape::Marker { x, y, steps, .. } => {
                p(x, y);
                for (dx, dy) in steps.iter_mut() {
                    l(dx);
                    l(dy);
                }
            }
            Shape::Path(q) => {
                // Straight maps only: where the corners go says it all.
                let (o, x, y) = (f(0.0, 0.0), f(1.0, 0.0), f(0.0, 1.0));
                let a = kurbo::Affine::new([x.0 - o.0, x.1 - o.1, y.0 - o.0, y.1 - o.1, o.0, o.1]);
                **q = q.mapped(a, k);
            }
            Shape::Box { .. } | Shape::Oval { .. } | Shape::Step { .. } | Shape::Caption { .. } => return None,
        }
        Some(s)
    }

    /// The smallest box around the shape: (x0, y0, x1, y1).
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let pts = self.outline()?;
        let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (x, y) in pts {
            b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
        }
        Some(b)
    }

    fn color_name(&self) -> Option<&str> {
        match self {
            Shape::Box { color, .. }
            | Shape::Circle { color, .. }
            | Shape::Ring { color, .. }
            | Shape::Highlight { color, .. }
            | Shape::Oval { color, .. }
            | Shape::Line { color, .. }
            | Shape::Arrow { color, .. }
            | Shape::Step { color, .. }
            | Shape::Label { color, .. }
            | Shape::Pen { color, .. }
            | Shape::Text { color, .. }
            | Shape::Marker { color, .. }
            | Shape::Pin { color, .. }
            | Shape::Note { color, .. }
            | Shape::Platter { color, .. } => color.as_deref(),
            Shape::Card { .. } | Shape::Caption { .. } | Shape::Path(_) => None,
        }
    }

    pub fn color(&self) -> Rgba {
        let default = if let Shape::Marker { .. } | Shape::Highlight { .. } = self {
            crate::art::AMBER
        } else {
            crate::art::ACCENT
        };
        self.color_name().and_then(parse_color).unwrap_or(default)
    }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let opt = |s: &Option<String>| s.as_ref().map(|s| format!(" {}", quote(s))).unwrap_or_default();
        match self {
            Shape::Box { at, label, .. } => match at {
                Anchor::Element(n) => write!(f, "box #{n}{}", opt(label)),
                Anchor::Rect { x, y, w, h } => write!(f, "box {x} {y} {w} {h}{}", opt(label)),
            },
            Shape::Circle { x, y, r, .. } => write!(f, "circle {x} {y} {r}"),
            Shape::Ring { x, y, w, h, label, .. } => write!(f, "circle {x} {y} {w} {h}{}", opt(label)),
            Shape::Highlight { x, y, w, h, .. } => write!(f, "highlight {x} {y} {w} {h}"),
            Shape::Oval { on, label, .. } => write!(f, "circle #{on}{}", opt(label)),
            Shape::Line { x1, y1, x2, y2, .. } => write!(f, "line {x1} {y1} {x2} {y2}"),
            Shape::Arrow {
                x1, y1, x2, y2, label, ..
            } => write!(f, "arrow {x1} {y1} {x2} {y2}{}", opt(label)),
            Shape::Step {
                k, on: Some(n), label, ..
            } => write!(f, "step {k} #{n}{}", opt(label)),
            Shape::Step { k, x, y, label, .. } => write!(f, "step {k} {x} {y}{}", opt(label)),
            Shape::Label { x, y, text, .. } => write!(f, "label {x} {y} {}", quote(text)),
            Shape::Card { x, y, w, text, style } => match w {
                Some(w) => write!(f, "card {x} {y} {w} {}{}", quote(text), style.words()),
                None => write!(f, "card {x} {y} {}{}", quote(text), style.words()),
            },
            Shape::Text {
                x, y, w, text, style, ..
            } => match w {
                Some(w) => write!(f, "text {x} {y} {w} {}{}", quote(text), style.words()),
                None => write!(f, "text {x} {y} {}{}", quote(text), style.words()),
            },
            Shape::Platter { x1, y1, x2, y2, .. } => write!(f, "platter {x1} {y1} {x2} {y2}"),
            Shape::Caption { text } => write!(f, "say {}", quote(text)),
            Shape::Pen { x, y, steps, .. } | Shape::Marker { x, y, steps, .. } => {
                write!(f, "{} {x} {y}", self.verb())?;
                for (dx, dy) in steps {
                    write!(f, " {dx} {dy}")?;
                }
                Ok(())
            }
            Shape::Pin { x, y, text, .. } => write!(f, "pin {x} {y} {}", quote(text)),
            Shape::Note { x, y, w, h, text, .. } => write!(f, "note {x} {y} {w} {h}{}", opt(text)),
            Shape::Path(p) => write!(f, "{p}"),
        }?;
        if let Some(c) = self.color_name() {
            write!(f, " {c}")?;
        }
        Ok(())
    }
}

/// Named colours, and `#RRGGBB`.
pub fn parse_color(s: &str) -> Option<Rgba> {
    let named = match s.to_ascii_lowercase().as_str() {
        "accent" | "tim" | "purple" => Some(crate::art::ACCENT),
        "red" | "do" => Some(crate::art::RED),
        "green" | "xanhla" => Some(Rgba::rgb(34, 197, 94, 1.0)),
        "blue" | "xanh" => Some(Rgba::rgb(59, 130, 246, 1.0)),
        "yellow" | "vang" => Some(crate::art::AMBER),
        "white" | "trang" | "primary" => Some(crate::art::WHITE),
        "secondary" => Some(Rgba::rgb(255, 255, 255, 0.72)),
        "orange" | "cam" => Some(Rgba::rgb(249, 115, 22, 1.0)),
        "black" | "den" => Some(Rgba::rgb(17, 17, 17, 1.0)),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Rgba::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.0))
}

/// Tokens after the verb, as the command parser hands them over.
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Word(String),
    Str(String),
}

fn coord(v: &str, what: &str) -> Result<i32, String> {
    let n: i32 = v.parse().map_err(|_| format!("{what}: \"{v}\" không phải số nguyên"))?;
    if n.abs() > MAX_COORD {
        return Err(format!("{what}: {n} nằm ngoài khung ảnh"));
    }
    Ok(n)
}

fn text(s: &str, verb: &str) -> Result<String, String> {
    if s.trim().is_empty() {
        return Err(format!("{verb}: chữ rỗng"));
    }
    if s.chars().count() > MAX_TEXT {
        return Err(format!("{verb}: chữ dài quá {MAX_TEXT} ký tự"));
    }
    if s.chars().any(|c| c.is_control()) {
        return Err(format!("{verb}: chữ có ký tự điều khiển"));
    }
    Ok(s.to_string())
}

/// Parse the arguments of a draw verb (`box`, `circle`, ...).
pub fn parse(verb: &str, args: &[Arg]) -> Result<Shape, String> {
    let mut nums: Vec<&str> = Vec::new();
    let mut strings: Vec<&str> = Vec::new();
    let mut element: Option<u32> = None;
    let mut color: Option<String> = None;
    let mut style = Style::default();
    let mut styled = false;
    for (i, a) in args.iter().enumerate() {
        match a {
            Arg::Str(s) => {
                if !strings.is_empty() {
                    return Err(format!("{verb}: chỉ một chuỗi chữ"));
                }
                strings.push(s);
            }
            Arg::Word(w) if w.starts_with('#') && (i == 0 || parse_color(w).is_none()) => {
                let n: u32 = w[1..].parse().map_err(|_| format!("{verb}: \"{w}\" không phải #N"))?;
                if n == 0 {
                    return Err("#N bắt đầu từ #1".into());
                }
                // step K #N: the number comes first.
                let at = if verb == "step" { 1 } else { 0 };
                if i != at {
                    return Err(format!(
                        "{verb}: #N phải đứng {}",
                        if at == 0 { "đầu" } else { "sau số bước" }
                    ));
                }
                element = Some(n);
            }
            Arg::Word(w) if w.parse::<i64>().is_ok() => {
                if color.is_some() || !strings.is_empty() {
                    return Err(format!("{verb}: số phải đứng trước chữ và màu"));
                }
                nums.push(w);
            }
            Arg::Word(w)
                if Level::parse(w).is_some() || matches!(w.to_ascii_lowercase().as_str(), "bold" | "emphasized") =>
            {
                if let Some(l) = Level::parse(w) {
                    style.level = l;
                } else {
                    style.bold = true;
                }
                styled = true;
            }
            Arg::Word(w) => {
                if parse_color(w).is_none() {
                    return Err(format!(
                        "{verb}: không hiểu \"{w}\" (màu: accent, red, green, blue, yellow, white, #RRGGBB)"
                    ));
                }
                // A colour (and a text style) come after the numbers and text.
                let rest_ok = args[i + 1..].iter().all(|a| match a {
                    Arg::Word(w) => {
                        Level::parse(w).is_some() || matches!(w.to_ascii_lowercase().as_str(), "bold" | "emphasized")
                    }
                    Arg::Str(_) => false,
                });
                if !rest_ok {
                    return Err(format!("{verb}: màu phải đứng cuối"));
                }
                color = Some(w.to_ascii_lowercase());
            }
        }
    }
    let label = strings.first().map(|s| text(s, verb)).transpose()?;
    if styled && !matches!(verb, "card" | "text") {
        return Err(format!("{verb}: cỡ chữ chỉ dùng cho text và card"));
    }
    let need = |n: usize| -> Result<Vec<i32>, String> {
        if nums.len() != n {
            return Err(format!("{verb}: cần {n} số, có {}", nums.len()));
        }
        nums.iter().map(|v| coord(v, verb)).collect()
    };
    let no_label = |l: &Option<String>| -> Result<(), String> {
        if l.is_some() {
            return Err(format!("{verb}: không nhận chữ"));
        }
        Ok(())
    };
    let shape = match verb {
        "box" => {
            let at = match element {
                Some(n) => {
                    need(0)?;
                    Anchor::Element(n)
                }
                None => {
                    let v = need(4)?;
                    if v[2] <= 0 || v[3] <= 0 {
                        return Err("box: rộng và cao phải lớn hơn 0".into());
                    }
                    Anchor::Rect {
                        x: v[0],
                        y: v[1],
                        w: v[2],
                        h: v[3],
                    }
                }
            };
            Shape::Box { at, label, color }
        }
        "step" if element.is_some() => {
            let v = need(1)?;
            if !(1..=99).contains(&v[0]) {
                return Err("step: số bước từ 1 tới 99".into());
            }
            Shape::Step {
                k: v[0] as u32,
                x: 0,
                y: 0,
                on: element,
                label,
                color,
            }
        }
        "circle" if element.is_some() => {
            need(0)?;
            Shape::Oval {
                on: element.unwrap_or(1),
                label,
                color,
            }
        }
        _ if element.is_some() => return Err(format!("{verb}: chỉ box, circle và step nhận #N")),
        "circle" if nums.len() == 4 => {
            let v = need(4)?;
            if v[2] <= 0 || v[3] <= 0 {
                return Err("circle: rộng và cao phải lớn hơn 0".into());
            }
            Shape::Ring {
                x: v[0],
                y: v[1],
                w: v[2],
                h: v[3],
                label,
                color,
            }
        }
        "note" => {
            let v = need(4)?;
            if v[2] <= 0 || v[3] <= 0 {
                return Err("note: rộng và cao phải lớn hơn 0".into());
            }
            Shape::Note {
                x: v[0],
                y: v[1],
                w: v[2],
                h: v[3],
                text: label,
                color,
                lay: None,
            }
        }
        "highlight" => {
            no_label(&label)?;
            let v = need(4)?;
            if v[2] <= 0 || v[3] <= 0 {
                return Err("highlight: rộng và cao phải lớn hơn 0".into());
            }
            Shape::Highlight {
                x: v[0],
                y: v[1],
                w: v[2],
                h: v[3],
                color,
            }
        }
        "circle" => {
            no_label(&label)?;
            let v = need(3)?;
            if v[2] <= 0 {
                return Err("circle: bán kính phải lớn hơn 0".into());
            }
            Shape::Circle {
                x: v[0],
                y: v[1],
                r: v[2],
                color,
            }
        }
        "line" => {
            no_label(&label)?;
            let v = need(4)?;
            Shape::Line {
                x1: v[0],
                y1: v[1],
                x2: v[2],
                y2: v[3],
                color,
            }
        }
        "arrow" => {
            let v = need(4)?;
            if v[0] == v[2] && v[1] == v[3] {
                return Err("arrow: hai điểm trùng nhau".into());
            }
            Shape::Arrow {
                x1: v[0],
                y1: v[1],
                x2: v[2],
                y2: v[3],
                label,
                color,
            }
        }
        "step" => {
            let v = need(3)?;
            if !(1..=99).contains(&v[0]) {
                return Err("step: số bước từ 1 tới 99".into());
            }
            Shape::Step {
                k: v[0] as u32,
                x: v[1],
                y: v[2],
                on: None,
                label,
                color,
            }
        }
        "card" | "text" => {
            let v = match nums.len() {
                3 => need(3)?,
                _ => need(2)?,
            };
            let Some(t) = label else {
                return Err(format!("{verb}: thiếu chữ trong ngoặc kép"));
            };
            let w = v.get(2).copied();
            if w.is_some_and(|w| w < 40) {
                return Err(format!("{verb}: bề rộng tối thiểu 40"));
            }
            if verb == "card" {
                if color.is_some() {
                    return Err("card: không nhận màu".into());
                }
                Shape::Card {
                    x: v[0],
                    y: v[1],
                    w,
                    text: t,
                    style,
                }
            } else {
                Shape::Text {
                    x: v[0],
                    y: v[1],
                    w,
                    text: t,
                    style,
                    color,
                }
            }
        }
        "platter" => {
            no_label(&label)?;
            let v = need(4)?;
            if v[2] - v[0] < 8 || v[3] - v[1] < 8 {
                return Err("platter: cần 2 góc X1 Y1 X2 Y2, góc thứ hai ở dưới bên phải".into());
            }
            Shape::Platter {
                x1: v[0],
                y1: v[1],
                x2: v[2],
                y2: v[3],
                color,
            }
        }
        "label" => {
            let v = need(2)?;
            let Some(t) = label else {
                return Err(format!("{verb}: thiếu chữ trong ngoặc kép"));
            };
            Shape::Label {
                x: v[0],
                y: v[1],
                text: t,
                color,
            }
        }
        "pen" | "marker" => {
            no_label(&label)?;
            if nums.len() < 4 || !nums.len().is_multiple_of(2) {
                return Err(format!("{verb}: cần X Y rồi từng cặp DX DY"));
            }
            if nums.len() / 2 > MAX_PEN_POINTS {
                return Err(format!("{verb}: quá {MAX_PEN_POINTS} điểm"));
            }
            let v: Vec<i32> = nums.iter().map(|v| coord(v, verb)).collect::<Result<_, _>>()?;
            let (x, y) = (v[0], v[1]);
            let steps = v[2..].chunks(2).map(|c| (c[0], c[1])).collect();
            if verb == "pen" {
                Shape::Pen { x, y, steps, color }
            } else {
                Shape::Marker { x, y, steps, color }
            }
        }
        "pin" => {
            let v = need(2)?;
            let Some(t) = label else {
                return Err("pin: thiếu chữ trong ngoặc kép".into());
            };
            Shape::Pin {
                x: v[0],
                y: v[1],
                text: t,
                color,
            }
        }
        _ => return Err(format!("không biết hình \"{verb}\"")),
    };
    Ok(shape)
}

/// Verbs that draw.
pub const VERBS: [&str; 14] = [
    "note",
    "box",
    "circle",
    "line",
    "arrow",
    "step",
    "label",
    "card",
    "pen",
    "text",
    "platter",
    "marker",
    "pin",
    "highlight",
];

/// How fast a caption is typed out, characters a second.
pub const CAPTION_CPS: f64 = 35.0;

/// How long a caption of `text` stays, typing included (ms).
pub fn caption_ttl(text: &str) -> f64 {
    let n = text.chars().count() as f64;
    (n / CAPTION_CPS * 1000.0 + (n * 70.0).clamp(2500.0, 9000.0)).min(14_000.0)
}

// ---------------------------------------------------------------- scene

#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub id: u32,
    pub shape: Shape,
    pub born_ms: f64,
    /// When it started fading out.
    pub dying_ms: Option<f64>,
    /// Fades out by itself this long after it was born.
    pub ttl_ms: Option<f64>,
}

/// The shapes on screen, with ids and fades. Times are milliseconds on any
/// monotonic clock.
#[derive(Debug, Default)]
pub struct Scene {
    shapes: Vec<Placed>,
    next_id: u32,
    /// Shapes picked by `select`.
    picked: Vec<u32>,
    /// What `copy` or `cut` took.
    clipboard: Vec<Shape>,
    /// Most shapes at once (the screen keeps few, a board many).
    pub limit: usize,
    /// Shapes fade by themselves this long after they appear (Live mode);
    /// None keeps them until erased.
    pub draw_ttl_ms: Option<f64>,
}

impl Scene {
    pub fn new() -> Scene {
        Scene {
            shapes: Vec::new(),
            next_id: 1,
            picked: Vec::new(),
            clipboard: Vec::new(),
            limit: MAX_SHAPES,
            draw_ttl_ms: None,
        }
    }

    fn live(&self) -> impl Iterator<Item = &Placed> {
        self.shapes.iter().filter(|p| p.dying_ms.is_none())
    }

    /// Move every shape drawn around `(x, y)` by `(dx, dy)`, keeping its id
    /// and fade: the thing it marks moved (a taskbar that re-centred).
    /// How many moved.
    pub fn shift_at(&mut self, x: f64, y: f64, dx: i32, dy: i32) -> usize {
        let mut n = 0;
        for p in self.shapes.iter_mut().filter(|p| p.dying_ms.is_none()) {
            if matches!(p.shape, Shape::Caption { .. }) {
                continue;
            }
            let Some((x0, y0, x1, y1)) = p.shape.bounds() else {
                continue;
            };
            if x < x0 || x > x1 || y < y0 || y > y1 {
                continue;
            }
            if let Some(m) = p.shape.moved(dx, dy) {
                p.shape = m;
                n += 1;
            }
        }
        n
    }

    /// Add a shape; its id (`@id`), or `draw_limit`.
    pub fn add(&mut self, mut shape: Shape, now_ms: f64) -> Result<u32, String> {
        if let Shape::Path(p) = &mut shape
            && let Some(to) = p.on.clone()
            && let Some(q) = self.part(&to)
        {
            **p = p.joined(q);
        }
        // A part drawn again takes the place of the old one, under and over
        // the same things.
        if let Shape::Path(p) = &shape
            && let Some(old) = self.shapes.iter_mut().find(|o| {
                o.dying_ms.is_none() && matches!(&o.shape, Shape::Path(q) if q.name.eq_ignore_ascii_case(&p.name))
            })
        {
            let id = old.id;
            old.shape = shape;
            old.born_ms = now_ms;
            self.rejoin(id);
            return Ok(id);
        }
        if self
            .live()
            .filter(|p| !matches!(p.shape, Shape::Caption { .. }))
            .count()
            >= self.limit.max(1)
        {
            return Err(format!(
                "draw_limit: đã có {} hình, xoá bớt (erase @id hoặc clear)",
                self.limit
            ));
        }
        // The time it takes to appear, and to read, does not count.
        let ttl_ms = self.draw_ttl_ms.map(|t| t + settle_ms(&shape));
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        // Under a part it names, else on top.
        let place = match &shape {
            Shape::Path(p) => p.under.as_ref().and_then(|name| {
                self.shapes.iter().position(|o| {
                    o.dying_ms.is_none() && matches!(&o.shape, Shape::Path(q) if q.name.eq_ignore_ascii_case(name))
                })
            }),
            _ => None,
        };
        self.shapes.insert(
            place.unwrap_or(self.shapes.len()),
            Placed {
                id,
                shape,
                born_ms: now_ms,
                dying_ms: None,
                ttl_ms,
            },
        );
        // A leg may be written before the body that will cover its top.
        self.rejoin(id);
        Ok(id)
    }

    /// The parts of pictures, the lowest first.
    pub fn parts(&self) -> Vec<&pic::Path> {
        self.live()
            .filter_map(|o| match &o.shape {
                Shape::Path(p) => Some(&**p),
                _ => None,
            })
            .collect()
    }

    fn part(&self, name: &str) -> Option<&pic::Path> {
        self.live().find_map(|o| match &o.shape {
            Shape::Path(b) if b.name.eq_ignore_ascii_case(name) => Some(&**b),
            _ => None,
        })
    }

    /// What is joined to a part that was drawn again follows it.
    fn rejoin(&mut self, id: u32) {
        let Some(Shape::Path(to)) = self.shapes.iter().find(|p| p.id == id).map(|p| p.shape.clone()) else {
            return;
        };
        for p in self.shapes.iter_mut().filter(|p| p.dying_ms.is_none()) {
            if let Shape::Path(q) = &mut p.shape
                && q.on.as_ref().is_some_and(|o| o.eq_ignore_ascii_case(&to.name))
            {
                **q = q.joined(&to);
            }
        }
    }

    /// Show what Yui says. One caption at a time: a new one replaces the
    /// last. Captions do not count against the shape limit.
    pub fn caption(&mut self, text: &str, now_ms: f64) -> u32 {
        for p in self.shapes.iter_mut() {
            if matches!(p.shape, Shape::Caption { .. }) && p.dying_ms.is_none() {
                p.dying_ms = Some(now_ms);
            }
        }
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        self.shapes.push(Placed {
            id,
            shape: Shape::Caption { text: text.to_string() },
            born_ms: now_ms,
            dying_ms: None,
            ttl_ms: Some(caption_ttl(text)),
        });
        id
    }

    /// Whether a caption is typing out or fading (only the caption band
    /// needs drawing again).
    pub fn caption_animating(&self, now_ms: f64) -> bool {
        self.shapes.iter().any(|p| match &p.shape {
            Shape::Caption { text } => {
                now_ms - p.born_ms < text.chars().count() as f64 / CAPTION_CPS * 1000.0 + FADE_IN_MS + 50.0
                    || p.dying_ms.is_some_and(|d| now_ms - d < FADE_OUT_MS)
            }
            _ => false,
        })
    }

    /// Whether a shape other than a caption is fading in or out.
    pub fn static_animating(&self, now_ms: f64) -> bool {
        self.shapes.iter().any(|p| {
            !matches!(p.shape, Shape::Caption { .. })
                && (now_ms - p.born_ms < FADE_IN_MS.max(appear_ms(&p.shape)) + 50.0
                    || p.dying_ms.is_some_and(|d| now_ms - d < FADE_OUT_MS))
        })
    }

    /// Whether everything on screen is a caption (or nothing is).
    pub fn only_captions(&self) -> bool {
        self.shapes.iter().all(|p| matches!(p.shape, Shape::Caption { .. }))
    }

    pub fn erase(&mut self, id: u32, now_ms: f64) -> Result<(), String> {
        match self.shapes.iter_mut().find(|p| p.id == id && p.dying_ms.is_none()) {
            Some(p) => {
                p.dying_ms = Some(now_ms);
                Ok(())
            }
            None => Err(format!("không có hình @{id}")),
        }
    }

    /// Apply an edit; a line for the model saying what changed.
    pub fn edit(&mut self, e: &Edit, now_ms: f64) -> Result<String, String> {
        let pts = |p: &[(i32, i32)]| p.iter().map(|(x, y)| (*x as f64, *y as f64)).collect::<Vec<_>>();
        let ids = |v: &[u32]| v.iter().map(|i| format!("@{i}")).collect::<Vec<_>>().join(" ");
        match e {
            Edit::Sweep(p) => {
                let path = pts(p);
                let hit: Vec<u32> = self
                    .live()
                    .filter(|s| s.shape.swept_by(&path, SWEEP_TOL))
                    .map(|s| s.id)
                    .collect();
                for id in &hit {
                    let _ = self.erase(*id, now_ms);
                }
                Ok(if hit.is_empty() {
                    "tẩy: đường quét không chạm hình nào".into()
                } else {
                    format!("đã tẩy {}", ids(&hit))
                })
            }
            Edit::Select(p) => {
                let poly = pts(p);
                self.picked = self.live().filter(|s| s.shape.inside(&poly)).map(|s| s.id).collect();
                Ok(if self.picked.is_empty() {
                    "chọn: trong vòng không có hình nào".into()
                } else {
                    format!("đã chọn {}", ids(&self.picked))
                })
            }
            Edit::Copy | Edit::Cut => {
                if self.picked.is_empty() {
                    return Err(format!("{e}: chưa chọn hình nào (dùng select trước)"));
                }
                let picked = self.picked.clone();
                self.clipboard = self
                    .live()
                    .filter(|s| picked.contains(&s.id))
                    .map(|s| s.shape.clone())
                    .collect();
                if matches!(e, Edit::Cut) {
                    for id in &picked {
                        let _ = self.erase(*id, now_ms);
                    }
                    self.picked.clear();
                    return Ok(format!("đã cắt {}", ids(&picked)));
                }
                Ok(format!("đã chép {}", ids(&picked)))
            }
            Edit::Paste { x, y } => {
                if self.clipboard.is_empty() {
                    return Err("paste: chưa chép/cắt gì".into());
                }
                let (mut x0, mut y0) = (f64::MAX, f64::MAX);
                for s in &self.clipboard {
                    if let Some(b) = s.bounds() {
                        x0 = x0.min(b.0);
                        y0 = y0.min(b.1);
                    }
                }
                let (dx, dy) = (*x - x0.round() as i32, *y - y0.round() as i32);
                let mut made = Vec::new();
                for s in self.clipboard.clone() {
                    if let Some(m) = s.moved(dx, dy) {
                        made.push(self.add(m, now_ms)?);
                    }
                }
                Ok(format!("đã dán thành {}", ids(&made)))
            }
            Edit::Group(g) => self.regroup(g, now_ms),
            Edit::Paper(_) => Err("paper: chỉ bảng vẽ mới có giấy".into()),
        }
    }

    /// Every live part of a named thing, changed together.
    fn regroup(&mut self, g: &pic::Group, now_ms: f64) -> Result<String, String> {
        let is =
            |p: &Placed| p.dying_ms.is_none() && matches!(&p.shape, Shape::Path(q) if pic::belongs(&q.name, &g.name));
        let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        let mut n = 0;
        for q in self.shapes.iter().filter(|p| is(p)).filter_map(|p| p.shape.bounds()) {
            b = (b.0.min(q.0), b.1.min(q.1), b.2.max(q.2), b.3.max(q.3));
            n += 1;
        }
        if n == 0 {
            let mut names: Vec<&str> = self
                .live()
                .filter_map(|p| match &p.shape {
                    Shape::Path(q) => q.name.split('/').next(),
                    _ => None,
                })
                .collect();
            names.dedup();
            return Err(format!(
                "không có phần nào tên \"{}\"; đang có: {}",
                g.name,
                names.join(", ")
            ));
        }
        match g.op {
            pic::Op::Front | pic::Op::Back => {
                let (mine, rest): (Vec<Placed>, Vec<Placed>) = self.shapes.drain(..).partition(|p| is(p));
                let (first, last) = if g.op == pic::Op::Back {
                    (mine, rest)
                } else {
                    (rest, mine)
                };
                self.shapes = first.into_iter().chain(last).collect();
            }
            pic::Op::Drop => {
                for p in self.shapes.iter_mut().filter(|p| is(p)) {
                    p.dying_ms = Some(now_ms);
                }
            }
            _ => {
                let (a, k) = pic::affine(&g.op, b);
                for p in self.shapes.iter_mut().filter(|p| is(p)) {
                    if let Shape::Path(q) = &mut p.shape {
                        **q = q.mapped(a, k);
                    }
                }
            }
        }
        Ok(format!("đã sửa {n} phần của \"{}\"", g.name))
    }

    pub fn clear(&mut self, now_ms: f64) {
        for p in self.shapes.iter_mut().filter(|p| p.dying_ms.is_none()) {
            p.dying_ms = Some(now_ms);
        }
    }

    /// Drop shapes whose fade-out ended. True while something is fading.
    pub fn tick(&mut self, now_ms: f64) -> bool {
        for p in self.shapes.iter_mut() {
            if p.dying_ms.is_none()
                && let Some(t) = p.ttl_ms
                && now_ms - p.born_ms >= t
            {
                p.dying_ms = Some(now_ms);
            }
        }
        let typing = self.shapes.iter().any(|p| match &p.shape {
            Shape::Caption { text } => now_ms - p.born_ms < text.chars().count() as f64 / CAPTION_CPS * 1000.0 + 50.0,
            _ => false,
        });
        typing || self.tick_fades(now_ms)
    }

    fn tick_fades(&mut self, now_ms: f64) -> bool {
        self.shapes
            .retain(|p| p.dying_ms.is_none_or(|d| now_ms - d < FADE_OUT_MS));
        self.shapes
            .iter()
            .any(|p| now_ms - p.born_ms < FADE_IN_MS || p.dying_ms.is_some_and(|d| now_ms - d < FADE_OUT_MS))
    }

    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty()
    }

    pub fn shapes(&self) -> &[Placed] {
        &self.shapes
    }

    /// Lines for the model: `@id <shape>` for each live shape.
    pub fn describe(&self) -> Vec<String> {
        self.live()
            .filter(|p| !matches!(p.shape, Shape::Caption { .. }))
            .map(|p| format!("@{} {}", p.id, p.shape))
            .collect()
    }
}

/// 0..1: how visible a shape is at `now_ms`.
pub fn opacity(p: &Placed, now_ms: f64) -> f32 {
    let fade_in = ((now_ms - p.born_ms) / FADE_IN_MS).clamp(0.0, 1.0);
    let fade_out = match p.dying_ms {
        Some(d) => 1.0 - ((now_ms - d) / FADE_OUT_MS).clamp(0.0, 1.0),
        None => 1.0,
    };
    (fade_in * fade_out) as f32
}

/// How fast words on the screen are written, characters a second; long ones
/// faster, so nobody waits for them.
const WRITE_CPS: f64 = 45.0;
const WRITE_MAX_MS: f64 = 1600.0;
/// A line, an arrow or a stroke is drawn in about this time.
const STROKE_MS: f64 = 340.0;

fn write_ms(t: &str) -> f64 {
    (t.chars().count() as f64 / WRITE_CPS * 1000.0).min(WRITE_MAX_MS)
}

/// How long a shape takes to be there: words are written, lines are drawn.
pub fn appear_ms(s: &Shape) -> f64 {
    match s {
        Shape::Note { text, .. } => text.as_deref().map_or(0.0, write_ms) + STROKE_MS,
        Shape::Label { text, .. } | Shape::Card { text, .. } | Shape::Text { text, .. } => write_ms(text),
        Shape::Line { .. } | Shape::Arrow { .. } | Shape::Highlight { .. } => STROKE_MS,
        Shape::Pen { .. } | Shape::Marker { .. } => 2.0 * STROKE_MS,
        _ => 0.0,
    }
}

/// The time to appear and to be read, on top of how long a shape stays.
fn settle_ms(s: &Shape) -> f64 {
    let read = match s {
        Shape::Note { text: Some(t), .. } | Shape::Card { text: t, .. } | Shape::Text { text: t, .. } => {
            t.chars().count() as f64 * 60.0
        }
        _ => 0.0,
    };
    appear_ms(s) + read
}

/// The first `part` (0..1) of a stroke, by its length.
fn first_part(pts: &[(f64, f64)], part: f64) -> Vec<(f64, f64)> {
    if part >= 1.0 || pts.len() < 2 {
        return pts.to_vec();
    }
    let long = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0).hypot(b.1 - a.1);
    let mut left = pts.windows(2).map(|w| long(w[0], w[1])).sum::<f64>() * part.max(0.0);
    let mut out = vec![pts[0]];
    for w in pts.windows(2) {
        let d = long(w[0], w[1]);
        if d >= left {
            let t = left / d.max(1e-9);
            out.push((w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t));
            break;
        }
        left -= d;
        out.push(w[1]);
    }
    out
}

/// The colour of Yui's pen.
const PEN: Rgba = Rgba::rgb(74, 52, 140, 1.0);

/// The tip of Yui's pen, where it writes or draws.
pub fn pen_tip(c: &mut Canvas, k: f64, (x, y): (f64, f64), alpha: f32) {
    let r = 5.5 * k.max(0.5);
    c.disc(x, y, r + 2.2, crate::art::WHITE.with_alpha(0.9 * alpha));
    c.disc(x, y, r, PEN.with_alpha(alpha));
    c.disc(
        x - r * 0.3,
        y - r * 0.35,
        r * 0.28,
        crate::art::WHITE.with_alpha(0.75 * alpha),
    );
}

// ---------------------------------------------------------------- render

/// A text coverage mask from the platform: one byte per pixel.
#[derive(Debug, Clone, Default)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

/// What the renderer needs from the platform, in canvas pixels.
pub trait Surface {
    /// Image pixel to canvas pixel.
    fn map(&self, x: f64, y: f64) -> (f64, f64);
    /// Physical pixels per image pixel (for sizes like radii).
    fn zoom(&self) -> f64;
    /// Physical pixels per point (the monitor's DPI scale).
    fn scale(&self) -> f64;
    /// The element `#N`'s rectangle in canvas pixels, if known.
    fn element(&self, n: u32) -> Option<(f64, f64, f64, f64)>;
    /// Text rendered white on black, `px` tall.
    fn text(&mut self, s: &str, px: f64, bold: bool) -> Mask;
    /// What is on screen under the canvas rectangle (x, y, w, h), already
    /// blurred, for frosted glass. None when the screen is not seen.
    fn backdrop(&mut self, _rect: (f64, f64, f64, f64)) -> Option<Backdrop> {
        None
    }
}

/// A blurred picture of the screen under a glass panel, stretched over it.
#[derive(Debug, Clone, Default)]
pub struct Backdrop {
    pub w: usize,
    pub h: usize,
    /// RGB 0..1, row by row.
    pub px: Vec<[f32; 3]>,
}

impl Backdrop {
    /// Bilinear sample at (u, v) in 0..1.
    pub fn sample(&self, u: f64, v: f64) -> [f32; 3] {
        if self.w == 0 || self.h == 0 {
            return [0.1, 0.1, 0.12];
        }
        let fx = (u.clamp(0.0, 1.0) * (self.w - 1) as f64) as f32;
        let fy = (v.clamp(0.0, 1.0) * (self.h - 1) as f64) as f32;
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let p = |x: usize, y: usize| self.px[y * self.w + x];
        let mut out = [0.0; 3];
        for (i, o) in out.iter_mut().enumerate() {
            let a = p(x0, y0)[i] * (1.0 - tx) + p(x1, y0)[i] * tx;
            let b = p(x0, y1)[i] * (1.0 - tx) + p(x1, y1)[i] * tx;
            *o = a * (1.0 - ty) + b * ty;
        }
        out
    }

    /// Blur an RGB crop (`w` x `h`, 3 bytes a pixel): shrink by `step`,
    /// then three box passes of radius 2 each way (close to a gaussian).
    pub fn blurred(rgb: &[u8], w: usize, h: usize, step: usize) -> Backdrop {
        let step = step.max(1);
        let (bw, bh) = (w.div_ceil(step).max(1), h.div_ceil(step).max(1));
        let mut px = vec![[0.0f32; 3]; bw * bh];
        for by in 0..bh {
            for bx in 0..bw {
                let mut acc = [0.0f32; 3];
                let mut n = 0.0;
                for y in by * step..((by + 1) * step).min(h) {
                    for x in bx * step..((bx + 1) * step).min(w) {
                        let i = (y * w + x) * 3;
                        if i + 2 < rgb.len() {
                            for (c, a) in acc.iter_mut().enumerate() {
                                *a += rgb[i + c] as f32 / 255.0;
                            }
                            n += 1.0;
                        }
                    }
                }
                if n > 0.0 {
                    px[by * bw + bx] = acc.map(|a| a / n);
                }
            }
        }
        let mut b = Backdrop { w: bw, h: bh, px };
        for _ in 0..3 {
            b.box_pass(2, true);
            b.box_pass(2, false);
        }
        b
    }

    fn box_pass(&mut self, r: usize, horizontal: bool) {
        let (w, h) = (self.w, self.h);
        let src = self.px.clone();
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0f32; 3];
                for d in 0..=2 * r {
                    let (sx, sy) = if horizontal {
                        ((x + d).saturating_sub(r).min(w - 1), y)
                    } else {
                        (x, (y + d).saturating_sub(r).min(h - 1))
                    };
                    let p = src[sy * w + sx];
                    for (a, v) in acc.iter_mut().zip(p) {
                        *a += v;
                    }
                }
                let n = (2 * r + 1) as f32;
                self.px[y * w + x] = acc.map(|a| a / n);
            }
        }
    }
}

/// A rounded rectangle outline; `rect` is (x, y, w, h).
fn stroke_rect(c: &mut Canvas, rect: (f64, f64, f64, f64), r: f64, width: f64, col: Rgba) {
    let (x, y, w, h) = rect;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let (hx, hy) = (w / 2.0 - r, h / 2.0 - r);
    let o = width + 1.0;
    c.fill_sdf((x - o, y - o, x + w + o, y + h + o), col, |px, py| {
        let qx = (px - cx).abs() - hx;
        let qy = (py - cy).abs() - hy;
        let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
        d.abs() - width / 2.0
    });
}

/// A thick segment with round caps.
pub fn segment(c: &mut Canvas, a: (f64, f64), b: (f64, f64), width: f64, col: Rgba) {
    let r = width / 2.0;
    let bx = (
        a.0.min(b.0) - r - 1.0,
        a.1.min(b.1) - r - 1.0,
        a.0.max(b.0) + r + 1.0,
        a.1.max(b.1) + r + 1.0,
    );
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let len2 = (vx * vx + vy * vy).max(1e-9);
    c.fill_sdf(bx, col, |px, py| {
        let t = (((px - a.0) * vx + (py - a.1) * vy) / len2).clamp(0.0, 1.0);
        let (qx, qy) = (a.0 + vx * t - px, a.1 + vy * t - py);
        (qx * qx + qy * qy).sqrt() - r
    });
}

/// The points of a hand-drawn oval: it starts up-left, goes once round a
/// little unevenly and overshoots its start, like a pen circling a word.
pub fn oval(cx: f64, cy: f64, rx: f64, ry: f64) -> Vec<(f64, f64)> {
    let n = 72;
    let start = -2.0_f64;
    let turn = std::f64::consts::TAU * 1.08;
    (0..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let a = start + turn * t;
            // Slightly wider at the end of the loop, so the ends do not meet.
            let k = 1.0 + 0.06 * t + 0.015 * (3.0 * a).sin();
            (cx + rx * k * a.cos(), cy + ry * k * a.sin())
        })
        .collect()
}

/// A polyline drawn as one stroke: each pixel takes its strongest coverage
/// once, so joints are not darker than the rest.
fn polyline(c: &mut Canvas, pts: &[(f64, f64)], width: f64, col: Rgba) {
    if pts.len() < 2 {
        return;
    }
    let r = width / 2.0;
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in pts {
        x0 = x0.min(p.0);
        y0 = y0.min(p.1);
        x1 = x1.max(p.0);
        y1 = y1.max(p.1);
    }
    c.fill_sdf(
        (x0 - r - 1.0, y0 - r - 1.0, x1 + r + 1.0, y1 + r + 1.0),
        col,
        |px, py| {
            let mut best = f64::MAX;
            for w in pts.windows(2) {
                let (a, b) = (w[0], w[1]);
                let (vx, vy) = (b.0 - a.0, b.1 - a.1);
                let len2 = (vx * vx + vy * vy).max(1e-9);
                let t = (((px - a.0) * vx + (py - a.1) * vy) / len2).clamp(0.0, 1.0);
                let (qx, qy) = (a.0 + vx * t - px, a.1 + vy * t - py);
                best = best.min(qx * qx + qy * qy);
            }
            best.sqrt() - r
        },
    );
}

/// Points of the gentle curve of an arrow from `a` to `b`.
pub fn arrow_curve(a: (f64, f64), b: (f64, f64)) -> Vec<(f64, f64)> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt().max(1e-9);
    // Control point off the middle, to the left of travel, 18% of the length.
    let bend = 0.18 * len;
    let ctrl = ((a.0 + b.0) / 2.0 + dy / len * bend, (a.1 + b.1) / 2.0 - dx / len * bend);
    let n = ((len / 6.0).ceil() as usize).clamp(8, 64);
    (0..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            (
                u * u * a.0 + 2.0 * u * t * ctrl.0 + t * t * b.0,
                u * u * a.1 + 2.0 * u * t * ctrl.1 + t * t * b.1,
            )
        })
        .collect()
}

fn blit_mask(c: &mut Canvas, m: &Mask, ox: f64, oy: f64, col: Rgba) {
    let (ox, oy) = (ox.round() as i64, oy.round() as i64);
    for y in 0..m.h {
        let cy = oy + y as i64;
        if cy < 0 || cy >= c.h as i64 {
            continue;
        }
        for x in 0..m.w {
            let cx = ox + x as i64;
            if cx < 0 || cx >= c.w as i64 {
                continue;
            }
            let v = m.data[y * m.w + x];
            if v > 0 {
                c.blend(cx as usize, cy as usize, col, v as f32 / 255.0);
            }
        }
    }
}

/// A text chip: dark rounded background with the text, top-left at (x, y).
/// Returns its size.
fn chip(c: &mut Canvas, s: &mut dyn Surface, t: &str, x: f64, y: f64, alpha: f32, dot: Option<Rgba>) -> (f64, f64) {
    chip_at(c, s, t, x, y, alpha, dot, 1.0)
}

/// The same with its words written this far (0..1).
#[allow(clippy::too_many_arguments)]
fn chip_at(
    c: &mut Canvas,
    s: &mut dyn Surface,
    t: &str,
    x: f64,
    y: f64,
    alpha: f32,
    dot: Option<Rgba>,
    part: f64,
) -> (f64, f64) {
    let k = s.scale();
    let m = s.text(t, 15.0 * k, false);
    let pad = 8.0 * k;
    let dot_w = if dot.is_some() { 14.0 * k } else { 0.0 };
    let (w, h) = (m.w as f64 + pad * 2.0 + dot_w, m.h as f64 + pad * 1.2);
    let bg = crate::art::PILL_BG;
    c.round_rect(x, y, w, h, h / 2.0, bg.with_alpha(bg.a * alpha));
    if let Some(d) = dot {
        c.disc(x + pad + 4.0 * k, y + h / 2.0, 4.0 * k, d.with_alpha(alpha));
    }
    write(
        c,
        s,
        &[t.to_string()],
        (x + pad + dot_w, y + (h - m.h as f64) / 2.0),
        (15.0 * k, false),
        crate::art::WHITE.with_alpha(alpha),
        0.0,
        part,
    );
    (w, h)
}

/// A hand-drawn loop with round ends and long flat sides, its end crossing
/// its start a little like a pen's.
fn capsule(cx: f64, cy: f64, rx: f64, ry: f64) -> Vec<(f64, f64)> {
    use std::f64::consts::PI;
    let flat = (rx - ry).max(0.0);
    // Clockwise from the top left: top side, right end, bottom, left end.
    let mut pts = vec![(cx - flat, cy - ry), (cx, cy - ry * 1.04), (cx + flat, cy - ry)];
    for i in 1..16 {
        let a = -PI / 2.0 + PI * i as f64 / 16.0;
        pts.push((cx + flat + ry * a.cos(), cy + ry * a.sin()));
    }
    pts.extend([(cx + flat, cy + ry), (cx, cy + ry * 1.04), (cx - flat, cy + ry)]);
    for i in 1..16 {
        let a = PI / 2.0 + PI * i as f64 / 16.0;
        pts.push((cx - flat + ry * a.cos(), cy + ry * a.sin()));
    }
    // Over the start, a hair above it.
    pts.push((cx - flat, cy - ry * 1.08));
    pts.push((cx - flat + (flat * 0.12).min(ry * 2.0), cy - ry * 1.12));
    pts
}

/// A hand-drawn oval around a rectangle in canvas pixels, with a halo so it
/// reads on any background.
fn ring_around(
    c: &mut Canvas,
    s: &mut dyn Surface,
    (x, y, w, h): (f64, f64, f64, f64),
    label: Option<&str>,
    color: Rgba,
    alpha: f32,
) {
    let k = s.scale();
    let width = STROKE * k;
    // Air around the thing. An oval around a long line of text would cut
    // the lines above and below or miss its ends: that gets a capsule.
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let pts = if w > h * 5.0 {
        capsule(
            cx,
            cy,
            w / 2.0 + 10.0 * k,
            h / 2.0 + (h * 0.22).clamp(3.0 * k, 10.0 * k),
        )
    } else {
        oval(
            cx,
            cy,
            w / 2.0 + (10.0 * k).max(w * 0.12).min(60.0 * k),
            h / 2.0 + (8.0 * k).max(h * 0.3).min(30.0 * k),
        )
    };
    polyline(
        c,
        &pts,
        width * 1.4 + 3.0 * k,
        crate::art::WHITE.with_alpha(alpha * 0.55),
    );
    polyline(c, &pts, width * 1.4, color.with_alpha(alpha));
    if let Some(l) = label {
        chip(c, s, l, x, y + h + h * 0.3 + 14.0 * k, alpha, Some(color));
    }
}

/// Where a surface puts its units.
pub fn affine(s: &dyn Surface) -> kurbo::Affine {
    let (ox, oy) = s.map(0.0, 0.0);
    kurbo::Affine::translate((ox, oy)) * kurbo::Affine::scale(s.zoom())
}

/// Draw one shape at `alpha`, all of it.
pub fn render_shape(c: &mut Canvas, s: &mut dyn Surface, shape: &Shape, alpha: f32) {
    render_shape_at(c, s, shape, alpha, f64::MAX);
}

/// One shape as it is `ms` after it began: words as far as they are
/// written, lines as far as they are drawn, the pen at the end of them.
pub fn render_shape_at(c: &mut Canvas, s: &mut dyn Surface, shape: &Shape, alpha: f32, ms: f64) {
    // 0..1 of the way there.
    let part = match appear_ms(shape) {
        0.0 => 1.0,
        all => (ms / all).clamp(0.0, 1.0),
    };
    let k = s.scale();
    let col = shape.color().with_alpha(alpha);
    let width = STROKE * k;
    match shape {
        Shape::Box { at, label, .. } => {
            let rect = match at {
                Anchor::Element(n) => s.element(*n),
                Anchor::Rect { x, y, w, h } => {
                    let (x0, y0) = s.map(*x as f64, *y as f64);
                    let (x1, y1) = s.map((*x + *w) as f64, (*y + *h) as f64);
                    Some((x0, y0, x1 - x0, y1 - y0))
                }
            };
            let Some((x, y, w, h)) = rect else { return };
            // A little air around the target.
            let m = 4.0 * k;
            stroke_rect(c, (x - m, y - m, w + 2.0 * m, h + 2.0 * m), 6.0 * k, width, col);
            if let Some(l) = label {
                chip(c, s, l, x - m, y + h + m + 6.0 * k, alpha, Some(shape.color()));
            }
        }
        Shape::Path(p) => pic::paint(c, p, affine(s), s.zoom(), None, alpha as f64, 1.0),
        Shape::Circle { x, y, r, .. } => {
            let (cx, cy) = s.map(*x as f64, *y as f64);
            let r = *r as f64 * s.zoom();
            // A white halo under the ink keeps it readable on any background.
            c.ring(
                cx,
                cy,
                r,
                width * 1.4 + 3.0 * k,
                crate::art::WHITE.with_alpha(alpha * 0.55),
            );
            c.ring(cx, cy, r, width * 1.4, col);
        }
        Shape::Oval { on, label, .. } => {
            let Some(rect) = s.element(*on) else { return };
            ring_around(c, s, rect, label.as_deref(), shape.color(), alpha);
        }
        Shape::Ring { x, y, w, h, label, .. } => {
            let (x0, y0) = s.map(*x as f64, *y as f64);
            let (x1, y1) = s.map((*x + *w) as f64, (*y + *h) as f64);
            ring_around(c, s, (x0, y0, x1 - x0, y1 - y0), label.as_deref(), shape.color(), alpha);
        }
        Shape::Highlight { x, y, w, h, .. } => {
            let (x0, y0) = s.map(*x as f64, *y as f64);
            let (x1, y1) = s.map(*x as f64 + *w as f64 * part.max(0.02), (*y + *h) as f64);
            // A little past the letters on both sides, like a real pen.
            let (px, py) = (4.0 * k, 1.5 * k);
            let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let (hw, hh) = ((x1 - x0) / 2.0 + px, (y1 - y0) / 2.0 + py);
            let r = (4.0 * k).min(hh).min(hw);
            c.fill_sdf(
                (cx - hw - 1.0, cy - hh - 1.0, cx + hw + 1.0, cy + hh + 1.0),
                shape.color().with_alpha(MARKER_ALPHA * alpha),
                |qx, qy| {
                    let (dx, dy) = ((qx - cx).abs() - hw + r, (qy - cy).abs() - hh + r);
                    (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0) - r
                },
            );
        }
        Shape::Line { x1, y1, x2, y2, .. } => {
            let ends = [s.map(*x1 as f64, *y1 as f64), s.map(*x2 as f64, *y2 as f64)];
            stroke(c, &ends, width, col, part, k);
        }
        Shape::Arrow {
            x1, y1, x2, y2, label, ..
        } => {
            let a = s.map(*x1 as f64, *y1 as f64);
            let b = s.map(*x2 as f64, *y2 as f64);
            let pts = arrow_curve(a, b);
            stroke(c, &pts, width, col, part, k);
            if part >= 1.0 {
                head(c, &pts, 14.0 * k, width, col);
            }
            if let Some(l) = label {
                chip(c, s, l, a.0 + 6.0 * k, a.1 + 6.0 * k, alpha, None);
            }
        }
        Shape::Step {
            k: n, x, y, on, label, ..
        } => {
            let (cx, cy) = match on {
                Some(e) => match s.element(*e) {
                    Some((ex, ey, _, _)) => (ex, ey),
                    None => return,
                },
                None => s.map(*x as f64, *y as f64),
            };
            let r = 13.0 * k;
            c.disc(cx, cy, r + 2.0 * k, crate::art::WHITE.with_alpha(alpha));
            c.disc(cx, cy, r, col);
            let m = s.text(&n.to_string(), 15.0 * k, true);
            blit_mask(
                c,
                &m,
                cx - m.w as f64 / 2.0,
                cy - m.h as f64 / 2.0,
                crate::art::WHITE.with_alpha(alpha),
            );
            if let Some(l) = label {
                chip(c, s, l, cx + r + 6.0 * k, cy - 15.0 * k, alpha, None);
            }
        }
        Shape::Label { x, y, text, .. } => {
            let (cx, cy) = s.map(*x as f64, *y as f64);
            chip_at(c, s, text, cx, cy, alpha, Some(shape.color()), part);
        }
        Shape::Card {
            x, y, w, text, style, ..
        } => {
            let (cx, cy) = s.map(*x as f64, *y as f64);
            let (pt, bold) = style.font();
            let px = pt * k;
            let pad = 14.0 * k;
            let lines = match w {
                Some(w) => {
                    let max_w = *w as f64 * s.zoom() - 2.0 * pad;
                    wrap(s, text, px, bold, max_w)
                }
                None => vec![text.clone()],
            };
            let tw = lines.iter().map(|l| s.text(l, px, bold).w as f64).fold(0.0, f64::max);
            let th = (px * 1.32).round() * lines.len() as f64;
            glass(c, s, (cx, cy, tw + 2.0 * pad, th + 2.0 * pad), None, alpha);
            write(
                c,
                s,
                &lines,
                (cx + pad, cy + pad),
                (px, bold),
                crate::art::WHITE.with_alpha(alpha),
                0.0,
                part,
            );
        }
        Shape::Text {
            x, y, w, text, style, ..
        } => {
            let (cx, cy) = s.map(*x as f64, *y as f64);
            let (pt, bold) = style.font();
            let px = pt * k;
            let lines = match w {
                Some(w) => {
                    let max_w = *w as f64 * s.zoom();
                    wrap(s, text, px, bold, max_w)
                }
                None => vec![text.clone()],
            };
            let col = shape.color_name().map_or(crate::art::WHITE, |_| shape.color());
            write(
                c,
                s,
                &lines,
                (cx, cy),
                (px, bold),
                col.with_alpha(col.a * alpha),
                alpha,
                part,
            );
        }
        Shape::Platter { x1, y1, x2, y2, .. } => {
            let (ax, ay) = s.map(*x1 as f64, *y1 as f64);
            let (bx, by) = s.map(*x2 as f64, *y2 as f64);
            let tint = shape.color_name().map(|_| shape.color());
            glass(c, s, (ax, ay, bx - ax, by - ay), tint, alpha);
        }
        Shape::Caption { text } => render_caption(c, s, text, usize::MAX, alpha),
        Shape::Note { .. } => render_note(c, s, shape, alpha, ms),
        Shape::Pen { x, y, steps, .. } => {
            let mapped: Vec<_> = walk(*x, *y, steps)
                .iter()
                .map(|(px, py)| s.map(*px as f64, *py as f64))
                .collect();
            stroke(c, &mapped, width, col, part, k);
        }
        Shape::Marker { x, y, steps, .. } => {
            let mapped: Vec<_> = walk(*x, *y, steps)
                .iter()
                .map(|(px, py)| s.map(*px as f64, *py as f64))
                .collect();
            // One pass over the whole stroke: where it crosses itself it is
            // no darker, like real highlighter ink.
            stroke(
                c,
                &mapped,
                MARKER_WIDTH * s.zoom(),
                shape.color().with_alpha(MARKER_ALPHA * alpha),
                part,
                k,
            );
        }
        Shape::Pin { x, y, text, .. } => {
            let (cx, cy) = s.map(*x as f64, *y as f64);
            let r = 5.0 * k;
            c.fill_sdf(
                (cx - r - 3.0, cy - r - 3.0, cx + r + 3.0, cy + r + 3.0),
                crate::art::WHITE.with_alpha(alpha),
                |px, py| ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r - 1.5 * k,
            );
            c.fill_sdf(
                (cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0),
                col,
                |px, py| ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r,
            );
            let (lx, ly) = (cx + 18.0 * k, cy - 22.0 * k);
            segment(c, (cx, cy), (lx, ly + 10.0 * k), 2.0 * k, col);
            chip(c, s, text, lx, ly, alpha, Some(shape.color()));
        }
    }
}

/// A stroke as far as the hand has got, the pen at its end.
fn stroke(c: &mut Canvas, pts: &[(f64, f64)], width: f64, col: Rgba, part: f64, k: f64) {
    let done = first_part(pts, part);
    polyline(c, &done, width, col);
    if part < 1.0
        && let Some(p) = done.last()
    {
        pen_tip(c, k, *p, 1.0);
    }
}

/// The two strokes of an arrow's head, along the line's last direction.
fn head(c: &mut Canvas, pts: &[(f64, f64)], size: f64, width: f64, col: Rgba) {
    let Some(b) = pts.last().copied() else { return };
    let (px, py) = pts[pts.len().saturating_sub(3)];
    let (dx, dy) = (b.0 - px, b.1 - py);
    let len = (dx * dx + dy * dy).sqrt().max(1e-9);
    let (ux, uy) = (dx / len, dy / len);
    for side in [-1.0, 1.0] {
        let to = (
            b.0 - size * (ux * 0.866 - side * uy * 0.5),
            b.1 - size * (uy * 0.866 + side * ux * 0.5),
        );
        segment(c, b, to, width, col);
    }
}

/// Lines of text as far as they are written, the pen after the last letter.
#[allow(clippy::too_many_arguments)]
fn write(
    c: &mut Canvas,
    s: &mut dyn Surface,
    lines: &[String],
    at: (f64, f64),
    (px, bold): (f64, bool),
    col: Rgba,
    shadow: f32,
    part: f64,
) {
    if part >= 1.0 {
        text_block(c, s, lines, at, px, bold, col, shadow);
        return;
    }
    let all: usize = lines.iter().map(|l| l.chars().count()).sum();
    let mut left = (all as f64 * part).ceil() as usize;
    let mut done: Vec<String> = Vec::new();
    for l in lines {
        if left == 0 {
            break;
        }
        done.push(l.chars().take(left).collect());
        left = left.saturating_sub(l.chars().count());
    }
    text_block(c, s, &done, at, px, bold, col, shadow);
    let row = done.len().saturating_sub(1);
    let end = done.last().map_or(0.0, |l| s.text(l.trim_end(), px, bold).w as f64);
    let y = at.1 + row as f64 * (px * 1.32).round() + px * 0.75;
    pen_tip(c, s.scale(), (at.0 + end + 5.0 * s.scale(), y), col.a.min(1.0));
}

// The words of a note, in design pixels.
const NOTE_PT: f64 = 16.0;
const NOTE_WIDE: f64 = 300.0;
const NOTE_PAD: (f64, f64) = (14.0, 11.0);
/// The close button's radius, and the room it takes beside the words.
const CLOSE_R: f64 = 8.0;
const CLOSE_ROOM: f64 = 20.0;

/// The words of a note in lines, and the size of their box in canvas pixels.
fn note_words(s: &mut dyn Surface, text: &str) -> (Vec<String>, (f64, f64)) {
    let k = s.scale();
    let px = NOTE_PT * k;
    let lines = wrap(s, text, px, false, NOTE_WIDE * k);
    let w = lines.iter().map(|l| s.text(l, px, false).w as f64).fold(0.0, f64::max);
    let h = (px * 1.32).round() * lines.len() as f64;
    (
        lines,
        (w + (2.0 * NOTE_PAD.0 + CLOSE_ROOM) * k, h + 2.0 * NOTE_PAD.1 * k),
    )
}

/// A note with its place chosen: beside its thing, over as little as can be
/// of the `things` around it (image pixels) on a `screen` that large.
pub fn settled(shape: Shape, s: &mut dyn Surface, things: &[Area], screen: (f64, f64)) -> Shape {
    let Shape::Note {
        x,
        y,
        w,
        h,
        text,
        color,
        ..
    } = shape
    else {
        return shape;
    };
    let zoom = s.zoom().max(1e-6);
    let size = text.as_deref().map_or((0.0, 0.0), |t| {
        let (_, (w, h)) = note_words(s, t);
        (w / zoom, h / zoom)
    });
    let target = Area::new(x as f64, y as f64, w as f64, h as f64);
    let lay = Some(note::lay(target, size, things, screen, s.scale() / zoom));
    Shape::Note {
        x,
        y,
        w,
        h,
        text,
        color,
        lay,
    }
}

/// Where a click closes the shape: the middle and radius of its button, in
/// canvas pixels.
pub fn close_button(s: &dyn Surface, shape: &Shape) -> Option<(f64, f64, f64)> {
    let Shape::Note {
        text: Some(_),
        lay: Some(l),
        ..
    } = shape
    else {
        return None;
    };
    let k = s.scale();
    let (x, y) = s.map(l.words.x + l.words.w, l.words.y);
    Some((x - (CLOSE_R + 6.0) * k, y + (CLOSE_R + 6.0) * k, CLOSE_R * k))
}

fn render_note(c: &mut Canvas, s: &mut dyn Surface, shape: &Shape, alpha: f32, ms: f64) {
    let Shape::Note {
        x, y, w, h, text, lay, ..
    } = shape
    else {
        return;
    };
    let k = s.scale();
    // Not put anywhere yet: as if nothing else were there.
    let Some(l) = lay else {
        let (zoom, o) = (s.zoom().max(1e-6), s.map(0.0, 0.0));
        let screen = ((c.w as f64 - o.0) / zoom, (c.h as f64 - o.1) / zoom);
        let put = settled(shape.clone(), s, &[], screen);
        if matches!(put, Shape::Note { lay: Some(_), .. }) {
            render_note(c, s, &put, alpha, ms);
        }
        return;
    };
    let col = shape.color().with_alpha(alpha);
    let writing = text.as_deref().map_or(0.0, write_ms);
    let (bx, by) = s.map(l.words.x, l.words.y);
    let (bw, bh) = (l.words.w * s.zoom(), l.words.h * s.zoom());
    // The line first: it begins under the edge of the words.
    let drawn = ((ms - writing) / STROKE_MS).clamp(0.0, 1.0);
    let curve: Vec<(f64, f64)> = note::along(&l.line, 48).into_iter().map(|p| s.map(p.0, p.1)).collect();
    if drawn > 0.0 {
        let width = STROKE * k;
        let done = first_part(&curve, drawn);
        polyline(c, &done, width + 3.0 * k, crate::art::WHITE.with_alpha(0.6 * alpha));
        if drawn >= 1.0 {
            head(
                c,
                &curve,
                13.0 * k,
                width + 3.0 * k,
                crate::art::WHITE.with_alpha(0.6 * alpha),
            );
            head(c, &curve, 13.0 * k, width, col);
            // The thing itself, so nobody takes the one beside it.
            let (tx, ty) = s.map(*x as f64, *y as f64);
            let (tw, th, air) = (*w as f64 * s.zoom(), *h as f64 * s.zoom(), 3.0 * k);
            let r = (7.0 * k).min(th / 2.0 + air);
            stroke_rect(c, (tx - air, ty - air, tw + 2.0 * air, th + 2.0 * air), r, 2.0 * k, col);
        }
        polyline(c, &done, width, col);
        if drawn < 1.0
            && let Some(p) = done.last()
        {
            pen_tip(c, k, *p, alpha);
        }
    }
    let Some(t) = text else { return };
    glass(c, s, (bx, by, bw, bh), None, alpha);
    let (lines, _) = note_words(s, t);
    let part = if writing > 0.0 {
        (ms / writing).clamp(0.0, 1.0)
    } else {
        1.0
    };
    write(
        c,
        s,
        &lines,
        (bx + NOTE_PAD.0 * k, by + NOTE_PAD.1 * k),
        (NOTE_PT * k, false),
        crate::art::WHITE.with_alpha(alpha),
        0.0,
        part,
    );
    if let Some((cx, cy, r)) = close_button(s, shape) {
        c.disc(cx, cy, r, Rgba::rgb(255, 255, 255, 0.18 * alpha));
        let a = r * 0.42;
        let ink = crate::art::WHITE.with_alpha(0.9 * alpha);
        segment(c, (cx - a, cy - a), (cx + a, cy + a), 1.6 * k, ink);
        segment(c, (cx - a, cy + a), (cx + a, cy - a), 1.6 * k, ink);
    }
}

/// Draw the whole scene at `now_ms`.
pub fn render(c: &mut Canvas, s: &mut dyn Surface, scene: &Scene, now_ms: f64) {
    render_part(c, s, scene, now_ms, None);
}

/// The first canvas row a caption can reach (it sits above the taskbar).
pub fn caption_band(canvas_h: usize, scale: f64) -> usize {
    canvas_h.saturating_sub((380.0 * scale) as usize)
}

/// Draw only captions (`Some(true)`), only the rest (`Some(false)`), or
/// everything (`None`).
pub fn render_part(c: &mut Canvas, s: &mut dyn Surface, scene: &Scene, now_ms: f64, captions: Option<bool>) {
    let list: Vec<Placed> = ordered(scene)
        .into_iter()
        .filter(|p| captions.is_none_or(|want| want == matches!(p.shape, Shape::Caption { .. })))
        .cloned()
        .collect();
    render_list(c, s, scene, &list, now_ms);
}

/// The shapes, the lowest first: panels and text underneath, marks (boxes,
/// arrows, labels, pictures) above them, the caption on top.
pub fn ordered(scene: &Scene) -> Vec<&Placed> {
    let layer = |sh: &Shape| match sh {
        Shape::Platter { .. } | Shape::Card { .. } | Shape::Text { .. } => 0,
        Shape::Caption { .. } => 2,
        _ => 1,
    };
    let mut order: Vec<&Placed> = scene.shapes().iter().collect();
    order.sort_by_key(|p| layer(&p.shape));
    order
}

/// Draw these shapes of the scene, in this order.
pub fn render_list(c: &mut Canvas, s: &mut dyn Surface, scene: &Scene, list: &[Placed], now_ms: f64) {
    for p in list {
        let a = opacity(p, now_ms);
        if a <= 0.0 {
            continue;
        }
        match &p.shape {
            Shape::Caption { text } => {
                let shown = ((now_ms - p.born_ms) / 1000.0 * CAPTION_CPS).max(1.0) as usize;
                render_caption(c, s, text, shown, a);
            }
            Shape::Path(q) => picture_part(c, s, scene, q, a as f64, 1.0),
            shape => render_shape_at(c, s, shape, a, now_ms - p.born_ms),
        }
    }
}

/// A part of a picture as far as the hand has got (0..1).
pub fn render_part_of(c: &mut Canvas, s: &mut dyn Surface, scene: &Scene, p: &pic::Path, shown: f64) {
    picture_part(c, s, scene, p, 1.0, shown);
}

fn picture_part(c: &mut Canvas, s: &mut dyn Surface, scene: &Scene, q: &pic::Path, alpha: f64, shown: f64) {
    let to = affine(s);
    // Drawn only where the part it belongs to is filled.
    let part = q.within.as_ref().and_then(|name| scene.part(name));
    let cover = part.and_then(|b| pic::inside(b, to, (c.w, c.h)));
    if q.within.is_some() && cover.is_none() {
        return;
    }
    pic::paint(c, q, to, s.zoom(), cover.as_ref(), alpha, shown);
}

/// Greedy word wrap at `max_w` canvas pixels.
fn wrap(s: &mut dyn Surface, text: &str, px: f64, bold: bool, max_w: f64) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && s.text(&candidate, px, bold).w as f64 > max_w {
            lines.push(std::mem::replace(&mut line, word.to_string()));
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Lines of text, each with a soft dark shadow so it reads on any
/// background. Returns the block's (w, h).
#[allow(clippy::too_many_arguments)]
fn text_block(
    c: &mut Canvas,
    s: &mut dyn Surface,
    lines: &[String],
    (x, y): (f64, f64),
    px: f64,
    bold: bool,
    col: Rgba,
    shadow: f32,
) -> (f64, f64) {
    let k = s.scale();
    let lh = (px * 1.32).round();
    let mut w: f64 = 0.0;
    for (i, l) in lines.iter().enumerate() {
        let m = s.text(l, px, bold);
        let ly = y + i as f64 * lh;
        if shadow > 0.0 {
            // A dark outline all round, then a drop: reads on light windows.
            let sh = Rgba::rgb(0, 0, 0, 0.5 * shadow);
            for (dx, dy) in [
                (-1.2, 0.0),
                (1.2, 0.0),
                (0.0, -1.2),
                (0.0, 1.2),
                (-1.0, -1.0),
                (1.0, -1.0),
                (-1.0, 1.0),
                (1.0, 1.0),
                (0.0, 2.5),
            ] {
                blit_mask(c, &m, x + dx * k, ly + dy * k, sh);
            }
        }
        blit_mask(c, &m, x, ly, col);
        w = w.max(m.w as f64);
    }
    (w, lh * lines.len() as f64)
}

/// A frosted glass panel at (x, y, w, h), canvas pixels: the screen
/// under it blurred and darkened, so text on it reads on any background.
fn glass(c: &mut Canvas, s: &mut dyn Surface, (x, y, w, h): (f64, f64, f64, f64), tint: Option<Rgba>, alpha: f32) {
    let k = s.scale();
    let r = (14.0 * k).min(h / 2.0);
    // A soft shadow under it.
    c.round_rect(
        x - 1.0 * k,
        y + 3.0 * k,
        w + 2.0 * k,
        h,
        r,
        Rgba::rgb(0, 0, 0, 0.22 * alpha),
    );
    let base = Rgba::rgb(24, 22, 34, 1.0);
    let base = tint.map_or(base, |t| Rgba {
        r: t.r * 0.3 + base.r * 0.7,
        g: t.g * 0.3 + base.g * 0.7,
        b: t.b * 0.3 + base.b * 0.7,
        a: 1.0,
    });
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let (hx, hy) = (w / 2.0 - r, h / 2.0 - r);
    let sdf = move |px: f64, py: f64| {
        let qx = (px - cx).abs() - hx;
        let qy = (py - cy).abs() - hy;
        (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
    };
    let bounds = (x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0);
    match s.backdrop((x, y, w, h)) {
        Some(b) => {
            // Blurred screen pulled towards the dark tint: bright windows
            // turn a soft grey, dark ones stay dark.
            let mix = 0.58f32;
            c.paint_sdf(bounds, sdf, |px, py| {
                let p = b.sample((px - x) / w, (py - y) / h);
                Rgba {
                    r: p[0] * (1.0 - mix) * 0.8 + base.r * mix,
                    g: p[1] * (1.0 - mix) * 0.8 + base.g * mix,
                    b: p[2] * (1.0 - mix) * 0.8 + base.b * mix,
                    a: 0.97 * alpha,
                }
            });
        }
        None => c.fill_sdf(bounds, base.with_alpha(0.92 * alpha), sdf),
    }
    // A hairline border.
    stroke_rect(c, (x, y, w, h), r, 1.0 * k, Rgba::rgb(255, 255, 255, 0.24 * alpha));
}

/// Yui's words at the bottom centre of the screen, the first `shown`
/// characters of them.
fn render_caption(c: &mut Canvas, s: &mut dyn Surface, text: &str, shown: usize, alpha: f32) {
    let k = s.scale();
    let (px, bold) = (20.0 * k, false);
    let max_w = (c.w as f64 * 0.6).min(880.0 * k);
    let lines = wrap(s, text, px, bold, max_w);
    // Measure the whole text so the panel does not grow while typing.
    let widths: Vec<f64> = lines.iter().map(|l| s.text(l, px, bold).w as f64).collect();
    let tw = widths.iter().cloned().fold(0.0, f64::max);
    let lh = (px * 1.32).round();
    let (pad_x, pad_y) = (22.0 * k, 14.0 * k);
    let tag = s.text("Yui", 14.0 * k, true);
    let w = tw.max(tag.w as f64 + 14.0 * k) + 2.0 * pad_x;
    let h = lh * lines.len() as f64 + tag.h as f64 + 4.0 * k + 2.0 * pad_y;
    let x = (c.w as f64 - w) / 2.0;
    // Above the taskbar and the pill.
    let y = c.h as f64 - h - 110.0 * k;
    glass(c, s, (x, y, w, h), None, alpha);
    c.disc(
        x + pad_x + 4.0 * k,
        y + pad_y + tag.h as f64 / 2.0,
        4.5 * k,
        crate::art::ACCENT.with_alpha(alpha),
    );
    blit_mask(
        c,
        &tag,
        x + pad_x + 14.0 * k,
        y + pad_y,
        Rgba::rgb(221, 214, 254, alpha),
    );
    let mut left = shown;
    let mut part: Vec<String> = Vec::new();
    for l in &lines {
        if left == 0 {
            break;
        }
        let n = l.chars().count();
        part.push(l.chars().take(left).collect());
        left = left.saturating_sub(n + 1);
    }
    text_block(
        c,
        s,
        &part,
        (x + pad_x, y + pad_y + tag.h as f64 + 4.0 * k),
        px,
        bold,
        crate::art::WHITE.with_alpha(alpha),
        0.0,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<Arg> {
        // A tiny splitter for tests: "..." is one string.
        let mut out = Vec::new();
        let mut rest = s.trim();
        while !rest.is_empty() {
            if let Some(r) = rest.strip_prefix('"') {
                let end = r.find('"').unwrap();
                out.push(Arg::Str(r[..end].to_string()));
                rest = r[end + 1..].trim_start();
            } else {
                let end = rest.find(' ').unwrap_or(rest.len());
                out.push(Arg::Word(rest[..end].to_string()));
                rest = rest[end..].trim_start();
            }
        }
        out
    }

    fn ok(verb: &str, args: &str) -> Shape {
        parse(verb, &words(args)).unwrap_or_else(|e| panic!("{verb} {args}: {e}"))
    }

    fn bad(verb: &str, args: &str) -> String {
        parse(verb, &words(args)).expect_err(args)
    }

    #[test]
    fn parses_core_shapes() {
        assert_eq!(
            ok("box", "#3 \"nút Gửi\""),
            Shape::Box {
                at: Anchor::Element(3),
                label: Some("nút Gửi".into()),
                color: None
            }
        );
        assert_eq!(
            ok("box", "10 20 100 40 red"),
            Shape::Box {
                at: Anchor::Rect {
                    x: 10,
                    y: 20,
                    w: 100,
                    h: 40
                },
                label: None,
                color: Some("red".into())
            }
        );
        assert!(matches!(ok("arrow", "0 0 100 100 \"đây\""), Shape::Arrow { .. }));
        assert!(matches!(
            ok("step", "2 50 60 \"bấm vào đây\" #22c55e"),
            Shape::Step { k: 2, .. }
        ));
        assert!(matches!(
            parse(
                "step",
                &[Arg::Word("1".into()), Arg::Word("#7".into()), Arg::Str("File".into())]
            ),
            Ok(Shape::Step { k: 1, on: Some(7), .. })
        ));
        assert!(matches!(ok("pen", "10 10 5 0 5 5"), Shape::Pen { ref steps, .. } if steps.len() == 2));
        assert!(matches!(
            ok("card", "100 100 \"Mẹo: bấm Ctrl+S để lưu\""),
            Shape::Card { .. }
        ));
    }

    #[test]
    fn rejects_bad_input_before_any_drawing() {
        assert!(bad("circle", "10 10 -5").contains("bán kính"));
        assert!(bad("box", "1 2 0 5").contains("rộng"));
        assert!(bad("box", "1 2 3").contains("4 số"));
        assert!(bad("circle", "99999 1 5").contains("ngoài khung"));
        assert!(bad("label", "1 2").contains("thiếu chữ"));
        assert!(bad("arrow", "5 5 5 5").contains("trùng"));
        assert!(bad("line", "1 2 3 4 magenta").contains("không hiểu"));
        assert!(matches!(ok("circle", "#2 \"đây\""), Shape::Oval { on: 2, .. }));
        assert!(bad("line", "#2").contains("chỉ box"));
        assert!(bad("pen", "1 2 3").contains("cặp"));
        assert!(bad("step", "0 1 1").contains("1 tới 99"));
    }

    #[test]
    fn display_round_trips() {
        for (v, a) in [
            ("box", "#3 \"nút Gửi\" red"),
            ("box", "1 2 30 40"),
            ("circle", "5 6 7"),
            ("line", "1 2 3 4 #112233"),
            ("arrow", "1 2 30 40 \"x\""),
            ("step", "1 2 3"),
            ("label", "1 2 \"chào\""),
            ("card", "1 2 \"thẻ\""),
            ("pen", "1 2 3 4 -5 6"),
            ("card", "1 2 300 \"thẻ dài\" title2 bold"),
            ("text", "10 20 \"Bước 1\" headline yellow"),
            ("text", "10 20 400 \"Một đoạn chữ dài\""),
            ("platter", "10 10 300 200 blue"),
        ] {
            let s = ok(v, a);
            let text = s.to_string();
            let (verb, rest) = text.split_once(' ').unwrap();
            assert_eq!(ok(verb, rest), s, "{text}");
        }
    }

    #[test]
    fn text_styles_and_platters() {
        assert!(matches!(
            ok("text", "1 2 \"x\" largetitle"),
            Shape::Text {
                style: Style {
                    level: Level::LargeTitle,
                    bold: false
                },
                w: None,
                ..
            }
        ));
        assert!(matches!(ok("card", "1 2 200 \"x\""), Shape::Card { w: Some(200), .. }));
        assert!(matches!(
            ok("text", "1 2 \"x\" red bold"),
            Shape::Text {
                style: Style { bold: true, .. },
                ..
            }
        ));
        assert_eq!(
            Style {
                level: Level::Headline,
                bold: false
            }
            .font(),
            (17.0, true)
        );
        assert!(bad("box", "1 2 3 4 title1").contains("cỡ chữ"));
        assert!(bad("platter", "10 10 5 5").contains("2 góc"));
        assert!(bad("text", "1 2 10 \"x\"").contains("tối thiểu"));
    }

    #[test]
    fn backdrop_blurs_and_samples() {
        // Left half black, right half white, 40 x 10.
        let mut rgb = vec![0u8; 40 * 10 * 3];
        for y in 0..10 {
            for x in 20..40 {
                let i = (y * 40 + x) * 3;
                rgb[i..i + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let b = Backdrop::blurred(&rgb, 40, 10, 2);
        assert_eq!((b.w, b.h), (20, 5));
        assert!(b.sample(0.0, 0.5)[0] < 0.05, "far left stays dark");
        assert!(b.sample(1.0, 0.5)[0] > 0.95, "far right stays light");
        let mid = b.sample(0.5, 0.5)[0];
        assert!(mid > 0.2 && mid < 0.8, "the edge is soft: {mid}");
    }

    #[test]
    fn captions_type_out_then_go() {
        let mut sc = Scene::new();
        sc.add(ok("circle", "1 1 5"), 0.0).unwrap();
        sc.caption("Mình mở Notepad cho bạn nhé", 0.0);
        assert_eq!(sc.describe().len(), 1, "captions are not shown to the model");
        assert!(!sc.only_captions());
        assert!(sc.tick(100.0), "typing");
        let ttl = caption_ttl("Mình mở Notepad cho bạn nhé");
        assert!((2500.0..14_000.0).contains(&ttl));
        sc.caption("Xong", 200.0);
        assert_eq!(
            sc.shapes()
                .iter()
                .filter(|p| matches!(p.shape, Shape::Caption { .. }) && p.dying_ms.is_none())
                .count(),
            1,
            "a new caption replaces the last"
        );
        sc.tick(200.0 + caption_ttl("Xong") + 1.0);
        sc.tick(200.0 + caption_ttl("Xong") + FADE_OUT_MS + 2.0);
        assert!(
            sc.shapes().iter().all(|p| !matches!(p.shape, Shape::Caption { .. })),
            "gone after its time"
        );
        sc.clear(20_000.0);
        sc.tick(30_000.0);
        assert!(sc.only_captions() && sc.is_empty());
    }

    #[test]
    fn scene_ids_limit_and_fades() {
        let mut sc = Scene::new();
        let a = sc.add(ok("circle", "1 1 5"), 0.0).unwrap();
        let b = sc.add(ok("circle", "2 2 5"), 0.0).unwrap();
        assert_eq!((a, b), (1, 2));
        assert_eq!(sc.describe(), vec!["@1 circle 1 1 5", "@2 circle 2 2 5"]);
        assert!(opacity(&sc.shapes()[0], 75.0) > 0.4 && opacity(&sc.shapes()[0], 75.0) < 0.6);
        sc.erase(1, 1000.0).unwrap();
        assert!(sc.erase(1, 1000.0).is_err(), "already going");
        assert_eq!(sc.describe().len(), 1);
        assert!(sc.tick(1400.0), "still fading");
        assert!(!sc.tick(2000.0));
        assert_eq!(sc.shapes().len(), 1, "faded shape dropped");
        for _ in 0..MAX_SHAPES - 1 {
            sc.add(ok("circle", "1 1 1"), 0.0).unwrap();
        }
        assert!(
            sc.add(ok("circle", "1 1 1"), 0.0)
                .unwrap_err()
                .starts_with("draw_limit")
        );
        sc.clear(3000.0);
        assert!(sc.describe().is_empty());
        assert!(sc.add(ok("circle", "1 1 1"), 3000.0).is_ok(), "room again after clear");
    }

    struct Test;
    impl Surface for Test {
        fn map(&self, x: f64, y: f64) -> (f64, f64) {
            (x, y)
        }
        fn zoom(&self) -> f64 {
            1.0
        }
        fn scale(&self) -> f64 {
            1.0
        }
        fn element(&self, _n: u32) -> Option<(f64, f64, f64, f64)> {
            Some((20.0, 20.0, 40.0, 20.0))
        }
        fn text(&mut self, s: &str, px: f64, _bold: bool) -> Mask {
            let w = (s.chars().count() as f64 * px * 0.5) as usize;
            let h = px as usize;
            Mask {
                w,
                h,
                data: vec![255; w * h],
            }
        }
    }

    #[test]
    fn a_note_is_written_then_its_line_drawn_then_closed() {
        let n = settled(
            ok("note", "300 200 60 24 \"bấm vào đây để lưu\" red"),
            &mut Test,
            &[],
            (800.0, 600.0),
        );
        let Shape::Note { lay: Some(l), .. } = &n else {
            panic!("{n:?}")
        };
        let shot = |ms: f64| {
            let mut c = Canvas::new(800, 600);
            render_shape_at(&mut c, &mut Test, &n, 1.0, ms);
            c
        };
        let ink = |c: &Canvas| c.px.iter().filter(|p| **p >> 24 > 0).count();
        let end = l.line[3];
        let on_edge = |c: &Canvas| c.alpha_at(end.0 as usize, end.1 as usize);
        let write = write_ms("bấm vào đây để lưu");
        assert_eq!(on_edge(&shot(write * 0.5)), 0, "words first");
        assert_eq!(on_edge(&shot(write + STROKE_MS * 0.3)), 0, "the line is on its way");
        let whole = shot(f64::MAX);
        assert!(on_edge(&whole) > 200, "the line reaches the thing");
        assert!(ink(&whole) > ink(&shot(10.0)));
        assert_eq!(shot(appear_ms(&n) + 1.0).px, whole.px, "then it stands still");
        assert_eq!(whole.alpha_at(330, 212), 0, "the thing itself stays clear");

        // The button is in the box of the words, off the words.
        let (x, y, r) = close_button(&Test, &n).unwrap();
        assert!(l.words.has((x - r, y - r)) && l.words.has((x + r, y + r)));
        assert_eq!(close_button(&Test, &ok("arrow", "1 1 9 9")), None);

        // It moves as one, and the scene waits for it to be written and read.
        let Some(Shape::Note { lay: Some(m), x, .. }) = n.moved(10, 5) else {
            panic!()
        };
        assert_eq!((m, x), (l.moved(10.0, 5.0), 310));
        let mut sc = Scene::new();
        sc.draw_ttl_ms = Some(1000.0);
        sc.add(n.clone(), 0.0).unwrap();
        assert!(sc.static_animating(appear_ms(&n) - 10.0));
        assert!(!sc.static_animating(appear_ms(&n) + 100.0));
        sc.tick(1100.0);
        assert_eq!(sc.describe(), ["@1 note 300 200 60 24 \"bấm vào đây để lưu\" red"]);
        sc.tick(1000.0 + settle_ms(&n) + 1.0);
        assert!(sc.describe().is_empty());
    }

    #[test]
    fn renders_strokes_where_they_belong() {
        let mut c = Canvas::new(120, 120);
        render_shape(&mut c, &mut Test, &ok("box", "#1"), 1.0);
        // The frame sits 4 px outside the element's left edge (x = 16).
        assert!(c.alpha_at(16, 30) > 200);
        assert_eq!(c.alpha_at(40, 30), 0, "inside stays clear");

        let mut c = Canvas::new(120, 120);
        render_shape(&mut c, &mut Test, &ok("circle", "60 60 30"), 1.0);
        assert!(c.alpha_at(90, 60) > 200);
        assert_eq!(c.alpha_at(60, 60), 0);

        let mut c = Canvas::new(120, 120);
        render_shape(&mut c, &mut Test, &ok("arrow", "10 10 100 100"), 1.0);
        assert!(c.alpha_at(100, 100) > 100, "tip");
        assert!(c.alpha_at(10, 10) > 100, "tail");

        let mut c = Canvas::new(400, 300);
        render_shape(&mut c, &mut Test, &ok("platter", "10 10 200 100"), 1.0);
        assert!(c.alpha_at(100, 50) > 150, "glass is mostly opaque");
        assert_eq!(c.alpha_at(300, 200), 0);

        let mut c = Canvas::new(400, 300);
        render_shape(
            &mut c,
            &mut Test,
            &ok("card", "10 10 120 \"một hai ba bốn năm sáu bảy\""),
            1.0,
        );
        assert!(c.alpha_at(20, 20) > 150);

        let mut c = Canvas::new(800, 600);
        let mut sc = Scene::new();
        sc.caption("chào bạn", 0.0);
        render(&mut c, &mut Test, &sc, 400.0);
        assert!(c.alpha_at(400, 600 - 110 - 20) > 100, "caption near the bottom centre");

        let mut c = Canvas::new(120, 120);
        render_shape(&mut c, &mut Test, &ok("circle", "60 60 30"), 0.0);
        assert!(c.px.iter().all(|p| *p == 0), "invisible at alpha 0");
    }
}

#[cfg(test)]
mod phase6 {
    use super::*;

    fn shape(line: &str) -> Shape {
        match crate::command::parse_line(line).unwrap() {
            crate::command::Command::Draw(s) => s,
            other => panic!("not a shape: {other:?}"),
        }
    }

    fn edit(line: &str) -> Edit {
        match crate::command::parse_line(line).unwrap() {
            crate::command::Command::Edit(e) => e,
            other => panic!("not an edit: {other:?}"),
        }
    }

    #[test]
    fn a_ring_follows_what_it_marks() {
        let mut sc = Scene::new();
        let a = sc.add(shape("circle 463 1050 45"), 0.0).unwrap();
        let b = sc.add(shape("circle 100 100 20"), 0.0).unwrap();
        assert_eq!(sc.shift_at(463.0, 1050.0, -21, 0), 1);
        let d = sc.describe();
        assert!(d.contains(&format!("@{a} circle 442 1050 45")), "{d:?}");
        assert!(d.contains(&format!("@{b} circle 100 100 20")), "{d:?}");
    }

    #[test]
    fn marker_and_pin_parse_and_print_back() {
        let m = shape("marker 10 20 30 0 30 0");
        assert!(matches!(m, Shape::Marker { ref steps, .. } if steps.len() == 2));
        assert_eq!(m.to_string(), "marker 10 20 30 0 30 0");
        assert_eq!(m.color(), crate::art::AMBER);
        let p = shape("pin 5 6 \"ở đây\" red");
        assert_eq!(p.to_string(), "pin 5 6 \"ở đây\" red");
        assert!(crate::command::parse_line("pin 5 6").is_err());
    }

    #[test]
    fn edits_parse() {
        assert_eq!(edit("eraser 0 0 10 0"), Edit::Sweep(vec![(0, 0), (10, 0)]));
        assert_eq!(edit("paste 3,4"), Edit::Paste { x: 3, y: 4 });
        assert_eq!(edit("copy"), Edit::Copy);
        assert!(crate::command::parse_line("select 0 0 10 0").is_err());
        assert!(crate::command::parse_line("copy 1").is_err());
        assert_eq!(
            edit("select 0 0 10 0 0 10 -10 0").to_string(),
            "select 0 0 10 0 0 10 -10 0"
        );
    }

    #[test]
    fn sweep_erases_only_what_it_touches() {
        let mut sc = Scene::new();
        let a = sc.add(shape("pen 0 0 100 0"), 0.0).unwrap();
        let b = sc.add(shape("pen 0 100 100 0"), 0.0).unwrap();
        let c = sc.add(shape("circle 300 300 20"), 0.0).unwrap();
        // A vertical sweep through the first stroke only.
        let r = sc.edit(&Edit::Sweep(vec![(50, -20), (50, 20)]), 1.0).unwrap();
        assert_eq!(r, format!("đã tẩy @{a}"));
        let live: Vec<u32> = sc
            .describe()
            .iter()
            .map(|l| l[1..].split(' ').next().unwrap().parse().unwrap())
            .collect();
        assert_eq!(live, vec![b, c]);
        // Passing just outside a circle's ring still counts within tolerance.
        let r = sc.edit(&Edit::Sweep(vec![(325, 250), (325, 260)]), 2.0).unwrap();
        assert!(r.contains("không chạm"));
        let r = sc.edit(&Edit::Sweep(vec![(300, 250), (300, 285)]), 2.0).unwrap();
        assert_eq!(r, format!("đã tẩy @{c}"));
    }

    #[test]
    fn lasso_copy_paste_and_cut() {
        let mut sc = Scene::new();
        let a = sc.add(shape("box 10 10 20 20"), 0.0).unwrap();
        let _b = sc.add(shape("circle 500 500 10"), 0.0).unwrap();
        let r = sc.edit(&edit("select 0 0 100 0 0 100 -100 0"), 0.0).unwrap();
        assert_eq!(r, format!("đã chọn @{a}"));
        assert!(sc.edit(&Edit::Paste { x: 0, y: 0 }, 0.0).is_err());
        sc.edit(&Edit::Copy, 0.0).unwrap();
        let r = sc.edit(&Edit::Paste { x: 200, y: 300 }, 0.0).unwrap();
        assert!(r.starts_with("đã dán thành @"));
        assert!(sc.describe().iter().any(|l| l.ends_with("box 200 300 20 20")));
        sc.edit(&edit("select 0 0 100 0 0 100 -100 0"), 0.0).unwrap();
        let r = sc.edit(&Edit::Cut, 1.0).unwrap();
        assert_eq!(r, format!("đã cắt @{a}"));
        assert!(!sc.describe().iter().any(|l| l.starts_with(&format!("@{a} "))));
    }

    #[test]
    fn element_shapes_do_not_move() {
        assert!(shape("box #3").moved(5, 5).is_none());
        assert_eq!(
            shape("line 0 0 10 10").moved(1, 2).unwrap().to_string(),
            "line 1 2 11 12"
        );
    }
}
