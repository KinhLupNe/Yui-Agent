//! A note on a thing of the screen: a box of words set where it hides
//! nothing the user needs, and a curved line from it to the edge of the
//! thing, going round the others. Places come from the frames the app
//! itself gives; the model only says what thing and what words. Pure.

/// A place, in image pixels.
pub type P = (f64, f64);

/// x, y, width, height.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Area {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Area {
        Area { x, y, w, h }
    }

    pub fn grown(self, by: f64) -> Area {
        Area::new(self.x - by, self.y - by, self.w + 2.0 * by, self.h + 2.0 * by)
    }

    pub fn center(self) -> P {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn has(self, p: P) -> bool {
        p.0 >= self.x && p.0 <= self.x + self.w && p.1 >= self.y && p.1 <= self.y + self.h
    }

    /// Wholly around the other one.
    fn holds(self, o: Area) -> bool {
        o.x >= self.x && o.y >= self.y && o.x + o.w <= self.x + self.w && o.y + o.h <= self.y + self.h
    }

    fn shared(self, o: Area) -> f64 {
        let w = (self.x + self.w).min(o.x + o.w) - self.x.max(o.x);
        let h = (self.y + self.h).min(o.y + o.h) - self.y.max(o.y);
        w.max(0.0) * h.max(0.0)
    }

    fn area(self) -> f64 {
        (self.w * self.h).max(1.0)
    }
}

/// Where a note is: the box of its words and the line to the thing (a
/// curve by its four points, the last on the thing's edge).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lay {
    pub words: Area,
    pub line: [P; 4],
}

impl Lay {
    pub fn moved(self, dx: f64, dy: f64) -> Lay {
        Lay {
            words: Area {
                x: self.words.x + dx,
                y: self.words.y + dy,
                ..self.words
            },
            line: self.line.map(|(x, y)| (x + dx, y + dy)),
        }
    }
}

/// `n + 1` points along the curve.
pub fn along(l: &[P; 4], n: usize) -> Vec<P> {
    (0..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            ((0..4).map(|i| k[i] * l[i].0).sum(), (0..4).map(|i| k[i] * l[i].1).sum())
        })
        .collect()
}

/// How far from the thing the words may stand, in design pixels.
const REACH: [f64; 5] = [62.0, 95.0, 150.0, 230.0, 340.0];
/// Directions tried around the thing.
const WAYS: usize = 16;
/// Places for the words that get a line looked for.
const BEST: usize = 14;
/// Air between the line's end and the thing.
const AIR: f64 = 7.0;
/// Points of a line looked at.
const LOOKS: usize = 28;

