//! Pictures: one kind of shape strong enough to draw a hen. A `path` is an
//! outline of curves with a colour inside and an ink line on it, and it has
//! a name, so a part can be changed later ("con gà/mào"):
//!
//! ```text
//! path "con gà/thân" "M 200 300 C ..." fill #F6E3C0 #D9A861 90 ink #3A2A1E 5 brush ink
//! path "con gà/bóng" "M ..." fill #000000 alpha 0.18 soft 14
//! path "con gà/vằn" "M ..." ink #C98B3C 4 brush pencil in "con gà/thân"
//! group "con gà" scale 1.3
//! ```
//!
//! Two more kinds write the curves for the painter: `body` grows one skin
//! over a row of joints ([`body`]), `many` repeats a feather or a leaf along
//! a line, each a little different ([`many`]).
//!
//! The curves come from the model; the hand does not. How a line swells,
//! thins, trembles and ends is Yui's own ([`Brush`]), the same for the same
//! part every time. Pure: tested without a window.

pub mod body;
pub mod many;
pub mod proof;

use std::fmt;

use kurbo::{Affine, BezPath, PathEl, Point, Shape as _, Vec2};
use tiny_skia::{FillRule, Mask as SkMask, PathBuilder, Transform};

use crate::art::{Canvas, Rgba};
use crate::draw::parse_color;
use body::Bones;
use many::Many;

/// Most curve pieces in one path, and the longest its text may be.
pub const MAX_PIECES: usize = 600;
pub const MAX_CHARS: usize = 12_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Brush {
    /// A nib: swells in curves and on the way down, thin at both ends.
    #[default]
    Ink,
    /// Two light grainy passes that do not quite meet.
    Pencil,
    /// Even and flat, round ends.
    Marker,
    /// Wide, made of hairs, dry towards the end.
    Brush,
}

impl Brush {
    pub const ALL: [(&'static str, Brush); 4] = [
        ("ink", Brush::Ink),
        ("pencil", Brush::Pencil),
        ("marker", Brush::Marker),
        ("brush", Brush::Brush),
    ];

    fn parse(w: &str) -> Option<Brush> {
        Brush::ALL.iter().find(|(n, _)| *n == w).map(|(_, b)| *b)
    }

    fn name(self) -> &'static str {
        Brush::ALL.iter().find(|(_, b)| *b == self).map_or("ink", |(n, _)| n)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fill {
    pub color: String,
    /// The colour at the other side, and which way it goes (degrees, 0 is
    /// left to right, 90 top to bottom).
    pub to: Option<(String, f64)>,
    /// Watercolour: darker at the rim, uneven inside.
    pub wash: bool,
    /// Swelling: light from the upper left, its own shade on the other
    /// side and a little light back from below.
    pub round: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ink {
    pub color: String,
    pub width: f64,
    pub brush: Brush,
    /// A thin line on both sides of it: legs, twigs, spokes.
    pub edge: Option<(String, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub name: String,
    pub d: BezPath,
    pub fill: Option<Fill>,
    pub ink: Option<Ink>,
    pub alpha: f64,
    /// Blurred by so much: a shadow, a blush.
    pub soft: f64,
    /// Only where this other part is filled.
    pub within: Option<String>,
    /// Joined to this other part: moved until it reaches into it. The model
    /// says what belongs together, Yui measures where that is.
    pub on: Option<String>,
    /// Put under this other part, wherever that lies in the pile.
    pub under: Option<String>,
    /// What the curves are made from, when the painter gave that instead.
    pub bones: Option<Bones>,
    pub many: Option<Many>,
}

fn num(v: f64) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn svg(d: &BezPath) -> String {
    let mut out = String::new();
    let p = |p: Point| format!("{} {}", num(p.x), num(p.y));
    for e in d.elements() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&match e {
            PathEl::MoveTo(a) => format!("M {}", p(*a)),
            PathEl::LineTo(a) => format!("L {}", p(*a)),
            PathEl::QuadTo(a, b) => format!("Q {} {}", p(*a), p(*b)),
            PathEl::CurveTo(a, b, c) => format!("C {} {} {}", p(*a), p(*b), p(*c)),
            PathEl::ClosePath => "Z".into(),
        });
    }
    out
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = quote(&self.name);
        if let Some(b) = &self.bones {
            let row = |r: &Vec<(f64, f64, f64)>| {
                let j: Vec<String> = r
                    .iter()
                    .map(|c| format!("{},{},{}", num(c.0), num(c.1), num(c.2)))
                    .collect();
                j.join(" ")
            };
            let rows: Vec<String> = b.rows.iter().map(row).collect();
            write!(f, "body {name} {} blend {}", quote(&rows.join(" | ")), num(b.blend))?;
        } else if let Some(m) = &self.many {
            write!(
                f,
                "many {name} {} {} {} count {}",
                quote(&m.what),
                if m.over { "over" } else { "along" },
                quote(&svg(&m.along)),
                m.count
            )?;
            write!(
                f,
                " size {} {} turn {} {}",
                num(m.size.0),
                num(m.size.1),
                num(m.turn.0),
                num(m.turn.1)
            )?;
            write!(f, " rows {} gap {} vary {:.2}", m.rows, num(m.gap), m.vary)?;
            if m.mirrored {
                write!(f, " mirrored")?;
            }
        } else {
            write!(f, "path {name} {}", quote(&svg(&self.d)))?;
        }
        if let Some(c) = &self.fill {
            write!(f, " {} {}", if c.wash { "wash" } else { "fill" }, c.color)?;
            if let Some((to, a)) = &c.to {
                write!(f, " {to} {}", num(*a))?;
            }
            if c.round {
                write!(f, " round")?;
            }
        }
        if let Some(i) = &self.ink {
            write!(f, " ink {} {} brush {}", i.color, num(i.width), i.brush.name())?;
            if let Some((c, w)) = &i.edge {
                write!(f, " edge {c} {}", num(*w))?;
            }
        }
        if self.alpha < 1.0 {
            write!(f, " alpha {:.2}", self.alpha)?;
        }
        if self.soft > 0.0 {
            write!(f, " soft {}", num(self.soft))?;
        }
        if let Some(w) = &self.within {
            write!(f, " in {}", quote(w))?;
        }
        if let Some(w) = &self.on {
            write!(f, " on {}", quote(w))?;
        }
        if let Some(w) = &self.under {
            write!(f, " under {}", quote(w))?;
        }
        Ok(())
    }
}

/// Words and quoted texts of a line, after its verb.
#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
}

fn toks(line: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut it = line.chars().peekable();
    while let Some(&c) = it.peek() {
        if c.is_whitespace() {
            it.next();
        } else if c == '"' {
            it.next();
            let mut s = String::new();
            loop {
                match it.next() {
                    Some('\\') => s.extend(it.next()),
                    Some('"') => break,
                    Some(c) => s.push(c),
                    None => return Err("thiếu dấu \" đóng".into()),
                }
            }
            out.push(Tok::Str(s));
        } else {
            let mut s = String::new();
            while let Some(&c) = it.peek().filter(|c| !c.is_whitespace() && **c != '"') {
                s.push(c);
                it.next();
            }
            out.push(Tok::Word(s));
        }
    }
    Ok(out)
}

const HOW_LOOK: &str = "[fill|wash #MÀU [#MÀU2 GÓC] [round]] [ink #MÀU RỘNG [brush ink|pencil|marker|brush] [edge #MÀU RỘNG]] [alpha 0-1] [soft N] [in \"phần\"] [on \"phần\"] [under \"phần\"]";

