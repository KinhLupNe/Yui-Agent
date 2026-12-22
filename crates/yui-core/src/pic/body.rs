//! A body from its bones: rows of circles along a spine, swollen into one
//! another, become one outline. Whatever the painter hangs on a bird, its
//! head, neck and belly are one skin.

use kurbo::{BezPath, Point};

/// Rows of (x, y, radius), and how softly the rows run together.
#[derive(Debug, Clone, PartialEq)]
pub struct Bones {
    pub rows: Vec<Vec<(f64, f64, f64)>>,
    pub blend: f64,
}

/// A body before it has a skin: its joints as circles, its spine as lines.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sketch {
    pub joints: Vec<(f64, f64, f64)>,
    pub spine: Vec<Vec<(f64, f64)>>,
}

/// Most circles the painter may name.
const MOST: usize = 80;

impl Bones {
    /// `"500,300,90 420,260,60 | 420,250,20 400,160,30"`.
    pub fn parse(s: &str) -> Result<Bones, String> {
        let mut rows = Vec::new();
        for row in s.split('|') {
            let n: Vec<f64> = row
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|w| !w.is_empty())
                .map(|w| w.parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() < 20_000.0))
                .collect::<Option<_>>()
                .ok_or("body: mỗi khớp là X,Y,BÁN_KÍNH")?;
            if n.is_empty() {
                continue;
            }
            if !n.len().is_multiple_of(3) || n.chunks(3).any(|c| c[2] <= 0.0) {
                return Err("body: mỗi khớp là X,Y,BÁN_KÍNH, bán kính lớn hơn 0".into());
            }
            rows.push(n.chunks(3).map(|c| (c[0], c[1], c[2])).collect::<Vec<_>>());
        }
        let all: usize = rows.iter().map(Vec::len).sum();
        if all == 0 || all > MOST {
            return Err(format!("body: cần từ 1 tới {MOST} khớp"));
        }
        Ok(Bones { rows, blend: 24.0 })
    }

    /// The spine as it bends through its joints, thick with circles.
    fn flesh(&self) -> Vec<Vec<(f64, f64, f64)>> {
        self.rows
            .iter()
            .map(|r| {
                let at = |i: isize| r[i.clamp(0, r.len() as isize - 1) as usize];
                let mut out = Vec::new();
                for i in 0..r.len().max(2) - 1 {
                    let (a, b, c, d) = (
                        at(i as isize - 1),
                        at(i as isize),
                        at(i as isize + 1),
                        at(i as isize + 2),
                    );
                    let n = 14;
                    for k in 0..=n {
                        let t = k as f64 / n as f64;
                        let go = |a: f64, b: f64, c: f64, d: f64| {
                            0.5 * (2.0 * b
                                + (c - a) * t
                                + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                                + (3.0 * b - a - 3.0 * c + d) * t * t * t)
                        };
                        let r = go(a.2, b.2, c.2, d.2).clamp(b.2.min(c.2) * 0.85, b.2.max(c.2) * 1.1);
                        out.push((go(a.0, b.0, c.0, d.0), go(a.1, b.1, c.1, d.1), r));
                    }
                }
                out
            })
            .collect()
    }

    pub fn map(&mut self, f: impl Fn(f64, f64) -> (f64, f64), k: f64) {
        for (x, y, r) in self.rows.iter_mut().flatten() {
            (*x, *y) = f(*x, *y);
            *r *= k;
        }
        self.blend *= k;
    }

    /// The skin around it all: closed smooth curves.
    pub fn outline(&self) -> BezPath {
        let flesh = self.flesh();
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (x, y, r) in flesh.iter().flatten() {
            (x0, y0) = (x0.min(x - r), y0.min(y - r));
            (x1, y1) = (x1.max(x + r), y1.max(y + r));
        }
        let least = self.rows.iter().flatten().map(|c| c.2).fold(f64::MAX, f64::min);
        let cell = ((x1 - x0).max(y1 - y0) / 150.0).min(least / 2.5).max(0.6);
        let pad = cell * 3.0 + self.blend * 0.3;
        let (x0, y0) = (x0 - pad, y0 - pad);
        let (w, h) = (
            ((x1 + pad - x0) / cell).ceil().min(700.0) as usize + 1,
            ((y1 + pad - y0) / cell).ceil().min(700.0) as usize + 1,
        );
        let k = self.blend.max(0.01);
        let field = |x: f64, y: f64| {
            flesh
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|(cx, cy, r)| (x - cx).hypot(y - cy) - r)
                        .fold(f64::MAX, f64::min)
                })
                .reduce(|a, b| {
                    let m = (k - (a - b).abs()).max(0.0) / k;
                    a.min(b) - m * m * k * 0.25
                })
                .unwrap_or(f64::MAX)
        };
        let v: Vec<f64> = (0..w * h)
            .map(|i| field(x0 + (i % w) as f64 * cell, y0 + (i / w) as f64 * cell))
            .collect();
        let mut out = BezPath::new();
        for l in loops(&v, w, h) {
            let l: Vec<Point> = l
                .into_iter()
                .map(|(x, y)| Point::new(x0 + x * cell, y0 + y * cell))
                .collect();
            skin(&mut out, &l, cell * 2.4);
        }
        out
    }

    /// The same thing as a light pencil sketch: each joint a circle, the
    /// spine a line. What is seen while the painter still thinks.
    pub fn sketch(&self) -> Sketch {
        Sketch {
            joints: self.rows.iter().flatten().copied().collect(),
            spine: self
                .flesh()
                .iter()
                .map(|r| r.iter().step_by(4).map(|c| (c.0, c.1)).collect())
                .collect(),
        }
    }
}

