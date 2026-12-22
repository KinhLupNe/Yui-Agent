//! The one ruler. Every number the model reads or writes about the screen
//! is on it: 0 to 1000 across the frame it sees and 0 to 1000 down, from
//! the top-left corner, whatever the frame's size in pixels. That is how
//! Gemini counts by itself (measured: asked for pixels it answers on this
//! scale anyway). This is the only place where such a number becomes a
//! pixel, or a pixel such a number.
//!
//! On a wide screen a step across is longer than a step down, so lengths
//! (a radius, the steps of a pen) have a rule of their own: they are
//! thousandths of the screen's WIDTH in both directions, and a circle stays
//! round. The drawing board has its own paper ruler, the same length both
//! ways: 0 to 1000 across and 0 to 625 down.

use crate::board;
use crate::coords::Rect;

pub const UNIT: f64 = 1000.0;

/// How far the model's eye is off, in pixels of the frame it sees: things
/// smaller than this are not aimed at by numbers alone.
pub const SMALL: f64 = 12.0;
/// The long side of the frame the model sees.
pub const FRAME_LONG: f64 = 768.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ruler {
    /// The screen: `iw` x `ih` image pixels (1:1 with the monitor), whose
    /// top-left corner is at `region` on the desktop.
    Screen { iw: f64, ih: f64, region: Rect },
    /// The board's paper; places come out in board units.
    Paper,
}

impl Ruler {
    pub fn screen(iw: u32, ih: u32, region: Rect) -> Ruler {
        Ruler::Screen {
            iw: iw.max(1) as f64,
            ih: ih.max(1) as f64,
            region,
        }
    }

    /// How far the ruler goes down (it always goes 1000 across).
    pub fn down(&self) -> f64 {
        match self {
            Ruler::Screen { .. } => UNIT,
            Ruler::Paper => UNIT * board::H / board::W,
        }
    }

    /// A place on the ruler as an image pixel (or a board unit).
    pub fn at(&self, x: f64, y: f64) -> Result<(u32, u32), String> {
        let d = self.down();
        if !(-0.5..=UNIT + 0.5).contains(&x) || !(-0.5..=d + 0.5).contains(&y) {
            let what = match self {
                Ruler::Screen { .. } => "hình",
                Ruler::Paper => "tờ giấy của bảng vẽ",
            };
            return Err(format!(
                "{x},{y} nằm ngoài {what}: số ngang từ 0 tới 1000, số dọc từ 0 tới {d}, tính từ góc trên trái"
            ));
        }
        Ok(match self {
            Ruler::Screen { iw, ih, .. } => (
                (x / UNIT * iw).round().clamp(0.0, iw - 1.0) as u32,
                (y / UNIT * ih).round().clamp(0.0, ih - 1.0) as u32,
            ),
            Ruler::Paper => {
                let k = board::W / UNIT;
                (
                    (x * k).round().clamp(0.0, board::W) as u32,
                    (y * k).round().clamp(0.0, board::H) as u32,
                )
            }
        })
    }

    /// A length (sign kept): thousandths of the width, in any direction.
    pub fn len(&self, v: f64) -> i64 {
        let w = match self {
            Ruler::Screen { iw, .. } => *iw,
            Ruler::Paper => board::W,
        };
        (v / UNIT * w).round() as i64
    }

    /// A point of the desktop on the ruler, kept on the frame.
    pub fn of_physical(&self, x: f64, y: f64) -> (i64, i64) {
        let Ruler::Screen { region: r, .. } = self else {
            return (0, 0);
        };
        let on = |v: f64, from: i32, len: i32| {
            ((v - from as f64) / len.max(1) as f64 * UNIT).round().clamp(0.0, UNIT) as i64
        };
        (on(x, r.x, r.w), on(y, r.y, r.h))
    }

    /// A box in image pixels, on the ruler: x0, y0, x1, y1.
    pub fn of_image(&self, (x, y, w, h): (i32, i32, i32, i32)) -> (i64, i64, i64, i64) {
        let Ruler::Screen { region: r, .. } = self else {
            return (0, 0, 0, 0);
        };
        let (x0, y0) = self.of_physical((r.x + x) as f64, (r.y + y) as f64);
        let (x1, y1) = self.of_physical((r.x + x + w) as f64, (r.y + y + h) as f64);
        (x0, y0, x1, y1)
    }

