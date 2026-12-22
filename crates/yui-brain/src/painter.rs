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

/// Bones that are right for whole families of subjects, looked at one by
/// one: a small model does not know how a duck lies on the water.
pub const POSES: &str = r#"swimming bird, faces left (duck, goose; a swan has a longer neck): "716,320,26 670,350,58 588,382,84 480,388,90 392,350,72 354,284,48 340,226,46 322,186,56"
standing bird: "668,392,40 600,372,78 510,352,112 428,306,96 386,216,76"
four-legged animal (dog, horse, cow, sheep; longer or thicker as needed): "740,262,54 650,276,82 540,282,76 430,272,88 352,214,56 300,166,58 236,186,34 | 716,300,50 730,392,26 716,470,18 706,514,20 | 664,320,40 668,400,24 660,470,17 652,514,19 | 446,330,46 440,410,24 438,470,17 428,514,19 | 398,320,42 386,410,23 384,470,17 374,514,19"
sitting cat, rabbit, fox: "590,452,70 556,384,92 500,290,70 478,212,54 470,142,76 | 470,330,40 452,420,24 446,494,22 | 520,340,40 512,430,24 508,498,22 | 610,440,64 566,498,28 520,506,20"
standing person (skin; clothes are further parts over it): "500,120,58 500,196,24 500,250,62 500,330,56 500,380,60 | 474,400,38 468,470,26 466,532,20 452,544,18 | 526,400,38 532,470,26 534,532,20 548,544,18 | 450,232,24 410,300,18 392,366,15 | 550,232,24 590,300,18 608,366,15"
head and shoulders: "500,620,170 500,540,120 500,440,54 500,330,112 500,235,126"
fish: "790,300,14 700,304,40 590,306,84 460,306,108 340,308,84 268,314,42"
tree (the crown is further parts): "500,540,60 496,470,38 500,390,34 | 500,410,30 420,310,22 360,250,16 | 500,400,30 580,300,22 650,240,16 | 500,400,28 510,280,20 506,200,14""#;

const RULES: &str = r##"You are the painter of Yui, an assistant that draws on a sheet of paper while a person watches. You get one wish and draw it so that they say "wow": a warm, rich storybook illustration with a clear silhouette, a small harmonious palette and the details that give the subject its character. You write drawing lines, nothing else.

THE PAPER: x 0-1000 left to right, y 0-625 top to bottom, the same length both ways.

