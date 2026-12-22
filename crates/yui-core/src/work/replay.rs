//! The core against the made-up computer: a whole talk that once went wrong,
//! single traps, and thousands of talks nobody thought of.

use std::collections::BTreeMap;

use super::Aim;
use super::deed::{self, Deed};
use super::fake::{App, Event, Focus, Rng};
use super::ledger::{BEFORE_HEARD, End, Ms};
use crate::{aim, typing};

fn say(a: &mut App, t: Ms, s: &str) {
    a.at(t, Event::Say(s.into()));
}

fn call(a: &mut App, t: Ms, id: &str, lines: &str) {
    a.at(t, Event::Call(id.into(), lines.into()));
}

fn end(a: &App, id: &str) -> End {
    let r = a.receipts(id);
    assert_eq!(r.len(), 1, "{id}: {r:?}");
    r[0].end
}

/// The order of things in a talk that went wrong: calls written twice while
/// the first still waited, a cell typed into three times because nobody
/// committed it (100, 100100, 10010100), a choice dropped for having waited
/// too long, a dialog opened at the end, and a stop in the middle.
#[test]
fn the_talk_that_went_wrong_comes_out_right() {
    for lag in [0, 60, 250, 400] {
        let mut a = App::new(7);
        a.lag = lag;
        a.st.up = false;
        say(&mut a, 100, "Mở bảng tính");
        call(&mut a, 400, "1", "open \"Bảng tính\"");
        say(&mut a, 500, "Thu nhỏ bảng tính sang trái");
        call(&mut a, 520, "2", "window \"Bảng tính\" left");
        call(&mut a, 560, "3", "window \"Bảng tính\" left");
        say(&mut a, 700, "Ok, mở một bảng trống đi");
        call(&mut a, 720, "4", "click @\"Bảng trống\"");
        call(&mut a, 900, "5", "click @\"Bảng trống\"");
        say(&mut a, 1000, "Chọn ô B2");
        call(&mut a, 1050, "6", "click @\"ô B2\"");
        say(&mut a, 1300, "B2 cơ mà");
        call(&mut a, 1350, "7", "click @\"ô B2\"");
        call(&mut a, 1400, "8", "click @\"ô B2\"");
        say(&mut a, 6000, "Điền số vào ô đó đi");
        call(&mut a, 6100, "9", "type \"100\"");
        call(&mut a, 9000, "10", "type @\"ô B2\" \"100\"");
        call(&mut a, 12000, "11", "click @\"ô B2\"");
        call(&mut a, 14000, "12", "type \"100\"");
        call(&mut a, 16000, "13", "click @\"ô B2\"\npress Esc\ntype \"100\"");
        call(&mut a, 20000, "14", "press F5\nwait 500\ntype \"B2\"\npress Enter");
        a.at(20_300, Event::Hear("Thôi dừng".into()));
        say(&mut a, 20_900, "Thôi dừng dừng dừng.");
        call(&mut a, 21_000, "15", "press Enter");
        a.run();
        for id in 1..=12 {
            let id = &id.to_string();
            assert_eq!(end(&a, id), End::Reached, "lag {lag}, call {id}: {:?}", a.receipts(id));
        }
        // Nobody can see what Esc did in a cell that is not open.
        assert_eq!(end(&a, "13"), End::Unclear);
        assert_eq!(a.cell("B2"), "100", "lag {lag}: {:?}", a.st.grid);
        assert_eq!(a.st.grid.len(), 1);
        assert_eq!(a.pressed("Bảng trống"), 1);
        assert_eq!(a.pressed("open \"Bảng tính\""), 1);
        assert_eq!(a.pressed("window \"Bảng tính\" left"), 1);
        assert_eq!(end(&a, "14"), End::Failed);
        assert_eq!(end(&a, "15"), End::Dropped);
        assert_eq!(a.pressed("OK"), 0);
    }
}