    /// Whether a thing this big (image pixels) is too small to be hit by a
    /// number read off the frame.
    pub fn too_small(&self, w: i32, h: i32) -> bool {
        let Ruler::Screen { iw, ih, .. } = self else {
            return false;
        };
        (w.min(h) as f64) * FRAME_LONG / iw.max(*ih) < SMALL
    }

    /// A line of the model with its numbers turned into image pixels (or
    /// board units), in the form [`crate::command::parse_line`] takes.
    /// Lines with `@"names"` are not for this. `+dx,-dy` are real screen
    /// pixels and pass through.
    pub fn line(&self, line: &str, draw: bool) -> Result<String, String> {
        match line.split_whitespace().next().unwrap_or("") {
            "paper" => return Ok(line.to_string()),
            // A picture's numbers are inside its curves.
            "path" | "body" | "many" | "group" if draw => {
                let (kx, ky) = match self {
                    Ruler::Screen { iw, ih, .. } => (iw / UNIT, ih / UNIT),
                    Ruler::Paper => (board::W / UNIT, board::W / UNIT),
                };
                let f = |x: f64, y: f64| (x * kx, y * ky);
                return match crate::command::parse_line(line)? {
                    crate::command::Command::Draw(s) => {
                        Ok(s.mapped(&f, kx).map_or(line.to_string(), |s| s.to_string()))
                    }
                    crate::command::Command::Edit(e) => Ok(e.mapped(&f).to_string()),
                    _ => Ok(line.to_string()),
                };
            }
            _ => {}
        }
        let (head, tail) = match line.find('"') {
            Some(i) => line.split_at(i),
            None => (line, ""),
        };
        let toks: Vec<String> = head.split_whitespace().map(String::from).collect();
        let Some(verb) = toks.first().map(|v| v.to_lowercase()) else {
            return Ok(line.to_string());
        };
        let done = |t: Vec<String>| Ok(format!("{} {tail}", t.join(" ")).trim().to_string());
        if !draw {
            return done(self.act_words(&verb, toks)?);
        }
        if toks.iter().any(|t| t.starts_with('@')) {
            return Ok(line.to_string());
        }
        if matches!(verb.as_str(), "pen" | "marker" | "eraser" | "select")
            && let Some(t) = self.path(&toks)?
        {
            return done(t);
        }
        // "CX,CY,R" and "X,Y" split into numbers; "width N" / "id NAME"
        // are dropped (Yui gives ids itself).
        let mut words: Vec<String> = Vec::new();
        let mut it = toks.into_iter().enumerate();
        while let Some((i, t)) = it.next() {
            if i > 0 && matches!(t.to_lowercase().as_str(), "width" | "id" | "fill" | "stroke") {
                it.next();
                continue;
            }
            let parts: Vec<&str> = t.split(',').collect();
            if parts.len() > 1 && !t.starts_with(['+', '-']) && parts.iter().all(|p| num(p).is_some()) {
                words.extend(parts.iter().map(|p| p.to_string()));
            } else {
                words.push(t);
            }
        }
        let nums: Vec<usize> = (1..words.len()).filter(|&i| num(&words[i]).is_some()).collect();
        let v: Vec<f64> = nums.iter().filter_map(|&i| num(&words[i])).collect();
        let mut put = |k: usize, v: i64| words[nums[k]] = v.to_string();
        match (verb.as_str(), nums.len()) {
            ("circle", 2) => {
                let (x, y) = self.at(v[0], v[1])?;
                put(0, x as i64);
                put(1, y as i64);
                words.insert(nums[1] + 1, self.len(20.0).max(12).to_string());
            }
            ("circle", 3) => {
                let (x, y) = self.at(v[0], v[1])?;
                put(0, x as i64);
                put(1, y as i64);
                put(2, self.len(v[2].abs()).max(6));
            }
            ("box" | "circle" | "highlight", 4) => {
                // x1 y1 x2 y2 -> X Y W H.
                let (x0, y0) = self.at(v[0].min(v[2]), v[1].min(v[3]))?;
                let (x1, y1) = self.at(v[0].max(v[2]), v[1].max(v[3]))?;
                put(0, x0 as i64);
                put(1, y0 as i64);
                put(2, (x1 as i64 - x0 as i64).max(4));
                put(3, (y1 as i64 - y0 as i64).max(4));
            }
            ("arrow" | "line" | "platter", 4) => {
                for k in [0, 2] {
                    let (x, y) = self.at(v[k], v[k + 1])?;
                    put(k, x as i64);
                    put(k + 1, y as i64);
                }
            }
            ("step", 3) => {
                let (x, y) = self.at(v[1], v[2])?;
                put(1, x as i64);
                put(2, y as i64);
            }
            ("pen" | "marker" | "eraser" | "select", n) if n >= 4 && n % 2 == 0 => {
                // The first pair is a place, the rest are steps (lengths).
                let (x, y) = self.at(v[0], v[1])?;
                put(0, x as i64);
                put(1, y as i64);
                for (k, s) in v.iter().enumerate().skip(2) {
                    put(k, self.len(*s));
                }
            }
            ("point", 2) => {
                let (x, y) = self.at(v[0], v[1])?;
                words = vec![verb, format!("{x},{y}")];
            }
            ("paste" | "pin" | "label" | "card" | "text", 2) => {
                let (x, y) = self.at(v[0], v[1])?;
                put(0, x as i64);
                put(1, y as i64);
            }
            _ => {}
        }
        done(words)
    }

