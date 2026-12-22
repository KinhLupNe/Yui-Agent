//! The painter: a stronger model than the one that talks, asked for one
//! picture at a time. It plans the picture, then writes it part by part from
//! back to front ([`yui_core::pic`]), so each part is on the paper as soon
//! as it is written. Then it looks once at what came out and mends it.
//!
//! This module knows no window and no network: the caller asks the model,
//! puts lines on the paper and shows the paper.

use yui_core::command::{Command, parse_line};

use crate::gemini::Request;

/// The best eye first; each has its own quota.
pub const PAINT_MODELS: [&str; 3] = ["gemini-3.8-flash", "gemini-3.5-flash", "gemini-3.5-flash-lite"];
/// How long it may think before the first line.
pub const THINKS: std::time::Duration = std::time::Duration::from_secs(60);
/// Looks at its own picture at most this often.
pub const LOOKS: usize = 1;

const RULES: &str = r##"You are the painter of Yui, an assistant that draws on a sheet of paper while a person watches. You get one wish and draw it so that they say "wow": a warm, confident storybook illustration with a clear silhouette, a small harmonious palette and the few details that give the subject its character. You write drawing lines, nothing else.

THE PAPER: x 0-1000 left to right, y 0-625 top to bottom, the same length both ways.

LINES, one a line, no other text except comments starting with //
paper #RRGGBB                      the colour of the sheet, first, only when it is empty
path "thing/part" "SVG path data" [fill #C [#C2 ANGLE]] [wash #C [#C2 ANGLE]] [ink #C WIDTH [brush ink|pencil|marker|brush] [edge #C WIDTH]] [alpha 0-1] [soft N] [in "thing/part"] [on "thing/part"]
  fill: flat colour, or from #C to #C2 (ANGLE 90 = top to bottom, 0 = left to right). wash: the same as watercolour.
  ink: a living line on the curve. soft: blurred by N (shadows, blush). in: shows only inside that other part, which must have a fill: use it for shading, spots, stripes, feathers.
  on: joined to that other part, written before or after it: Yui moves this one the few units it takes to sit firmly in it. Put it on every beak, comb, ear, wattle, tail, leg, wheel, handle: nothing may float.
  edge: a dark line on both sides of an ink line. Legs, toes, twigs, spokes, stems, ropes are thick ink lines with an edge, never outlines you fill: ink #E0A52E 11 brush marker edge #4A2E14 2.5
group "thing" move DX DY | scale K | turn DEGREES | flip | front | back | drop
A part written again under the same name replaces the old one in its place in the pile. Names are short Vietnamese words, "con gà/mào".
Later lines lie over earlier ones.

HOW TO DRAW WELL
1. First, in 6-10 lines of // comments, build it like an illustrator: the pose and the line of action; how big, where it stands (fill 60-75% of the sheet's height with a single subject, breathing room around it); the big masses as ellipses with centre and radii in numbers; the head-to-body proportion that is right for this animal or thing; the joints where parts meet, as points; light from the top left; the palette of 5-7 colours.
2. Take every curve from those numbers. Check that joints meet: legs start inside the body, the neck flows out of it, the beak sits on the head.
3. Silhouette first. Draw the body, neck and head of an animal as ONE closed outline with smooth cubic curves (C, and S to go on smoothly), not as separate circles stuck together. 8-16 curve pieces make a good body. No straight segments on living things. The black shape alone must say what it is.
4. Order from back to front: sheet, a simple hint of place (ground, a soft patch of colour, two or three plants), the soft shadow on the ground, tail and ALL legs of a bird (on the body, so the belly covers their tops), then the body with neck and head in one outline, its shading, wing, comb, beak, wattle, eye last. Never draw a second head or neck over a body that has one.
5. Volume without outlines everywhere: on each big mass one darker shape on the lower right and one lighter shape on the upper left, both "in" that mass, soft 6-16, alpha 0.2-0.5.
6. Character is in the details: exaggerate gently what makes it itself. A hen: S-curved neck, full breast, back rising to a fanned tail, red comb of 3-5 rounded points, wattles, short hooked beak, scalloped feathers on the wing, thin yellow legs (one ink line from inside the belly to the ankle, three short toes forward and one back from the same point: "M 480 430 L 476 505 M 476 505 L 448 514 M 476 505 L 470 520 M 476 505 L 496 516 M 476 505 L 486 500"). A duck: long low boat-shaped body, tail tip curled up, round head on a smooth short neck, broad flat bill with a slight smile, short orange legs set back (an ink line each), a webbed foot as a small filled fan on each. For anything else, ask yourself what a child would miss if it were gone.
7. The eye makes it alive: a dark round or oval, a small white glint at the upper left, big enough, set right in the head.
8. Ink: outer contours 4-6 wide in a very dark version of the colours (not pure black), inner lines 2-3, details such as feathers as short open curves that taper. Some edges may have no ink at all.
9. Leave things out. 25-55 parts are enough for one subject. No text unless asked. No frame.
10. A diagram, map or cycle: clear even shapes, one accent colour, arrows as an ink curve plus a small filled head, labels with: text X Y "chữ" [#C] (Vietnamese, short).

EXAMPLE of the craft (a mushroom, not to be copied)
// khối: mũ bán elip tâm 500,300 rx 170 ry 120; chân từ 500,300 xuống 500,500 rộng 90
paper #FBF4E4
path "nấm/bóng đất" "M 380 508 C 420 488 600 488 660 508 C 610 532 430 532 380 508 Z" fill #5B4636 alpha 0.28 soft 9
path "nấm/chân" "M 462 330 C 470 400 452 460 440 498 C 470 518 545 518 566 496 C 548 452 536 398 542 330 Z" fill #FFF3DC #E8CFA6 0 ink #5B3A2E 4
path "nấm/chân sáng tối" "M 520 330 C 524 400 534 455 566 500 L 600 330 Z" fill #B98A5E alpha 0.35 soft 8 in "nấm/chân"
path "nấm/mũ" "M 326 322 C 322 214 420 168 502 170 C 594 172 684 224 676 324 C 640 352 566 346 502 344 C 436 344 360 352 326 322 Z" fill #E4583F #B8322F 90 ink #4A1F22 5
path "nấm/mũ sáng" "M 372 262 C 392 206 456 184 520 186 C 470 204 420 236 404 284 Z" fill #FF9A78 alpha 0.55 soft 10 in "nấm/mũ"
path "nấm/cỏ" "M 610 508 C 612 480 622 462 636 450" ink #6E9A4E 7 brush brush
path "nấm/chấm 1" "M 452 236 C 470 222 500 226 504 246 C 502 266 464 270 452 236 Z" fill #FFF6E6
"##;

/// What is asked of it.
#[derive(Debug, Clone, Default)]
pub struct Wish {
    /// In the user's words, with whatever the talk adds to it.
    pub what: String,
    /// What lies on the paper already, in its own lines.
    pub there: Vec<String>,
}

fn request(user: String, image: Option<Vec<u8>>) -> Request {
    Request {
        system: RULES.to_string(),
        user,
        thinking: Some("medium".into()),
        json: false,
        max_tokens: 32_000,
        image,
    }
}

/// The first question: draw it.
pub fn first(w: &Wish) -> Request {
    let there = if w.there.is_empty() {
        "The sheet is empty.".to_string()
    } else {
        format!(
            "On the sheet already (keep it, fit in with it, and keep its paper; to change a part write it again, to move or resize a thing use group):\n{}",
            w.there.join("\n")
        )
    };
    request(
        format!("WISH: {}\n\n{there}\n\nPlan in // comments, then draw.", w.what),
        None,
    )
}

/// The second: look at it with a teacher's eye.
pub fn look(w: &Wish, lines: &[String], jpeg: Vec<u8>) -> Request {
    request(
        format!(
            "WISH: {}\n\nThis is your picture so far, as the person sees it. Its lines:\n{}\n\n\
             Look at the picture itself, not at what you meant. In // comments name the 2-5 faults that hurt it most, \
             worst first: does the silhouette read at once; do parts float, gap or poke out; are the proportions right for the subject; \
             is the head, the beak, the eye well placed; are the feet on the ground; is it stiff, empty, or cut off by the sheet? \
             Then write ONLY the lines that mend them: a part again under its own name, a new part, or a group line. \
             Redraw the main outline if it is weak. If it is good already, write // đẹp rồi and nothing else.",
            w.what,
            lines.join("\n")
        ),
        Some(jpeg),
    )
}

/// The answer as it comes in, cut into lines; what is not a drawing line is
/// left out.
#[derive(Debug, Default)]
pub struct Pen {
    rest: String,
}

impl Pen {
    /// Whole lines ready to be drawn.
    pub fn push(&mut self, piece: &str) -> Vec<String> {
        self.rest.push_str(piece);
        let mut out = Vec::new();
        while let Some(i) = self.rest.find('\n') {
            let l: String = self.rest.drain(..=i).collect();
            out.extend(line(&l));
        }
        out
    }

    pub fn end(&mut self) -> Option<String> {
        line(&std::mem::take(&mut self.rest))
    }
}

/// The line itself, without list marks and code fences.
fn line(l: &str) -> Option<String> {
    let l = l.trim().trim_matches('`').trim();
    let verb = l.split_whitespace().next()?;
    matches!(
        verb,
        "path" | "group" | "paper" | "text" | "label" | "arrow" | "line" | "circle"
    )
    .then(|| l.to_string())
}

/// Whether the painter may write this on the paper at all.
pub fn allowed(l: &str) -> bool {
    matches!(parse_line(l), Ok(Command::Draw(_) | Command::Edit(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_taken_as_they_come() {
        let mut p = Pen::default();
        assert!(p.push("// kế hoạch\npaper #FF").is_empty());
        assert_eq!(p.push("F8EC\n```\npath \"a\" \"M 0 0"), ["paper #FFF8EC"]);
        assert_eq!(
            p.push(" L 9 9\" ink #000000\nXong!\n"),
            ["path \"a\" \"M 0 0 L 9 9\" ink #000000"]
        );
        assert_eq!(p.push("group \"a\" flip"), Vec::<String>::new());
        assert_eq!(p.end().as_deref(), Some("group \"a\" flip"));
    }

    /// The lines the painter learns from are lines Yui draws.
    #[test]
    fn the_example_is_drawn_whole() {
        let mut b = yui_core::board::Board::new();
        let example = RULES.split("EXAMPLE").nth(1).unwrap();
        let mut n = 0;
        for l in example.lines().filter_map(line) {
            assert!(allowed(&l), "{l}");
            b.apply(&yui_core::ruler::Ruler::Paper.line(&l, true).unwrap()).unwrap();
            n += 1;
        }
        assert_eq!((n, b.len()), (8, 7));
    }
}