#[test]
fn an_open_cell_is_not_typed_behind() {
    let mut a = App::new(1);
    a.st.sel = (2, 2);
    a.st.edit = Some(((2, 2), "10".into()));
    say(&mut a, 1, "ghi 100");
    call(&mut a, 2, "a", "type @\"ô B2\" \"100\"");
    a.run();
    assert_eq!((a.cell("B2"), end(&a, "a")), ("100", End::Reached));
    // An open formula takes the address of a clicked cell.
    a.st.edit = Some(((3, 3), "=1+".into()));
    a.st.sel = (3, 3);
    let t = a.now + 10;
    say(&mut a, t, "ghi vào D4");
    call(&mut a, t + 400, "b", "type @\"ô D4\" \"7\"");
    a.run();
    assert_eq!((a.cell("D4"), end(&a, "b")), ("7", End::Reached));
}

#[test]
fn a_table_is_filled_and_only_wrong_cells_are_written_again() {
    let mut a = App::new(2);
    let lines = "fill @\"ô A1\" \"Tên | Giá\" \"Bút | 5000\" \"Vở | 12000\"";
    say(&mut a, 1, "lập bảng");
    call(&mut a, 2, "a", lines);
    a.run();
    assert_eq!(end(&a, "a"), End::Reached);
    assert_eq!((a.cell("A3"), a.cell("B3")), ("Vở", "12000"));
    a.st.grid.insert((2, 2), "sai".into());
    let (t, n) = (a.now + 10, a.did.len());
    say(&mut a, t, "sửa bảng cho đúng");
    call(&mut a, t + 400, "b", lines);
    a.run();
    assert_eq!((a.cell("B2"), end(&a, "b")), ("5000", End::Reached));
    let keys = a.did[n..].iter().filter(|d| d.starts_with("key")).count();
    assert_eq!(keys, 4, "{:?}", &a.did[n..]);
}

/// An app that names its cells but never says which one is chosen.
#[test]
fn a_table_is_filled_without_knowing_where_the_cursor_is() {
    let mut a = App::new(12);
    a.tells_choice = false;
    say(&mut a, 1, "lập bảng");
    call(&mut a, 400, "a", "fill @\"ô B2\" \"1 | 2 | 3\" \"4 | | 6\"");
    a.run();
    assert_eq!(end(&a, "a"), End::Reached);
    let row = |r: i32| ["B", "C", "D"].map(|c| a.cell(&format!("{c}{r}")).to_string());
    assert_eq!(
        (row(2), row(3)),
        (["1", "2", "3"].map(String::from), ["4", "", "6"].map(String::from))
    );
    // One click a row, and one after the empty cell.
    assert_eq!(
        a.did.iter().filter(|d| d.starts_with("click")).count(),
        3,
        "{:?}",
        a.did
    );
}

#[test]
fn doing_it_again_changes_nothing() {
    let mut a = App::new(3);
    for (i, l) in ["set @\"Đậm\" on", "type @\"Tên\" \"Mai\"", "type @\"ô C3\" \"9\""]
        .iter()
        .enumerate()
    {
        for again in 0..3 {
            let t = a.now + 10;
            say(&mut a, t, "làm cho tôi việc này");
            call(&mut a, t + 400, &format!("{i}{again}"), l);
            a.run();
            assert_eq!(end(&a, &format!("{i}{again}")), End::Reached);
        }
    }
    assert!(a.st.on);
    assert_eq!((a.st.field.as_str(), a.cell("C3")), ("Mai", "9"));
}

#[test]
fn cut_off_typing_goes_on_where_it_ended() {
    let mut a = App::new(4);
    a.st.focus = Focus::Page;
    say(&mut a, 1, "viết một câu");
    call(&mut a, 2, "a", "type \"một hai ba bốn năm\"");
    a.at(60, Event::Key);
    call(&mut a, 3000, "b", "type \"một hai ba bốn năm\"");
    a.run();
    assert!(a.receipts("a")[0].text.contains("đã gõ"), "{:?}", a.receipts("a"));
    assert_eq!((end(&a, "a"), end(&a, "b")), (End::Failed, End::Reached));
    assert_eq!(a.st.page, "một hai ba bốn năm");
}