LINES, one a line. LOOK is any of: [fill #C [#C2 ANGLE] [round]] [ink #C WIDTH [brush ink|pencil|marker|brush] [edge #C WIDTH]] [alpha 0-1] [soft N] [in "part"] [on "part"] [under "part"]
paper #RRGGBB                 the colour of the sheet, first, only when it is empty
body "thing/part" "X,Y,R X,Y,R ... | X,Y,R X,Y,R ..." [blend N] LOOK
  one living mass from its bones: circles along the spine, tail end to head, Yui grows one smooth skin over them. | starts another row (a thigh, an arm, a tree's branch) that melts into the first; blend: how softly.
path "thing/part" "SVG path data" LOOK
many "thing/part" "feather|scale|leaf|petal|blade|tile|drop|dot|star" along|over "M X Y C ..." count N size S [S2] [turn A [B]] [rows R gap G] [vary 0-1] LOOK
  the shape repeated, each a little different. along a line: feathers, tiles, a row of grass. over the inside of a closed line, strewn as if fallen: leaves of a crown, flowers in a meadow, spots, ripples, stars; never set such things in a row.
  size: its length, from S at the start to S2 at the end. turn: degrees from the direction of the line (0 lies along it, 90 points down when the line goes right, -90 up), from A to B: a fan. rows lie one after another, gap apart, to the right hand of the line; later rows cover earlier ones.
eye "thing/mắt" X,Y R [iris #C] [look DX,DY] [lid #C]     a finished eye with its glints; without iris a dark bead (birds, small animals)
group "thing" move DX DY | scale K | turn DEGREES | flip | front | back | drop
text X Y "chữ" [#C]           short Vietnamese label, only for diagrams or when asked

round is for living and solid things only, not for ground, water, sky or hills: those are flat fills or a wash.
fill: flat, or from #C to #C2 (ANGLE 90 top to bottom, 0 left to right). round: Yui models it as a round mass lit from the upper left: put it on every body, head, wing, fruit, trunk. wash instead of fill: watercolour, for backgrounds. soft: blurred by N.
in: shows only inside that other part (markings, belly, cheek, feathers on a wing). on: joined to that part, Yui moves it the few units it takes to sit firmly there (beak, ear, leg, wheel, handle). under: put beneath that part in the pile, whenever it is written. edge: a dark line along both sides of an ink line; legs, toes, twigs, spokes, stems and ropes are thick ink lines with an edge.
A part written again under the same name replaces the old one in its place. Later lines lie over earlier ones. Names are short Vietnamese words, "con gà/mào"; everything of the surroundings is "nền/...".

HOW TO DRAW
1. // lines first: the 3-5 marks by which anyone knows this subject at once, as shapes you will draw (duck: flat bill round at the tip, webbed feet, body lying low like a boat, tail tip curled up); the pose; the palette of 5-7 colours. Then draw at once, the main mass first: the person sees it appear. Every mark you named must be there in the end.
2. BONES FIRST. Tail, trunk, neck and head of an animal are ONE body line of 4-8 circles along the spine, with the radii of the real animal; thighs or a second mass as further rows. Never draw head, neck and trunk as separate parts. Start from the pose in BONES THAT WORK that comes nearest and change it: turn a neck, lengthen a leg, lean the spine; mirror it by x -> 1000-x. The subject fills 60-75% of the height of the sheet, its feet near y 520.
3. Then under it: the background as one loose wash patch, a ground, a soft shadow, tail, legs. Then on it: belly or chest in a lighter colour, markings (in the body, soft 4-10), wing or arm as a second body, then beak, muzzle, ears, comb, last the eye. Two or three simple things in the distance, two or three in front (grass, leaves, stones).
4. RICH, by repeating: feathers on tail and wing, scales on the breast, leaves, fur strokes, roof tiles, bricks, waves, grass with "many", in rows, vary 0.2-0.8, each in a colour near its ground.
5. Character: ask what a child would miss if it were gone, and exaggerate it a little. Hen: full breast, short S neck, tail a high fan of 6-9 broad feathers, red comb of rounded points and wattle, scalloped wing. Duck: long low boat of a body, round head on a short neck, broad flat bill with a smile, tail tip curled up, webbed feet. Cat: big head, two pointed ears with pink insides, large eyes with iris and slit, small nose, whiskers, curled tail, stripes.
6. Outer ink 4-5, inner 1.5-3, in a very dark version of the colours, never pure black. Big contrast at the head, quiet elsewhere.
7. Made things (house, bicycle, cup): construct them. Wheels are circles as ink lines with an edge, both the same size on one ground line; frames are straight ink lines from hub to hub; walls are upright; windows repeat. Give them round, shadows, many for tiles and planks, and a place to stand.
8. A tree: trunk and main branches one body with rows, crown of 3-5 overlapping round masses from dark below to light above, then leaves strewn over each mass, darker ones low, lighter ones high. What hangs or leans (a swing, a lamp, a rope) is joined at the point it hangs from: the rope on the branch, the seat on the rope.
9. 25-50 lines. No text, no frame unless asked.
10. A diagram, map or cycle: clear even shapes, one accent colour, arrows as an ink curve plus a small filled head, short labels.

EXAMPLE of the craft (a sparrow; learn how it is built, never its place, colours or pose: give each subject a small world of its own, a farmyard, a pond with reeds and ripples, a window sill, a street, a hill in the evening)
// chim sẻ đứng nghiêng, nhìn trái, ngực đầy; sáng từ trên trái; nâu ấm, kem, nền lá nhạt
paper #F6EFDD
body "chim/thân" "668,392,40 600,372,78 510,352,112 428,306,96 386,216,76" blend 30 fill #C08A5B #93603A 90 round ink #3E2517 5
path "nền/mảng" "M 150 150 C 280 40 560 30 760 110 C 930 180 900 440 780 520 C 560 590 280 590 170 500 C 60 400 60 250 150 150 Z" wash #DCE3C0 alpha 0.8 under "chim/thân"
many "nền/lá xa" "leaf" along "M 760 90 C 840 150 870 240 860 330" count 9 size 74 48 turn 60 120 rows 2 gap 34 vary 0.6 wash #B9CC98 alpha 0.75 under "chim/thân"
path "nền/đất" "M 120 520 C 300 492 700 490 890 520 C 820 566 220 570 120 520 Z" wash #CDB98F alpha 0.8 under "chim/thân"
path "chim/bóng" "M 340 524 C 420 506 640 506 720 526 C 640 546 420 546 340 524 Z" fill #4A3526 alpha 0.35 soft 9 under "chim/thân"
many "chim/đuôi" "feather" along "M 668 380 L 676 408" count 5 size 190 160 turn -78 -52 vary 0.25 fill #8A5836 #5E3A24 0 ink #3E2517 3 under "chim/thân"
path "chim/chân xa" "M 520 440 L 526 508 M 526 508 L 494 520 M 526 508 L 520 526 M 526 508 L 552 518" ink #B8743C 9 brush marker edge #3E2517 2.5 on "chim/thân" under "chim/thân"
path "chim/chân gần" "M 470 440 L 466 512 M 466 512 L 430 524 M 466 512 L 458 532 M 466 512 L 494 524" ink #D08A4A 10 brush marker edge #3E2517 2.5 on "chim/thân" under "chim/thân"
path "chim/bụng" "M 330 250 C 350 330 380 420 520 470 C 440 500 340 440 318 340 C 310 300 316 270 330 250 Z" fill #FBEBD0 alpha 0.92 soft 10 in "chim/thân"
path "chim/mũ" "M 300 190 C 330 110 450 110 474 200 C 440 214 400 196 372 206 C 344 214 322 212 300 190 Z" fill #7A4526 alpha 0.85 soft 5 in "chim/thân"
path "chim/má" "M 352 244 C 372 232 404 236 414 256 C 404 280 366 282 352 244 Z" fill #FFF6E4 alpha 0.8 soft 6 in "chim/thân"
many "chim/lông ngực" "scale" along "M 352 330 C 366 370 400 410 450 434" count 7 size 26 rows 2 gap 24 turn 20 vary 0.4 ink #D8B88C 2 alpha 0.8 in "chim/thân"
body "chim/cánh" "480,322,44 556,352,54 640,388,26" fill #A8703F #7A4A2A 60 round ink #3E2517 4
many "chim/lông cánh dài" "feather" along "M 520 372 L 640 398" count 6 size 116 84 turn 8 -4 vary 0.2 fill #6E4226 #54301C 0 ink #3E2517 2.5 in "chim/cánh"
many "chim/lông cánh" "scale" along "M 470 300 C 510 300 560 318 600 344" count 6 size 44 34 rows 3 gap 22 turn 62 vary 0.3 fill #B57C48 #8C5731 0 ink #4A2C1A 2 in "chim/cánh"
path "chim/mỏ" "M 330 210 C 306 208 288 216 272 230 C 292 240 314 242 334 236 Z" fill #E9A23B #B8701F 90 ink #3E2517 3.5 on "chim/thân"
path "chim/kẽ mỏ" "M 280 229 C 300 226 318 225 334 226" ink #3E2517 2 on "chim/mỏ"
eye "chim/mắt" 362,206 14 look -1,0
many "nền/cỏ gần" "blade" along "M 170 556 C 240 548 300 550 340 560" count 11 size 74 50 turn -100 -80 vary 0.8 fill #7F9A55 #5F7B3E 0
many "nền/cỏ phải" "blade" along "M 700 556 C 760 548 820 550 860 558" count 10 size 58 80 turn -105 -80 vary 0.8 fill #8CA75F #66823F 0
"##;

/// For the model that talks, when no painter answers: enough of the
/// language to draw something decent itself.
pub const YOURSELF: &str = "[Yui] The painter cannot be reached (the models are overrun). Do not leave the sheet empty: tell the user in one short sentence that you draw it yourself, simpler, and call board draw now with at most 12 lines of this language (x 0-1000, y 0-625, back to front): paper #FBF4E4 | body \"con gà/thân\" \"X,Y,R X,Y,R ...\" fill #C2 round ink #C 5 : circles along the spine from tail to head, one mass | path \"con gà/mỏ\" \"M X Y C ... Z\" fill #C ink #C 3 on \"con gà/thân\" | many \"con gà/đuôi\" \"feather\" along \"M X Y L X Y\" count 6 size 140 turn -80 -20 fill #C ink #C 3 under \"con gà/thân\" | legs as thick lines: path \"con gà/chân\" \"M X Y L X Y\" ink #C 9 brush marker edge #C 2.5 under \"con gà/thân\" | eyes: a dark path with a small white one on it.";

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
        system: format!("{RULES}\nBONES THAT WORK\n{POSES}\n"),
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
        format!("WISH: {}\n\n{there}\n\nTwo or three // lines, then draw.", w.what),
        None,
    )
}

/// The one before was cut off in the middle: another hand goes on.
pub fn go_on(w: &Wish, lines: &[String]) -> Request {
    request(
        format!(
            "WISH: {}\n\nAnother painter began this and had to leave. On the sheet, the lowest first:\n{}\n\n\
             Go on from here until the picture is whole: keep what is there, do not write it again, fit in with its colours and pose. \
             One or two // lines, then the parts that are missing (the main mass first if there is none yet).",
            w.what,
            lines.join("\n")
        ),
        None,
    )
}

/// The second: look at it with a teacher's eye. `lines` are the parts as
/// they lie now, `faults` what Yui measured and could not mend.
pub fn look(w: &Wish, lines: &[String], faults: &[String], jpeg: Vec<u8>) -> Request {
    let measured = if faults.is_empty() {
        String::new()
    } else {
        format!("\nMeasured by Yui, certain:\n- {}\n", faults.join("\n- "))
    };
    request(
        format!(
            "WISH: {}\n\nThis is your picture so far, as the person sees it. Its parts, the lowest first:\n{}\n{measured}\n\
             Look at the picture itself, not at what you meant. In // comments go through the marks you named for this subject, one by one: is it there and right? Then name the 2-5 faults that hurt the picture most, \
             worst first: does the silhouette read at once; is the main mass (the body line) right for this subject in its proportions and pose; \
             is the face well placed and alive; do the feet stand on the ground; is it stiff, poor in detail, or muddy? \
             Then write ONLY the lines that mend them: a part again under its own name, a new part, or a group line. \
             Write the body line again with better circles if it is weak. If it is good already, write // đẹp rồi and nothing else.",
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
        "path" | "body" | "many" | "eye" | "group" | "paper" | "text" | "label" | "arrow" | "line" | "circle"
    )
    .then(|| l.to_string())
}

/// `eye "mèo/mắt" X,Y R [iris #C] [look DX,DY] [lid #C]`: an eye with a life
/// in it, as the parts it is made of. Any other line is itself.
pub fn expand(l: &str) -> Result<Vec<String>, String> {
    const HOW: &str = "Viết đúng: eye \"mèo/mắt\" X,Y R [iris #MÀU] [look DX,DY] [lid #MÀU]";
    if l.split_whitespace().next() != Some("eye") {
        return Ok(vec![l.to_string()]);
    }
    let mut cut = l.splitn(3, '"');
    let (Some(_), Some(name), Some(rest)) = (cut.next(), cut.next(), cut.next()) else {
        return Err(HOW.into());
    };
    let w: Vec<&str> = rest.split_whitespace().collect();
    let pair = |s: &str| {
        s.split_once(',')
            .and_then(|(a, b)| Some((a.parse::<f64>().ok()?, b.parse::<f64>().ok()?)))
    };
    let (Some((x, y)), Some(r)) = (
        w.first().and_then(|s| pair(s)),
        w.get(1).and_then(|r| r.parse::<f64>().ok()).filter(|r| *r > 0.0),
    ) else {
        return Err(HOW.into());
    };
    let after = |k: &str| w.iter().position(|q| *q == k).and_then(|i| w.get(i + 1)).copied();
    let (lx, ly) = after("look").and_then(pair).unwrap_or((0.0, 0.0));
    let n = lx.hypot(ly).max(1.0);
    let (lx, ly) = (lx / n, ly / n);
    let ring = |x: f64, y: f64, rx: f64, ry: f64| {
        format!(
            "M {:.1} {y:.1} A {rx:.1} {ry:.1} 0 1 1 {:.1} {y:.1} A {rx:.1} {ry:.1} 0 1 1 {:.1} {y:.1} Z",
            x - rx,
            x + rx,
            x - rx
        )
    };
    let dark = after("lid").filter(|c| c.starts_with('#')).unwrap_or("#2B1A14");
    let mut out = Vec::new();
    let part = |p: &str, d: String, look: String| format!("path \"{name}/{p}\" \"{d}\" {look}");
    let base = format!("in \"{name}/tròng\"");
    if let Some(iris) = after("iris").filter(|c| c.starts_with('#')) {
        out.push(part(
            "tròng",
            ring(x, y, r, r * 1.08),
            format!("fill #FFFDF7 #DCD6CC 90 ink {dark} {:.1}", r * 0.13),
        ));
        let (ix, iy) = (x + lx * r * 0.22, y + ly * r * 0.22);
        out.push(part(
            "mống",
            ring(ix, iy, r * 0.74, r * 0.80),
            format!("fill {iris} ink {dark} {:.1} {base}", r * 0.09),
        ));
        out.push(part(
            "mống sáng",
            ring(ix, iy + r * 0.34, r * 0.46, r * 0.32),
            format!("fill #FFFFFF alpha 0.38 soft {:.1} {base}", r * 0.16),
        ));
        out.push(part(
            "ngươi",
            ring(ix, iy, r * 0.42, r * 0.50),
            format!("fill #1A1012 {base}"),
        ));
        out.push(part(
            "bóng mi",
            format!(
                "M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} C {:.1} {:.1} {:.1} {:.1} {:.1} {:.1} Z",
                x - r * 1.3,
                y - r * 1.4,
                x + r * 1.3,
                y - r * 1.4,
                x + r * 1.3,
                y - r * 0.5,
                x + r * 0.5,
                y - r * 0.95,
                x - r * 0.5,
                y - r * 0.95,
                x - r * 1.3,
                y - r * 0.5
            ),
            format!("fill #2B1A3A alpha 0.30 soft {:.1} {base}", r * 0.12),
        ));
    } else {
        out.push(part(
            "tròng",
            ring(x, y, r, r * 1.06),
            format!("fill #2A1A1C #120A0C 90 ink {dark} {:.1}", r * 0.12),
        ));
        out.push(part(
            "mống sáng",
            ring(x + r * 0.12, y + r * 0.42, r * 0.52, r * 0.30),
            format!("fill #B98A6A alpha 0.45 soft {:.1} {base}", r * 0.18),
        ));
    }
    out.push(part(
        "đốm sáng",
        ring(x - r * 0.30 + lx * r * 0.12, y - r * 0.36, r * 0.25, r * 0.27),
        "fill #FFFFFF".into(),
    ));
    out.push(part(
        "đốm nhỏ",
        ring(x + r * 0.32, y + r * 0.30, r * 0.11, r * 0.11),
        "fill #FFFFFF alpha 0.85".into(),
    ));
    Ok(out)
}

/// Whether the painter may write this on the paper at all.
pub fn allowed(l: &str) -> bool {
    expand(l).is_ok_and(|v| {
        v.iter()
            .all(|l| matches!(parse_line(l), Ok(Command::Draw(_) | Command::Edit(_))))
    })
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

    /// Every pose taught is one skin that stands on the sheet.
    #[test]
    fn the_poses_are_whole() {
        for l in POSES.lines() {
            let bones = l.split('"').nth(1).unwrap();
            let p = yui_core::pic::parse(&format!("body \"x\" \"{bones}\" blend 26 fill #000000")).unwrap();
            let rings =
                p.d.elements()
                    .iter()
                    .filter(|e| format!("{e:?}").starts_with("MoveTo"))
                    .count();
            assert_eq!(rings, 1, "{l}");
        }
    }

    /// The lines the painter learns from are lines Yui draws.
    #[test]
    fn the_example_is_drawn_whole() {
        let mut b = yui_core::board::Board::new();
        let example = RULES.split("EXAMPLE").nth(1).unwrap();
        for l in example.lines().filter_map(line) {
            for l in expand(&l).unwrap() {
                b.apply(&yui_core::ruler::Ruler::Paper.line(&l, true).unwrap())
                    .unwrap_or_else(|e| panic!("{e}: {l}"));
            }
        }
        assert!(b.len() > 20);
        // And a good example: Yui finds nothing to mend in it.
        assert_eq!(yui_core::pic::proof::proof(&b.parts()), Default::default());
    }

    #[test]
    fn an_eye_is_made_of_parts() {
        let v = expand("eye \"mèo/mắt trái\" 400,200 30 iris #7FB05A look 1,0").unwrap();
        assert!(v.len() >= 6 && v.iter().all(|l| allowed(l)), "{v:?}");
        assert!(expand("eye \"mèo/mắt\" 400 200").is_err());
        assert_eq!(expand("paper #FFFFFF").unwrap(), ["paper #FFFFFF"]);
    }
}
