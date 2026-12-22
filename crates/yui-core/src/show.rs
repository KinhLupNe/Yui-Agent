//! A picture being drawn, not appearing: one part after another, each by a
//! hand that goes along its line, with the pen seen going ahead. The parts
//! come from the model in bursts; the hand hurries when many wait and takes
//! its time when few do. Times are milliseconds of any steady clock.

use std::collections::{HashMap, VecDeque};

use crate::art::{Canvas, Rgba};
use crate::draw::{self, Scene, Shape, Surface};
use crate::pic::{self, Path};

/// Waiting parts worth this much time make the hand twice as fast.
const HURRY_MS: f64 = 3000.0;
const PEN: Rgba = Rgba::rgb(74, 52, 140, 1.0);

#[derive(Debug, Clone, PartialEq)]
struct Turn {
    id: u32,
    ms: f64,
}

#[derive(Default)]
pub struct Show {
    waiting: VecDeque<Turn>,
    /// The part under the pen, and since when.
    now: Option<(Turn, f64)>,
    /// Parts already drawn, each as a picture of its own: a frame only lays
    /// them over one another and draws the one under the pen.
    layers: HashMap<u32, Layer>,
    /// How big the sheet was when they were drawn.
    size: (usize, usize),
}

/// A part as pixels: the box of the canvas it takes up.
struct Layer {
    x: usize,
    y: usize,
    w: usize,
    px: Vec<u32>,
}

impl Layer {
    fn of(c: &Canvas) -> Layer {
        let row = |y: usize| &c.px[y * c.w..(y + 1) * c.w];
        let some = |y: &usize| row(*y).iter().any(|p| *p != 0);
        let (Some(y0), Some(y1)) = ((0..c.h).find(some), (0..c.h).rev().find(some)) else {
            return Layer {
                x: 0,
                y: 0,
                w: 0,
                px: Vec::new(),
            };
        };
        let (mut x0, mut x1) = (c.w, 0);
        for y in y0..=y1 {
            if let Some(a) = row(y).iter().position(|p| *p != 0) {
                x0 = x0.min(a);
                x1 = x1.max(c.w - row(y).iter().rev().position(|p| *p != 0).unwrap_or(0));
            }
        }
        Layer {
            x: x0,
            y: y0,
            w: x1 - x0,
            px: (y0..=y1).flat_map(|y| row(y)[x0..x1].iter().copied()).collect(),
        }
    }

    fn lay(&self, c: &mut Canvas) {
        if self.w == 0 {
            return;
        }
        for (i, line) in self.px.chunks(self.w).enumerate() {
            let at = (self.y + i) * c.w + self.x;
            for (d, s) in c.px[at..at + self.w].iter_mut().zip(line) {
                *d = over(*d, *s);
            }
        }
    }
}

/// How long the hand takes over a part: long lines go faster than short
/// ones, small details get care.
fn pace(p: &Path) -> f64 {
    if let Some(m) = &p.many {
        return (260.0 + (m.count * m.rows) as f64 * 30.0).min(1000.0);
    }
    let long: f64 = p
        .outline()
        .windows(2)
        .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
        .sum();
    let line = if p.ink.is_some() {
        17.0 * long.sqrt()
    } else {
        5.0 * long.sqrt()
    };
    let sketch = if p.bones.is_some() { 420.0 } else { 0.0 };
    (120.0 + line).min(950.0) + sketch
}

impl Show {
    /// A part to be drawn after those that wait.
    pub fn add(&mut self, id: u32, p: &Path) {
        self.waiting.retain(|t| t.id != id);
        self.waiting.push_back(Turn { id, ms: pace(p) });
        // Drawn again while under the pen: begun again.
        if self.now.as_ref().is_some_and(|(t, _)| t.id == id) {
            self.now = None;
        }
    }

    pub fn busy(&self) -> bool {
        self.now.is_some() || !self.waiting.is_empty()
    }

    /// Nothing more is drawn: what was not begun is given back to be taken
    /// off the sheet.
    pub fn halt(&mut self) -> Vec<u32> {
        self.now = None;
        self.waiting.drain(..).map(|t| t.id).collect()
    }

    /// Move on to where the hand is at `now`.
    pub fn tick(&mut self, now: f64) {
        loop {
            let start = match &self.now {
                Some((t, since)) if now - since < t.ms => return,
                Some((t, since)) => since + t.ms,
                None => now,
            };
            self.now = None;
            let left: f64 = self.waiting.iter().map(|t| t.ms).sum();
            let Some(mut t) = self.waiting.pop_front() else { return };
            t.ms /= 1.0 + left / HURRY_MS;
            // Long asleep: go on from here, not from back then.
            self.now = Some((t, if now - start > 400.0 { now } else { start }));
        }
    }

    /// How much of a part is there: 0 when it still waits, 1 when done.
    pub fn shown(&self, id: u32, now: f64) -> f64 {
        match &self.now {
            Some((t, since)) if t.id == id => ((now - since) / t.ms).clamp(0.0, 1.0),
            _ if self.waiting.iter().any(|t| t.id == id) => 0.0,
            _ => 1.0,
        }
    }

    /// These parts are not what they were (all of them: None).
    pub fn forget(&mut self, ids: Option<&[u32]>) {
        match ids {
            Some(v) => v.iter().for_each(|id| {
                self.layers.remove(id);
            }),
            None => self.layers.clear(),
        }
    }

