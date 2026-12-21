//! Layer 1: annotations Yui draws over the screen (design 7.1, 7.2).
//!
//! ```text
//! box #N ["nhãn"] | box X Y W H ["nhãn"]    frame a target (prefer #N)
//! circle X Y R                              a circle
//! line X1 Y1 X2 Y2                          a straight line
//! arrow X1 Y1 X2 Y2 ["nhãn"]                a curved arrow to the second point
//! step K X Y ["nhãn"]                       numbered step badge
//! label X Y "chữ"                           a short label
//! card X Y "chữ"                            a glass card with text
//! pen X Y DX DY DX DY ...                   a hand-drawn stroke (relative steps)
//! erase @id | clear                         remove one shape, or all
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
        text: String,
    },
    Pen {
        x: i32,
        y: i32,
        steps: Vec<(i32, i32)>,
        color: Option<String>,
    },
}

impl Shape {
    pub fn verb(&self) -> &'static str {
        match self {
            Shape::Box { .. } => "box",
            Shape::Circle { .. } => "circle",
            Shape::Line { .. } => "line",
            Shape::Arrow { .. } => "arrow",
            Shape::Step { .. } => "step",
            Shape::Label { .. } => "label",
            Shape::Card { .. } => "card",
            Shape::Pen { .. } => "pen",
        }
    }

    fn color_name(&self) -> Option<&str> {
        match self {
            Shape::Box { color, .. }
            | Shape::Circle { color, .. }
            | Shape::Line { color, .. }
            | Shape::Arrow { color, .. }
            | Shape::Step { color, .. }
            | Shape::Label { color, .. }
            | Shape::Pen { color, .. } => color.as_deref(),
            Shape::Card { .. } => None,
        }
    }

    pub fn color(&self) -> Rgba {
        self.color_name().and_then(parse_color).unwrap_or(crate::art::ACCENT)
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
            Shape::Line { x1, y1, x2, y2, .. } => write!(f, "line {x1} {y1} {x2} {y2}"),
            Shape::Arrow {
                x1, y1, x2, y2, label, ..
            } => write!(f, "arrow {x1} {y1} {x2} {y2}{}", opt(label)),
            Shape::Step {
                k, on: Some(n), label, ..
            } => write!(f, "step {k} #{n}{}", opt(label)),
            Shape::Step { k, x, y, label, .. } => write!(f, "step {k} {x} {y}{}", opt(label)),
            Shape::Label { x, y, text, .. } => write!(f, "label {x} {y} {}", quote(text)),
            Shape::Card { x, y, text } => write!(f, "card {x} {y} {}", quote(text)),
            Shape::Pen { x, y, steps, .. } => {
                write!(f, "pen {x} {y}")?;
                for (dx, dy) in steps {
                    write!(f, " {dx} {dy}")?;
                }
                Ok(())
            }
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
        "white" | "trang" => Some(crate::art::WHITE),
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
            Arg::Word(w) => {
                if parse_color(w).is_none() {
                    return Err(format!(
                        "{verb}: không hiểu \"{w}\" (màu: accent, red, green, blue, yellow, white, #RRGGBB)"
                    ));
                }
                if i + 1 != args.len() {
                    return Err(format!("{verb}: màu phải đứng cuối"));
                }
                color = Some(w.to_ascii_lowercase());
            }
        }
    }
    let label = strings.first().map(|s| text(s, verb)).transpose()?;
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
        _ if element.is_some() => return Err(format!("{verb}: chỉ box và step nhận #N")),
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
        "label" | "card" => {
            let v = need(2)?;
            let Some(t) = label else {
                return Err(format!("{verb}: thiếu chữ trong ngoặc kép"));
            };
            if verb == "label" {
                Shape::Label {
                    x: v[0],
                    y: v[1],
                    text: t,
                    color,
                }
            } else {
                if color.is_some() {
                    return Err("card: không nhận màu".into());
                }
                Shape::Card {
                    x: v[0],
                    y: v[1],
                    text: t,
                }
            }
        }
        "pen" => {
            no_label(&label)?;
            if nums.len() < 4 || !nums.len().is_multiple_of(2) {
                return Err("pen: cần X Y rồi từng cặp DX DY".into());
            }
            if nums.len() / 2 > MAX_PEN_POINTS {
                return Err(format!("pen: quá {MAX_PEN_POINTS} điểm"));
            }
            let v: Vec<i32> = nums.iter().map(|v| coord(v, "pen")).collect::<Result<_, _>>()?;
            Shape::Pen {
                x: v[0],
                y: v[1],
                steps: v[2..].chunks(2).map(|c| (c[0], c[1])).collect(),
                color,
            }
        }
        _ => return Err(format!("không biết hình \"{verb}\"")),
    };
    Ok(shape)
}

/// Verbs that draw.
pub const VERBS: [&str; 8] = ["box", "circle", "line", "arrow", "step", "label", "card", "pen"];

// ---------------------------------------------------------------- scene

#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub id: u32,
    pub shape: Shape,
    pub born_ms: f64,
    /// When it started fading out.
    pub dying_ms: Option<f64>,
}

/// The shapes on screen, with ids and fades. Times are milliseconds on any
/// monotonic clock.
#[derive(Debug, Default)]
pub struct Scene {
    shapes: Vec<Placed>,
    next_id: u32,
}

