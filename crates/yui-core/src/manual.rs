//! The commands as the model is taught them: one line each, how to write
//! it, what it does, an example. The prompt and the answers to a line that
//! was written wrong both come from here, so they never disagree.

pub struct Entry {
    pub verb: &'static str,
    /// How to write it. T is a target: `@"name"`, or `@"name" X,Y`.
    pub form: &'static str,
    pub does: &'static str,
    pub example: &'static str,
}

const fn e(verb: &'static str, form: &'static str, does: &'static str, example: &'static str) -> Entry {
    Entry {
        verb,
        form,
        does,
        example,
    }
}

/// Lines for `act`.
pub const ACT: [Entry; 14] = [
    e(
        "click",
        "click T [right|middle] [double]",
        "click a thing",
        "click @\"nút Lưu\"",
    ),
    e(
        "type",
        "type [T] [add] \"text\"",
        "one line of text. In a field or a cell it takes the place of what is there, and a cell is committed: no click before it, no Enter after it. In a page it goes in at the caret. add: behind what is there. Enter in a chat or a search is its own press",
        "type @\"ô tìm kiếm\" \"mèo con\"",
    ),
    e(
        "fill",
        "fill @\"ô FIRST\" \"a | b\" \"c | d\"",
        "a table from that cell on: one text per row, | between cells; read back cell by cell",
        "fill @\"ô A1\" \"Tên | Giá\" \"Bút | 5000\"",
    ),
    e(
        "set",
        "set T on|off",
        "a switch or a check box: touched only when it is not so yet",
        "set @\"ô chọn In đậm\" on",
    ),
    e("press", "press KEYS", "keys go to the window in front", "press Ctrl+S"),
    e(
        "scroll",
        "scroll [T] N",
        "N notches, minus is down; look again before scrolling more",
        "scroll @\"danh sách tin nhắn\" -3",
    ),
    e(
        "drag",
        "drag T T",
        "hold on the first, let go on the second",
        "drag @\"tệp a.txt\" @\"thư mục Ảnh\"",
    ),
    e(
        "move",
        "move T | move +DX,-DY",
        "pointer only; signed numbers are real screen pixels from where it is",
        "move @\"menu Xem\"",
    ),
    e(
        "open",
        "open \"what\"",
        "an app, a web address or a folder",
        "open \"Chrome\"",
    ),
    e(
        "window",
        "window [\"title or app\"] PLACE",
        "put a window: left right top bottom top-left top-right bottom-left bottom-right center aside other max min restore front",
        "window \"bảng vẽ\" aside",
    ),
    e(
        "wait",
        "wait MS",
        "time already gone since your last act counts",
        "wait 500",
    ),
    e(
        "confirm",
        "confirm \"what you are about to do\"",
        "ask the user first; before anything that cannot be undone",
        "confirm \"xoá 3 tệp\"",
    ),
    e(
        "say",
        "say \"text\"",
        "a short text on the screen",
        "say \"mã là 4821\"",
    ),
    e("done", "done \"summary\"", "end of the work", "done \"đã lưu\""),
];

/// Lines for `draw` and for the board.
pub const DRAW: [Entry; 20] = [
    e(
        "circle",
        "circle T [colour] | circle X,Y,R",
        "ring around a small thing",
        "circle @\"nút Lưu\"",
    ),
    e(
        "box",
        "box T [\"label\"] [colour] | box X1,Y1 X2,Y2 [\"label\"]",
        "frame around a panel, a field, a window",
        "box @\"bảng giá\" \"giá mới\"",
    ),
    e(
        "marker",
        "marker T [colour] | marker X,Y X,Y ...",
        "highlighter exactly over a line, a sentence or words",
        "marker @\"dòng 'Tổng quan'\" yellow",
    ),
    e(
        "underline",
        "underline T [colour]",
        "line under text",
        "underline @\"câu 'Hạn cuối là thứ Sáu'\"",
    ),
    e(
        "arrow",
        "arrow T [\"label\"] | arrow T T | arrow X,Y X,Y",
        "finds its own start and stops at the edge of the thing",
        "arrow @\"nút Lưu\" \"bấm đây\"",
    ),
    e(
        "step",
        "step K T \"label\" | step K X,Y \"label\"",
        "numbered steps",
        "step 1 @\"menu Tệp\" \"Mở Tệp\"",
    ),
    e(
        "point",
        "point T [\"label\"]",
        "Yui's pointer flies there, nothing is clicked",
        "point @\"ô Tên\" \"điền ở đây\"",
    ),
    e(
        "label",
        "label T \"text\" | label X,Y \"text\"",
        "a few words beside a thing",
        "label @\"cột Giá\" \"đã gồm thuế\"",
    ),
    e(
        "card",
        "card T \"text\" | card X,Y \"text\"",
        "a longer explanation, in empty space",
        "card @\"biểu đồ\" \"Doanh thu tăng từ tháng 6\"",
    ),
    e(
        "pin",
        "pin T \"text\" | pin X,Y \"text\"",
        "a small tag tied to a point",
        "pin @\"ô B2\" \"sai số này\"",
    ),
    e(
        "line",
        "line X,Y X,Y [colour]",
        "a straight line",
        "line 100,200 400,200",
    ),
    e(
        "pen",
        "pen X,Y DX DY DX DY ... | pen X,Y X,Y X,Y ...",
        "a hand stroke: steps are lengths, comma pairs are places",
        "pen 300,200 40 0 0 40 -40 0 0 -40",
    ),
    e(
        "eraser",
        "eraser X,Y X,Y ...",
        "erase what the path crosses",
        "eraser 300,200 500,200",
    ),
    e(
        "select",
        "select X,Y X,Y X,Y X,Y ...",
        "a closed loop: picks the drawings inside, then copy or cut",
        "select 100,100 300,100 300,300 100,300",
    ),
    e("copy", "copy", "the selected drawings", "copy"),
    e("cut", "cut", "the selected drawings", "cut"),
    e("paste", "paste X,Y", "top-left corner of the copy", "paste 400,300"),
    e(
        "group",
        "group \"NAME\" move DX DY | scale K | turn DEGREES | flip | front | back | drop",
        "board only: every part of a named thing of a picture",
        "group \"con gà\" scale 1.3",
    ),
    e("erase", "erase @ID", "one drawing", "erase @3"),
    e("clear", "clear", "all drawings", "clear"),
];

