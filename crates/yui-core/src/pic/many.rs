//! One thing drawn many times, never twice the same: feathers, leaves,
//! scales, tiles, grass. The painter says what, along which line, how many;
//! Yui turns, sizes and shades each one a little differently.

use kurbo::{Affine, BezPath, ParamCurve, ParamCurveArclen, ParamCurveDeriv, PathSeg, Point, Shape as _};

use super::hash;

/// Shapes of Yui's own, 100 long, from 0,0 to the right.
pub const MOTIFS: [(&str, &str); 9] = [
    ("feather", "M 0 -9 C 26 -30 78 -30 100 -2 C 82 16 28 24 0 9 Z"),
    ("scale", "M 0 -30 C 40 -52 98 -42 100 0 C 98 42 40 52 0 30 Z"),
    ("leaf", "M 0 0 C 16 -36 64 -42 100 -4 C 66 30 22 34 0 0 Z"),
    (
        "petal",
        "M 0 0 C 8 -28 56 -54 90 -30 C 108 -14 108 14 90 30 C 56 54 8 28 0 0 Z",
    ),
    ("blade", "M 0 -7 C 38 -14 74 -14 100 -30 C 80 -2 38 8 0 7 Z"),
    (
        "tile",
        "M 0 -48 L 62 -48 C 90 -44 100 -24 100 0 C 100 24 90 44 62 48 L 0 48 Z",
    ),
    (
        "drop",
        "M 0 0 C 30 -8 60 -34 82 -24 C 106 -12 106 12 82 24 C 60 34 30 8 0 0 Z",
    ),
    ("dot", "M 0 0 C 0 -66 100 -66 100 0 C 100 66 0 66 0 0 Z"),
    (
        "star",
        "M 0 0 L 38 -12 L 50 -50 L 62 -12 L 100 0 L 62 12 L 50 50 L 38 12 Z",
    ),
];

pub const MOST: usize = 400;

#[derive(Debug, Clone, PartialEq)]
pub struct Many {
    /// A name of [`MOTIFS`], or curves of the painter's own.
    pub what: String,
    pub along: BezPath,
    /// Strewn over the inside of that line, not set along it.
    pub over: bool,
    pub count: usize,
    /// Length at the start of the line and at its end.
    pub size: (f64, f64),
    /// Turned from the line's direction, at its start and at its end.
    pub turn: (f64, f64),
    pub rows: usize,
    pub gap: f64,
    /// How different they are, 0..1.
    pub vary: f64,
    pub mirrored: bool,
}

/// One of them: where it goes, and how much lighter it is.
#[derive(Debug, Clone, PartialEq)]
pub struct One {
    pub d: BezPath,
    /// The line around it, open where it grows out of the thing it is on.
    pub line: BezPath,
    pub light: f64,
}

impl Many {
    pub fn motif(what: &str) -> Result<BezPath, String> {
        let d = MOTIFS.iter().find(|(n, _)| *n == what).map_or(what, |(_, d)| d);
        BezPath::from_svg(d)
            .ok()
            .filter(|d| d.elements().len() > 2)
            .ok_or_else(|| {
                let names: Vec<&str> = MOTIFS.iter().map(|m| m.0).collect();
                format!("many: \"{what}\" không phải {} hay một đường path", names.join(", "))
            })
    }

    /// Each of them, the ones underneath first.
    pub fn each(&self, seed: u64) -> Vec<One> {
        let Ok(motif) = Self::motif(&self.what) else {
            return Vec::new();
        };
        // Yui's own shapes begin and end at their root.
        let own = MOTIFS.iter().any(|(n, _)| *n == self.what) && !matches!(self.what.as_str(), "dot" | "star");
        let open: BezPath = motif
            .iter()
            .filter(|e| !(own && matches!(e, kurbo::PathEl::ClosePath)))
            .collect();
        if self.over {
            return self.strewn(&motif, &open, seed);
        }
        let segs: Vec<(PathSeg, f64)> = self.along.segments().map(|s| (s, s.arclen(0.1))).collect();
        let long: f64 = segs.iter().map(|s| s.1).sum();
        if long <= 0.0 {
            return Vec::new();
        }
        let place = |t: f64| -> (Point, f64) {
            let mut left = t.clamp(0.0, 1.0) * long;
            for (i, (s, l)) in segs.iter().enumerate() {
                if left <= *l || i + 1 == segs.len() {
                    let u = s.inv_arclen(left.min(*l), 0.1);
                    let e = 1e-3;
                    let v = match s {
                        PathSeg::Line(l) => l.p1 - l.p0,
                        PathSeg::Quad(q) => q.deriv().eval(u).to_vec2(),
                        PathSeg::Cubic(c) => c.deriv().eval(u).to_vec2(),
                    };
                    let v = if v.hypot() > 1e-9 {
                        v
                    } else {
                        s.eval((u + e).min(1.0)) - s.eval((u - e).max(0.0))
                    };
                    return (s.eval(u), v.atan2());
                }
                left -= l;
            }
            (Point::ZERO, 0.0)
        };
        let side = if self.mirrored { -1.0 } else { 1.0 };
        let mut out = Vec::new();
        for row in 0..self.rows {
            let odd = row % 2 == 1;
            let n = if odd && self.count > 2 {
                self.count - 1
            } else {
                self.count
            };
            for i in 0..n {
                let own = |k: i64| hash(i as i64 + row as i64 * 1009, k, seed) * 2.0 - 1.0;
                let t = if n == 1 {
                    0.5
                } else {
                    let step = 1.0 / (self.count.max(2) - 1) as f64;
                    (i as f64 + if odd { 0.5 } else { 0.0 } + own(1) * 0.22 * self.vary) * step
                };
                let (p, dir) = place(t);
                let go = |(a, b): (f64, f64)| a + (b - a) * t.clamp(0.0, 1.0);
                let size = (go(self.size) * (1.0 + own(2) * 0.35 * self.vary)).max(0.5);
                let turn = go(self.turn).to_radians() + own(3) * 0.45 * self.vary;
                let away = (row as f64 + own(4) * 0.18 * self.vary) * self.gap;
                let normal = dir + std::f64::consts::FRAC_PI_2 * side;
                let a = Affine::translate((p.x + normal.cos() * away, p.y + normal.sin() * away))
                    * Affine::rotate(dir + turn * side)
                    * Affine::scale_non_uniform(size / 100.0, side * size / 100.0);
                out.push(One {
                    d: a * motif.clone(),
                    line: a * open.clone(),
                    light: own(5) * 0.16 * self.vary.max(0.15),
                });
            }
        }
        out
    }
}

