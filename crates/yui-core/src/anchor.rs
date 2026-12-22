//! Drawing on real things. A draw line that names what it marks
//! (`marker @"dòng tiêu đề"`, `arrow @"nút Lưu" "bấm đây"`) becomes lines
//! with the numbers of the frame Yui measured: highlighter covers the text
//! line exactly, an arrow stops at the edge, a label sits beside the thing
//! and not on it. The same rule for every shape, so no shape needs the
//! model to work out pixels. Pure.

use crate::aim::{self, Kind, Node};
use crate::coords::Rect;
use crate::draw::{Anchor, Shape};
use crate::refs::{self, Ref};

/// How a thing was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The app's own name for it: exact.
    Name,
    /// The app's own text: exact.
    Text,
    /// The picture chose it, the app's own frame was then taken.
    Measured,
    /// The picture only: a few pixels may be off.
    Picture,
}

impl How {
    pub fn text(self) -> &'static str {
        match self {
            How::Name => "theo tên nút",
            How::Text => "theo dòng chữ",
            How::Measured => "nhìn ảnh rồi đo khung thật",
            How::Picture => "chỉ theo ảnh",
        }
    }
}

/// A thing found on the screen, in image pixels: x, y, width, height.
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub rect: (i32, i32, i32, i32),
    /// One rectangle per line of text; the frame itself for a control.
    pub lines: Vec<(i32, i32, i32, i32)>,
    /// What the app calls it, or the request's own words.
    pub name: String,
    pub how: How,
    /// What sort of control the app says it is (0: not known).
    pub role: i32,
    /// A cell of a grid.
    pub cell: bool,
}

impl Spot {
    /// From rectangles in image pixels: one per line, or the frame alone.
    pub fn of(lines: &[Rect], name: &str, how: How) -> Option<Spot> {
        let all = lines.iter().copied().reduce(|a, b| a.union(&b))?;
        let t = |r: Rect| (r.x, r.y, r.w, r.h);
        Some(Spot {
            rect: t(all),
            lines: lines.iter().copied().map(t).collect(),
            name: name.chars().take(60).collect(),
            how,
            role: 0,
            cell: false,
        })
    }

    /// The same, known to be this thing of the app.
    pub fn being(mut self, n: &Node) -> Spot {
        self.role = n.role;
        self.cell = n.grid.is_some();
        self
    }

    pub fn center(&self) -> (i32, i32) {
        let (x, y, w, h) = self.rect;
        (x + w / 2, y + h / 2)
    }

    /// Radius of a ring around a thing about as wide as it is high.
    pub fn radius(&self) -> i32 {
        let (_, _, w, h) = self.rect;
        (((w * w + h * h) as f64).sqrt() / 2.0 + 4.0).round().max(12.0) as i32
    }

    /// The same thing moved.
    pub fn shifted(&self, dx: i32, dy: i32) -> Spot {
        let m = |(x, y, w, h): (i32, i32, i32, i32)| (x + dx, y + dy, w, h);
        Spot {
            rect: m(self.rect),
            lines: self.lines.iter().copied().map(m).collect(),
            ..self.clone()
        }
    }
}

/// Where the segment from `from` to the middle of `r` meets the edge of
/// `r` grown by `air`.
fn edge(r: (i32, i32, i32, i32), from: (f64, f64), air: f64) -> (i32, i32) {
    let (hw, hh) = (r.2 as f64 / 2.0 + air, r.3 as f64 / 2.0 + air);
    let (cx, cy) = (r.0 as f64 + r.2 as f64 / 2.0, r.1 as f64 + r.3 as f64 / 2.0);
    let (dx, dy) = (from.0 - cx, from.1 - cy);
    let t = (hw / dx.abs().max(1e-9)).min(hh / dy.abs().max(1e-9));
    if t >= 1.0 {
        // The other end is inside: point at the middle.
        return (cx.round() as i32, cy.round() as i32);
    }
    ((cx + dx * t).round() as i32, (cy + dy * t).round() as i32)
}

/// A start for an arrow to `r` that nobody placed: on the side with the
/// most room on a `size` image.
fn tail(r: (i32, i32, i32, i32), size: (i32, i32)) -> (f64, f64) {
    let (x, y, w, h) = r;
    let len = (size.1 / 9).clamp(70, 160);
    let (cx, cy) = (x + w / 2, y + h / 2);
    let rooms = [
        (size.0 - (x + w), (x + w + len, cy + len / 3)),
        (x, (x - len, cy + len / 3)),
        (size.1 - (y + h), (cx + len / 3, y + h + len)),
        (y, (cx + len / 3, y - len)),
    ];
    let &(_, p) = rooms.iter().max_by_key(|(room, _)| *room).expect("four sides");
    (
        p.0.clamp(2, (size.0 - 3).max(2)) as f64,
        p.1.clamp(2, (size.1 - 3).max(2)) as f64,
    )
}

