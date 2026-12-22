//! The painter at work ([`crate::painter`]): asked in the background, so the
//! hands stay free. While it thinks a small model sketches the pose, so the
//! sheet is never empty for long. When the strong model does not answer the
//! next one is asked as well, and whoever begins first draws.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use yui_core::board::{self, Board};
use yui_core::command::{Command, parse_line};
use yui_core::draw::Shape;
use yui_core::pic::proof::proof;
use yui_core::ruler::Ruler;
use yui_core::tidy;

use crate::gemini::{self, Gemini, Request};
use crate::painter::{self, Pen, Wish};

/// The best eye first, and what still draws when that is overrun.
const LADDER: [&str; 4] = [
    "gemini-3.8-flash",
    "gemini-3.5-flash",
    "gemini-3.5-flash-lite",
    "gemini-3.1-flash-lite",
];
const SKETCHERS: [&str; 2] = ["gemini-3.5-flash-lite", "gemini-3.1-flash-lite"];
/// Not a sign of life for this long: the next one is asked too.
const SILENT: Duration = Duration::from_secs(20);
/// Alive but still only thinking.
const THINKING: Duration = Duration::from_secs(75);
/// A model that was overrun goes to the end of the ladder this long.
const OVERRUN: Duration = Duration::from_secs(180);
/// Fewer parts than this are not a picture yet.
const LEAST: usize = 7;
/// The name the quick sketch goes by.
pub const SKETCH: &str = "phác";

/// What the painter tells whoever hung up the sheet.
#[derive(Debug, Clone, PartialEq)]
pub enum FromStudio {
    /// A line for the board, in board units.
    Line(String),
    /// For the person: what is going on.
    Status(String),
    /// Over: what was drawn, or why not.
    Done { ok: bool, text: String },
}

/// How a picture of the board is made (text needs the platform's letters).
pub type Look = Box<dyn Fn(&Board) -> Option<Vec<u8>> + Send>;

pub struct Studio {
    stop: Arc<AtomicBool>,
}

impl Studio {
    /// Begin to paint `what`. `there` are the lines on the board already.
    pub fn begin(what: String, there: Vec<String>, look: Look, tx: Sender<FromStudio>) -> Studio {
        let stop = Arc::new(AtomicBool::new(false));
        let mine = Arc::clone(&stop);
        let _ = std::thread::Builder::new().name("yui-painter".into()).spawn(move || {
            let end = match Gemini::waiting(THINKING) {
                Ok(g) => paint(&Arc::new(g), &what, &there, &look, &tx, &mine),
                Err(e) => Err(e),
            };
            let (ok, text) = match end {
                Ok(t) => (true, t),
                Err(e) => (false, e),
            };
            let _ = tx.send(FromStudio::Done { ok, text });
        });
        Studio { stop }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        self.stop();
    }
}

fn overrun() -> &'static Mutex<HashMap<String, Instant>> {
    static M: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// The ladder as it stands now: models that were overrun a moment ago last.
fn ladder() -> Vec<String> {
    let bad = overrun().lock().unwrap_or_else(|p| p.into_inner());
    let tired = |m: &&str| bad.get(*m).is_some_and(|t| t.elapsed() < OVERRUN);
    let (last, first): (Vec<&str>, Vec<&str>) = LADDER.iter().copied().partition(tired);
    first.into_iter().chain(last).map(String::from).collect()
}

enum Msg {
    /// Some sign of life: a thought.
    Alive,
    Text(String),
    End,
    Fail(String),
}

/// Asks the model named; every piece goes to the listener, who says
/// whether to go on.
type Ask = Arc<dyn Fn(&str, &dyn Fn(Msg) -> bool) + Send + Sync>;

/// Who drew, and whether they were cut off before the end.
#[derive(Debug, PartialEq)]
struct Ran {
    model: String,
    cut: bool,
}

fn tired(model: &str) {
    overrun()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(model.to_string(), Instant::now());
}