#[test]
fn the_mouse_does_not_end_typing_nor_keys_a_click() {
    let mut a = App::new(5);
    a.st.focus = Focus::Page;
    say(&mut a, 1, "viết một câu");
    call(&mut a, 2, "a", "type \"một hai ba bốn năm\"");
    a.at(40, Event::Mouse);
    call(&mut a, 3000, "b", "click @\"Tiếp\"");
    a.at(3050, Event::Key);
    call(&mut a, 6000, "c", "click @\"Tiếp\"");
    a.at(6050, Event::Mouse);
    a.run();
    assert_eq!((end(&a, "a"), end(&a, "b")), (End::Reached, End::Reached));
    let r = a.receipts("c")[0];
    assert!(r.end == End::Failed && r.text.contains("chưa chạm gì"), "{r:?}");
    assert_eq!(a.pressed("Tiếp"), 1);
}

#[test]
fn text_never_goes_to_a_window_that_came_in_between() {
    let mut a = App::new(6);
    a.st.focus = Focus::Page;
    say(&mut a, 1, "viết một câu");
    call(&mut a, 2, "a", "type \"một hai ba bốn năm\"");
    a.at(50, Event::Cover(true));
    a.run();
    let r = a.receipts("a")[0];
    assert!(r.end == End::Failed && r.text.contains("đã gõ"), "{r:?}");
}

#[test]
fn text_for_a_window_that_says_nothing_stays_in_it() {
    let mut a = App::new(6);
    a.st.focus = Focus::Page;
    a.st.covered = true;
    say(&mut a, 1, "viết một câu");
    call(&mut a, 2, "a", "type \"một hai ba bốn năm\"");
    a.at(50, Event::Cover(false));
    a.run();
    let r = a.receipts("a")[0];
    assert!(r.end == End::Failed && r.text.contains("đã gõ"), "{r:?}");
    assert_eq!(a.st.page, "");
}

#[test]
fn a_thing_that_moves_is_pressed_where_it_went() {
    // At every moment of the way: while it is looked for, looked at again,
    // and while the hand is flying.
    for at in (403..520).step_by(3) {
        let mut a = App::new(11);
        say(&mut a, 1, "sang trang");
        call(&mut a, 400, "a", "click @\"Tiếp\"");
        a.at(at, Event::Shift(45));
        a.run();
        assert_eq!((end(&a, "a"), a.pressed("Tiếp")), (End::Reached, 1), "moved at {at}");
        assert_eq!(a.did, ["click Tiếp"]);
    }
}

/// Both windows have a "Tiếp". Going there is the user's own business; the
/// order was for the window they left.
#[test]
fn an_order_does_not_follow_the_user_to_another_window() {
    for at in (380..520).step_by(4) {
        let mut a = App::new(13);
        say(&mut a, 1, "sang trang");
        call(&mut a, 370, "a", "click @\"Tiếp\"");
        a.at(at, Event::Switch(true));
        a.run();
        assert_eq!(a.pressed("Tiếp bên kia"), 0, "switched at {at}");
        let r = a.receipts("a")[0];
        assert!(
            a.pressed("Tiếp") == 1 || r.text.contains("không phải do Yui") || r.text.contains("chưa chạm gì"),
            "{r:?}"
        );
    }
}

/// A window Yui opened itself is where the work goes on.
#[test]
fn an_order_follows_what_it_opened() {
    let mut a = App::new(14);
    a.st.buttons.push("Mở cửa sổ".into());
    say(&mut a, 1, "mở rồi sang trang");
    call(&mut a, 400, "a", "click @\"Mở cửa sổ\"\nclick @\"Tiếp\"");
    a.run();
    assert_eq!(
        (a.pressed("Tiếp bên kia"), a.pressed("Tiếp")),
        (1, 0),
        "{:?}",
        a.receipts("a")
    );
}

/// It came up by itself while the order waited: nothing is typed into it.
#[test]
fn nothing_is_typed_into_a_window_that_came_up_while_waiting() {
    let mut a = App::new(17);
    a.st.focus = Focus::Page;
    say(&mut a, 1, "sang trang rồi viết");
    call(&mut a, 400, "a", "click @\"Tiếp\"");
    call(&mut a, 410, "b", "type \"một hai\"");
    a.at(480, Event::Cover(true));
    a.run();
    assert_ne!(end(&a, "b"), End::Reached);
    assert!(!a.did.iter().any(|d| d.starts_with("key")), "{:?}", a.did);
}