/// The leading `X Y` of a text and what follows it.
fn lead_pair(s: &str) -> Option<((f64, f64), &str)> {
    let mut rest = s.trim_start();
    let mut n = [0.0; 2];
    for v in &mut n {
        let end = rest.find(|c: char| c.is_whitespace() || c == ',').unwrap_or(rest.len());
        *v = rest[..end].parse().ok()?;
        rest = rest[end..].trim_start_matches([' ', ',', '\t']);
    }
    Some(((n[0], n[1]), rest))
}

/// The draw lines a line with names stands for. `spots` answers `refs` one
/// to one; numbers in the line are image pixels already.
pub fn expand(line: &str, rs: &[Ref], spots: &[Spot], size: (i32, i32)) -> Result<Vec<String>, String> {
    let (Some(r0), Some(s0)) = (rs.first(), spots.first()) else {
        return Ok(vec![line.to_string()]);
    };
    let head = line[..r0.start].trim();
    let (verb, before) = head.split_once(char::is_whitespace).unwrap_or((head, ""));
    let verb = verb.to_lowercase();
    let before = before.trim();
    let after = line[rs[rs.len() - 1].end..].trim();
    let with = |s: String| if after.is_empty() { s } else { format!("{s} {after}") };
    let one = |v: Vec<String>| -> Result<Vec<String>, String> {
        if rs.len() > 1 {
            return Err(format!("{verb}: chỉ một @\"...\" mỗi dòng"));
        }
        Ok(v)
    };
    let (x, y, w, h) = s0.rect;
    match verb.as_str() {
        "circle" => {
            let squarish = w.max(h) * 10 <= w.min(h).max(1) * 16;
            let (cx, cy) = s0.center();
            one(vec![if squarish && !after.contains('"') {
                with(format!("circle {cx} {cy} {}", s0.radius()))
            } else {
                with(format!("circle {x} {y} {w} {h}"))
            }])
        }
        "box" => one(vec![with(format!("box {x} {y} {w} {h}"))]),
        "marker" | "highlight" => one(s0
            .lines
            .iter()
            .map(|(x, y, w, h)| with(format!("highlight {x} {y} {w} {h}")))
            .collect()),
        "underline" => one(s0
            .lines
            .iter()
            .map(|(x, y, w, h)| with(format!("line {x} {} {} {}", y + h + 2, x + w, y + h + 2)))
            .collect()),
        "arrow" | "line" => {
            let air = if verb == "arrow" { 6.0 } else { 0.0 };
            if let Some(s1) = spots.get(1) {
                let mid = |s: &Spot| {
                    let c = s.center();
                    (c.0 as f64, c.1 as f64)
                };
                let (ax, ay) = edge(s0.rect, mid(s1), air);
                let (bx, by) = edge(s1.rect, mid(s0), air);
                return Ok(vec![with(format!("{verb} {ax} {ay} {bx} {by}"))]);
            }
            // `arrow X Y @"..."` ends on the thing, `arrow @"..." X Y`
            // starts at it, `arrow @"..."` finds its own start.
            if let Some((p, _)) = lead_pair(before) {
                let (bx, by) = edge(s0.rect, p, air);
                return Ok(vec![with(format!("{verb} {} {} {bx} {by}", p.0 as i32, p.1 as i32))]);
            }
            if let Some((p, rest)) = lead_pair(after) {
                let (ax, ay) = edge(s0.rect, p, air);
                let l = format!("{verb} {ax} {ay} {} {} {rest}", p.0 as i32, p.1 as i32);
                return Ok(vec![l.trim_end().to_string()]);
            }
            let p = tail(s0.rect, size);
            let (bx, by) = edge(s0.rect, p, air);
            Ok(vec![with(format!("{verb} {} {} {bx} {by}", p.0 as i32, p.1 as i32))])
        }
        "step" => {
            if before.parse::<u32>().is_err() {
                return Err("step: cần số bước, ví dụ step 1 @\"nút Lưu\"".into());
            }
            one(vec![with(format!(
                "step {before} {} {}",
                (x - 4).max(0),
                (y - 4).max(0)
            ))])
        }
        "label" | "card" | "text" => {
            // Under the thing, or over it when there is no room below.
            let high = if verb == "label" { 34 } else { 90 };
            let ly = if y + h + 10 + high <= size.1 {
                y + h + 10
            } else {
                (y - 10 - high).max(0)
            };
            one(vec![with(format!("{verb} {} {ly}", x.max(0)))])
        }
        "pin" => one(vec![with(format!("pin {} {}", x + w, y))]),
        "point" => {
            let (cx, cy) = s0.center();
            one(vec![with(format!("point {cx},{cy}"))])
        }
        "erase" | "eraser" => {
            let my = y + h / 2;
            one(vec![format!("eraser {x} {my} {w} 0")])
        }
        _ => Err(format!("{verb}: không nhận @\"...\", hãy viết tọa độ")),
    }
}