/// How a line of this verb is written.
pub fn how(verb: &str) -> String {
    let head = match verb {
        "body" => "body \"tên\" \"X,Y,R X,Y,R ... | X,Y,R ...\" [blend N]",
        "many" => {
            "many \"tên\" \"feather|scale|leaf|petal|blade|tile|drop|dot|star\" along|over \"M X Y C ...\" count N size S [S2] [turn A [B]] [rows R gap G] [vary 0-1]"
        }
        _ => "path \"tên\" \"M X Y C ... Z\"",
    };
    format!("{head} {HOW_LOOK}")
}

/// Verbs that make a part of a picture.
pub const VERBS: [&str; 3] = ["path", "body", "many"];

fn color(w: &str) -> Result<String, String> {
    parse_color(w)
        .map(|_| w.to_string())
        .ok_or_else(|| format!("path: \"{w}\" không phải màu (#RRGGBB)"))
}

/// Curves as models write them: a `C` with two points where three belong
/// is a `Q`.
fn read(d: &str) -> Result<BezPath, kurbo::SvgParseError> {
    BezPath::from_svg(d).or_else(|e| {
        let mut out = String::new();
        for (i, c) in d.char_indices() {
            let run = |c: char| {
                let rest = &d[i + c.len_utf8()..];
                let end = rest
                    .find(|c: char| c.is_ascii_alphabetic() && c != 'e')
                    .unwrap_or(rest.len());
                rest[..end]
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|w| !w.is_empty())
                    .count()
            };
            out.push(match c {
                'C' if run(c) == 4 => 'Q',
                'c' if run(c) == 4 => 'q',
                c => c,
            });
        }
        BezPath::from_svg(&out).map_err(|_| e)
    })
}

/// A line that makes a part, verb included.
pub fn parse(line: &str) -> Result<Path, String> {
    let t = toks(line)?;
    let mut it = t.into_iter().peekable();
    let verb = match it.next() {
        Some(Tok::Word(w)) if VERBS.contains(&w.to_ascii_lowercase().as_str()) => w.to_ascii_lowercase(),
        _ => return Err(format!("Viết đúng: {}", how("path"))),
    };
    let wrong = |e: &str| format!("{verb}: {e}. Viết đúng: {}", how(&verb));
    let (Some(Tok::Str(name)), Some(Tok::Str(d))) = (it.next(), it.next()) else {
        return Err(wrong("cần tên rồi hình, đều trong ngoặc kép"));
    };
    if name.trim().is_empty() || name.chars().count() > 80 {
        return Err(format!("{verb}: tên rỗng hoặc dài quá 80 ký tự"));
    }
    if d.len() > MAX_CHARS {
        return Err(format!("{verb}: dài quá {MAX_CHARS} ký tự; chia thành nhiều phần"));
    }
    let curves = |d: &str| read(d.trim()).map_err(|e| format!("{verb} \"{name}\": đường sai cú pháp ({e})"));
    let (mut bones, mut many) = (None, None);
    let d = match verb.as_str() {
        "body" => {
            bones = Some(Bones::parse(&d)?);
            BezPath::new()
        }
        "many" => {
            Many::motif(d.trim())?;
            many = Some(Many {
                what: d.trim().to_string(),
                along: BezPath::new(),
                over: false,
                count: 0,
                size: (0.0, 0.0),
                turn: (0.0, 0.0),
                rows: 1,
                gap: 0.0,
                vary: 0.35,
                mirrored: false,
            });
            BezPath::new()
        }
        _ => {
            let d = curves(&d)?;
            if d.elements().len() < 2 || d.elements().len() > MAX_PIECES {
                return Err(format!("path \"{name}\": cần từ 2 tới {MAX_PIECES} đoạn"));
            }
            d
        }
    };
    let mut p = Path {
        name: name.trim().to_string(),
        d,
        fill: None,
        ink: None,
        alpha: 1.0,
        soft: 0.0,
        within: None,
        on: None,
        under: None,
        bones,
        many,
    };
    let number = |t: Option<&Tok>| match t {
        Some(Tok::Word(w)) => w
            .trim_end_matches(['%', '°'])
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite()),
        _ => None,
    };
    while let Some(t) = it.next() {
        let Tok::Word(w) = t else {
            return Err(wrong("thừa chuỗi chữ"));
        };
        match w.to_ascii_lowercase().as_str() {
            k @ ("fill" | "wash") => {
                let Some(Tok::Word(c)) = it.next() else {
                    return Err(format!("path: {k} cần một màu"));
                };
                if c.eq_ignore_ascii_case("none") {
                    continue;
                }
                let mut f = Fill {
                    color: color(&c)?,
                    to: None,
                    wash: k == "wash",
                    round: false,
                };
                if let Some(Tok::Word(c2)) = it.peek()
                    && c2.starts_with('#')
                {
                    let c2 = color(&c2.clone())?;
                    it.next();
                    let angle = number(it.peek()).unwrap_or(90.0);
                    if number(it.peek()).is_some() {
                        it.next();
                    }
                    f.to = Some((c2, angle));
                }
                p.fill = Some(f);
            }
            "ink" | "stroke" => {
                let Some(Tok::Word(c)) = it.next() else {
                    return Err("path: ink cần một màu".into());
                };
                if c.eq_ignore_ascii_case("none") {
                    continue;
                }
                let color = color(&c)?;
                let width = number(it.peek());
                if width.is_some() {
                    it.next();
                }
                p.ink = Some(Ink {
                    color,
                    width: width.unwrap_or(3.0).clamp(0.3, 200.0),
                    brush: Brush::Ink,
                    edge: None,
                });
            }
            "edge" => {
                let Some(Tok::Word(c)) = it.next() else {
                    return Err("path: edge cần một màu".into());
                };
                let c = color(&c)?;
                let w = number(it.peek());
                if w.is_some() {
                    it.next();
                }
                if let Some(i) = &mut p.ink {
                    i.edge = Some((c, w.unwrap_or(2.5).clamp(0.3, 40.0)));
                }
            }
            "brush" => {
                let b = match it.next() {
                    Some(Tok::Word(b)) => Brush::parse(&b.to_ascii_lowercase()),
                    _ => None,
                }
                .ok_or("path: brush là ink, pencil, marker hoặc brush")?;
                if let Some(i) = &mut p.ink {
                    i.brush = b;
                }
            }
            "alpha" => {
                p.alpha = number(it.next().as_ref())
                    .ok_or("path: alpha cần số từ 0 tới 1")?
                    .clamp(0.0, 1.0)
            }
            "soft" => {
                p.soft = number(it.next().as_ref())
                    .ok_or("path: soft cần một số")?
                    .clamp(0.0, 200.0)
            }
            k @ ("in" | "on" | "under") => match it.next() {
                Some(Tok::Str(n)) => match k {
                    "in" => p.within = Some(n),
                    "on" => p.on = Some(n),
                    _ => p.under = Some(n),
                },
                _ => return Err(wrong(&format!("{k} cần tên phần trong ngoặc kép"))),
            },
            "round" => {
                if let Some(f) = &mut p.fill {
                    f.round = true;
                }
            }
            k @ ("along" | "over") => match (it.next(), &mut p.many) {
                (Some(Tok::Str(d)), Some(m)) => {
                    m.along = curves(&d)?;
                    m.over = k == "over";
                }
                _ => return Err(wrong("along hay over cần một đường trong ngoặc kép")),
            },
            "mirrored" => {
                if let Some(m) = &mut p.many {
                    m.mirrored = true;
                }
            }
            k @ ("blend" | "count" | "size" | "turn" | "rows" | "gap" | "vary") => {
                let v = number(it.next().as_ref()).ok_or_else(|| wrong(&format!("{k} cần một số")))?;
                let two = matches!(k, "size" | "turn").then(|| number(it.peek())).flatten();
                if two.is_some() {
                    it.next();
                }
                match (k, &mut p.bones, &mut p.many) {
                    ("blend", Some(b), _) => b.blend = v.clamp(0.0, 400.0),
                    ("count", _, Some(m)) => m.count = v.clamp(0.0, many::MOST as f64) as usize,
                    ("size", _, Some(m)) => m.size = (v.abs(), two.unwrap_or(v).abs()),
                    ("turn", _, Some(m)) => m.turn = (v, two.unwrap_or(v)),
                    ("rows", _, Some(m)) => m.rows = v.clamp(1.0, 40.0) as usize,
                    ("gap", _, Some(m)) => m.gap = v,
                    ("vary", _, Some(m)) => m.vary = v.clamp(0.0, 1.0),
                    _ => return Err(wrong(&format!("không có {k}"))),
                }
            }
            o => return Err(wrong(&format!("không hiểu \"{o}\""))),
        }
    }
    if let Some(m) = &mut p.many {
        if m.along.elements().len() < 2 || m.count == 0 || m.size.0 <= 0.0 {
            return Err(wrong("cần along hoặc over, count và size"));
        }
        if m.count * m.rows > many::MOST {
            return Err(format!("many: nhiều quá {} cái", many::MOST));
        }
        if m.rows > 1 && m.gap == 0.0 {
            m.gap = m.size.0 * 0.55;
        }
    }
    p.grow();
    let b = p.d.bounding_box();
    if !b.is_finite() || b.x0 < -20_000.0 || b.x1 > 20_000.0 || b.y0 < -20_000.0 || b.y1 > 20_000.0 {
        return Err(format!("{verb} \"{}\": toạ độ quá xa tờ giấy", p.name));
    }
    if p.fill.is_none() && p.ink.is_none() {
        return Err("path: cần fill (màu trong) hoặc ink (nét viền)".into());
    }
    Ok(p)
}

