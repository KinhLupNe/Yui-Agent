//! The drawing board (design 7.3, phase 6): a window of its own, apart from
//! the app being worked on, where the person and Yui draw with the same
//! shapes as on the screen. Its ids are its own (separate from the screen's
//! `@id`), shapes stay until erased, and a board is saved as plain Yui draw
//! lines, one shape per line, so a file can be read and fixed by hand.
//!
//! Coordinates are board units: `W` x `H`, whatever the window's size.

use crate::art::{Canvas, Rgba};
use crate::command::{Command, parse_line};
use crate::draw::{self, Scene, Shape, Surface};
use crate::show::Show;

/// The board's size in units.
pub const W: f64 = 1600.0;
pub const H: f64 = 1000.0;
/// Most shapes on one board.
pub const MAX_BOARD_SHAPES: usize = 2000;
/// The first line of a saved board.
pub const HEADER: &str = "# Yui board v1";
/// The board's background.
pub const PAPER: Rgba = Rgba::rgb(30, 32, 38, 1.0);

pub struct Board {
    scene: Scene,
    /// The name it was saved or opened under.
    pub name: Option<String>,
    /// Goes up with every change (the viewer redraws on a new one).
    pub version: u64,
    /// Changed since it was saved.
    pub dirty: bool,
    /// The colour of the paper, when it is not the usual one.
    paper: Option<String>,
    /// What Yui is still drawing.
    show: Show,
    /// The board's own clock: every change moves it past the fades, so
    /// nothing is ever drawn half-faded.
    clock: f64,
}

impl Default for Board {
    fn default() -> Self {
        Self::new()
    }
}

impl Board {
    pub fn new() -> Board {
        let mut scene = Scene::new();
        scene.limit = MAX_BOARD_SHAPES;
        Board {
            scene,
            name: None,
            version: 0,
            dirty: false,
            paper: None,
            show: Show::default(),
            clock: 0.0,
        }
    }

    fn tick(&mut self) -> f64 {
        self.clock += draw::FADE_OUT_MS + draw::FADE_IN_MS + 1.0;
        self.clock
    }

    fn changed(&mut self) {
        let now = self.tick();
        self.scene.tick(now);
        self.version += 1;
        self.dirty = true;
    }