/// The same for a line that acts: the pointer goes to the middle.
/// `type @"ô tìm kiếm" "chữ"` becomes a click in the field, then typing.
pub fn expand_act(line: &str, rs: &[Ref], spots: &[Spot]) -> Vec<String> {
    let verb = line.split_whitespace().next().unwrap_or("").to_lowercase();
    let at = |s: &Spot| {
        let (x, y) = s.center();
        refs::point_for(&verb, x.max(0) as u32, y.max(0) as u32)
    };
    if matches!(verb.as_str(), "type" | "fill")
        && let (Some(r), Some(s)) = (rs.first(), spots.first())
    {
        let (x, y) = s.center();
        return vec![
            format!("click {},{}", x.max(0), y.max(0)),
            format!("{verb} {}", line[r.end..].trim()),
        ];
    }
    vec![refs::substitute(line, rs, &spots.iter().map(at).collect::<Vec<_>>())]
}

/// A line with names, its loose numbers turned from the model's picture
/// pixels into image pixels by `f`. `act`: a line that acts (`click X,Y`,
/// `scroll @"x" -3` keeps its -3); else a draw line, whose numbers all come
/// in pairs (but the step's own number). A radius or width left over is
/// dropped: Yui measures the thing itself.
pub fn to_pixels(line: &str, act: bool, f: &dyn Fn(f64, f64) -> Result<(u32, u32), String>) -> Result<String, String> {
    // Words, with quoted pieces (and their @) kept whole.
    let mut toks: Vec<String> = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut escaped) = (false, false);
    for c in line.chars() {
        if quoted {
            cur.push(c);
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => quoted = false,
                _ => {}
            }
        } else if c.is_whitespace() {
            if !cur.is_empty() {
                toks.push(std::mem::take(&mut cur));
            }
        } else {
            quoted = c == '"';
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        toks.push(cur);
    }
    let num = |t: &str| -> Option<f64> {
        if t.starts_with(['+', '-']) {
            return None;
        }
        t.parse::<f64>().ok().filter(|v| v.is_finite())
    };
    let verb = toks.first().map(|v| v.to_lowercase()).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    let mut wait: Option<f64> = None;
    let mut keep = usize::from(verb == "step");
    let pairs = !act || matches!(verb.as_str(), "click" | "double" | "move" | "drag");
    let mut it = toks.into_iter().peekable();
    out.extend(it.next());
    while let Some(t) = it.next() {
        if !act && matches!(t.to_lowercase().as_str(), "width" | "id" | "fill" | "stroke") {
            it.next();
            continue;
        }
        let parts: Vec<Option<f64>> = t.split(',').map(num).collect();
        let comma = parts.len() > 1;
        if parts.iter().any(Option::is_none) || (!comma && !pairs) {
            wait = None;
            out.push(t);
            continue;
        }
        if keep > 0 && !comma {
            keep -= 1;
            out.push(t);
            continue;
        }
        for v in parts.into_iter().flatten() {
            match wait.take() {
                None => wait = Some(v),
                Some(x) => {
                    let (x, y) = f(x, v)?;
                    out.push(if act { format!("{x},{y}") } else { format!("{x} {y}") });
                }
            }
        }
    }
    Ok(out.join(" "))
}