/// What is done to every part of a thing.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Move(f64, f64),
    /// About the middle of its foot, so it stays on the ground.
    Scale(f64),
    Turn(f64),
    Flip,
    Front,
    Back,
    Drop,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub op: Op,
}

impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "group {} ", quote(&self.name))?;
        match &self.op {
            Op::Move(x, y) => write!(f, "move {} {}", num(*x), num(*y)),
            Op::Scale(k) => write!(f, "scale {k:.3}"),
            Op::Turn(a) => write!(f, "turn {}", num(*a)),
            Op::Flip => write!(f, "flip"),
            Op::Front => write!(f, "front"),
            Op::Back => write!(f, "back"),
            Op::Drop => write!(f, "drop"),
        }
    }
}

pub const HOW_GROUP: &str = "group \"tên\" move DX DY | scale K | turn ĐỘ | flip | front | back | drop";

pub fn parse_group(line: &str) -> Result<Group, String> {
    let bad = || format!("Viết đúng: {HOW_GROUP}");
    let t = toks(line)?;
    let [Tok::Word(_), Tok::Str(name), Tok::Word(op), rest @ ..] = &t[..] else {
        return Err(bad());
    };
    let n: Vec<f64> = rest
        .iter()
        .flat_map(|t| match t {
            Tok::Word(w) => w.split(',').map(str::to_string).collect::<Vec<_>>(),
            Tok::Str(_) => Vec::new(),
        })
        .map(|w| w.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(bad))
        .collect::<Result<_, _>>()?;
    let op = match (op.to_ascii_lowercase().as_str(), &n[..]) {
        ("move", [x, y]) => Op::Move(*x, *y),
        ("scale", [k]) if (0.05..=20.0).contains(k) => Op::Scale(*k),
        ("turn", [a]) => Op::Turn(*a),
        ("flip", []) => Op::Flip,
        ("front", []) => Op::Front,
        ("back", []) => Op::Back,
        ("drop", []) => Op::Drop,
        _ => return Err(bad()),
    };
    Ok(Group {
        name: name.trim().to_string(),
        op,
    })
}

/// Whether a part is, or belongs to, the thing named: "con gà/đầu/mào" is
/// in "con gà", in "đầu" and in "con gà/đầu".
pub fn belongs(part: &str, thing: &str) -> bool {
    let seg = |s: &str| s.split('/').map(|w| w.trim().to_lowercase()).collect::<Vec<_>>();
    let (p, t) = (seg(part), seg(thing));
    !t.is_empty() && p.windows(t.len()).any(|w| w == t)
}

impl Path {
    /// The curves, from the bones or the repeats they are made of.
    fn grow(&mut self) {
        if let Some(b) = &self.bones {
            self.d = b.outline();
        } else if let Some(m) = &self.many {
            self.d = BezPath::new();
            for o in m.each(seed_of(&self.name)) {
                self.d.extend(o.d);
            }
        }
    }

    /// The same part, moved and scaled as `a` says; `k` is how much lengths
    /// grow.
    pub fn mapped(&self, a: Affine, k: f64) -> Path {
        let mut p = self.clone();
        p.d.apply_affine(a);
        if let Some(b) = &mut p.bones {
            b.map(
                |x, y| {
                    let q = a * Point::new(x, y);
                    (q.x, q.y)
                },
                k,
            );
        }
        if let Some(m) = &mut p.many {
            m.along.apply_affine(a);
            m.size = (m.size.0 * k, m.size.1 * k);
            m.gap *= k;
            m.mirrored ^= a.determinant() < 0.0;
        }
        p.soft *= k;
        if let Some(i) = &mut p.ink {
            i.width *= k;
            if let Some((_, w)) = &mut i.edge {
                *w *= k;
            }
        }
        p
    }