    /// The sheet as it is at `now`, the pen on it. `paper` is its colour.
    pub fn render(&mut self, c: &mut Canvas, s: &mut dyn Surface, scene: &Scene, paper: u32, now: f64) {
        self.tick(now);
        if self.size != (c.w, c.h) {
            self.size = (c.w, c.h);
            self.layers.clear();
        }
        c.px.fill(paper);
        // Fades of the scene are over: only the hand moves here.
        let settled = f64::MAX / 4.0;
        let mut pen = None;
        for p in draw::ordered(scene) {
            let shown = self.shown(p.id, now);
            if shown <= 0.0 || p.dying_ms.is_some() {
                continue;
            }
            let Shape::Path(q) = &p.shape else {
                draw::render_list(c, s, scene, std::slice::from_ref(p), settled);
                continue;
            };
            if shown < 1.0 {
                draw::render_part_of(c, s, scene, q, shown);
                pen = pic::tip(q, draw::affine(s), shown);
                continue;
            }
            self.layers
                .entry(p.id)
                .or_insert_with(|| {
                    let mut one = Canvas::new(c.w, c.h);
                    draw::render_part_of(&mut one, s, scene, q, 1.0);
                    Layer::of(&one)
                })
                .lay(c);
        }
        // The pen, ahead of its line.
        if let Some(t) = pen {
            let r = 5.5 * s.scale().max(0.5);
            c.disc(t.0, t.1, r + 2.2, crate::art::WHITE.with_alpha(0.9));
            c.disc(t.0, t.1, r, PEN);
            c.disc(
                t.0 - r * 0.3,
                t.1 - r * 0.35,
                r * 0.28,
                crate::art::WHITE.with_alpha(0.75),
            );
        }
    }
}

/// One premultiplied pixel over another.
fn over(d: u32, s: u32) -> u32 {
    let a = s >> 24;
    match a {
        0 => d,
        255 => s,
        _ => {
            let k = 255 - a;
            let m = |sh: u32| {
                let v = (s >> sh & 0xFF) + ((d >> sh & 0xFF) * k + 127) / 255;
                v.min(255) << sh
            };
            m(24) | m(16) | m(8) | m(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Board, BoardSurface, Fit};

    fn frame(b: &mut Board, now: f64) -> Vec<u32> {
        let mut c = Canvas::new(320, 200);
        let mut s = BoardSurface {
            fit: Fit::new(320, 200),
            scale: 1.0,
            text: |_: &str, _: f64, _: bool| draw::Mask::default(),
        };
        b.render_at(&mut c, &mut s, now);
        c.px
    }

    fn board() -> Board {
        let mut b = Board::new();
        b.draw_shown("paper #FFFFFF").unwrap();
        b.draw_shown("body \"gà/thân\" \"500,500,200 900,450,180\" fill #C08A5B round ink #3E2517 6")
            .unwrap();
        b.draw_shown("path \"gà/chân\" \"M 700 600 L 700 900\" ink #E0A030 20 edge #3E2517 4 under \"gà/thân\"")
            .unwrap();
        b.draw_shown("path \"gà/mỏ\" \"M 1050 420 L 1200 450 L 1050 480 Z\" fill #E0A030 on \"gà/thân\"")
            .unwrap();
        b
    }

    fn whole(b: &Board) -> Vec<u32> {
        let mut c = Canvas::new(320, 200);
        let mut s = BoardSurface {
            fit: Fit::new(320, 200),
            scale: 1.0,
            text: |_: &str, _: f64, _: bool| draw::Mask::default(),
        };
        b.render(&mut c, &mut s);
        c.px
    }

    /// The same picture but for a rounding here and there.
    fn near(a: &[u32], b: &[u32]) {
        let far = |a: u32, b: u32| (0..4).any(|i| (a >> (i * 8) & 0xFF).abs_diff(b >> (i * 8) & 0xFF) > 4);
        assert_eq!(a.iter().zip(b).filter(|(a, b)| far(**a, **b)).count(), 0);
    }

    #[test]
    fn it_is_drawn_bit_by_bit_and_ends_as_the_whole_picture() {
        let mut b = board();
        let white = |v: &[u32]| v.iter().filter(|p| **p == 0xFFFF_FFFF).count();
        // Nothing yet but the pen.
        assert!(white(&frame(&mut b, 1000.0)) > 320 * 200 - 300);
        assert!(b.showing());
        let mut left = 320 * 200;
        let mut t = 1000.0;
        while b.showing() && t < 20_000.0 {
            t += 50.0;
            let w = white(&frame(&mut b, t));
            // The sketch and the pen come and go; the picture only grows.
            assert!(w <= left + 1500, "at {t}: {w} after {left}");
            left = w.min(left);
        }
        assert!(t > 1500.0 && t < 6000.0, "{t}");
        near(&frame(&mut b, t + 50.0), &whole(&b));
    }

    #[test]
    fn many_waiting_parts_do_not_keep_anyone_waiting() {
        let mut b = Board::new();
        for i in 0..60 {
            let x = 20 + i * 25;
            b.draw_shown(&format!(
                "path \"a/{i}\" \"M {x} 100 C {x} 300 {} 500 {x} 900\" ink #FF0000 6",
                x + 90
            ))
            .unwrap();
        }
        let mut t = 0.0;
        while b.showing() && t < 60_000.0 {
            t += 40.0;
            b.pass(t);
        }
        assert!((3000.0..14_000.0).contains(&t), "{t}");
    }

    #[test]
    fn a_stop_leaves_only_what_was_drawn() {
        let mut b = board();
        frame(&mut b, 0.0);
        frame(&mut b, 300.0);
        assert_eq!(b.halt(), 2);
        assert!(!b.showing());
        assert_eq!(
            b.parts().iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["gà/thân"]
        );
        near(&frame(&mut b, 320.0), &whole(&b));
    }
}