/// Written while an earlier order still worked and opened the window.
#[test]
fn a_waiting_order_goes_where_the_one_before_it_went() {
    let mut a = App::new(15);
    a.st.buttons.push("Mở cửa sổ".into());
    say(&mut a, 1, "mở rồi sang trang");
    call(&mut a, 400, "a", "click @\"Mở cửa sổ\"");
    call(&mut a, 420, "b", "click @\"Tiếp\"");
    a.run();
    assert_eq!(
        (a.pressed("Tiếp bên kia"), a.pressed("Tiếp")),
        (1, 0),
        "{:?}",
        a.receipts("b")
    );
}

/// The user clicks a cell just after Yui put the cursor on the page.
#[test]
fn text_goes_to_the_named_thing_or_nowhere() {
    for at in (400..640).step_by(4) {
        let mut a = App::new(16);
        say(&mut a, 1, "viết vào trang");
        call(&mut a, 390, "a", "type @\"Trang\" \"một hai ba\"");
        a.at(at, Event::Pick(2, 7));
        a.run();
        let cell = a.st.edit.as_ref().map_or(a.cell("B7"), |e| e.1.as_str());
        assert_eq!(cell, "", "picked at {at}: {:?}", a.receipts("a"));
    }
}

#[test]
fn a_press_nobody_confirmed_is_not_repeated() {
    let mut a = App::new(8);
    a.loses = 100;
    say(&mut a, 1, "gửi đi");
    call(&mut a, 2, "a", "click @\"Gửi\"");
    call(&mut a, 5000, "b", "click @\"Gửi\"");
    a.run();
    assert_eq!((end(&a, "a"), end(&a, "b")), (End::Unclear, End::Unclear));
    assert_eq!(a.did.iter().filter(|d| *d == "click Gửi").count(), 1);
}

#[test]
fn what_the_app_does_not_tell_is_never_called_reached() {
    let mut a = App::new(9);
    (a.tells_choice, a.tells_value) = (false, false);
    say(&mut a, 1, "ghi 5 vào B2");
    call(&mut a, 2, "a", "type @\"ô B2\" \"5\"");
    call(&mut a, 3, "b", "click @\"ô C3\"");
    a.run();
    assert_eq!((end(&a, "a"), end(&a, "b")), (End::Unclear, End::Unclear));
    assert_eq!((a.cell("B2"), a.st.sel), ("5", (3, 3)));
}

#[test]
fn a_thing_that_is_gone_is_told_and_nothing_is_pressed() {
    let mut a = App::new(10);
    a.st.buttons = vec!["Tiếp".into()];
    say(&mut a, 1, "bấm gửi");
    call(&mut a, 2, "a", "click @\"Gửi\"");
    // It goes away while the hand is on its way, and its neighbour takes
    // its place.
    a.at(4000, Event::Appear("Bảng trống".into()));
    call(&mut a, 5000, "b", "click @\"Bảng trống\"");
    a.at(5060, Event::Vanish("Bảng trống".into()));
    a.run();
    for id in ["a", "b"] {
        let r = a.receipts(id)[0];
        assert!(r.end == End::Failed && r.text.contains("chưa chạm gì"), "{r:?}");
    }
    assert!(a.did.is_empty(), "{:?}", a.did);
}

/// What was asked, for the check at the end.
struct Asked {
    cells: BTreeMap<String, Vec<String>>,
    /// A piece of text for the page: how many requests asked for it.
    pieces: BTreeMap<String, u32>,
}