    /// Run one draw line given in board units: a shape, erase, clear or an
    /// edit. What it did (a new shape's `@id`, what was erased...).
    pub fn apply(&mut self, line: &str) -> Result<String, String> {
        let now = self.tick();
        let line = parse_line(line)?;
        let (new, edit) = match &line {
            Command::Draw(Shape::Path(p)) => (Some(p.name.clone()), false),
            Command::Draw(_) => (None, false),
            _ => (None, true),
        };
        let r = match line {
            Command::Draw(s) => self.add(s, now).map(|id| format!("@{id}")),
            Command::Erase { id } => self.scene.erase(id, now).map(|_| format!("đã xoá @{id}")),
            Command::Clear => {
                self.scene.clear(now);
                Ok("đã xoá hết".into())
            }
            Command::Edit(draw::Edit::Paper(c)) => {
                self.paper = Some(c.clone());
                Ok(format!("giấy màu {c}"))
            }
            Command::Edit(e) => self.scene.edit(&e, now),
            other => Err(format!("bảng vẽ không nhận \"{}\"", other.verb())),
        }?;
        // Pictures of parts that are not what they were.
        if edit {
            self.show.forget(None);
        } else if let Some(name) = new {
            let is = |n: &Option<String>| n.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(&name));
            let old: Vec<u32> = self
                .scene
                .shapes()
                .iter()
                .filter(|p| matches!(&p.shape, Shape::Path(q) if q.name.eq_ignore_ascii_case(&name) || is(&q.within) || is(&q.on)))
                .map(|p| p.id)
                .collect();
            self.show.forget(Some(&old));
        }
        self.changed();
        Ok(r)
    }

    /// The same for a line of Yui's: a part of a picture is drawn before
    /// the person's eyes ([`Board::render_at`]) instead of being there.
    pub fn draw_shown(&mut self, line: &str) -> Result<String, String> {
        let r = self.apply(line)?;
        let id = r.strip_prefix('@').and_then(|n| n.parse::<u32>().ok());
        if let Some(id) = id
            && let Some(Shape::Path(p)) = self.scene.shapes().iter().find(|p| p.id == id).map(|p| &p.shape)
        {
            self.show.add(id, p);
        }
        Ok(r)
    }

    /// Yui is still drawing.
    pub fn showing(&self) -> bool {
        self.show.busy()
    }

    /// The hand goes on without anybody looking.
    pub fn pass(&mut self, now: f64) {
        self.show.tick(now);
    }

    /// Yui puts the pen down: parts not begun are taken off. How many.
    pub fn halt(&mut self) -> usize {
        let gone = self.show.halt();
        let now = self.tick();
        for id in &gone {
            let _ = self.scene.erase(*id, now);
        }
        self.changed();
        gone.len()
    }

    /// The board as it is at `now` (ms of a steady clock), the pen on it
    /// while Yui draws.
    pub fn render_at(&mut self, c: &mut Canvas, s: &mut dyn Surface, now: f64) {
        let paper = pack(self.paper());
        self.show.render(c, s, &self.scene, paper, now);
    }

    fn add(&mut self, s: Shape, now: f64) -> Result<u32, String> {
        if s.outline().is_none() {
            return Err(format!("bảng vẽ không có #N: dùng {} với toạ độ", s.verb()));
        }
        self.scene.add(s, now)
    }

    /// `@id <shape>` for each shape, for the model and the viewer.
    pub fn describe(&self) -> Vec<String> {
        self.scene.describe()
    }

    /// The parts of the pictures on it, in board units, the lowest first.
    pub fn parts(&self) -> Vec<&crate::pic::Path> {
        self.scene.parts()
    }

    pub fn paper(&self) -> Rgba {
        self.paper.as_deref().and_then(draw::parse_color).unwrap_or(PAPER)
    }

    pub fn len(&self) -> usize {
        self.scene.describe().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The board as a file: the header, then one draw line per shape.
    pub fn to_text(&self) -> String {
        let mut out = String::from(HEADER);
        out.push('\n');
        if let Some(c) = &self.paper {
            out.push_str(&format!("paper {c}\n"));
        }
        for l in self.describe() {
            // "@3 pen ..." -> "pen ..."
            out.push_str(l.split_once(' ').map_or(l.as_str(), |(_, rest)| rest));
            out.push('\n');
        }
        out
    }

    /// A board read back from [`Board::to_text`]. Bad lines are skipped
    /// and counted.
    pub fn from_text(text: &str) -> (Board, usize) {
        let mut b = Board::new();
        let mut bad = 0;
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if b.apply(line).is_err() {
                bad += 1;
            }
        }
        b.dirty = false;
        (b, bad)
    }

    /// Draw the board onto `c` (any size: units are fitted in).
    pub fn render(&self, c: &mut Canvas, s: &mut dyn Surface) {
        let px = pack(self.paper());
        c.px.iter_mut().for_each(|p| *p = px);
        draw::render(c, s, &self.scene, self.clock + draw::FADE_OUT_MS + draw::FADE_IN_MS);
    }
}

fn pack(c: Rgba) -> u32 {
    let to8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    to8(c.a) << 24 | to8(c.r * c.a) << 16 | to8(c.g * c.a) << 8 | to8(c.b * c.a)
}

/// Board units onto a canvas of `w` x `h` pixels, letterboxed.
#[derive(Debug, Clone, Copy)]
pub struct Fit {
    pub k: f64,
    pub ox: f64,
    pub oy: f64,
}

impl Fit {
    pub fn new(w: usize, h: usize) -> Fit {
        let k = (w as f64 / W).min(h as f64 / H);
        Fit {
            k,
            ox: (w as f64 - W * k) / 2.0,
            oy: (h as f64 - H * k) / 2.0,
        }
    }
}

/// A board surface: units to canvas pixels, text from the platform.
pub struct BoardSurface<F: FnMut(&str, f64, bool) -> draw::Mask> {
    pub fit: Fit,
    /// Physical pixels per point on the screen showing it.
    pub scale: f64,
    pub text: F,
}

impl<F: FnMut(&str, f64, bool) -> draw::Mask> Surface for BoardSurface<F> {
    fn map(&self, x: f64, y: f64) -> (f64, f64) {
        (self.fit.ox + x * self.fit.k, self.fit.oy + y * self.fit.k)
    }

    fn zoom(&self) -> f64 {
        self.fit.k
    }

    fn scale(&self) -> f64 {
        self.scale
    }

    fn element(&self, _n: u32) -> Option<(f64, f64, f64, f64)> {
        None
    }

    fn text(&mut self, s: &str, px: f64, bold: bool) -> draw::Mask {
        (self.text)(s, px, bold)
    }
}

