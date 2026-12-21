//! `yui ask "<request>"` (phase 2): the whole loop.
//!
//! 1. Fast-path: a familiar request becomes commands by rule, no model.
//! 2. Otherwise the decider (small model, one JSON answer) checks clarity,
//!    risk and prompt injection, in parallel with the planner's first turn;
//!    it is waited for before the first action with an effect.
//! 3. The planner streams commands; each line runs the moment it arrives,
//!    through the safety gate, then is verified. After steps that change the
//!    screen the planner stops; Yui reads the screen again and asks for the
//!    next turn, until `done` or the turn limit.

use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use yui_brain::gemini::{self, Gemini, Request};
use yui_brain::prompt::{self, Observation};
use yui_core::command::{Command, Line};
use yui_core::fastpath::{self, Route};
use yui_core::gate::{self, Policy};
use yui_core::log::Stage;
use yui_core::stream::{Item, LineStream, StreamGuard, Verdict};
use yui_win::exec::{Session, Step};
use yui_win::focus;
use yui_win::state::{self, Control};

use crate::Args;
use crate::platform::{ask_resume, fail, log, options, pick_target, print_report, run_lines, stdin_lines};

const DEFAULT_TURNS: usize = 8;
/// Turns in a row that may end in an error before Yui gives up.
const MAX_FAILED_TURNS: usize = 3;

fn last_request_path() -> Option<std::path::PathBuf> {
    std::env::var("LOCALAPPDATA")
        .ok()
        .map(|d| std::path::PathBuf::from(d).join("Yui").join("last_request.txt"))
}

fn remember(req: &str) {
    if let Some(p) = last_request_path() {
        let _ = std::fs::create_dir_all(p.parent().unwrap_or(&p));
        let _ = std::fs::write(p, req);
    }
}

/// Slots tried in one turn when every slot is marked busy.
const ALL_BUSY_TRIES: usize = 3;

/// How long a guide step waits for the user to do it.
const GUIDE_WAIT_SECS: u64 = 90;

/// How long a model that answered "busy" is skipped.
const BUSY_SECS: u64 = 2 * 60;