/// The place of a note on `target`. `size`: how large the words are (0, 0
/// for a line alone); `things`: what else shows there; `unit`: one design
/// pixel in image pixels.
pub fn lay(target: Area, size: P, things: &[Area], screen: P, unit: f64) -> Lay {
    let all = Area::new(0.0, 0.0, screen.0, screen.1);
    // What the thing sits in, and what sits in it, is not in the way.
    let near = target.grown(2.0 * unit);
    let things: Vec<Area> = things
        .iter()
        .copied()
        .filter(|t| !t.holds(target) && !near.holds(*t) && t.area() < 0.2 * all.area())
        .collect();
    let (cx, cy) = target.center();
    let edge = 10.0 * unit;
    let mut places: Vec<(f64, Area)> = Vec::new();
    for reach in REACH {
        for i in 0..WAYS {
            let a = i as f64 / WAYS as f64 * std::f64::consts::TAU;
            let (dx, dy) = (a.cos(), a.sin());
            // From the middle to where both frames end that way.
            let far = |w: f64, h: f64| (w / 2.0 / dx.abs().max(1e-9)).min(h / 2.0 / dy.abs().max(1e-9));
            let d = far(target.w, target.h) + reach * unit + far(size.0.max(1.0), size.1.max(1.0));
            let x = cx + dx * d - size.0 / 2.0;
            let y = cy + dy * d - size.1 / 2.0;
            let b = Area::new(
                x.clamp(edge, (screen.0 - edge - size.0).max(edge)),
                y.clamp(edge, (screen.1 - edge - size.1).max(edge)),
                size.0,
                size.1,
            );
            let pushed = (b.x - x).hypot(b.y - y);
            // Words too close leave no room for a line.
            if b.grown(18.0 * unit).shared(target) > 0.0 {
                continue;
            }
            let hidden: f64 = things.iter().map(|t| b.shared(*t) / t.area().min(b.area())).sum();
            places.push((3.0 * hidden.min(8.0) + 0.008 * reach + 0.004 * pushed / unit, b));
        }
    }
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    places.truncate(BEST);
    if places.is_empty() {
        // The thing fills the screen: the words stand on it.
        let b = Area::new(cx - size.0 / 2.0, cy - size.1 / 2.0, size.0, size.1);
        places.push((0.0, b));
    }
    let mut best: Option<(f64, Lay)> = None;
    for (cost, b) in places {
        for (from, out) in sides(b, target, 0.0) {
            for (to, back) in sides(target, b, AIR * unit) {
                let (vx, vy) = (to.0 - from.0, to.1 - from.1);
                let len = vx.hypot(vy).max(1.0);
                // A line that starts or ends the wrong way round.
                if vx * out.0 + vy * out.1 <= 0.0 || vx * back.0 + vy * back.1 >= 0.0 {
                    continue;
                }
                // One bow is a hand's line; leaving and arriving along the
                // same way it winds twice, unless it is bent to one side.
                let turns = (out.0 * back.0 + out.1 * back.1).abs() < 0.5;
                let bends: &[f64] = if turns { &[0.0] } else { &[-0.2, 0.2] };
                for pull in if turns { [0.4, 0.6] } else { [0.15, 0.3] } {
                    for &bend in bends {
                        let (bx, by) = (-vy * bend, vx * bend);
                        let line = [
                            from,
                            (from.0 + out.0 * len * pull + bx, from.1 + out.1 * len * pull + by),
                            (to.0 + back.0 * len * pull + bx, to.1 + back.1 * len * pull + by),
                            to,
                        ];
                        let c = cost + if turns { 0.0 } else { 0.35 } + toll(&line, b, target, &things, all, unit);
                        if best.is_none_or(|(k, _)| c < k) {
                            best = Some((c, Lay { words: b, line }));
                        }
                    }
                }
            }
        }
    }
    best.map_or_else(
        || {
            let b = Area::new(cx - size.0 / 2.0, cy - size.1 / 2.0, size.0, size.1);
            Lay {
                words: b,
                line: [b.center(); 4],
            }
        },
        |(_, l)| l,
    )
}

/// Where a line may leave `a` towards `b`: a place on each side, and which
/// way is out there.
fn sides(a: Area, b: Area, air: f64) -> [(P, P); 4] {
    let (bx, by) = b.center();
    // In the middle of a side; on a long one, near the other frame.
    let slide = |at: f64, from: f64, long: f64| {
        let r = (long * 0.5).min(60.0);
        at.clamp(from + r, (from + long - r).max(from + r))
    };
    let (x, y) = (slide(bx, a.x, a.w), slide(by, a.y, a.h));
    [
        ((a.x + a.w + air, y), (1.0, 0.0)),
        ((x, a.y + a.h + air), (0.0, 1.0)),
        ((a.x - air, y), (-1.0, 0.0)),
        ((x, a.y - air), (0.0, -1.0)),
    ]
}