    /// Pointer lines: "click 412,300", "click 412 300", "drag a,b c,d".
    fn act_words(&self, verb: &str, toks: Vec<String>) -> Result<Vec<String>, String> {
        let mut out = vec![toks[0].clone()];
        let mut i = 1;
        while i < toks.len() {
            let t = &toks[i];
            let n: Vec<f64> = if t.starts_with(['+', '-']) {
                Vec::new()
            } else {
                t.split(',').map_while(num).collect()
            };
            if t.contains(',') && n.len() == t.split(',').count() && n.len().is_multiple_of(2) {
                for p in n.chunks(2) {
                    let (x, y) = self.at(p[0], p[1])?;
                    out.push(format!("{x},{y}"));
                }
            } else if n.len() == 1
                && matches!(verb, "click" | "move" | "drag")
                && let Some(y) = toks.get(i + 1).and_then(|u| num(u))
            {
                let (x, y) = self.at(n[0], y)?;
                out.push(format!("{x},{y}"));
                i += 1;
            } else {
                out.push(t.clone());
            }
            i += 1;
        }
        Ok(out)
    }

    /// A stroke given as places, `pen X,Y X,Y X,Y`: the same stroke as a
    /// start and steps. None when it is written as steps already.
    fn path(&self, toks: &[String]) -> Result<Option<Vec<String>>, String> {
        let pair = |t: &String| -> Option<(f64, f64)> {
            let (a, b) = t.split_once(',')?;
            Some((num(a)?, num(b)?))
        };
        let pts: Vec<(f64, f64)> = toks[1..].iter().map_while(pair).collect();
        if pts.len() < 2 {
            return Ok(None);
        }
        let mut out = vec![toks[0].clone()];
        let mut last: Option<(i64, i64)> = None;
        for (x, y) in &pts {
            let (x, y) = self.at(*x, *y)?;
            let (x, y) = (x as i64, y as i64);
            let (dx, dy) = last.map_or((x, y), |l| (x - l.0, y - l.1));
            out.push(dx.to_string());
            out.push(dy.to_string());
            last = Some((x, y));
        }
        out.extend(toks[1 + pts.len()..].iter().cloned());
        Ok(Some(out))
    }
}