/// A safe file name for a board ("Sơ đồ 1" stays, "../x" does not).
pub fn file_name(name: &str) -> Option<String> {
    let n: String = name
        .trim()
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
        .collect();
    let n = n.trim().trim_matches('.').to_string();
    if n.is_empty() || n.chars().count() > 80 {
        return None;
    }
    Some(format!("{n}.yuiboard"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_edits_and_round_trips_through_a_file() {
        let mut b = Board::new();
        assert_eq!(b.apply("pen 100 100 50 0 0 50").unwrap(), "@1");
        assert_eq!(b.apply("marker 100 300 400 0").unwrap(), "@2");
        assert_eq!(b.apply("pin 800 500 \"ý chính\"").unwrap(), "@3");
        assert!(b.apply("box #2").is_err());
        assert!(b.apply("click 1,1").is_err());
        assert_eq!(b.apply("eraser 300 280 0 40").unwrap(), "đã tẩy @2");
        assert_eq!(b.len(), 2);
        let text = b.to_text();
        assert!(text.starts_with(HEADER));
        assert!(text.contains("pen 100 100 50 0 0 50\n"));
        let (back, bad) = Board::from_text(&text);
        assert_eq!(bad, 0);
        assert_eq!(back.to_text(), text);
        assert!(!back.dirty);
    }

    #[test]
    fn a_picture_is_kept_part_by_part() {
        let mut b = Board::new();
        b.apply("paper #FFF8EC").unwrap();
        b.apply("path \"gà/thân\" \"M 100 100 L 300 100 L 300 300 Z\" fill #F6E3C0")
            .unwrap();
        b.apply("path \"gà/mào\" \"M 200 60 L 240 60 L 240 100 Z\" fill #D94A38")
            .unwrap();
        b.apply("path \"cây\" \"M 600 60 L 640 60 L 640 100 Z\" fill #22AA55")
            .unwrap();
        // Drawn again: the same part, in the same place of the pile.
        assert_eq!(
            b.apply("path \"gà/thân\" \"M 100 100 L 320 100 L 300 300 Z\" fill #FFFFFF")
                .unwrap(),
            "@1"
        );
        assert_eq!(b.len(), 3);
        assert!(b.apply("group \"gà\" move 50 0").unwrap().contains("2 phần"));
        assert!(b.describe()[0].contains("M 150 100"));
        assert!(b.apply("group \"vịt\" flip").unwrap_err().contains("gà, cây"));
        // A part drawn before what it is on is joined when that comes.
        b.apply("path \"vịt/chân\" \"M 900 520 L 900 600\" ink #E0A52E 10 on \"vịt/thân\"")
            .unwrap();
        b.apply("path \"vịt/thân\" \"M 800 400 L 1000 400 L 1000 500 L 800 500 Z\" fill #FFFFFF")
            .unwrap();
        let leg = b.describe().into_iter().find(|l| l.contains("chân")).unwrap();
        assert!(leg.contains("M 900 48"), "{leg}");
        b.apply("group \"vịt\" drop").unwrap();
        let text = b.to_text();
        let (back, bad) = Board::from_text(&text);
        assert_eq!((bad, back.to_text()), (0, text));
        b.apply("group \"gà\" drop").unwrap();
        assert_eq!(b.len(), 1);
    }

    #[test]
    fn many_shapes_fit_on_a_board() {
        let mut b = Board::new();
        for i in 0..100 {
            b.apply(&format!("circle {} 100 10", i * 10)).unwrap();
        }
        assert_eq!(b.len(), 100);
    }

    #[test]
    fn renders_on_dark_paper() {
        let mut b = Board::new();
        b.apply("line 0 0 1600 1000 red").unwrap();
        let mut c = Canvas::new(320, 200);
        let mut s = BoardSurface {
            fit: Fit::new(320, 200),
            scale: 1.0,
            text: |_: &str, _: f64, _: bool| draw::Mask::default(),
        };
        b.render(&mut c, &mut s);
        // A corner away from the line is paper; the middle is ink.
        assert_eq!(c.px[200 * 320 - 1 - 300], pack(PAPER));
        assert_ne!(c.px[100 * 320 + 160], pack(PAPER));
    }

    #[test]
    fn file_names_stay_in_their_folder() {
        assert_eq!(file_name("Sơ đồ 1").as_deref(), Some("Sơ đồ 1.yuiboard"));
        assert_eq!(file_name("../x").as_deref(), Some("x.yuiboard"));
        assert!(file_name("  ").is_none());
    }
}