/// Closed lines where the field is 0, the inside on one side.
fn loops(v: &[f64], w: usize, h: usize) -> Vec<Vec<(f64, f64)>> {
    use std::collections::HashMap;
    // An edge of the grid: its first corner, and whether it goes down.
    type Edge = (usize, usize, bool);
    let at = |x: usize, y: usize| v[y * w + x];
    let place = |(x, y, down): Edge| {
        let (a, b) = (at(x, y), if down { at(x, y + 1) } else { at(x + 1, y) });
        let t = (a / (a - b)).clamp(0.0, 1.0);
        if down {
            (x as f64, y as f64 + t)
        } else {
            (x as f64 + t, y as f64)
        }
    };
    let mut next: HashMap<Edge, Vec<Edge>> = HashMap::new();
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            let (a, b, c, d) = (
                at(x, y) < 0.0,
                at(x + 1, y) < 0.0,
                at(x + 1, y + 1) < 0.0,
                at(x, y + 1) < 0.0,
            );
            let (top, right, low, left): (Edge, Edge, Edge, Edge) =
                ((x, y, false), (x + 1, y, true), (x, y + 1, false), (x, y, true));
            let mut go = |a: Edge, b: Edge| next.entry(a).or_default().push(b);
            // Clockwise around the inside.
            match (a, b, c, d) {
                (true, true, true, true) | (false, false, false, false) => {}
                (true, false, false, false) => go(top, left),
                (false, true, false, false) => go(right, top),
                (false, false, true, false) => go(low, right),
                (false, false, false, true) => go(left, low),
                (true, true, false, false) => go(right, left),
                (false, true, true, false) => go(low, top),
                (false, false, true, true) => go(left, right),
                (true, false, false, true) => go(top, low),
                (false, true, true, true) => go(left, top),
                (true, false, true, true) => go(top, right),
                (true, true, false, true) => go(right, low),
                (true, true, true, false) => go(low, left),
                (true, false, true, false) => {
                    go(top, right);
                    go(low, left);
                }
                (false, true, false, true) => {
                    go(right, low);
                    go(left, top);
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut starts: Vec<Edge> = next.keys().copied().collect();
    starts.sort_unstable();
    for s in starts {
        let mut line = Vec::new();
        let mut e = s;
        while let Some(n) = next.get_mut(&e).and_then(Vec::pop) {
            line.push(place(e));
            e = n;
        }
        if line.len() > 7 {
            out.push(line);
        }
    }
    out
}

/// A ring of points as one smooth closed curve.
fn skin(out: &mut BezPath, ring: &[Point], step: f64) {
    let around: f64 = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| a.distance(*b))
        .sum();
    let n = ((around / step) as usize).clamp(8, 220);
    let step = around / n as f64;
    let mut p = Vec::with_capacity(n);
    let mut need = 0.0;
    for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let len = a.distance(*b);
        while need < len && p.len() < n {
            p.push(a.lerp(*b, need / len.max(1e-9)));
            need += step;
        }
        need -= len;
    }
    let m = p.len();
    if m < 4 {
        return;
    }
    for _ in 0..2 {
        p = (0..m)
            .map(|i| {
                let (a, b, c) = (p[(i + m - 1) % m], p[i], p[(i + 1) % m]);
                Point::new((a.x + 2.0 * b.x + c.x) / 4.0, (a.y + 2.0 * b.y + c.y) / 4.0)
            })
            .collect();
    }
    out.move_to(p[0]);
    for i in 0..m {
        let (a, b, c, d) = (p[(i + m - 1) % m], p[i], p[(i + 1) % m], p[(i + 2) % m]);
        out.curve_to(b + (c - a) / 6.0, c - (d - b) / 6.0, c);
    }
    out.close_path();
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape;

    #[test]
    fn head_neck_and_belly_are_one_skin() {
        let b = Bones::parse("360,330,70 470,340,95 580,320,60 | 400,300,45 380,230,34 370,180,46").unwrap();
        let d = b.outline();
        let starts = d
            .elements()
            .iter()
            .filter(|e| matches!(e, kurbo::PathEl::MoveTo(_)))
            .count();
        assert_eq!(starts, 1);
        assert!(d.elements().len() < 260);
        // Every joint is inside, and it is about as big as its circles.
        for (x, y, _) in b.rows.iter().flatten() {
            assert!(d.winding(Point::new(*x, *y)) != 0, "{x},{y}");
        }
        let r = d.bounding_box();
        assert!(
            (r.y0 - 134.0).abs() < 6.0 && (r.y1 - 435.0).abs() < 8.0 && (r.x0 - 290.0).abs() < 8.0,
            "{r:?}"
        );
    }

    #[test]
    fn bones_are_checked() {
        for bad in ["", "1,2", "1,2,0", "a,b,c"] {
            assert!(Bones::parse(bad).is_err(), "{bad}");
        }
        // One joint is a ball; far apart rows are two.
        assert!(!Bones::parse("100,100,30").unwrap().outline().elements().is_empty());
    }
}