/// A race that is decided by who begins to draw.
///
/// `ask` starts one model: it sends what comes and returns when it is over.
fn race(
    models: &[String],
    silent: Duration,
    thinking: Duration,
    stop: &AtomicBool,
    ask: Ask,
    on_text: &mut dyn FnMut(&str),
    on_next: &mut dyn FnMut(&str),
) -> Result<Ran, String> {
    let (tx, rx) = mpsc::channel::<(usize, Msg)>();
    // Who may still talk: all, until one has begun.
    let winner = Arc::new(Mutex::new(None::<usize>));
    let over = Arc::new(AtomicBool::new(false));
    let mut next = 0;
    let start = |i: usize| {
        let (tx, ask, model) = (tx.clone(), Arc::clone(&ask), models[i].clone());
        let (winner, over) = (Arc::clone(&winner), Arc::clone(&over));
        let _ = std::thread::Builder::new().name("yui-paint-ask".into()).spawn(move || {
            ask(&model, &|m| {
                let mine = winner.lock().unwrap_or_else(|p| p.into_inner()).is_none_or(|w| w == i);
                mine && !over.load(Ordering::SeqCst) && tx.send((i, m)).is_ok()
            });
        });
    };
    let mut open = 0;
    let mut errors = Vec::new();
    let mut heard = Instant::now();
    let mut alive = false;
    let end = loop {
        if stop.load(Ordering::SeqCst) {
            break Err("dừng theo lời người dùng".to_string());
        }
        let begun = *winner.lock().unwrap_or_else(|p| p.into_inner());
        let wait = if alive { thinking } else { silent };
        if begun.is_none() && next < models.len() && (open == 0 || heard.elapsed() > wait) {
            if next > 0 {
                if !alive {
                    tired(&models[next - 1]);
                }
                on_next(&models[next]);
            }
            start(next);
            (next, open, heard, alive) = (next + 1, open + 1, Instant::now(), false);
        }
        if open == 0 && next >= models.len() {
            break Err(errors.join("; "));
        }
        match rx.recv_timeout(Duration::from_millis(60)) {
            Ok((i, m)) if begun.is_none_or(|w| w == i) => match m {
                Msg::Alive => {
                    alive = true;
                    heard = Instant::now();
                }
                Msg::Text(t) => {
                    winner.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert(i);
                    on_text(&t);
                }
                Msg::End if begun.is_some() => {
                    break Ok(Ran {
                        model: models[i].clone(),
                        cut: false,
                    });
                }
                Msg::End => {
                    open -= 1;
                    errors.push(format!("{}: không trả lời gì", models[i]));
                }
                Msg::Fail(e) => {
                    let full =
                        e.contains("503") || e.contains("429") || e.contains("high demand") || e.contains("timeout");
                    if full || begun.is_some() {
                        tired(&models[i]);
                    }
                    // Cut off in the middle: what is drawn is drawn, and
                    // somebody has to go on.
                    if begun.is_some() {
                        break Ok(Ran {
                            model: models[i].clone(),
                            cut: true,
                        });
                    }
                    open -= 1;
                    errors.push(format!("{}: {}", models[i], e.chars().take(80).collect::<String>()));
                }
            },
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break Err(errors.join("; ")),
        }
    };
    over.store(true, Ordering::SeqCst);
    end
}

/// One model asked over the network; its thoughts are the sign of life.
fn asker(g: &Arc<Gemini>, r: Request) -> Ask {
    let g = Arc::clone(g);
    Arc::new(move |model, say| {
        let slots = g.slots(&[model.to_string()]);
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as usize);
        let mut body = gemini::body(&r);
        body["generationConfig"]["thinkingConfig"]["includeThoughts"] = json!(true);
        let done = g.stream_raw(&slots[n % slots.len()], &body, &mut |v: &Value| {
            let t = gemini::chunk_text(v);
            say(if t.is_empty() { Msg::Alive } else { Msg::Text(t) })
        });
        say(match done {
            Ok(_) => Msg::End,
            Err(e) => Msg::Fail(e),
        });
    })
}