impl Asked {
    fn of(plan: &[(Ms, Event)]) -> Asked {
        let mut asked = Asked {
            cells: BTreeMap::new(),
            pieces: BTreeMap::new(),
        };
        // Orders of this request, and of the one before.
        let (mut fresh, mut before): (Vec<&str>, Vec<&str>) = Default::default();
        let mut said = 0;
        for (t, e) in plan {
            let lines = match e {
                Event::Say(s) => {
                    if !s.starts_with('ừ') && !s.contains("dừng") {
                        before = std::mem::take(&mut fresh);
                        said = *t;
                    }
                    continue;
                }
                Event::Call(_, lines) => lines.as_str(),
                _ => continue,
            };
            // Written before the sentence was heard: a twin of the old one.
            let late = *t < said + BEFORE_HEARD && before.contains(&lines);
            let twin = late || fresh.contains(&lines);
            if !late {
                fresh.push(lines);
            }
            for l in lines.lines() {
                match deed::parse(l).unwrap() {
                    Deed::Write { text, .. } | Deed::TypeHere { text } if text.contains('«') => {
                        *asked.pieces.entry(text).or_default() += u32::from(!twin);
                    }
                    Deed::Write {
                        what: Aim::Name { name, .. },
                        text,
                        ..
                    } => asked.cells.entry(name.replace("ô ", "")).or_default().push(text),
                    Deed::Fill { rows, .. } => {
                        for (i, r) in rows.iter().enumerate() {
                            for (j, c) in r.iter().enumerate() {
                                let n = aim::cell_name(1 + j as i32, 1 + i as i32);
                                asked.cells.entry(n).or_default().push(c.clone());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        asked
    }
}

/// One made-up talk.
fn random_talk(seed: u64) {
    let mut g = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1);
    let mut a = App::new(seed);
    a.lag = [0, 0, 50, 150, 400, 900][g.below(6) as usize];
    a.tells_choice = !g.chance(20);
    a.tells_value = !g.chance(15);
    a.loses = if g.chance(25) { 10 } else { 0 };
    let mut t: Ms = 10;
    let mut id = 0;
    let mut old: Vec<String> = Vec::new();
    say(&mut a, 5, "làm việc này cho tôi");
    for _ in 0..g.below(18) + 4 {
        t += [1, 3, 20, 90, 400, 1500, 4000][g.below(7) as usize];
        match g.below(100) {
            0..=54 => {
                let again = !old.is_empty() && g.chance(30);
                let lines = if again {
                    old[g.below(old.len() as u64) as usize].clone()
                } else {
                    let n = if g.chance(20) { 2 } else { 1 };
                    (0..n).map(|_| random_line(&mut g)).collect::<Vec<_>>().join("\n")
                };
                id += 1;
                call(&mut a, t, &format!("c{id}"), &lines);
                // The same call written again at once.
                if g.chance(20) {
                    id += 1;
                    call(&mut a, t + g.below(300), &format!("c{id}"), &lines);
                }
                old.push(lines);
            }
            55..=62 => {
                say(&mut a, t, "làm thêm một việc nữa");
            }
            63..=67 => {
                say(&mut a, t, "không phải, ý tôi là khác cơ");
            }
            68..=72 => {
                a.at(t, Event::Hear("thôi dừng".into()));
                t += g.below(600);
                say(&mut a, t, "thôi dừng lại đi");
                if g.chance(70) {
                    t += g.below(900);
                    say(&mut a, t, "mở cái khác xem nào");
                }
            }
            73..=76 => say(&mut a, t, "ừ đúng rồi"),
            77..=80 => a.at(t, Event::Mouse),
            81..=84 => a.at(t, Event::Key),
            85..=87 => a.at(t, Event::Pick(1 + g.below(5) as i32, 1 + g.below(9) as i32)),
            88..=90 => a.at(t, Event::Vanish(["Tiếp", "Gửi"][g.below(2) as usize].into())),
            91..=93 => a.at(t, Event::Appear(["Tiếp", "Gửi", "Mới"][g.below(3) as usize].into())),
            94..=95 => a.at(t, Event::Shift(g.below(60) as i32)),
            96..=97 => {
                let user = g.chance(60);
                let go = |on| if user { Event::Switch(on) } else { Event::Cover(on) };
                a.at(t, go(true));
                t += g.below(800);
                a.at(t, go(false));
            }
            _ if id > 0 => a.at(t, Event::Forget(format!("c{}", 1 + g.below(id)))),
            _ => {}
        }
    }
    let mut plan: Vec<_> = a.plan.drain(..).collect();
    plan.sort_by_key(|p| p.0);
    let asked = Asked::of(&plan);
    // Before it runs, so that a rule broken on the way can be looked into.
    if std::env::var("YUI_SEED").is_ok() {
        for p in &plan {
            println!("plan {p:?}");
        }
    }
    a.plan = plan.clone().into();
    a.run();

    if std::env::var("YUI_SEED").is_ok() {
        for o in &a.started {
            println!(
                "{} req {}.{} resume {:?}: {:?}",
                o.no, o.request, o.edition, o.resume, o.call.key
            );
        }
        for r in &a.replies {
            println!("{r:?}");
        }
        println!("lag {} page {:?}\n{:?}", a.lag, a.st.page, a.did);
    }

    // Every call is answered, once.
    for c in &a.calls {
        let n = a.replies.iter().filter(|r| r.call == *c).count();
        assert_eq!(n, 1, "{c} was answered {n} times");
    }
    assert_eq!(a.replies.len(), a.calls.len());
    // A cell has what was asked for it, or the beginning of it: never the
    // same thing twice, never something else.
    for ((c, r), v) in &a.st.grid {
        let n = aim::cell_name(*c, *r);
        let good = |t: &String| t.starts_with(v.as_str()) || typing::holds(v, t);
        let piece = asked.pieces.keys().any(good);
        assert!(
            v.is_empty() || piece || asked.cells.get(&n).is_some_and(|a| a.iter().any(good)),
            "{n} has {v:?}; asked {:?}\n{:?}",
            asked.cells.get(&n),
            a.did
        );
    }
    for (p, n) in &asked.pieces {
        let there = a.st.page.matches(p.as_str()).count() as u32;
        assert!(there <= *n, "{p} is there {there} times, asked {n}: {}", a.st.page);
    }
    // One press for every time an order with it ran, at the most.
    for b in ["Tiếp", "Gửi", "OK", "Mới"] {
        let ran: usize = a
            .started
            .iter()
            .map(|o| o.call.key.matches(&format!("click @\"{b}\"")).count())
            .sum();
        let there = a.pressed(b) + a.pressed(&format!("{b} bên kia"));
        assert!(there as usize <= ran, "{b}: {there} presses, {ran} orders");
    }
}

fn random_line(g: &mut Rng) -> String {
    let cell = format!("ô {}{}", ["A", "B", "C"][g.below(3) as usize], 1 + g.below(4));
    match g.below(14) {
        0 | 1 => format!("click @\"{cell}\""),
        2..=4 => format!("type @\"{cell}\" \"{}\"", [100, 7, 2500, 31][g.below(4) as usize]),
        5 => format!("type @\"{cell}\" \"=1+{}\"", g.below(9)),
        6 => "fill @\"ô A1\" \"x | 20\" \"y | 30\"".into(),
        7 => format!("type @\"Trang\" \"«{} một hai ba»\"", g.below(6)),
        8 => format!("type \"«{} bốn năm»\"", g.below(6)),
        9 => format!("type @\"Tên\" \"{}\"", ["Mai", "Lan Anh"][g.below(2) as usize]),
        10 => format!("set @\"Đậm\" {}", ["on", "off"][g.below(2) as usize]),
        11 => "click @\"Tiếp\"".into(),
        12 => "click @\"Gửi\"".into(),
        _ => "click @\"OK\"".into(),
    }
}

#[test]
fn thousands_of_random_talks_break_no_rule() {
    let from: u64 = std::env::var("YUI_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    // One seed to see what happened in it, or a longer run by hand.
    let many = match std::env::var("YUI_TALKS").ok().and_then(|s| s.parse().ok()) {
        Some(n) => n,
        None if std::env::var("YUI_SEED").is_ok() => 1,
        None => 3000,
    };
    let mut bad = Vec::new();
    for seed in from..from + many {
        if std::panic::catch_unwind(|| random_talk(seed)).is_err() {
            bad.push(seed);
            if bad.len() >= 5 {
                break;
            }
        }
    }
    assert!(bad.is_empty(), "seeds that broke a rule: {bad:?}");
}