/// A shape drawn at numbers the model read off the picture, pulled onto the
/// real thing there: highlighter onto the lines of text under it, a box or
/// a ring onto the control it nearly frames. `lines` and `nodes` are in
/// image pixels. None: nothing fits, the shape stays as it is.
pub fn settle(shape: &Shape, nodes: &[Node], lines: &[Rect]) -> Option<(Vec<Shape>, String)> {
    match shape {
        Shape::Marker { color, .. } => {
            let (x0, y0, x1, y1) = shape.bounds()?;
            let b = Rect::from_ltrb(x0 as i32, y0 as i32, x1 as i32, (y1 as i32).max(y0 as i32 + 1));
            let on = aim::on_lines(b, lines, false);
            (!on.is_empty()).then(|| {
                let v = on
                    .iter()
                    .map(|l| Shape::Highlight {
                        x: l.x,
                        y: l.y,
                        w: l.w,
                        h: l.h,
                        color: color.clone(),
                    })
                    .collect();
                (v, "dòng chữ".to_string())
            })
        }
        Shape::Box {
            at: Anchor::Rect { x, y, w, h },
            label,
            color,
        } => {
            let n = &nodes[aim::refine(
                Kind::Any,
                Rect {
                    x: *x,
                    y: *y,
                    w: *w,
                    h: *h,
                },
                nodes,
            )?];
            let s = Shape::Box {
                at: Anchor::Rect {
                    x: n.rect.x,
                    y: n.rect.y,
                    w: n.rect.w,
                    h: n.rect.h,
                },
                label: label.clone(),
                color: color.clone(),
            };
            Some((vec![s], n.name.clone()))
        }
        Shape::Circle { x, y, r, color } => {
            let b = Rect {
                x: x - r,
                y: y - r,
                w: 2 * r,
                h: 2 * r,
            };
            let n = &nodes[aim::refine(Kind::Any, b, nodes)?];
            let s = Spot::of(&[n.rect], &n.name, How::Measured)?;
            let (cx, cy) = s.center();
            Some((
                vec![Shape::Circle {
                    x: cx,
                    y: cy,
                    r: s.radius(),
                    color: color.clone(),
                }],
                n.name.clone(),
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::parse_line;

    fn spot(x: i32, y: i32, w: i32, h: i32) -> Spot {
        Spot {
            rect: (x, y, w, h),
            lines: vec![(x, y, w, h)],
            name: "x".into(),
            how: How::Name,
            role: 0,
            cell: false,
        }
    }

    const SIZE: (i32, i32) = (1920, 1080);

    fn go(line: &str, spots: &[Spot]) -> Vec<String> {
        let out = expand(line, &refs::refs(line), spots, SIZE).unwrap();
        for l in &out {
            parse_line(l).unwrap_or_else(|e| panic!("{l}: {e}"));
        }
        out
    }

    #[test]
    fn highlighter_covers_each_line_and_nothing_else() {
        let mut s = spot(60, 140, 420, 80);
        s.lines = vec![(60, 140, 420, 38), (60, 182, 200, 38)];
        assert_eq!(
            go("marker @\"đoạn mở đầu\" green", &[s]),
            ["highlight 60 140 420 38 green", "highlight 60 182 200 38 green"]
        );
    }

    #[test]
    fn a_wide_title_gets_an_oval_and_an_icon_a_circle() {
        assert_eq!(
            go("circle @\"tiêu đề\"", &[spot(60, 140, 420, 44)]),
            ["circle 60 140 420 44"]
        );
        assert_eq!(go("circle @\"icon\"", &[spot(100, 100, 32, 32)]), ["circle 116 116 27"]);
        assert_eq!(
            go("box @\"nút Lưu\" \"bấm đây\" red", &[spot(10, 20, 60, 24)]),
            ["box 10 20 60 24 \"bấm đây\" red"]
        );
    }

    #[test]
    fn an_arrow_stops_at_the_edge() {
        let s = spot(500, 500, 100, 40);
        // From the left, level with the middle: ends 6 px before the edge.
        assert_eq!(
            go("arrow 200 520 @\"nút\"", std::slice::from_ref(&s)),
            ["arrow 200 520 494 520"]
        );
        assert_eq!(
            go("arrow @\"nút\" 900 520 \"ra đây\"", std::slice::from_ref(&s)),
            ["arrow 606 520 900 520 \"ra đây\""]
        );
        let two = go("arrow @\"a\" @\"b\"", &[s.clone(), spot(900, 500, 100, 40)]);
        assert_eq!(two, ["arrow 606 520 894 520"]);
        // On its own it finds a start, on the screen, that is not on the thing.
        for r in [
            spot(0, 0, 100, 40),
            spot(1820, 1040, 100, 40),
            spot(900, 500, 80, 30),
            spot(0, 0, 1920, 60),
        ] {
            let l = go("arrow @\"x\"", std::slice::from_ref(&r));
            let n: Vec<i32> = l[0].split(' ').skip(1).map(|v| v.parse().unwrap()).collect();
            assert!((0..1920).contains(&n[0]) && (0..1080).contains(&n[1]), "{l:?}");
            let (x, y, w, h) = r.rect;
            assert!(!(n[0] >= x && n[0] <= x + w && n[1] >= y && n[1] <= y + h), "{l:?}");
        }
    }

    #[test]
    fn labels_sit_beside_the_thing() {
        assert_eq!(
            go("label @\"x\" \"đây\"", &[spot(50, 100, 80, 30)]),
            ["label 50 140 \"đây\""]
        );
        // At the bottom of the screen: above it.
        let l = go("label @\"x\" \"đây\"", &[spot(50, 1040, 80, 30)]);
        assert_eq!(l, ["label 50 996 \"đây\""]);
        assert_eq!(
            go("step 2 @\"x\" \"rồi bấm\"", &[spot(50, 100, 80, 30)]),
            ["step 2 46 96 \"rồi bấm\""]
        );
        assert_eq!(go("point @\"x\"", &[spot(50, 100, 80, 30)]), ["point 90,115"]);
        assert_eq!(
            go("underline @\"x\"", &[spot(50, 100, 80, 30)]),
            ["line 50 132 130 132"]
        );
    }

    #[test]
    fn a_shape_that_cannot_take_a_name_says_so() {
        let l = "pen @\"x\" 10 10";
        assert!(expand(l, &refs::refs(l), &[spot(1, 1, 9, 9)], SIZE).is_err());
        let l = "step @\"x\"";
        assert!(expand(l, &refs::refs(l), &[spot(1, 1, 9, 9)], SIZE).is_err());
    }

    #[test]
    fn typing_into_a_named_field_clicks_it_first() {
        let l = "type @\"ô tìm kiếm\" \"mèo con\"";
        assert_eq!(
            expand_act(l, &refs::refs(l), &[spot(100, 50, 200, 30)]),
            ["click 200,65", "type \"mèo con\""]
        );
        let l = "click @\"nút Lưu\" double";
        assert_eq!(
            expand_act(l, &refs::refs(l), &[spot(100, 50, 40, 20)]),
            ["click 120,60 double"]
        );
    }

    #[test]
    fn loose_numbers_beside_a_name_become_image_pixels() {
        let f = |x: f64, y: f64| Ok(((x * 2.5) as u32, (y * 2.5) as u32));
        let go = |l: &str, act| to_pixels(l, act, &f).unwrap();
        assert_eq!(
            go("arrow 100 200 @\"nút 3 4\" \"bấm 5 6\" red", false),
            "arrow 250 500 @\"nút 3 4\" \"bấm 5 6\" red"
        );
        assert_eq!(go("arrow @\"a\" 10,20", false), "arrow @\"a\" 25 50");
        assert_eq!(go("step 2 @\"a\" \"x\"", false), "step 2 @\"a\" \"x\"");
        assert_eq!(go("circle @\"a\" 30", false), "circle @\"a\"");
        assert_eq!(go("marker @\"a\" width 12 green", false), "marker @\"a\" green");
        assert_eq!(go("drag @\"a\" 10,20", true), "drag @\"a\" 25,50");
        assert_eq!(go("drag 10 20 @\"a\"", true), "drag 25,50 @\"a\"");
        assert_eq!(go("scroll @\"a\" -3", true), "scroll @\"a\" -3");
        assert_eq!(go("type @\"ô\" \"1 2 \\\" 3\"", true), "type @\"ô\" \"1 2 \\\" 3\"");
        let bad = |_: f64, _: f64| -> Result<(u32, u32), String> { Err("ngoài ảnh".into()) };
        assert!(to_pixels("arrow @\"a\" 10 20", false, &bad).is_err());
    }

    #[test]
    fn a_shape_at_guessed_numbers_is_pulled_onto_the_real_thing() {
        let line = Rect {
            x: 60,
            y: 130,
            w: 400,
            h: 24,
        };
        let shape = |l: &str| match parse_line(l).unwrap() {
            crate::command::Command::Draw(s) => s,
            c => panic!("{c}"),
        };
        let (v, _) = settle(&shape("marker 70 126 370 0 green"), &[], &[line]).unwrap();
        assert_eq!(v[0].to_string(), "highlight 60 130 400 24 green");
        assert!(settle(&shape("marker 70 700 370 0"), &[], &[line]).is_none());
        let node = Node {
            role: crate::table::role::BUTTON,
            name: "Lưu".into(),
            rect: Rect {
                x: 100,
                y: 100,
                w: 80,
                h: 30,
            },
            enabled: true,
            grid: None,
        };
        let (v, n) = settle(&shape("box 94 96 90 40 \"đây\""), std::slice::from_ref(&node), &[]).unwrap();
        assert_eq!(
            (v[0].to_string(), n.as_str()),
            ("box 100 100 80 30 \"đây\"".into(), "Lưu")
        );
        // A box around a whole panel is not the button inside it.
        assert!(settle(&shape("box 0 0 600 400"), &[node], &[]).is_none());
    }
}