impl Many {
    /// Over a place, the way leaves fall: apart from one another, but never
    /// in rows. The higher ones first, so the nearer lie over them.
    fn strewn(&self, motif: &BezPath, open: &BezPath, seed: u64) -> Vec<One> {
        let b = self.along.bounding_box();
        let mut at: Vec<Point> = Vec::new();
        for i in 0..self.count * self.rows {
            let mut best: Option<(f64, Point)> = None;
            for k in 0..24 {
                let h = |n: i64| hash(i as i64 * 64 + k, n, seed);
                let p = Point::new(b.x0 + b.width() * h(1), b.y0 + b.height() * h(2));
                if self.along.winding(p) == 0 {
                    continue;
                }
                let d = at.iter().map(|q| q.distance(p)).fold(f64::MAX, f64::min);
                // Sometimes the second best will do: that is what makes it loose.
                let d = d * (0.55 + 0.45 * h(3));
                if best.is_none_or(|(o, _)| d > o) {
                    best = Some((d, p));
                }
            }
            at.extend(best.map(|b| b.1));
        }
        at.sort_by(|a, b| a.y.total_cmp(&b.y));
        at.into_iter()
            .enumerate()
            .map(|(i, p)| {
                let own = |k: i64| hash(i as i64, k, seed ^ 0xabcd) * 2.0 - 1.0;
                let far = ((p.y - b.y0) / b.height().max(1.0)).clamp(0.0, 1.0);
                let size = (self.size.0 + (self.size.1 - self.size.0) * far) * (1.0 + own(2) * 0.5 * self.vary);
                let turn = self.turn.0 + (self.turn.1 - self.turn.0) * (own(3) + 1.0) / 2.0 + own(4) * 50.0 * self.vary;
                let side = if self.mirrored { -1.0 } else { 1.0 };
                let a = Affine::translate((p.x, p.y))
                    * Affine::scale_non_uniform(side, 1.0)
                    * Affine::rotate(turn.to_radians())
                    * Affine::scale(size.max(0.5) / 100.0);
                One {
                    d: a * motif.clone(),
                    line: a * open.clone(),
                    light: own(5) * 0.16 * self.vary.max(0.15),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_follow_the_line_and_none_is_like_another() {
        let mut m = Many {
            what: "leaf".into(),
            along: BezPath::from_svg("M 100 100 L 500 100").unwrap(),
            over: false,
            count: 9,
            size: (40.0, 40.0),
            turn: (90.0, 90.0),
            rows: 2,
            gap: 20.0,
            vary: 0.5,
            mirrored: false,
        };
        let v = m.each(3);
        assert_eq!(v.len(), 17);
        assert_eq!(v, m.each(3));
        let b: Vec<_> = v.iter().map(|o| o.d.bounding_box()).collect();
        assert!(b.windows(2).all(|w| (w[0].width() - w[1].width()).abs() > 1e-6));
        // Turned a quarter: they hang below the line.
        assert!(b.iter().all(|r| r.y1 > 110.0 && r.y0 > 60.0));
        m.vary = 0.0;
        let b: Vec<_> = m.each(3).iter().map(|o| o.d.bounding_box().center().x).collect();
        assert!((b[1] - b[0] - 50.0).abs() < 1.0);
        assert!(Many::motif("cục").is_err());
        // Strewn: all inside, none on top of another.
        m.along = BezPath::from_svg("M 100 100 L 500 100 L 500 300 L 100 300 Z").unwrap();
        (m.over, m.count, m.rows, m.vary, m.turn) = (true, 24, 1, 0.5, (0.0, 0.0));
        let v = m.each(3);
        assert_eq!(v.len(), 24);
        let at: Vec<Point> = v
            .iter()
            .filter_map(|o| o.d.segments().next().map(|s| s.start()))
            .collect();
        assert!(at.iter().all(|p| m.along.winding(*p) != 0));
        let near = at
            .iter()
            .enumerate()
            .flat_map(|(i, a)| at[i + 1..].iter().map(move |b| a.distance(*b)));
        assert!(near.fold(f64::MAX, f64::min) > 12.0);
    }
}