/// What a line costs: going over other things, its own words or the thing
/// itself, off the screen, its length, and being dead straight or winding.
fn toll(line: &[P; 4], words: Area, target: Area, things: &[Area], all: Area, unit: f64) -> f64 {
    let pts = along(line, LOOKS);
    let mut c = 0.0;
    for (i, p) in pts.iter().enumerate() {
        if things.iter().any(|t| t.has(*p)) {
            c += 0.5;
        }
        if target.has(*p) || i > 1 && words.has(*p) {
            c += 2.0;
        }
        if !all.has(*p) {
            c += 2.0;
        }
    }
    let long: f64 = pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
    let straight = (line[3].0 - line[0].0).hypot(line[3].1 - line[0].1).max(1.0);
    let winding = long / straight - 1.0;
    // Too short to be seen as a line.
    let short = (60.0 - long / unit).max(0.0) / 60.0;
    c + 0.006 * long / unit + 2.0 * winding + short + if winding < 0.01 { 0.3 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: P = (1920.0, 1080.0);

    fn hits(l: &Lay, things: &[Area]) -> usize {
        along(&l.line, 200)
            .iter()
            .filter(|p| things.iter().any(|t| t.has(**p)))
            .count()
    }

    /// The end of the line is on the edge of the thing, a little air off.
    fn at_edge(l: &Lay, t: Area) {
        assert!(!t.has(l.line[3]), "{l:?}");
        assert!(t.grown(AIR + 1.0).has(l.line[3]), "{l:?}");
        assert_eq!(l.words.shared(t), 0.0, "{l:?}");
    }

    #[test]
    fn a_note_in_the_open_is_near_and_curved() {
        let t = Area::new(900.0, 500.0, 90.0, 32.0);
        let l = lay(t, (240.0, 60.0), &[], SCREEN, 1.0);
        at_edge(&l, t);
        let (a, b) = (l.line[0], l.line[3]);
        assert!((a.0 - b.0).hypot(a.1 - b.1) < 160.0, "{l:?}");
        let far = along(&l.line, 40)
            .iter()
            .map(|p| ((b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)).abs() / (b.0 - a.0).hypot(b.1 - a.1))
            .fold(0.0, f64::max);
        assert!(far > 2.0, "a curve, not a ruler: {l:?}");
    }

    /// A row of buttons in a tool bar, the one meant in the middle.
    #[test]
    fn the_line_goes_round_the_other_buttons() {
        let bar: Vec<Area> = (0..30)
            .flat_map(|i| (0..2).map(move |j| Area::new(20.0 + i as f64 * 62.0, 40.0 + j as f64 * 40.0, 56.0, 34.0)))
            .collect();
        for t in &bar {
            let others: Vec<Area> = bar.iter().copied().filter(|o| o != t).collect();
            let l = lay(*t, (240.0, 60.0), &others, SCREEN, 1.0);
            at_edge(&l, *t);
            assert!(others.iter().all(|o| l.words.shared(*o) == 0.0), "{t:?} {l:?}");
            // The upper row is reached over its own column at most.
            if t.y > 50.0 {
                assert_eq!(hits(&l, &others), 0, "{t:?} {l:?}");
            }
        }
    }

    #[test]
    fn corners_edges_and_large_things_stay_on_the_screen() {
        let all = Area::new(0.0, 0.0, SCREEN.0, SCREEN.1);
        for t in [
            Area::new(0.0, 0.0, 40.0, 30.0),
            Area::new(1880.0, 0.0, 40.0, 30.0),
            Area::new(0.0, 1050.0, 60.0, 30.0),
            Area::new(1860.0, 1050.0, 60.0, 30.0),
            Area::new(0.0, 0.0, 1920.0, 60.0),
            Area::new(0.0, 200.0, 1920.0, 500.0),
            Area::new(0.0, 0.0, 1920.0, 1080.0),
        ] {
            for size in [(260.0, 80.0), (0.0, 0.0)] {
                let l = lay(t, size, &[], SCREEN, 1.0);
                assert!(all.holds(l.words), "{t:?} {l:?}");
                assert!(along(&l.line, 20).iter().all(|p| all.has(*p)), "{t:?} {l:?}");
            }
        }
    }

    #[test]
    fn what_holds_the_thing_is_not_in_its_way() {
        let t = Area::new(300.0, 300.0, 80.0, 30.0);
        let pane = Area::new(200.0, 200.0, 500.0, 400.0);
        let icon = Area::new(305.0, 305.0, 16.0, 16.0);
        assert_eq!(
            lay(t, (200.0, 50.0), &[pane, icon], SCREEN, 1.0),
            lay(t, (200.0, 50.0), &[], SCREEN, 1.0)
        );
    }
}
