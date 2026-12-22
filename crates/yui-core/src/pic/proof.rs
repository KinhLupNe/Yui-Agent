//! Yui looks a picture over before the painter does: what a ruler can see,
//! an eye on a small picture often cannot. What Yui can mend by itself it
//! mends; the rest is told by name, with numbers.

use kurbo::{Affine, Shape as _};

use super::{Cover, Path, inside, num, strokes};
use crate::board::{H, W};

/// The background goes by this name; it may be cut by the sheet.
pub const GROUND: &str = "nền";

/// Looked at in small: this many units a pixel.
const COARSE: f64 = 2.0;

/// How high the subject should be, as a part of the sheet.
const LEAST: f64 = 0.55;
const BEST: f64 = 0.70;
const MOST: f64 = 0.86;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Proof {
    /// Lines (board units) that mend what is plain.
    pub mend: Vec<String>,
    /// What is left, for the painter, in the paper's numbers.
    pub faults: Vec<String>,
}

struct Seen<'a> {
    p: &'a Path,
    /// Pixels it covers, as a row of the small sheet each.
    on: Vec<bool>,
    count: usize,
}

const COLS: usize = (W / COARSE) as usize;
const ROWS: usize = (H / COARSE) as usize;

fn covers(p: &Path) -> Vec<bool> {
    let to = Affine::scale(1.0 / COARSE);
    let mut on = vec![false; COLS * ROWS];
    let mut add = |c: &Cover| {
        for y in 0..ROWS {
            for x in 0..COLS {
                if c.at(x as i32, y as i32) > 0.5 {
                    on[y * COLS + x] = true;
                }
            }
        }
    };
    if let Some(c) = inside(p, to, (COLS, ROWS)) {
        add(&c);
    }
    if let Some(i) = &p.ink {
        let mut b = tiny_skia::PathBuilder::new();
        for s in strokes(&(to * p.d.clone()), (i.width / COARSE).max(1.4), i.brush, 1, 0) {
            super::trace(&mut b, &s, 0.0, 1.0);
        }
        if let Some(c) = b.finish().and_then(|p| Cover::of(&p, (COLS, ROWS), 0.0)) {
            add(&c);
        }
    }
    on
}

/// The first word of a name: the thing a part belongs to.
fn thing(name: &str) -> String {
    name.split('/').next().unwrap_or(name).trim().to_lowercase()
}

/// Numbers of the paper (0-1000) from board units.
fn paper(v: f64) -> String {
    num((v * 1000.0 / W).round())
}