/// Lines of the painter as board lines.
fn units(l: &str) -> Result<Vec<String>, String> {
    painter::expand(l)?
        .iter()
        .map(|l| Ruler::Paper.line(&tidy::tidy(l)?, true))
        .collect()
}

fn paint(
    g: &Arc<Gemini>,
    what: &str,
    there: &[String],
    look: &Look,
    tx: &Sender<FromStudio>,
    stop: &AtomicBool,
) -> Result<String, String> {
    // The painter's own copy of the sheet: to look at and to measure.
    let mut sheet = Board::new();
    for l in there {
        let _ = sheet.apply(l);
    }
    let small = |b: &Board| -> Vec<String> {
        let k = 1000.0 / board::W;
        b.parts().into_iter().map(|p| p.scaled(k).to_string()).collect()
    };
    let wish = Wish {
        what: what.to_string(),
        there: small(&sheet),
    };
    let tell = |s: &str| {
        let _ = tx.send(FromStudio::Status(s.to_string()));
    };
    tell("Đang phác dáng...");
    let pencil = Arc::new(AtomicBool::new(true));
    let laid = Arc::new(AtomicBool::new(false));
    // The pencil goes when the real thing comes, if there was any.
    let rub = || {
        pencil.store(false, Ordering::SeqCst);
        if laid.swap(false, Ordering::SeqCst) {
            let _ = tx.send(FromStudio::Line(format!("group \"{SKETCH}\" drop")));
        }
    };
    if wish.there.is_empty() {
        sketch(g, what, tx.clone(), Arc::clone(&pencil), Arc::clone(&laid));
    }
    let before = sheet.parts().len();
    let mut models = ladder();
    let mut faults: Vec<String> = Vec::new();
    let mut painted = 0;
    // 0: the picture; then one look at it. A cut picture is gone on with
    // first, by whoever is awake.
    let (mut round, mut cuts) = (0, 0);
    while round <= painter::LOOKS {
        let r = if cuts > 0 && round == 0 {
            painter::go_on(&wish, &small(&sheet))
        } else if round == 0 {
            painter::first(&wish)
        } else {
            let Some(jpeg) = look(&sheet) else { break };
            tell("Đang ngắm lại...");
            painter::look(&wish, &small(&sheet), &faults, jpeg)
        };
        let mut pen = Pen::default();
        let mut lay = |lines: Vec<String>| {
            for l in lines {
                let Ok(v) = units(&l) else { continue };
                for l in v {
                    if stop.load(Ordering::SeqCst) || sheet.apply(&l).is_err() {
                        continue;
                    }
                    let real = matches!(parse_line(&l), Ok(Command::Draw(Shape::Path(p))) if p.bones.is_some());
                    if real || painted > 5 {
                        rub();
                    }
                    painted += 1;
                    let _ = tx.send(FromStudio::Line(l));
                }
            }
        };
        let got = race(
            &models,
            SILENT,
            THINKING,
            stop,
            asker(g, r),
            &mut |t| lay(pen.push(t)),
            &mut |m| {
                if round == 0 {
                    let small = m.contains("lite");
                    tell(if small {
                        "Model vẽ giỏi đang quá tải, mình vẽ bằng model nhỏ hơn..."
                    } else {
                        "Model vẽ đang bận, mình thử model khác..."
                    });
                }
            },
        );
        lay(pen.end().into_iter().collect());
        if stop.load(Ordering::SeqCst) {
            return Err("dừng theo lời người dùng".into());
        }
        // Hardly begun counts as cut, whatever the model says.
        let whole = sheet.parts().len() >= before + LEAST;
        match got {
            Ok(r) if round == 0 && (r.cut || !whole) && cuts < 2 => {
                cuts += 1;
                tired(&r.model);
                models = ladder();
                tell("Model vẽ bị ngắt, mình vẽ tiếp bằng model khác...");
                continue;
            }
            // Who began goes on alone; a second look is not worth a wait.
            Ok(r) => models = vec![r.model],
            Err(e) if round == 0 && sheet.parts().len() == before => {
                rub();
                return Err(e);
            }
            Err(_) => {}
        }
        round += 1;
        for _ in 0..3 {
            let p = proof(&sheet.parts());
            faults = p.faults;
            if p.mend.is_empty() {
                break;
            }
            for l in p.mend {
                if sheet.apply(&l).is_ok() {
                    let _ = tx.send(FromStudio::Line(l));
                }
            }
        }
    }
    let mut names: Vec<String> = sheet
        .parts()
        .iter()
        .skip(before.min(sheet.parts().len().saturating_sub(1)))
        .filter_map(|p| p.name.split('/').next().map(str::to_string))
        .collect();
    names.dedup();
    names.sort();
    names.dedup();
    Ok(format!("đã vẽ {painted} nét; các nhóm trên giấy: {}", names.join(", ")))
}