    /// Joined to `to`: moved the shortest way until it reaches well into it.
    /// A part that does already, or belongs far away, stays where it is.
    pub fn joined(&self, to: &Path) -> Path {
        let (mine, its) = (self.outline(), to.outline());
        if mine.is_empty() || its.len() < 3 {
            return self.clone();
        }
        let b = self.d.bounding_box();
        let size = b.width().max(b.height()).max(1.0);
        let deep = (size * 0.14).clamp(3.0, 14.0);
        // How far inside a point is; below 0 when it is outside.
        let depth = |p: (f64, f64)| {
            let near = its
                .iter()
                .zip(its.iter().cycle().skip(1))
                .map(|(a, b)| {
                    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
                    let t = (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / (vx * vx + vy * vy).max(1e-9)).clamp(0.0, 1.0);
                    let q = (a.0 + vx * t, a.1 + vy * t);
                    ((q.0 - p.0).hypot(q.1 - p.1), q)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap_or((f64::MAX, p));
            let within = to.d.winding(Point::new(p.0, p.1)) != 0;
            (if within { near.0 } else { -near.0 }, near.1)
        };
        let Some((p, (d, q))) = mine
            .iter()
            .map(|p| (*p, depth(*p)))
            .max_by(|a, b| a.1.0.total_cmp(&b.1.0))
        else {
            return self.clone();
        };
        if d >= deep || -d > size * 1.5 {
            return self.clone();
        }
        // On from the edge towards the middle of what it is joined to.
        let c = to.d.bounding_box().center();
        let v = Vec2::new(c.x - q.0, c.y - q.1);
        let into = if v.hypot() > 1e-6 {
            v.normalize() * deep
        } else {
            Vec2::ZERO
        };
        let step = Vec2::new(q.0 - p.0, q.1 - p.1) + into;
        self.mapped(Affine::translate(step), 1.0)
    }

    /// The same on a sheet with other units.
    pub fn scaled(&self, k: f64) -> Path {
        self.mapped(Affine::scale(k), k)
    }

    /// Its curves as points, for erasing and picking.
    pub fn outline(&self) -> Vec<(f64, f64)> {
        let mut v = Vec::new();
        kurbo::flatten(&self.d, 2.0, |e| match e {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => v.push((p.x, p.y)),
            _ => {}
        });
        v
    }
}

/// What a group operation does to the parts, given the box around them.
pub fn affine(op: &Op, b: (f64, f64, f64, f64)) -> (Affine, f64) {
    let (cx, cy, foot) = ((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0, b.3);
    let about = |x: f64, y: f64, a: Affine| Affine::translate((x, y)) * a * Affine::translate((-x, -y));
    match op {
        Op::Move(x, y) => (Affine::translate((*x, *y)), 1.0),
        Op::Scale(k) => (about(cx, foot, Affine::scale(*k)), *k),
        Op::Turn(d) => (about(cx, cy, Affine::rotate(d.to_radians())), 1.0),
        Op::Flip => (about(cx, cy, Affine::scale_non_uniform(-1.0, 1.0)), 1.0),
        Op::Front | Op::Back | Op::Drop => (Affine::IDENTITY, 1.0),
    }
}

// ---------------------------------------------------------------- noise

/// 0..1, always the same for the same place.
pub(crate) fn hash(x: i64, y: i64, seed: u64) -> f64 {
    let mut h = seed ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((h ^ (h >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// -1..1, changing gently along a line.
fn drift(t: f64, seed: u64) -> f64 {
    let i = t.floor();
    let (a, b) = (hash(i as i64, 0, seed), hash(i as i64 + 1, 0, seed));
    (a + (b - a) * smooth(t - i)) * 2.0 - 1.0
}

/// About -1..1, soft clouds over the paper: slopes instead of values, and
/// each finer layer turned, so no grid shows.
fn cloud(x: f64, y: f64, seed: u64) -> f64 {
    let layer = |x: f64, y: f64, seed: u64| {
        let (i, j) = (x.floor(), y.floor());
        let slope = |a: f64, b: f64| {
            let (s, c) = (hash((i + a) as i64, (j + b) as i64, seed) * std::f64::consts::TAU).sin_cos();
            c * (x - i - a) + s * (y - j - b)
        };
        let (u, v) = (smooth(x - i), smooth(y - j));
        let top = slope(0.0, 0.0) + (slope(1.0, 0.0) - slope(0.0, 0.0)) * u;
        let low = slope(0.0, 1.0) + (slope(1.0, 1.0) - slope(0.0, 1.0)) * u;
        (top + (low - top) * v) * 1.5
    };
    let turned = |k: f64| ((x * 0.8 - y * 0.6) * k, (x * 0.6 + y * 0.8) * k);
    let (a, b) = turned(2.1);
    layer(x, y, seed) * 0.7 + layer(a, b, seed ^ 0x33) * 0.3
}

fn seed_of(name: &str) -> u64 {
    name.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01B3)
    })
}

// ---------------------------------------------------------------- covering

/// How much of each pixel something covers, in a box of the canvas.
#[derive(Debug, Clone, Default)]
pub struct Cover {
    x0: i32,
    y0: i32,
    w: usize,
    h: usize,
    a: Vec<u8>,
}

impl Cover {
    fn of(p: &tiny_skia::Path, canvas: (usize, usize), room: f64) -> Option<Cover> {
        let b = p.bounds();
        let r = room.ceil() as f32 + 1.0;
        let x0 = (b.left() - r).floor().clamp(-4096.0, canvas.0 as f32) as i32;
        let y0 = (b.top() - r).floor().clamp(-4096.0, canvas.1 as f32) as i32;
        let x1 = (b.right() + r).ceil().clamp(0.0, canvas.0 as f32 + 4096.0) as i32;
        let y1 = (b.bottom() + r).ceil().clamp(0.0, canvas.1 as f32 + 4096.0) as i32;
        // Nothing of it shows.
        if x1 <= x0 || y1 <= y0 || x0 >= canvas.0 as i32 || y0 >= canvas.1 as i32 {
            return None;
        }
        // Without blur only what shows is worth covering.
        let (x0, y0, x1, y1) = if room == 0.0 {
            (x0.max(0), y0.max(0), x1.min(canvas.0 as i32), y1.min(canvas.1 as i32))
        } else {
            (x0, y0, x1, y1)
        };
        let (w, h) = ((x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32);
        let mut m = SkMask::new(w, h)?;
        m.fill_path(
            p,
            FillRule::Winding,
            true,
            Transform::from_translate(-x0 as f32, -y0 as f32),
        );
        Some(Cover {
            x0,
            y0,
            w: w as usize,
            h: h as usize,
            a: m.data().to_vec(),
        })
    }

    pub fn at(&self, x: i32, y: i32) -> f32 {
        let (i, j) = (x - self.x0, y - self.y0);
        if i < 0 || j < 0 || i as usize >= self.w || j as usize >= self.h {
            return 0.0;
        }
        self.a[j as usize * self.w + i as usize] as f32 / 255.0
    }

    /// Three box passes: near enough to a lens blur of this radius.
    fn blurred(&self, radius: f64) -> Cover {
        let mut c = self.clone();
        let r = (radius / 1.7).round().max(1.0) as usize;
        for _ in 0..3 {
            for horizontal in [true, false] {
                let (n, m, step, line) = if horizontal {
                    (c.w, c.h, 1, c.w)
                } else {
                    (c.h, c.w, c.w, 1)
                };
                let src = c.a.clone();
                for j in 0..m {
                    let at = |i: usize| src[j * line + i * step] as u32;
                    let mut sum: u32 = (0..=r.min(n - 1)).map(at).sum();
                    for i in 0..n {
                        c.a[j * line + i * step] = (sum / (2 * r as u32 + 1)).min(255) as u8;
                        if i + r + 1 < n {
                            sum += at(i + r + 1);
                        }
                        if i >= r {
                            sum -= at(i - r);
                        }
                    }
                }
            }
        }
        c
    }

    /// Lay a colour through it, kept inside `within`.
    fn paint(&self, c: &mut Canvas, within: Option<&Cover>, color: &dyn Fn(f64, f64, f32) -> Rgba) {
        for j in 0..self.h {
            let y = self.y0 + j as i32;
            if y < 0 || y as usize >= c.h {
                continue;
            }
            for i in 0..self.w {
                let x = self.x0 + i as i32;
                let a = self.a[j * self.w + i];
                if a == 0 || x < 0 || x as usize >= c.w {
                    continue;
                }
                let mut a = a as f32 / 255.0;
                if let Some(w) = within {
                    a *= w.at(x, y);
                }
                if a > 0.0 {
                    c.blend(x as usize, y as usize, color(x as f64 + 0.5, y as f64 + 0.5, a), a);
                }
            }
        }
    }
}

fn sk(d: &BezPath) -> Option<tiny_skia::Path> {
    let mut b = PathBuilder::new();
    for e in d.elements() {
        match e {
            PathEl::MoveTo(p) => b.move_to(p.x as f32, p.y as f32),
            PathEl::LineTo(p) => b.line_to(p.x as f32, p.y as f32),
            PathEl::QuadTo(a, p) => b.quad_to(a.x as f32, a.y as f32, p.x as f32, p.y as f32),
            PathEl::CurveTo(a, q, p) => {
                b.cubic_to(a.x as f32, a.y as f32, q.x as f32, q.y as f32, p.x as f32, p.y as f32)
            }
            PathEl::ClosePath => b.close(),
        }
    }
    b.finish()
}

/// The inside of a part on the canvas, for what is drawn only within it.
pub fn inside(p: &Path, to: Affine, canvas: (usize, usize)) -> Option<Cover> {
    p.fill.as_ref()?;
    Cover::of(&sk(&(to * p.d.clone()))?, canvas, 0.0)
}

// ---------------------------------------------------------------- the line

/// One point of a stroke as the hand makes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dab {
    pub at: Point,
    /// Half the width there.
    pub r: f64,
    /// Unit direction.
    pub dir: Vec2,
    /// How far along the whole stroke, 0..1.
    pub t: f64,
}

/// Even points along a curve, a step apart, and whether it closes.
fn walk(d: &BezPath, step: f64) -> Vec<(Vec<Point>, bool)> {
    let mut lines: Vec<(Vec<Point>, bool)> = Vec::new();
    kurbo::flatten(d, 0.1, |e| match e {
        PathEl::MoveTo(p) => lines.push((vec![p], false)),
        PathEl::LineTo(p) => {
            if let Some((l, _)) = lines.last_mut() {
                l.push(p)
            }
        }
        PathEl::ClosePath => {
            if let Some((l, closed)) = lines.last_mut() {
                l.push(l[0]);
                *closed = true;
            }
        }
        _ => {}
    });
    lines
        .into_iter()
        .filter_map(|(l, closed)| {
            let mut out = vec![*l.first()?];
            let mut need = step;
            for w in l.windows(2) {
                let len = w[0].distance(w[1]);
                let mut done = 0.0;
                while len - done >= need {
                    done += need;
                    out.push(w[0].lerp(w[1], done / len));
                    need = step;
                }
                need -= len - done;
            }
            let end = *l.last()?;
            if out.last().is_some_and(|p| p.distance(end) > step * 0.2) || out.len() == 1 {
                out.push(end);
            }
            let closed = closed || l.len() > 3 && l[0].distance(end) < step;
            Some((out, closed))
        })
        .collect()
}

/// The strokes a hand makes of these curves: `width` in canvas pixels.
/// `pass` tells one going over from the next.
pub fn strokes(d: &BezPath, width: f64, brush: Brush, seed: u64, pass: u64) -> Vec<Vec<Dab>> {
    let step = (width * 0.22).clamp(0.6, 3.0);
    let seed = seed ^ pass.wrapping_mul(0xA24B_AED4_963E_E407);
    walk(d, step)
        .into_iter()
        .enumerate()
        .map(|(n, (pts, closed))| {
            let seed = seed.wrapping_add(n as u64 * 7919);
            let m = pts.len();
            let len = step * (m - 1).max(1) as f64;
            // Direction and bend, looked at over a few widths: a corner of
            // the outline must not make the line jump.
            let reach = ((width * 1.6 / step).round() as usize).clamp(2, 40);
            let dir = |i: usize| {
                let (a, b) = (pts[i.saturating_sub(reach)], pts[(i + reach).min(m - 1)]);
                let v = b - a;
                if v.hypot() < 1e-6 {
                    Vec2::new(1.0, 0.0)
                } else {
                    v.normalize()
                }
            };
            let dirs: Vec<Vec2> = (0..m).map(dir).collect();
            let bend = |i: usize| {
                let (a, b) = (dirs[i.saturating_sub(reach)], dirs[(i + reach).min(m - 1)]);
                (a.cross(b).atan2(a.dot(b)).abs() / 1.2).min(1.0)
            };
            let soft: Vec<f64> = (0..m).map(bend).collect();
            pts.iter()
                .enumerate()
                .map(|(i, p)| {
                    let s = i as f64 * step;
                    let curve = {
                        let (a, b) = (i.saturating_sub(reach), (i + reach).min(m - 1));
                        soft[a..=b].iter().sum::<f64>() / (b - a + 1) as f64
                    };
                    let slow = drift(s / (width * 11.0 + 24.0), seed);
                    let (press, shake) = match brush {
                        // The hand slows in a curve and leans on the way
                        // down.
                        Brush::Ink => (0.70 + 0.34 * curve + 0.18 * dirs[i].y.max(0.0) + 0.13 * slow, 0.16),
                        Brush::Pencil => (0.62 + 0.16 * slow + 0.10 * curve, 0.42),
                        Brush::Marker => (0.98 + 0.02 * slow, 0.05),
                        Brush::Brush => (0.80 + 0.30 * curve + 0.24 * slow, 0.14),
                    };
                    // Ends: an open line comes in fast and leaves faster; a
                    // closed one only breathes where it meets itself.
                    let (inn, out, thin) = match (brush, closed) {
                        (Brush::Marker, _) => (0.0, 0.0, 1.0),
                        (_, true) => (width * 3.0, width * 3.0, 0.62),
                        (Brush::Brush, false) => (width * 1.6, width * 6.0, 0.12),
                        (_, false) => (width * 4.0, width * 8.0, 0.14),
                    };
                    let end = |d: f64, over: f64, least: f64| {
                        let over = over.min(len * 0.42);
                        if over <= 0.0 {
                            1.0
                        } else {
                            least + (1.0 - least) * smooth(d / over).powf(0.8)
                        }
                    };
                    let taper = end(s, inn, (thin * 2.2f64).min(1.0)) * end(len - s, out, thin);
                    let side = Vec2::new(-dirs[i].y, dirs[i].x);
                    // It trembles a little, less where it has to meet.
                    let calm = (s.min(len - s) / (width * 5.0)).min(1.0);
                    let wave = drift(s / (width * 7.0 + 16.0), seed ^ 0x5bd1) * shake * width.sqrt() * calm;
                    Dab {
                        at: *p + side * wave,
                        r: (width * 0.5 * press * taper).max(0.18),
                        dir: dirs[i],
                        t: if len > 0.0 { (s / len).min(1.0) } else { 1.0 },
                    }
                })
                .collect()
        })
        .collect()
}

/// One stroke as a single covering: every piece turns the same way, so
/// where they overlap nothing is darker and no joint shows.
fn trace(b: &mut PathBuilder, dabs: &[Dab], shift: f64, thin: f64) {
    let place = |d: &Dab| {
        let n = Vec2::new(-d.dir.y, d.dir.x);
        (d.at + n * (shift * d.r), d.r * thin)
    };
    for (i, d) in dabs.iter().enumerate() {
        let (p, r) = place(d);
        b.push_circle(p.x as f32, p.y as f32, r.max(0.15) as f32);
        let Some(e) = dabs.get(i + 1) else { break };
        let (q, s) = place(e);
        let v = q - p;
        if v.hypot() < 1e-6 {
            continue;
        }
        let n = Vec2::new(-v.y, v.x).normalize();
        // The way circles turn.
        let corners = [p - n * r, q - n * s, q + n * s, p + n * r];
        b.move_to(corners[0].x as f32, corners[0].y as f32);
        for c in &corners[1..] {
            b.line_to(c.x as f32, c.y as f32);
        }
        b.close();
    }
}

fn mix(a: Rgba, b: Rgba, t: f64) -> Rgba {
    let t = t.clamp(0.0, 1.0) as f32;
    let m = |a: f32, b: f32| a + (b - a) * t;
    Rgba {
        r: m(a.r, b.r),
        g: m(a.g, b.g),
        b: m(a.b, b.b),
        a: m(a.a, b.a),
    }
}

/// Lighter (above 0) or darker, the hue kept.
fn lit(c: Rgba, by: f64) -> Rgba {
    let to = if by > 0.0 {
        crate::art::WHITE
    } else {
        Rgba::rgb(20, 10, 30, 1.0)
    };
    mix(c, to.with_alpha(c.a), by.abs())
}

/// Draw a part. `to` takes its units to the canvas, `k` is how much bigger
/// they get; `within` keeps it inside another part; `shown` (0..1) is how
/// far the hand has got: the colour spreads first, then the line runs.
pub fn paint(c: &mut Canvas, p: &Path, to: Affine, k: f64, within: Option<&Cover>, alpha: f64, shown: f64) {
    let seed = seed_of(&p.name);
    let Some(m) = &p.many else {
        let mut shown = shown;
        if let Some(b) = p.bones.as_ref().filter(|_| shown < 1.0) {
            // First the bones, lightly in pencil; the skin grows over them.
            sketch(c, b, to, k, shown);
            shown = ((shown - SKETCH) / (1.0 - SKETCH)).max(0.0);
            if shown <= 0.0 {
                return;
            }
        }
        let d = to * p.d.clone();
        return lay(c, p, &d, &d, k, within, alpha, shown, seed, 0.0);
    };
    let all = m.each(seed);
    let n = (all.len() as f64 * shown.clamp(0.0, 1.0)).ceil() as usize;
    for (i, o) in all.into_iter().take(n).enumerate() {
        let one = seed ^ (i as u64 * 77_003);
        lay(c, p, &(to * o.d), &(to * o.line), k, within, alpha, 1.0, one, o.light);
    }
}

/// The part of a body's time that goes to its pencil sketch.
const SKETCH: f64 = 0.38;

fn sketch(c: &mut Canvas, b: &Bones, to: Affine, k: f64, shown: f64) {
    let s = b.sketch();
    let grey = Rgba::rgb(96, 90, 120, 1.0);
    let fade = 1.0 - smooth((shown - 0.62) / 0.34);
    let mut lines: Vec<BezPath> = s
        .spine
        .iter()
        .map(|l| {
            l.iter()
                .enumerate()
                .map(|(i, p)| {
                    if i == 0 {
                        PathEl::MoveTo((*p).into())
                    } else {
                        PathEl::LineTo((*p).into())
                    }
                })
                .collect()
        })
        .collect();
    for (x, y, r) in s.joints {
        lines.push(kurbo::Circle::new((x, y), r).to_path(0.5));
    }
    let n = lines.len() as f64;
    for (i, l) in lines.into_iter().enumerate() {
        let run = (shown / (SKETCH * 0.9) * n - i as f64).clamp(0.0, 1.0);
        if run <= 0.0 || fade <= 0.0 {
            break;
        }
        let mut b = PathBuilder::new();
        for d in strokes(&(to * l), 1.5 * k, Brush::Pencil, i as u64, 0) {
            trace(
                &mut b,
                &d[..((d.len() as f64 * run).ceil() as usize).min(d.len())],
                0.0,
                1.0,
            );
        }
        if let Some(cover) = b.finish().and_then(|p| Cover::of(&p, (c.w, c.h), 0.0)) {
            cover.paint(c, None, &|_, _, _| grey.with_alpha(0.62 * fade as f32));
        }
    }
}

/// Where the pen is when a part is `shown` so far, on the canvas.
pub fn tip(p: &Path, to: Affine, shown: f64) -> Option<(f64, f64)> {
    let along = |d: &BezPath, t: f64| {
        let mut v = Vec::new();
        kurbo::flatten(d, 0.5, |e| {
            if let PathEl::MoveTo(q) | PathEl::LineTo(q) = e {
                v.push(q)
            }
        });
        let long: f64 = v.windows(2).map(|w| w[0].distance(w[1])).sum();
        let mut left = long * t.clamp(0.0, 1.0);
        for w in v.windows(2) {
            let l = w[0].distance(w[1]);
            if left <= l {
                return Some(w[0].lerp(w[1], left / l.max(1e-9)));
            }
            left -= l;
        }
        v.last().copied()
    };
    let at = if let Some(m) = &p.many {
        let all = m.each(seed_of(&p.name));
        let i = ((all.len() as f64 * shown) as usize).min(all.len().checked_sub(1)?);
        to * along(&all[i].line, 0.6)?
    } else if let Some(b) = p.bones.as_ref().filter(|_| shown < SKETCH) {
        let s = b.sketch();
        let l = s.spine.first()?;
        let i = ((l.len() as f64 * shown / SKETCH) as usize).min(l.len() - 1);
        to * Point::new(l[i].0, l[i].1)
    } else {
        let shown = if p.bones.is_some() {
            (shown - SKETCH) / (1.0 - SKETCH)
        } else {
            shown
        };
        match (&p.fill, &p.ink) {
            // Laying colour the hand goes to and fro across it.
            (Some(_), ink) if shown < if ink.is_some() { 0.35 } else { 1.0 } => {
                let t = shown / if ink.is_some() { 0.35 } else { 1.0 };
                let b = p.d.bounding_box();
                let x = b.x0 + b.width() * (0.12 + 0.76 * t);
                let y = b.center().y + (t * 16.0).sin() * b.height() * 0.24;
                to * Point::new(x, y)
            }
            (f, Some(_)) => {
                let split = if f.is_some() { 0.35 } else { 0.0 };
                to * along(&p.d, (shown - split) / (1.0 - split))?
            }
            _ => return None,
        }
    };
    Some((at.x, at.y))
}

/// How wide the light goes over from bright to dark on a round thing.
fn swell(d: &BezPath, k: f64) -> f64 {
    let b = d.bounding_box();
    (b.width().min(b.height()) * 0.20).clamp(2.0, 60.0 * k)
}

/// One closed or open shape with the look of `p`; `light` is how much
/// lighter than the others it is.
#[allow(clippy::too_many_arguments)]
fn lay(
    c: &mut Canvas,
    p: &Path,
    d: &BezPath,
    line: &BezPath,
    k: f64,
    within: Option<&Cover>,
    alpha: f64,
    shown: f64,
    seed: u64,
    light: f64,
) {
    let canvas = (c.w, c.h);
    let alpha = (p.alpha * alpha) as f32;
    let soft = p.soft * k;
    let shown = shown.clamp(0.0, 1.0);
    let split = match (&p.fill, &p.ink) {
        (Some(_), Some(_)) => 0.35,
        (Some(_), None) => 1.0,
        _ => 0.0,
    };
    if let Some(f) = &p.fill
        && let Some(path) = sk(d)
        && let Some(cover) = Cover::of(
            &path,
            canvas,
            (soft * 3.0).max(if f.round { swell(d, k) * 3.0 } else { 0.0 }),
        )
    {
        let cover = if soft > 0.0 { cover.blurred(soft) } else { cover };
        let col = parse_color(&f.color).unwrap_or(crate::art::ACCENT);
        let far = f.to.as_ref().and_then(|(c, a)| Some((parse_color(c)?, *a)));
        let b = d.bounding_box();
        let (cx, cy) = (b.center().x, b.center().y);
        let rim = f
            .wash
            .then(|| cover.blurred((b.width().min(b.height()) * 0.05).clamp(2.0, 18.0 * k)));
        // Its swelling: how much more of it lies on one side of a point
        // than on the other, seen through a wide blur.
        let far_side = swell(d, k);
        let quiet = belongs(&p.name, proof::GROUND);
        let bleed = (f.wash && quiet).then(|| cover.blurred((b.width().min(b.height()) * 0.11).clamp(4.0, 46.0 * k)));
        let hill = f.round.then(|| cover.blurred(far_side));
        // Spreading from where the pen would be put down.
        let spread = if split > 0.0 { (shown / split).min(1.0) } else { 1.0 };
        let reach = b.width().hypot(b.height()).max(1.0);
        cover.paint(c, within, &|x, y, _| {
            let mut q = col;
            if let Some((g, a)) = far {
                let (s, co) = a.to_radians().sin_cos();
                let half = (b.width() * co.abs() + b.height() * s.abs()).max(1.0) / 2.0;
                q = mix(q, g, (((x - cx) * co + (y - cy) * s) / half + 1.0) / 2.0);
            }
            if light != 0.0 {
                q = lit(q, light);
            }
            if let Some(h) = &hill {
                let at = |s: f64| h.at((x - 0.62 * s) as i32, (y - 0.78 * s) as i32) as f64;
                // Falls away towards the light, and away from it.
                let slope = at(-far_side) - at(far_side);
                let core = smooth((-slope - 0.10) / 0.60);
                let glow = smooth((slope - 0.22) / 0.62);
                // The ground and the sky are no apples.
                let much = if quiet { 0.18 } else { 1.0 };
                q = lit(q, much * (0.24 * glow - 0.25 * core));
                // Light thrown back from the ground, along the lower rim.
                let back = smooth((-slope - 0.62) / 0.3);
                q = lit(q, much * 0.08 * back);
            }
            let mut a = alpha;
            if let Some(r) = &rim {
                let edge = 1.0 - r.at(x as i32, y as i32) as f64;
                let pool = cloud(x / (90.0 * k), y / (90.0 * k), seed) * 0.6
                    + cloud(x / (34.0 * k), y / (34.0 * k), seed ^ 9) * 0.4;
                q = lit(q, -0.30 * edge - 0.07 * pool);
                a *= (0.90 + 0.10 * pool) as f32;
            } else {
                // The tooth of the paper, barely there.
                q = lit(q, 0.012 * (hash(x as i64, y as i64, 7) * 2.0 - 1.0));
            }
            if let Some(e) = &bleed {
                let ragged = 0.20 * cloud(x / (70.0 * k), y / (70.0 * k), seed ^ 0x77);
                a *= smooth((e.at(x as i32, y as i32) as f64 + ragged - 0.42) / 0.34) as f32;
            }
            if spread < 1.0 {
                let from =
                    ((x - b.x0).hypot(y - b.y0) / reach + 0.10 * cloud(x / (30.0 * k), y / (30.0 * k), seed)) * 0.9;
                a *= smooth((spread * 1.15 - from) / 0.12) as f32;
            }
            q.with_alpha(a)
        });
    }
    let Some(i) = &p.ink else { return };
    let run = if split < 1.0 {
        ((shown - split) / (1.0 - split)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    if run <= 0.0 {
        return;
    }
    let width = (i.width * k).max(0.6);
    let own = parse_color(&i.color).unwrap_or(crate::art::ACCENT);
    let edge = i.edge.as_ref().and_then(|(c, w)| Some((parse_color(c)?, w * k)));
    let passes = if i.brush == Brush::Pencil { 2 } else { 1 };
    let over = (0..passes).map(|p| (p, own, 0.0));
    for (pass, col, more) in edge.map(|(c, w)| (0, c, w)).into_iter().chain(over) {
        let mut b = PathBuilder::new();
        let mut all = strokes(line, width, i.brush, seed, pass);
        for d in all.iter_mut().flatten() {
            d.r += more;
        }
        let total: usize = all.iter().map(Vec::len).sum();
        let mut left = (total as f64 * run).ceil() as usize;
        for s in &all {
            let s = &s[..s.len().min(left)];
            left -= s.len();
            if s.is_empty() {
                break;
            }
            if i.brush == Brush::Brush && width > 5.0 {
                let hairs = (width / 2.2).clamp(5.0, 14.0) as i32;
                for h in 0..hairs {
                    let at = (h as f64 + 0.5) / hairs as f64 * 2.0 - 1.0;
                    // Each hair is as thick as it is, and runs dry at its
                    // own place, lifting off now and then on the way there.
                    let thick = (0.7 + 0.9 * hash(h as i64, 5, seed)) / hairs as f64;
                    let dry = 0.62 + 0.55 * hash(h as i64, 3, seed);
                    let wet: Vec<bool> = s
                        .iter()
                        .map(|d| d.t < dry && drift(d.t * 9.0, seed ^ (h as u64 * 131)) < 1.15 - 1.1 * d.t)
                        .collect();
                    let mut from = 0;
                    while from < s.len() {
                        let n = wet[from..].iter().take_while(|w| **w).count();
                        if n > 1 {
                            trace(&mut b, &s[from..from + n], at * 0.9, thick * 1.25);
                        }
                        from += n.max(1);
                    }
                }
            } else {
                trace(&mut b, s, 0.0, 1.0);
            }
        }
        let Some(cover) = b.finish().and_then(|p| Cover::of(&p, canvas, soft * 3.0)) else {
            continue;
        };
        let cover = if soft > 0.0 { cover.blurred(soft) } else { cover };
        let pencil = i.brush == Brush::Pencil;
        cover.paint(c, within, &|x, y, _| {
            let mut a = alpha;
            if pencil {
                let g = hash(x as i64, y as i64, seed) * 0.6 + (cloud(x / 2.3, y / 2.3, 11) + 1.0) * 0.2;
                a *= (0.42 + 0.50 * g) as f32;
            } else if i.edge.is_none() {
                a *= (0.97 + 0.03 * cloud(x / 9.0, y / 9.0, seed)) as f32;
            }
            col.with_alpha(col.a * a)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEN: &str = "path \"con gà/thân\" \"M 100 100 C 160 60 240 60 300 100 S 300 220 200 220 A 100 60 0 0 1 100 100 Z\" fill #F6E3C0 #D9A861 90 ink #3A2A1E 5 brush pencil alpha 0.90 soft 2 in \"nền\"";

    #[test]
    fn a_path_is_read_and_printed_back() {
        let p = parse(HEN).unwrap();
        assert_eq!((p.name.as_str(), p.alpha, p.soft), ("con gà/thân", 0.9, 2.0));
        assert_eq!(p.ink.as_ref().unwrap().brush, Brush::Pencil);
        // Arcs and short forms become plain curves: once printed, it stays.
        let again = parse(&p.to_string()).unwrap();
        assert_eq!(again.to_string(), p.to_string());
        // Two points after a C: meant as a Q.
        let q = parse("path \"a\" \"M 640 490 C 690 435 665 370\" ink #000000 3").unwrap();
        assert!(q.to_string().contains("Q 690 435 665 370"));
        for bad in [
            "path \"a\"",
            "path \"a\" \"100 100\" fill #fff000",
            "path \"a\" \"M 0 0 L 9 9\"",
            "path \"a\" \"M 0 0 L 9 9\" fill mauve",
            "path \"a\" \"M 0 0 L 99999 9\" ink #000000",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_part_belongs_to_its_thing() {
        assert!(belongs("con gà/đầu/mào", "con gà"));
        assert!(belongs("con gà/đầu/mào", "Đầu"));
        assert!(!belongs("con gà con/đầu", "con gà"));
        let g = parse_group("group \"con gà\" scale 1.3").unwrap();
        assert_eq!(parse_group(&g.to_string()).unwrap(), g);
        // Bigger, and still standing where it stood.
        let (a, k) = affine(&g.op, (0.0, 0.0, 100.0, 200.0));
        assert_eq!(((a * Point::new(50.0, 200.0)), k), (Point::new(50.0, 200.0), 1.3));
    }

    fn line(brush: Brush) -> Vec<Dab> {
        let d = BezPath::from_svg("M 50 200 C 150 50 250 350 400 200").unwrap();
        strokes(&d, 8.0, brush, 5, 0).remove(0)
    }

    #[test]
    fn a_stroke_is_smooth_and_thin_at_its_ends() {
        for b in [Brush::Ink, Brush::Pencil, Brush::Brush] {
            let s = line(b);
            let widest = s.iter().map(|d| d.r).fold(0.0, f64::max);
            assert!(s[0].r < widest * 0.6 && s.last().unwrap().r < widest * 0.4, "{b:?}");
            for w in s.windows(2) {
                // No jump in place, width or direction.
                assert!(w[0].at.distance(w[1].at) < 4.5, "{b:?}");
                assert!((w[0].r - w[1].r).abs() < 0.6, "{b:?}");
                assert!(w[0].dir.dot(w[1].dir) > 0.9, "{b:?}");
            }
        }
        // The same line every time.
        assert_eq!(line(Brush::Ink), line(Brush::Ink));
        // It keeps to where the model put it.
        let s = line(Brush::Ink);
        assert!(s[0].at.distance(Point::new(50.0, 200.0)) < 1.0);
        assert!(s.last().unwrap().at.distance(Point::new(400.0, 200.0)) < 1.0);
    }

    fn canvas(lines: &[&str], shown: f64) -> Canvas {
        let mut c = Canvas::new(400, 300);
        for l in lines {
            paint(&mut c, &parse(l).unwrap(), Affine::IDENTITY, 1.0, None, 1.0, shown);
        }
        c
    }

    #[test]
    fn a_half_clear_line_has_no_darker_joints() {
        let c = canvas(
            &["path \"a\" \"M 40 150 C 140 20 260 280 360 150\" ink #000000 14 brush marker alpha 0.5"],
            1.0,
        );
        let most = c.px.iter().map(|p| p >> 24).max().unwrap();
        assert!((120..=132).contains(&most), "{most}");
    }

    #[test]
    fn colour_stays_inside_and_the_hand_gets_there_bit_by_bit() {
        let l = "path \"a\" \"M 100 50 L 300 50 L 300 250 L 100 250 Z\" fill #FF0000 ink #000000 6";
        let c = canvas(&[l], 1.0);
        assert_eq!(c.alpha_at(200, 150), 255);
        assert_eq!(c.alpha_at(20, 20), 0);
        let ink = |c: &Canvas| c.px.iter().filter(|p| **p >> 24 > 0).count();
        let (a, b, all) = (canvas(&[l], 0.1), canvas(&[l], 0.5), c);
        assert!(0 < ink(&a) && ink(&a) < ink(&b) && ink(&b) < ink(&all));
    }

    #[test]
    fn a_part_is_joined_to_what_it_is_on() {
        let head =
            parse("path \"đầu\" \"M 100 50 C 160 50 160 150 100 150 C 40 150 40 50 100 50 Z\" fill #FFFFFF").unwrap();
        let beak = |x: f64| {
            parse(&format!(
                "path \"mỏ\" \"M {x} 90 L {} 100 L {x} 110 Z\" fill #FFAA00 on \"đầu\"",
                x + 40.0
            ))
            .unwrap()
        };
        // Floating beside it: brought over, no further than needed.
        let b = beak(170.0).joined(&head).d.bounding_box();
        assert!(b.x0 < 145.0 && b.x0 > 120.0 && (b.y0 - 90.0).abs() < 8.0, "{b:?}");
        // In it already, or somewhere else altogether: left alone.
        for x in [125.0, 600.0] {
            assert_eq!(beak(x).joined(&head).d, beak(x).d, "{x}");
        }
        assert!(beak(1.0).to_string().ends_with("on \"đầu\""));
    }

    #[test]
    fn a_body_and_a_row_of_feathers_are_kept_as_they_were_said() {
        for l in [
            "body \"vịt/thân\" \"300,400,60 420,390,90 | 330,360,36 300,260,44\" blend 30 fill #F2C14E #D08B2A 90 round ink #4A2E14 4",
            "many \"gà/lông ngực\" \"scale\" along \"M 300 300 C 340 280 400 280 440 310\" count 7 size 30 22 rows 3 gap 14 turn 80 100 fill #C98B3C ink #6B4218 1.5 in \"gà/thân\" under \"gà/cánh\"",
        ] {
            let p = parse(l).unwrap();
            assert!(!p.d.elements().is_empty(), "{l}");
            let again = parse(&p.to_string()).unwrap();
            assert_eq!(again.to_string(), p.to_string());
            // Flipped twice is as it was.
            let flip = Affine::translate((800.0, 0.0)) * Affine::scale_non_uniform(-1.0, 1.0);
            let back = p.mapped(flip, 1.0).mapped(flip, 1.0);
            assert_eq!(back.to_string(), p.to_string());
            // Printed after a move, it grows to the same place.
            let far = p.mapped(Affine::translate((50.0, 20.0)), 1.0);
            let (a, b) = (far.d.bounding_box(), parse(&far.to_string()).unwrap().d.bounding_box());
            assert!((a.x0 - b.x0).abs() < 1.5 && (a.y1 - b.y1).abs() < 1.5, "{a:?} {b:?}");
        }
        assert!(parse("many \"a\" \"leaf\" count 5 size 9 fill #FFFFFF").is_err());
        assert!(parse("body \"a\" \"1,2\" fill #FFFFFF").is_err());
    }

    #[test]
    fn a_round_thing_is_light_above_and_dark_below() {
        let c = canvas(&["body \"a\" \"200,150,100\" fill #808080 round"], 1.0);
        let at = |x: usize, y: usize| c.px[y * 400 + x] & 0xFF;
        assert!(
            at(150, 90) > at(200, 150) + 8 && at(200, 150) > at(245, 215) + 8,
            "{} {} {}",
            at(150, 90),
            at(200, 150),
            at(245, 215)
        );
    }

    #[test]
    fn a_line_with_an_edge_is_wider_by_it() {
        let c = canvas(
            &["path \"chân\" \"M 200 50 L 200 250\" ink #FFCC00 20 brush marker edge #000000 4"],
            1.0,
        );
        let px = |x: usize| c.px[150 * 400 + x] & 0xFF_FFFF;
        assert_eq!((px(200), px(187)), (0xFFCC00, 0));
        assert_eq!(c.alpha_at(182, 150), 0);
    }

    #[test]
    fn what_is_drawn_in_a_part_stays_in_it() {
        let body = parse("path \"thân\" \"M 100 50 L 200 50 L 200 250 L 100 250 Z\" fill #FF0000").unwrap();
        let cover = inside(&body, Affine::IDENTITY, (400, 300)).unwrap();
        let mut c = Canvas::new(400, 300);
        let stripe = parse("path \"vằn\" \"M 20 150 L 380 150\" ink #000000 20 brush marker").unwrap();
        paint(&mut c, &stripe, Affine::IDENTITY, 1.0, Some(&cover), 1.0, 1.0);
        assert!(c.alpha_at(150, 150) > 200);
        assert_eq!((c.alpha_at(60, 150), c.alpha_at(260, 150)), (0, 0));
    }
}