/// The table as prompt text: `form | what it does | example`.
pub fn table(of: &[Entry]) -> String {
    of.iter()
        .map(|c| format!("{} | {} | {}\n", c.form, c.does, c.example))
        .collect()
}

/// The line belongs to the other tool: said before anything is looked for.
pub fn wrong_tool(line: &str, draw: bool) -> Option<String> {
    let verb = line.split_whitespace().next()?.to_lowercase();
    let has = |t: &[Entry]| t.iter().any(|c| c.verb == verb);
    let (mine, other) = if draw {
        (has(&DRAW), has(&ACT))
    } else {
        (has(&ACT), has(&DRAW))
    };
    (!mine && other).then(|| right_way(line, draw))
}

/// How a line that was written wrong should look: for the answer to it.
pub fn right_way(line: &str, draw: bool) -> String {
    let verb = line.split_whitespace().next().unwrap_or("").to_lowercase();
    let find = |t: &'static [Entry]| t.iter().find(|c| c.verb == verb);
    let (mine, other) = if draw {
        (&DRAW[..], &ACT[..])
    } else {
        (&ACT[..], &DRAW[..])
    };
    match (find(mine), find(other)) {
        (Some(c), _) => format!("Viết đúng: {}; ví dụ {}", c.form, c.example),
        (None, Some(_)) if draw => format!("\"{verb}\" là thao tác: gọi bằng act, không phải draw"),
        (None, Some(_)) => format!("\"{verb}\" là hình vẽ: gọi bằng draw, không phải act"),
        _ => format!(
            "Lệnh có: {}",
            mine.iter().map(|c| c.verb).collect::<Vec<_>>().join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::parse_line;
    use crate::coords::Rect;
    use crate::ruler::Ruler;
    use crate::work::deed;
    use crate::{anchor, refs, tidy};

    /// Every example the model reads must be a line Yui takes, names in it
    /// resolved the way the hands do.
    #[test]
    fn every_example_is_a_valid_line() {
        let r = Ruler::screen(
            1920,
            1080,
            Rect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            },
        );
        let spot = anchor::Spot {
            rect: (100, 100, 200, 30),
            lines: vec![(100, 100, 200, 30)],
            name: "x".into(),
            how: anchor::How::Name,
            role: 0,
            cell: false,
        };
        for (c, draw) in ACT.iter().map(|c| (c, false)).chain(DRAW.iter().map(|c| (c, true))) {
            let l = tidy::tidy(c.example).unwrap();
            assert_eq!(l, c.example, "an example is already tidy");
            assert!(right_way(c.example, draw).contains(c.form));
            if !draw {
                deed::parse(&l).unwrap_or_else(|e| panic!("{l}: {e}"));
                continue;
            }
            let rs = refs::refs(&l);
            let spots: Vec<_> = (0..rs.len() as i32).map(|i| spot.shifted(i * 600, 0)).collect();
            let out = if rs.is_empty() {
                vec![r.line(&l, draw).unwrap()]
            } else {
                anchor::expand(&l, &rs, &spots, (1920, 1080)).unwrap()
            };
            for o in out {
                parse_line(&o).unwrap_or_else(|e| panic!("{l} -> {o}: {e}"));
            }
        }
        assert!(right_way("circle 1 2", false).contains("draw"));
        assert!(wrong_tool("circle @\"x\"", false).is_some_and(|t| t.contains("draw")));
        assert_eq!(wrong_tool("circle @\"x\"", true), None);
        assert_eq!(wrong_tool("nhay", true), None);
        assert!(right_way("nhay 1", false).contains("click"));
    }

    #[test]
    fn examples_name_the_thing_first() {
        for c in &ACT {
            assert!(!c.example.contains(','), "{}", c.example);
        }
    }
}