/// The pose in pencil, from a small quick model, gone if it comes too late.
/// `wanted` until the painter draws; `laid` while some of it is on the sheet.
fn sketch(g: &Arc<Gemini>, what: &str, tx: Sender<FromStudio>, wanted: Arc<AtomicBool>, laid: Arc<AtomicBool>) {
    let g = Arc::clone(g);
    let r = Request {
        system: format!(
            "You place the main mass of a picture on a sheet, x 0-1000, y 0-625. Answer with ONE line only: body \"x\" \"X,Y,R X,Y,R ...\" fill #000000 : circles along the spine or axis of the subject. Take the nearest of these poses and fit it to the subject; a house or a thing: its big masses.\n{}",
            painter::POSES
        ),
        user: format!("Subject: {what}"),
        thinking: Some("minimal".into()),
        json: false,
        max_tokens: 400,
        image: None,
    };
    let _ = std::thread::Builder::new().name("yui-sketch".into()).spawn(move || {
        // Two small models, one after the other: it is only a sketch.
        let lines = SKETCHERS.iter().find_map(|m| {
            let slots = g.slots(&[m.to_string()]);
            let (text, _) = g.generate(&slots[0], &r).ok()?;
            Some(pencilled(&text)).filter(|l| !l.is_empty())
        });
        for l in lines.unwrap_or_default() {
            if !wanted.load(Ordering::SeqCst) {
                break;
            }
            laid.store(true, Ordering::SeqCst);
            if tx.send(FromStudio::Line(l)).is_err() {
                return;
            }
        }
        // It may have been called off between two lines.
        if !wanted.load(Ordering::SeqCst) && laid.swap(false, Ordering::SeqCst) {
            let _ = tx.send(FromStudio::Line(format!("group \"{SKETCH}\" drop")));
        }
    });
}