fn num(t: &str) -> Option<f64> {
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, parse_line};
    use crate::draw::Shape;

    fn screen(w: i32, h: i32, x: i32, y: i32) -> Ruler {
        Ruler::screen(w as u32, h as u32, Rect { x, y, w, h })
    }

    #[test]
    fn numbers_go_to_the_pixel_and_back_on_any_screen() {
        // 16:9, 16:10, portrait, and a monitor left of and above the main one.
        for r in [
            screen(1920, 1080, 0, 0),
            screen(1920, 1200, 0, 0),
            screen(1080, 1920, 1920, 0),
            screen(2560, 1440, -2560, -300),
        ] {
            let Ruler::Screen { iw, ih, region } = r else {
                unreachable!()
            };
            assert_eq!(r.at(0.0, 0.0).unwrap(), (0, 0));
            assert_eq!(r.at(1000.0, 1000.0).unwrap(), (iw as u32 - 1, ih as u32 - 1));
            assert_eq!(r.at(500.0, 250.0).unwrap(), ((iw / 2.0) as u32, (ih / 4.0) as u32));
            for (x, y) in [(0.0, 0.0), (58.0, 260.0), (915.0, 333.0), (1000.0, 999.0)] {
                let (ix, iy) = r.at(x, y).unwrap();
                let back = r.of_physical((region.x + ix as i32) as f64, (region.y + iy as i32) as f64);
                assert!(
                    (back.0 as f64 - x).abs() <= 1.0 && (back.1 as f64 - y).abs() <= 1.0,
                    "{back:?}"
                );
            }
        }
    }

    #[test]
    fn a_number_off_the_frame_says_how_to_count() {
        let e = screen(1920, 1080, 0, 0).at(1200.0, 40.0).unwrap_err();
        assert!(e.contains("0 tới 1000"), "{e}");
        let e = Ruler::Paper.at(500.0, 700.0).unwrap_err();
        assert!(e.contains("0 tới 625"), "{e}");
        assert!(screen(1920, 1080, 0, 0).at(1000.0, 1000.0).is_ok());
    }

    #[test]
    fn a_circle_and_a_square_stay_true() {
        for r in [screen(1920, 1080, 0, 0), screen(1920, 1200, 0, 0), Ruler::Paper] {
            // A radius and the steps of a pen are lengths, the same both ways.
            let l = r.line("circle 500,300,100", true).unwrap();
            let Command::Draw(Shape::Circle { r: rad, .. }) = parse_line(&l).unwrap() else {
                panic!("{l}")
            };
            assert_eq!(rad as i64, r.len(100.0));
            let l = r.line("pen 300 200 100 0 0 100 -100 0 0 -100", true).unwrap();
            let Command::Draw(Shape::Pen { steps, .. }) = parse_line(&l).unwrap() else {
                panic!("{l}")
            };
            let side = r.len(100.0) as i32;
            assert_eq!(steps, vec![(side, 0), (0, side), (-side, 0), (0, -side)]);
        }
    }

    #[test]
    fn a_stroke_through_places_goes_through_them() {
        let r = screen(1920, 1080, 0, 0);
        // Half across and half down are different pixels, both right.
        assert_eq!(
            r.line("marker 100,500 600,500 600,600 green", true).unwrap(),
            "marker 192 540 960 0 0 108 green"
        );
        assert_eq!(
            r.line("select 0,0 100,0 100,100 0,100", true).unwrap(),
            "select 0 0 192 0 0 108 -192 0"
        );
    }

    #[test]
    fn act_and_draw_lines_become_pixels() {
        let r = screen(1920, 1080, 0, 0);
        let go = |l: &str, d| r.line(l, d).unwrap();
        assert_eq!(go("click 500,500 right", false), "click 960,540 right");
        assert_eq!(go("click 500 500", false), "click 960,540");
        assert_eq!(go("drag 0,0 500,500", false), "drag 0,0 960,540");
        assert_eq!(go("move +3,-2", false), "move +3,-2");
        assert_eq!(go("scroll -3", false), "scroll -3");
        assert_eq!(go("scroll 500,500 -3", false), "scroll 960,540 -3");
        assert_eq!(go("type \"1,2\"", false), "type \"1,2\"");
        assert_eq!(go("press Ctrl+L", false), "press Ctrl+L");
        assert_eq!(go("box 100 100 200 200 \"giá\"", true), "box 192 108 192 108 \"giá\"");
        assert_eq!(go("step 2 500 500 \"mở\"", true), "step 2 960 540 \"mở\"");
        assert_eq!(go("circle 500 500 red", true), "circle 960 540 38 red");
        assert_eq!(go("point 500 500 \"đây\"", true), "point 960,540 \"đây\"");
        assert_eq!(go("circle @\"x\"", true), "circle @\"x\"");
    }

    #[test]
    fn small_things_are_known_by_the_eye_of_the_model() {
        let r = screen(1920, 1080, 0, 0);
        // An Excel cell at 125 % is 24 px high: about 10 px of the frame.
        assert!(r.too_small(80, 24));
        assert!(!r.too_small(34, 34));
        assert!(!screen(1280, 720, 0, 0).too_small(80, 24));
    }
}