pub fn proof(parts: &[&Path]) -> Proof {
    let mut out = Proof::default();
    let seen: Vec<Seen> = parts
        .iter()
        .map(|p| {
            let on = covers(p);
            Seen {
                p,
                count: on.iter().filter(|o| **o).count(),
                on,
            }
        })
        .collect();
    let solid = |s: &Seen| s.p.soft == 0.0 && s.p.alpha > 0.6 && s.p.within.is_none();
    let back = |s: &Seen| thing(&s.p.name) == GROUND;

    // What nobody will ever see.
    for (i, s) in seen.iter().enumerate() {
        if s.count == 0 {
            out.faults.push(match &s.p.within {
                Some(w) if !parts.iter().any(|q| q.name.eq_ignore_ascii_case(w)) => {
                    format!("\"{}\" nằm trong \"{w}\" nhưng không có phần đó", s.p.name)
                }
                _ => format!("\"{}\" nằm ngoài tờ giấy", s.p.name),
            });
            continue;
        }
        let mut left = s.count;
        let mut by: Option<(&str, usize)> = None;
        let mut on = s.on.clone();
        for o in seen[i + 1..].iter().filter(|o| solid(o) && o.p.fill.is_some()) {
            let mut n = 0;
            for (a, b) in on.iter_mut().zip(&o.on) {
                if *a && *b {
                    *a = false;
                    n += 1;
                }
            }
            left -= n;
            if n > by.map_or(0, |b| b.1) {
                by = Some((&o.p.name, n));
            }
        }
        if left * 100 < s.count * 8
            && let Some((by, _)) = by
        {
            out.faults.push(format!(
                "\"{}\" bị \"{by}\" che gần hết: viết nó sau, hoặc bỏ đi",
                s.p.name
            ));
        }
    }

    // Parts of one thing that touch none of the others.
    for (i, s) in seen.iter().enumerate() {
        if back(s) || !solid(s) || s.count == 0 || !s.p.name.contains('/') {
            continue;
        }
        let mine = thing(&s.p.name);
        let near = |o: &Seen| {
            let grown = |x: usize, y: usize| {
                (y.saturating_sub(1)..=(y + 1).min(ROWS - 1))
                    .any(|j| (x.saturating_sub(1)..=(x + 1).min(COLS - 1)).any(|i| o.on[j * COLS + i]))
            };
            s.on.iter().enumerate().any(|(k, on)| *on && grown(k % COLS, k / COLS))
        };
        let others: Vec<&Seen> = seen
            .iter()
            .enumerate()
            .filter(|(j, o)| *j != i && solid(o) && o.count > 0 && thing(&o.p.name) == mine)
            .map(|(_, o)| o)
            .collect();
        if others.is_empty() || others.iter().any(|o| near(o)) {
            continue;
        }
        // The nearest one with a body to sit in.
        let c = s.p.d.bounding_box();
        let gap = |o: &Path| {
            let b = o.d.bounding_box();
            let dx = (b.x0 - c.x1).max(c.x0 - b.x1).max(0.0);
            let dy = (b.y0 - c.y1).max(c.y0 - b.y1).max(0.0);
            dx.hypot(dy)
        };
        let Some(to) = others
            .iter()
            .filter(|o| o.p.fill.is_some() && o.count > s.count)
            .min_by(|a, b| gap(a.p).total_cmp(&gap(b.p)))
        else {
            continue;
        };
        let size = c.width().max(c.height());
        let mut q = s.p.clone();
        q.on = Some(to.p.name.clone());
        let moved = q.joined(to.p);
        if moved.d != s.p.d && gap(to.p) < size * 0.6 {
            out.mend.push(moved.to_string());
        } else {
            out.faults.push(format!(
                "\"{}\" rời ra, cách \"{}\" {} đơn vị",
                s.p.name,
                to.p.name,
                paper(gap(to.p).max(1.0))
            ));
        }
    }

    // One subject: big enough, on the sheet, in its middle.
    let mut b: Option<kurbo::Rect> = None;
    let mut names: Vec<String> = Vec::new();
    for s in seen
        .iter()
        .filter(|s| !back(s) && s.p.within.is_none() && s.p.soft == 0.0)
    {
        let r = s.p.d.bounding_box();
        b = Some(b.map_or(r, |b| b.union(r)));
        let n = thing(&s.p.name);
        if !names.contains(&n) {
            names.push(n);
        }
    }
    if let Some(b) = b {
        let (h, w) = (b.height() / H, b.width() / W);
        let off = b.x0 < 0.0 || b.y0 < 0.0 || b.x1 > W || b.y1 > H;
        let small = h < LEAST && w < 0.62;
        let big = h > MOST || w > 0.94;
        if let ([one], true) = (&names[..], off || small || big) {
            let k = (BEST * H / b.height()).min(0.80 * W / b.width()).clamp(0.2, 6.0);
            let (nw, nh) = (b.width() * k, b.height() * k);
            // Scaled on its foot, then put where it belongs.
            let foot = (H + nh) / 2.0 + H * 0.03;
            let dx = (W - nw) / 2.0 - (b.center().x - nw / 2.0);
            out.mend.push(format!("group \"{one}\" scale {k:.3}"));
            out.mend
                .push(format!("group \"{one}\" move {} {}", num(dx), num(foot - b.y1)));
        } else if off {
            out.faults.push(format!(
                "hình tràn khỏi giấy: từ {},{} tới {},{}",
                paper(b.x0),
                paper(b.y0),
                paper(b.x1),
                paper(b.y1)
            ));
        } else if small {
            out.faults
                .push(format!("cả hình chỉ cao {:.0}% tờ giấy, nên khoảng 65%", h * 100.0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::parse;
    use super::*;

    fn look(lines: &[&str]) -> Proof {
        let p: Vec<Path> = lines.iter().map(|l| parse(l).unwrap()).collect();
        proof(&p.iter().collect::<Vec<_>>())
    }

    const BODY: &str = "body \"gà/thân\" \"800,500,290\" fill #FFFFFF";

    #[test]
    fn a_good_picture_has_nothing_to_mend() {
        let p = look(&[
            BODY,
            "path \"gà/mỏ\" \"M 1060 480 L 1160 500 L 1060 520 Z\" fill #FFAA00",
            "path \"nền/đất\" \"M 0 900 L 1600 900 L 1600 1000 L 0 1000 Z\" fill #EEEEDD",
        ]);
        assert_eq!(p, Proof::default());
    }

    #[test]
    fn what_floats_near_is_joined_and_what_is_far_is_told() {
        let p = look(&[
            BODY,
            "path \"gà/mỏ\" \"M 1110 480 L 1210 500 L 1110 520 Z\" fill #FFAA00",
        ]);
        assert_eq!((p.mend.len(), p.faults.len()), (1, 0), "{p:?}");
        assert!(p.mend[0].contains("on \"gà/thân\""));
        let p = look(&[
            BODY,
            "path \"gà/mỏ\" \"M 1400 480 L 1500 500 L 1400 520 Z\" fill #FFAA00",
        ]);
        assert!(p.faults[0].contains("rời ra"), "{p:?}");
    }

    #[test]
    fn a_small_or_cut_subject_is_put_right() {
        for l in [
            "body \"gà/thân\" \"300,300,90\" fill #FFFFFF",
            "body \"gà/thân\" \"1500,900,260\" fill #FFFFFF",
        ] {
            let mut b = crate::board::Board::new();
            b.apply(l).unwrap();
            let p = proof(&b.parts());
            assert_eq!(p.mend.len(), 2, "{p:?}");
            for m in &p.mend {
                b.apply(m).unwrap();
            }
            assert_eq!(proof(&b.parts()), Proof::default());
            let r = b.parts()[0].d.bounding_box();
            assert!((r.center().x - W / 2.0).abs() < 12.0 && r.y1 < H, "{r:?}");
        }
    }

    #[test]
    fn a_hidden_part_is_named() {
        let p = look(&[
            "path \"gà/mắt\" \"M 780 480 L 820 480 L 820 520 L 780 520 Z\" fill #000000",
            BODY,
        ]);
        assert!(
            p.faults[0].contains("gà/mắt") && p.faults[0].contains("gà/thân"),
            "{p:?}"
        );
    }
}