impl Scene {
    pub fn new() -> Scene {
        Scene {
            shapes: Vec::new(),
            next_id: 1,
        }
    }

    fn live(&self) -> impl Iterator<Item = &Placed> {
        self.shapes.iter().filter(|p| p.dying_ms.is_none())
    }

    /// Add a shape; its id (`@id`), or `draw_limit`.
    pub fn add(&mut self, shape: Shape, now_ms: f64) -> Result<u32, String> {
        if self.live().count() >= MAX_SHAPES {
            return Err(format!(
                "draw_limit: đã có {MAX_SHAPES} hình, xoá bớt (erase @id hoặc clear)"
            ));
        }
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        self.shapes.push(Placed {
            id,
            shape,
            born_ms: now_ms,
            dying_ms: None,
        });
        Ok(id)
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

    pub fn clear(&mut self, now_ms: f64) {
        for p in self.shapes.iter_mut().filter(|p| p.dying_ms.is_none()) {
            p.dying_ms = Some(now_ms);
        }
    }

    /// Drop shapes whose fade-out ended. True while something is fading.
    pub fn tick(&mut self, now_ms: f64) -> bool {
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
        self.live().map(|p| format!("@{} {}", p.id, p.shape)).collect()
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
    blit_mask(
        c,
        &m,
        x + pad + dot_w,
        y + (h - m.h as f64) / 2.0,
        crate::art::WHITE.with_alpha(alpha),
    );
    (w, h)
}

/// Draw one shape at `alpha`.
pub fn render_shape(c: &mut Canvas, s: &mut dyn Surface, shape: &Shape, alpha: f32) {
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
        Shape::Circle { x, y, r, .. } => {
            let (cx, cy) = s.map(*x as f64, *y as f64);
            c.ring(cx, cy, *r as f64 * s.zoom(), width, col);
        }
        Shape::Line { x1, y1, x2, y2, .. } => {
            segment(
                c,
                s.map(*x1 as f64, *y1 as f64),
                s.map(*x2 as f64, *y2 as f64),
                width,
                col,
            );
        }
        Shape::Arrow {
            x1, y1, x2, y2, label, ..
        } => {
            let a = s.map(*x1 as f64, *y1 as f64);
            let b = s.map(*x2 as f64, *y2 as f64);
            let pts = arrow_curve(a, b);
            polyline(c, &pts, width, col);
            // Head along the curve's last direction.
            let n = pts.len();
            let (px, py) = pts[n.saturating_sub(3)];
            let (dx, dy) = (b.0 - px, b.1 - py);
            let len = (dx * dx + dy * dy).sqrt().max(1e-9);
            let (ux, uy) = (dx / len, dy / len);
            let head = 14.0 * k;
            for side in [-1.0, 1.0] {
                let (hx, hy) = (
                    b.0 - head * (ux * 0.866 - side * uy * 0.5),
                    b.1 - head * (uy * 0.866 + side * ux * 0.5),
                );
                segment(c, b, (hx, hy), width, col);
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
            chip(c, s, text, cx, cy, alpha, Some(shape.color()));
        }
        Shape::Card { x, y, text } => {
            let (cx, cy) = s.map(*x as f64, *y as f64);
            let m = s.text(text, 17.0 * k, false);
            let pad = 14.0 * k;
            let (w, h) = (m.w as f64 + 2.0 * pad, m.h as f64 + 2.0 * pad);
            c.round_rect(cx, cy, w, h, 12.0 * k, Rgba::rgb(30, 28, 40, 0.78 * alpha));
            stroke_rect(
                c,
                (cx, cy, w, h),
                12.0 * k,
                1.0 * k,
                Rgba::rgb(255, 255, 255, 0.25 * alpha),
            );
            blit_mask(c, &m, cx + pad, cy + pad, crate::art::WHITE.with_alpha(alpha));
        }
        Shape::Pen { x, y, steps, .. } => {
            let mut pts = vec![(*x as f64, *y as f64)];
            for (dx, dy) in steps {
                let (lx, ly) = *pts.last().unwrap_or(&(0.0, 0.0));
                pts.push((lx + *dx as f64, ly + *dy as f64));
            }
            let mapped: Vec<_> = pts.iter().map(|(px, py)| s.map(*px, *py)).collect();
            polyline(c, &mapped, width, col);
        }
    }
}

/// Draw the whole scene at `now_ms`.
pub fn render(c: &mut Canvas, s: &mut dyn Surface, scene: &Scene, now_ms: f64) {
    for p in scene.shapes() {
        let a = opacity(p, now_ms);
        if a > 0.0 {
            render_shape(c, s, &p.shape, a);
        }
    }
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
        assert!(bad("circle", "#2").contains("chỉ box"));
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
        ] {
            let s = ok(v, a);
            let text = s.to_string();
            let (verb, rest) = text.split_once(' ').unwrap();
            assert_eq!(ok(verb, rest), s, "{text}");
        }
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

        let mut c = Canvas::new(120, 120);
        render_shape(&mut c, &mut Test, &ok("circle", "60 60 30"), 0.0);
        assert!(c.px.iter().all(|p| *p == 0), "invisible at alpha 0");
    }
}