fn busy_path() -> Option<std::path::PathBuf> {
    std::env::var("LOCALAPPDATA")
        .ok()
        .map(|d| std::path::PathBuf::from(d).join("Yui").join("busy_models.txt"))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Busy marks still in force: (skip until, unix secs; model), lines
/// "<until> <model>".
fn busy_marks() -> Vec<(u64, String)> {
    let Some(text) = busy_path().and_then(|p| std::fs::read_to_string(p).ok()) else {
        return Vec::new();
    };
    let now = now_secs();
    text.lines()
        .filter_map(|l| l.split_once(' '))
        .filter_map(|(t, m)| Some((t.parse::<u64>().ok()?, m.trim().to_string())))
        .filter(|(t, _)| *t > now)
        .collect()
}

/// Skip `model` for `secs` (BUSY_SECS for an overload, the quota's own
/// "retry in" when it ran out).
fn mark_busy(model: &str, secs: u64) {
    let Some(p) = busy_path() else { return };
    let mut lines: Vec<String> = busy_marks()
        .into_iter()
        .filter(|(_, m)| m != model)
        .map(|(t, m)| format!("{t} {m}"))
        .collect();
    lines.push(format!("{} {model}", now_secs() + secs));
    let _ = std::fs::create_dir_all(p.parent().unwrap_or(&p));
    let _ = std::fs::write(p, lines.join("\n"));
}

/// Slots marked busy are left out while a free one remains; with none
/// free, all are kept, the one free soonest first.
fn free_first(slots: Vec<String>, marks: &[(u64, String)]) -> Vec<String> {
    let until = |s: &String| marks.iter().find(|(_, b)| b == s).map_or(0, |(t, _)| *t);
    let free: Vec<String> = slots.iter().filter(|s| until(s) == 0).cloned().collect();
    if !free.is_empty() {
        return free;
    }
    // All busy: a few tries at the ones free soonest, not every slot.
    let mut all = slots;
    all.sort_by_key(until);
    all.truncate(ALL_BUSY_TRIES);
    all
}

/// "gemini-3.8-flash#a1b2c3" → "gemini-3.8-flash (khóa a1b2c3)".
fn show(slot: &str) -> String {
    match gemini::split_slot(slot) {
        (m, Some(fp)) => format!("{m} (khóa {fp})"),
        (m, None) => m.to_string(),
    }
}

fn model(var: &str, default: &str) -> String {
    std::env::var(var)
        .ok()
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

pub fn ask(args: &Args) -> ExitCode {
    let Some(req) = args.arg.clone().filter(|r| !r.trim().is_empty()) else {
        return fail("yui ask \"<yêu cầu>\"", 3);
    };
    let mut req = req.trim().to_string();
    let mut route = fastpath::route(&req);
    if route == Some(Route::Repeat) {
        let Some(prev) = last_request_path().and_then(|p| std::fs::read_to_string(p).ok()) else {
            return fail("chưa có yêu cầu nào trước đó để làm lại", 1);
        };
        println!("↻ Làm lại: {prev}");
        req = prev;
        route = fastpath::route(&req);
    } else {
        remember(&req);
    }

    // Open the model connection while the user switches windows.
    let brain = match &route {
        Some(Route::Commands(_)) => None,
        _ => match Gemini::from_env() {
            Ok(g) => {
                let g = Arc::new(g);
                let w = Arc::clone(&g);
                std::thread::spawn(move || w.warm());
                Some(g)
            }
            Err(e) => return fail(e, 1),
        },
    };

    let target = match pick_target(args) {
        Ok(t) => t,
        Err(e) => return fail(e, 1),
    };
    let opts = match options(args) {
        Ok(o) => o,
        Err(e) => return fail(e, 3),
    };
    let mut s = match Session::new(target, opts, log(args)) {
        Ok(s) => s,
        Err(e) => return fail(e, 1),
    };
    let rx = stdin_lines();

    if let Some(Route::Commands(cmds)) = route {
        println!("⚡ Fast-path, không cần model.");
        let lines: Vec<Line> = cmds
            .into_iter()
            .enumerate()
            .map(|(i, command)| Line {
                number: i + 1,
                source: command.to_string(),
                command,
            })
            .collect();
        return run_lines(&mut s, &lines, &rx);
    }
    let Some(brain) = brain else { unreachable!() };
    plan(args, &mut s, &brain, &req, &rx)
}

enum TurnEnd {
    Done(String),
    /// Ran some lines; look again and continue.
    More,
    /// A line failed; the planner gets the error in the history.
    Failed,
    Paused,
    Stopped,
    /// Refused by the decider or the user.
    Refused(String),
    /// The planner wrote nothing to run.
    Empty,
}

fn plan(args: &Args, s: &mut Session, brain: &Arc<Gemini>, req: &str, rx: &mpsc::Receiver<String>) -> ExitCode {
    let planner_model = model("YUI_PLANNER_MODEL", gemini::PLANNER_MODEL);
    // Overloaded or unreachable models are skipped for the next one.
    let mut planners = vec![planner_model.clone()];
    for m in gemini::PLANNER_FALLBACKS {
        if !planners.iter().any(|p| p == m) {
            planners.push(m.to_string());
        }
    }
    // Every (model, key) slot, best model first, each key in turn.
    let marks = busy_marks();
    let mut planners = free_first(brain.slots(&planners), &marks);
    let decider_model = free_first(
        brain.slots(&[model("YUI_DECIDER_MODEL", gemini::DECIDER_MODEL)]),
        &marks,
    )
    .swap_remove(0);

    // The decider runs while the planner starts.
    let (dtx, drx) = mpsc::channel();
    {
        let brain = Arc::clone(brain);
        let input = prompt::decider_input(req, &focus::title(s.target), &s.table_lines());
        let decider_model = decider_model.clone();
        std::thread::spawn(move || {
            let r = Request {
                system: prompt::DECIDER_SYSTEM.into(),
                user: input,
                thinking: Some("minimal".into()),
                json: true,
                max_tokens: 400,
                image: None,
            };
            let out = brain
                .generate(&decider_model, &r)
                .and_then(|(text, t)| prompt::parse_decision(&text).map(|d| (d, t)));
            let _ = dtx.send(out);
        });
    }
    let mut decided = false;

    let mut history: Vec<prompt::Step> = Vec::new();
    let max_turns = args.max_turns.unwrap_or(DEFAULT_TURNS).clamp(1, 30);
    let mut failed_turns = 0;
    let mut note: Option<String> = None;

    if let Err(e) = s.begin() {
        return fail(e, 1);
    }
    println!("🧠 Đang nghĩ ({planner_model})... chạm chuột/phím để tạm dừng, Esc 2 lần để dừng hẳn.");
    let mut turn = 1;
    let code = loop {
        if turn > max_turns {
            break fail(
                format!("■ Hết {max_turns} lượt mà chưa xong. Thử nói rõ hơn hoặc tăng --max-turns."),
                1,
            );
        }
        if turn > 1 {
            // The next turn starts only once the screen shows what the last
            // action did (design 3.4), or after 1.5 s.
            s.wait_screen_after_action(Duration::from_millis(1500));
            // Look again: the window in front now (unless it is the terminal).
            let fg = focus::foreground();
            let r = if !fg.is_null() && !focus::is_terminal(fg) && fg != s.target {
                s.retarget(fg)
            } else {
                s.refresh()
            };
            if let Err(e) = r {
                note = Some(format!("không đọc được cửa sổ: {e}"));
            }
        }
        let shot = s.screenshot(Duration::from_millis(400));
        if turn == 1
            && let Some(e) = &s.eyes_error
        {
            s.log_note(Stage::Model, format!("không chụp được màn hình, chỉ gửi bảng: {e}"));
        }
        let obs = Observation {
            request: req.to_string(),
            window_title: focus::title(s.target),
            exe: focus::exe_name(focus::pid_of(s.target)).unwrap_or_default(),
            image: (s.frame.width, s.frame.height),
            pointer: s.pointer_in_frame(),
            table: s.table_lines(),
            history: history.clone(),
            turn,
            note: note.take(),
            has_image: shot.is_some(),
            shapes: s.shapes(),
            before: args.before.clone(),
        };
        let r = Request {
            system: prompt::PLANNER_SYSTEM.into(),
            user: prompt::observation(&obs),
            thinking: Some("low".into()),
            json: false,
            max_tokens: 2048,
            image: shot,
        };

        let mut s_notes: Vec<String> = Vec::new();
        let mut busy_now: Vec<(String, u64)> = Vec::new();
        let mut stream = LineStream::new();
        let mut guard = StreamGuard::new();
        let mut end: Option<TurnEnd> = None;
        let mut ran = 0usize;
        // Only shapes this turn (a guide step that forgot its wait).
        let mut shown_only = true;
        let mut on_item = |item: Item, s: &mut Session, history: &mut Vec<prompt::Step>| -> bool {
            if end.is_some() {
                return false;
            }
            let (index, source, command) = match item {
                Item::Bad { source, error, .. } => {
                    println!("✗ planner viết sai: {source}  ({error})");
                    history.push(prompt::Step {
                        line: source,
                        result: format!("LỖI CÚ PHÁP: {error}"),
                    });
                    end = Some(TurnEnd::Failed);
                    return false;
                }
                Item::Command { index, source, command } => (index, source, command),
            };
            match guard.check(index, &source) {
                Verdict::Skip => return true,
                Verdict::Diverged(e) => {
                    history.push(prompt::Step {
                        line: source,
                        result: format!("LỖI: {e}"),
                    });
                    end = Some(TurnEnd::Failed);
                    return false;
                }
                Verdict::Run => {}
            }
            guard.ran(&source);
            match &command {
                Command::Say { text } => {
                    println!("💬 Yui: {text}");
                    s.say(text);
                    history.push(prompt::Step {
                        line: source,
                        result: "đã nói".into(),
                    });
                    return true;
                }
                Command::Done { summary } => {
                    end = Some(TurnEnd::Done(summary.clone()));
                    return false;
                }
                Command::WaitUser { hint } => {
                    println!("👉 {hint} (Yui chờ bạn làm bước này, Esc để tắt)");
                    if s.wait_user(hint, Duration::from_secs(GUIDE_WAIT_SECS)) {
                        history.push(prompt::Step {
                            line: source,
                            result: "người dùng đã làm bước này; hình cũ đã xoá, màn hình mới ở dưới".into(),
                        });
                        end = Some(TurnEnd::More);
                    } else {
                        end = Some(TurnEnd::Done("Đã tắt hướng dẫn.".into()));
                    }
                    return false;
                }
                _ => {}
            }
            // The decider is waited for before the first action with an effect.
            if command.has_effect() && !decided {
                decided = true;
                match drx.recv_timeout(Duration::from_secs(4)) {
                    Ok(Ok((d, t))) => {
                        s.log_note(
                            Stage::Model,
                            format!(
                                "decider {decider_model}: {:.0} ms, clarity {:.2} risk {:.2} injection {:.2}: {}",
                                t.total_ms, d.clarity, d.risk, d.injection, d.reason
                            ),
                        );
                        match gate::policy(&d) {
                            Policy::Proceed => {}
                            Policy::Confirm(why) => s.confirm_next(if why.is_empty() { req.to_string() } else { why }),
                            Policy::Clarify(q) => {
                                end = Some(TurnEnd::Refused(format!("Yui cần hỏi lại: {q}")));
                                return false;
                            }
                            Policy::Block(why) => {
                                end = Some(TurnEnd::Refused(format!("Đã chặn: {why}")));
                                return false;
                            }
                        }
                    }
                    Ok(Err(e)) => {
                        // Without the decider, the local rules still apply.
                        s.log_note(Stage::Model, format!("decider lỗi, chỉ dùng luật tại máy: {e}"));
                    }
                    Err(_) => s.log_note(Stage::Model, "decider quá 4 s, chỉ dùng luật tại máy".into()),
                }
            }
            let line = Line {
                number: history.len() + 1,
                source: source.clone(),
                command,
            };
            ran += 1;
            shown_only &= line.command.is_overlay();
            match s.step(&line) {
                Step::Ok(r) => {
                    print_report(&line, &r);
                    let mut result = r.verdict.map(|v| v.text().to_string()).unwrap_or_else(|| "ok".into());
                    if let Some(n) = r.note {
                        result.push_str(&format!(" ({n})"));
                    }
                    history.push(prompt::Step { line: source, result });
                    true
                }
                Step::Paused { redo } => {
                    history.push(prompt::Step {
                        line: source,
                        result: if redo {
                            "bị người dùng ngắt, chưa làm".into()
                        } else {
                            "bị người dùng ngắt giữa chừng".into()
                        },
                    });
                    end = Some(TurnEnd::Paused);
                    false
                }
                Step::Stopped => {
                    end = Some(TurnEnd::Stopped);
                    false
                }
                Step::Failed(e) => {
                    println!("✗ {source}\n  Lỗi: {e}");
                    history.push(prompt::Step {
                        line: source,
                        result: format!("LỖI: {e}"),
                    });
                    end = Some(
                        if e.starts_with("bị chặn")
                            || e.starts_with("bạn không duyệt")
                            || e.starts_with("hết giờ chờ duyệt")
                        {
                            TurnEnd::Refused(e)
                        } else {
                            TurnEnd::Failed
                        },
                    );
                    false
                }
            }
        };

        let streamed = brain.stream_any(
            &planners,
            &r,
            &mut |text| {
                if state::control() == Control::Stopped {
                    return false;
                }
                for item in stream.push(text) {
                    if !on_item(item, s, &mut history) {
                        return false;
                    }
                }
                true
            },
            &mut |m, e, ms| {
                s_notes.push(format!("planner {m} lỗi sau {ms:.0} ms: {e}"));
                if Gemini::worth_another(e) {
                    busy_now.push((m.to_string(), Gemini::quota_wait(e).unwrap_or(BUSY_SECS)));
                }
            },
        );
        for n in s_notes.drain(..) {
            s.log_note(Stage::Model, n);
        }
        // Busy models go last, for this run and the next few minutes.
        for (m, secs) in busy_now.drain(..) {
            mark_busy(&m, secs);
            planners.retain(|p| *p != m);
            planners.push(m);
        }
        // A stream cut by an error leaves a half-written line: drop it.
        if streamed.is_ok()
            && let Some(item) = stream.finish()
        {
            on_item(item, s, &mut history);
        }
        match &streamed {
            Ok((used, t)) => {
                if *used != planners[0] {
                    println!("↪ {} đang bận, đã dùng {}.", show(&planners[0]), show(used));
                    // Stay on the model that answered for later turns.
                    planners.retain(|m| m != used);
                    planners.insert(0, used.clone());
                }
                s.log_note(
                    Stage::Model,
                    format!(
                        "planner {used} lượt {turn}: chữ đầu {:.0} ms, tổng {:.0} ms",
                        t.first_text_ms.unwrap_or(0.0),
                        t.total_ms
                    ),
                )
            }
            Err(e) => {
                s.log_note(Stage::Model, format!("planner lỗi: {e}"));
                if end.is_none() {
                    if let Some(msg) = Gemini::quota_message(e) {
                        break fail(format!("✗ {msg}"), 1);
                    }
                    if !Gemini::worth_another(e) {
                        break fail(format!("✗ Gọi model lỗi: {e}"), 1);
                    }
                    // Every model is busy, or the stream broke: wait a
                    // little and look again (counts as a failed turn).
                    println!("⏳ Model đang bận, thử lại sau 2 giây...");
                    std::thread::sleep(Duration::from_secs(2));
                    note = Some("lượt trước bị ngắt vì model bận; xem lịch sử để biết bước nào đã xong".into());
                    end = Some(TurnEnd::Failed);
                }
            }
        }
        // A turn that only drew shapes is a guide step: wait for the user
        // instead of asking the model again at once.
        if end.is_none() && ran > 0 && shown_only {
            println!("👉 Làm theo hình Yui vừa chỉ (Yui chờ bạn, Esc để tắt)");
            end = Some(
                if s.wait_user("Làm theo hình Yui vừa chỉ", Duration::from_secs(GUIDE_WAIT_SECS)) {
                    history.push(prompt::Step {
                        line: "(chờ người dùng)".into(),
                        result: "người dùng đã làm bước này; hình cũ đã xoá, màn hình mới ở dưới".into(),
                    });
                    TurnEnd::More
                } else {
                    TurnEnd::Done("Đã tắt hướng dẫn.".into())
                },
            );
        }
        let end = end.unwrap_or(if ran == 0 { TurnEnd::Empty } else { TurnEnd::More });
        match end {
            TurnEnd::Done(summary) => {
                println!("✅ {summary}");
                break ExitCode::SUCCESS;
            }
            TurnEnd::More => failed_turns = 0,
            TurnEnd::Failed => {
                failed_turns += 1;
                if failed_turns >= MAX_FAILED_TURNS {
                    break fail(format!("■ {MAX_FAILED_TURNS} lượt liền bị lỗi, Yui dừng lại."), 1);
                }
            }
            TurnEnd::Refused(why) => break fail(format!("■ {why}"), 1),
            TurnEnd::Empty => break fail("■ Model không đưa lệnh nào để làm.", 1),
            TurnEnd::Stopped => {
                break fail("■ Dừng hẳn.", 2);
            }
            TurnEnd::Paused => {
                s.end();
                println!("⏸ Tạm dừng (bạn vừa chạm chuột hoặc phím). Đã nhả hết phím và nút chuột.");
                if !ask_resume(rx) {
                    break fail("■ Đã thoát.", 2);
                }
                println!("Tiếp tục sau 2 giây, đừng chạm chuột...");
                std::thread::sleep(Duration::from_secs(2));
                s.resume();
                if let Err(e) = s.begin() {
                    break fail(e, 1);
                }
                note = Some("người dùng vừa tạm dừng rồi cho tiếp tục; màn hình có thể đã đổi".into());
            }
        }
        turn += 1;
    };
    // Drawings (Guide mode) stay up until Esc or 30 s.
    // Drawings stay up until Esc or 30 s; a caption until it is read.
    if code == ExitCode::SUCCESS && s.on_screen() {
        if !s.shapes().is_empty() {
            println!("🖍 Hình đang hiện trên màn hình. Esc để tắt (tự tắt sau 30 giây).");
        }
        s.linger(Duration::from_secs(30));
    }
    s.end();
    code
}