/// The circles and the spine of the first body in an answer, as light
/// pencil lines in board units.
fn pencilled(text: &str) -> Vec<String> {
    let Some(p) = text
        .lines()
        .find_map(|l| yui_core::pic::parse(l.trim().trim_matches('`')).ok())
    else {
        return Vec::new();
    };
    let Some(b) = p.scaled(board::W / 1000.0).bones else {
        return Vec::new();
    };
    let s = b.sketch();
    let look = "ink #8C86A6 3 brush pencil alpha 0.6";
    let mut out: Vec<String> = s
        .spine
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let d: Vec<String> = l.iter().map(|p| format!("{:.0} {:.0}", p.0, p.1)).collect();
            format!("path \"{SKETCH}/trục {i}\" \"M {}\" {look}", d.join(" L "))
        })
        .collect();
    for (i, (x, y, r)) in s.joints.iter().enumerate() {
        out.push(format!(
            "path \"{SKETCH}/khối {i}\" \"M {:.0} {y:.0} A {r:.0} {r:.0} 0 1 1 {:.0} {y:.0} A {r:.0} {r:.0} 0 1 1 {:.0} {y:.0} Z\" {look}",
            x - r,
            x + r,
            x - r
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    type Script = Vec<(&'static str, Vec<(u64, Msg)>)>;

    /// Models that answer as they are told to, in milliseconds.
    fn run(script: Script, stop_at: Option<u64>) -> (Result<Ran, String>, String, Vec<String>) {
        let models: Vec<String> = script.iter().map(|s| s.0.to_string()).collect();
        let script = Mutex::new(
            script
                .into_iter()
                .map(|(n, v)| (n.to_string(), v))
                .collect::<HashMap<_, _>>(),
        );
        let ask = Arc::new(move |m: &str, say: &dyn Fn(Msg) -> bool| {
            let v = script.lock().unwrap().remove(m).unwrap_or_default();
            for (ms, msg) in v {
                std::thread::sleep(Duration::from_millis(ms));
                if !say(msg) {
                    return;
                }
            }
        });
        let stop = Arc::new(AtomicBool::new(false));
        if let Some(ms) = stop_at {
            let s = Arc::clone(&stop);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                s.store(true, Ordering::SeqCst);
            });
        }
        let (mut text, mut asked) = (String::new(), Vec::new());
        let r = race(
            &models,
            Duration::from_millis(200),
            Duration::from_millis(900),
            &stop,
            ask,
            &mut |t| text.push_str(t),
            &mut |m| asked.push(m.to_string()),
        );
        (r, text, asked)
    }

    fn ran(r: &Result<Ran, String>) -> &str {
        r.as_ref().map_or("", |r| r.model.as_str())
    }

    fn t(s: &str) -> Msg {
        Msg::Text(s.into())
    }

    #[test]
    fn a_model_that_is_overrun_or_silent_is_not_waited_for() {
        // Refused at once: the next at once.
        let (r, text, _) = run(
            vec![
                ("a1", vec![(5, Msg::Fail("HTTP 503".into()))]),
                ("b1", vec![(20, t("x")), (5, Msg::End)]),
            ],
            None,
        );
        assert_eq!((ran(&r), text.as_str()), ("b1", "x"));
        // Nothing at all: the next is asked too, and the late one is not
        // mixed into its picture.
        let (r, text, asked) = run(
            vec![
                ("a2", vec![(320, t("LATE")), (5, Msg::End)]),
                ("b2", vec![(20, t("x")), (200, t("y")), (5, Msg::End)]),
            ],
            None,
        );
        assert_eq!((ran(&r), text.as_str(), asked), ("b2", "xy", vec!["b2".to_string()]));
    }

    #[test]
    fn a_model_that_thinks_aloud_is_given_time() {
        let (r, text, asked) = run(
            vec![
                ("a3", vec![(100, Msg::Alive), (350, t("good")), (5, Msg::End)]),
                ("b3", vec![(1, t("bad")), (1, Msg::End)]),
            ],
            None,
        );
        assert_eq!((ran(&r), text.as_str(), asked.len()), ("a3", "good", 0));
    }

    #[test]
    fn one_that_is_cut_off_is_known_to_be() {
        let (r, text, _) = run(
            vec![(
                "a6",
                vec![(5, t("half")), (5, Msg::Fail("mất kết nối giữa chừng".into()))],
            )],
            None,
        );
        assert_eq!((r.unwrap().cut, text.as_str()), (true, "half"));
    }

    #[test]
    fn a_stop_ends_it_and_all_failing_says_why() {
        let t0 = Instant::now();
        let (r, _, _) = run(vec![("a4", vec![(2000, t("x"))])], Some(80));
        assert!(r.is_err() && t0.elapsed() < Duration::from_millis(600));
        let (r, _, _) = run(
            vec![
                ("a5", vec![(1, Msg::Fail("503 a".into()))]),
                ("b5", vec![(1, Msg::Fail("429 b".into()))]),
            ],
            None,
        );
        assert!(r.unwrap_err().contains("429"));
    }

    #[test]
    fn a_sketch_is_pencil_only() {
        let v = pencilled("```\nbody \"x\" \"600,370,70 500,350,110 400,250,70\" fill #000000\n```");
        assert_eq!(v.len(), 4);
        let mut b = Board::new();
        for l in &v {
            b.apply(l).unwrap();
        }
        assert!(b.apply(&format!("group \"{SKETCH}\" drop")).unwrap().contains("4 phần"));
        assert!(pencilled("không biết").is_empty());
    }
}
