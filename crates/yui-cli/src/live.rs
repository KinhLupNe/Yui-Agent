//! `yui live`: the Live mode (design 8), Yui's main way to talk.
//!
//! One realtime session hears the user (mic open, Yui's own voice detector
//! marks each sentence), sees the screen about once a second and works the
//! computer through tools. The model only talks and calls tools; finding
//! the place, clicking, typing, checking, the safety gate and the approval
//! pill stay with Yui on this machine. Yui does not speak aloud: its words
//! come as text (the transcript of its audio), shown in the bar and as a
//! caption on the screen.
//!
//! Threads: the microphone; the hands (one [`Session`] of the executor,
//! which runs one tool at a time); the bar's orders on stdin; and this
//! loop, which owns the socket.
//!
//! For the command bar (`--bar`) it speaks the listener's line protocol
//! (see `listen.rs`) plus:
//!
//! ```text
//! M live | M fallback <why>   which mode (fallback: the bar runs `yui listen`)
//! U <text>                    the user's sentence, final
//! Y <text>                    Yui's words so far in this turn
//! T <text>                    what the hands are doing
//! W 1 | W 0                   Yui is working or not
//! ```
//!
//! and takes on stdin: `on`, `off`, `quit`, `target <hwnd>`, `text <words>`.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command as Proc, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use yui_brain::gemini::Gemini;
use yui_brain::live::{self, Live};
use yui_brain::memory::{self, Kind, Memory};
use yui_brain::painter;
use yui_brain::realtime::{self, AgentEvent, Scheduling, ToolCall};
use yui_brain::studio::{FromStudio, Studio};
use yui_brain::turns_wire::{Talker, Turns};
use yui_core::art::Canvas;
use yui_core::board::{Board, BoardSurface, Fit};
use yui_core::coords::Rect;
use yui_core::frame::{self, Rgb, Ring};
use yui_core::trace::{self, Lane as L};
use yui_core::voice::{self, Transcript, Vad, VadOut};
use yui_core::work::deed;
use yui_core::work::ledger::{BEFORE_HEARD, Call, End, Ms, Receipt, Reply, Said};
use yui_win::exec;
use yui_win::focus::{self, Win};
use yui_win::mic::{self, MicNews};
use yui_win::state;
use yui_win::{layer1, signal};

use crate::Args;
use crate::hands::{FromHands, Job, Shared, hands, not_a_target};
use crate::world::{clock, place};

/// Audio goes up in chunks of 100 ms.
const CHUNK: usize = 1600;
/// Frames: one a second while the user speaks or Yui works, else one
/// every 3 s, and only when the screen changed (design 8.4).
const FRAME_ACTIVE: Duration = Duration::from_millis(1000);
const FRAME_IDLE: Duration = Duration::from_millis(3000);
/// "Busy" (active pace): the user spoke in the last second, a tool ran in
/// the last 4 s, or the planner has work (design 8.4, after Freefall).
const AFTER_SPEECH: Duration = Duration::from_secs(1);
const AFTER_ACT: Duration = Duration::from_secs(4);
/// With nothing changing, the newest frame is sent again this often so
/// the server does not close the session as idle.
const FRAME_KEEPALIVE: Duration = Duration::from_secs(45);
/// Frames sent to the model: long side in pixels, JPEG quality.
const FRAME_LONG: usize = 768;
const FRAME_QUALITY: u8 = 70;
/// In turns the model gets one picture an answer: as sharp as the screen.
const SHARP_LONG: usize = 1920;
/// Close the session after this long with nothing going on (design 8.5).
const IDLE_CLOSE: Duration = Duration::from_secs(180);
/// Connection failures in a row (never once ready) before falling back to
/// the hotkey-and-transcribe mode.
const GIVE_UP: u32 = 3;

/// After the user stops talking: how long their words may still take, when
/// some came already and when none did (a cough, a door).
const WORDS_LATE: Duration = Duration::from_millis(300);
const NO_WORDS: Duration = Duration::from_millis(1200);

/// The receipt of something done waits this long for the picture taken after
/// it, so the model reads both together.
const PICTURE_WAIT: u64 = 700;

/// How long a drawing stays in Live mode.
const DRAW_TTL_MS: f64 = 20_000.0;
/// How long a board result waits for the bar's answer.
const BOARD_WAIT: Duration = Duration::from_millis(2500);
// ---------------------------------------------------------------- output

struct Out {
    bar: bool,
}

impl Out {
    fn line(&self, kind: char, text: &str) {
        let text = text.replace(['\n', '\r'], " ");
        let mut o = std::io::stdout().lock();
        if self.bar {
            let _ = writeln!(o, "{kind} {text}");
        } else {
            let tag = match kind {
                'U' => "🗣",
                'Y' => "💬",
                'T' => "🛠",
                'N' => "ℹ",
                'E' => "✗",
                'M' => "⚙",
                _ => return,
            };
            let _ = writeln!(o, "{tag} {text}");
        }
        let _ = o.flush();
    }

    fn level(&self, b: [f32; 4], speaking: bool) {
        if self.bar {
            let mut o = std::io::stdout().lock();
            let _ = writeln!(
                o,
                "L {:.2} {:.2} {:.2} {:.2} {}",
                b[0], b[1], b[2], b[3], speaking as u8
            );
            let _ = o.flush();
        }
    }
}

// ---------------------------------------------------------------- task

/// Long work handed to the planner (`yui ask`) in the background.
struct Task {
    child: Arc<Mutex<Child>>,
    text: String,
    last: Arc<Mutex<String>>,
    started: Instant,
}

fn start_task(text: &str, target: isize, lines: Sender<String>) -> Result<Task, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = Proc::new(exe);
    cmd.arg("ask").arg(text);
    if target != 0 {
        cmd.arg("--hwnd").arg(target.to_string());
    } else {
        cmd.arg("--delay").arg("0");
    }
    match memory::home() {
        Some(d) => cmd.arg("--log").arg(d.join("yui-log.jsonl")),
        None => cmd.arg("--no-log"),
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| format!("không chạy được việc nền: {e}"))?;
    let last = Arc::new(Mutex::new(String::new()));
    for r in [
        child
            .stdout
            .take()
            .map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
        child
            .stderr
            .take()
            .map(|e| Box::new(e) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let (last, lines) = (Arc::clone(&last), lines.clone());
        std::thread::spawn(move || {
            for l in BufReader::new(r).lines().map_while(Result::ok) {
                let l = l.trim().to_string();
                if !l.is_empty() {
                    *last.lock().unwrap() = l.clone();
                    let _ = lines.send(l);
                }
            }
        });
    }
    Ok(Task {
        child: Arc::new(Mutex::new(child)),
        text: text.to_string(),
        last,
        started: Instant::now(),
    })
}

impl Task {
    fn finished(&self) -> Option<i32> {
        match self.child.lock().unwrap().try_wait() {
            Ok(Some(s)) => Some(s.code().unwrap_or(-1)),
            Ok(None) => None,
            Err(_) => Some(-1),
        }
    }

    fn stop(&self) {
        let pid = self.child.lock().unwrap().id();
        signal::send_stop(pid);
        let child = Arc::clone(&self.child);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            let _ = child.lock().unwrap().kill();
        });
    }
}

// ---------------------------------------------------------------- session

enum Ctl {
    On,
    Off,
    Quit,
    Target(isize),
    Bar(isize),
    Text(String),
    /// Talk in turns (true) or Live (false) from now on.
    Turns(bool),
    /// What is on the drawing board (JSON from the bar).
    BoardState(String),
}

fn controls(bar: bool) -> Receiver<Ctl> {
    let (tx, rx) = mpsc::channel();
    if bar {
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                let line = line.trim();
                let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
                let c = match cmd {
                    "on" => Ctl::On,
                    "off" => Ctl::Off,
                    "quit" => Ctl::Quit,
                    "target" => match rest.trim().parse() {
                        Ok(h) => Ctl::Target(h),
                        Err(_) => continue,
                    },
                    "bar" => match rest.trim().parse() {
                        Ok(h) => Ctl::Bar(h),
                        Err(_) => continue,
                    },
                    "text" if !rest.trim().is_empty() => Ctl::Text(rest.trim().to_string()),
                    "talk" => Ctl::Turns(rest.trim() == "turns"),
                    "boardstate" => Ctl::BoardState(rest.trim().to_string()),
                    _ => continue,
                };
                if tx.send(c).is_err() {
                    return;
                }
            }
            let _ = tx.send(Ctl::Quit);
        });
    } else {
        let _ = tx.send(Ctl::On);
        std::mem::forget(tx);
    }
    rx
}

/// Open a Live session in the background, keys in turn. With a handle it
/// resumes; if that fails it opens a fresh one (the bool says which).
fn connect(keys: Vec<String>, first: usize, handle: Option<String>) -> Receiver<Result<(Live, bool), String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let model = realtime::model();
        let langs = live::languages();
        let mut last = String::from("không có khóa");
        let tries: Vec<Option<&str>> = match &handle {
            Some(h) => vec![Some(h.as_str()), None],
            None => vec![None],
        };
        // If the model refuses the frame resolution setting, go without it.
        let mut media = realtime::media_res();
        for h in tries {
            for i in 0..keys.len() {
                let key = &keys[(first + i) % keys.len()];
                match Live::open(key, &realtime::setup_with(&model, &langs, h, media.as_deref())) {
                    Ok(mut l) => {
                        let t0 = Instant::now();
                        let mut raw = Vec::new();
                        let mut err = None;
                        while !l.ready() && t0.elapsed() < Duration::from_secs(6) {
                            raw.clear();
                            if let Err(e) = l.poll_raw(&mut raw) {
                                err = Some(e);
                                break;
                            }
                            if let Some(AgentEvent::Error(m)) = raw
                                .iter()
                                .flat_map(|r| realtime::parse(r))
                                .find(|e| matches!(e, AgentEvent::Error(_)))
                            {
                                err = Some(m);
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        if l.ready() {
                            let _ = tx.send(Ok((l, h.is_some())));
                            return;
                        }
                        last = err.unwrap_or_else(|| "máy chủ không trả lời cấu hình".into());
                        if media.is_some() && (last.contains("1007") || last.to_lowercase().contains("media")) {
                            media = None;
                        }
                    }
                    Err(e) => last = e,
                }
            }
        }
        let _ = tx.send(Err(last));
    });
    rx
}

struct Conn {
    live: Talker,
}

/// The frame to send: the newest kept one, shrunk to `most` pixels on the
/// long side, as JPEG.
fn frame_jpeg(f: &Rgb, pointer: Option<(f64, f64)>, most: usize) -> Option<Vec<u8>> {
    let long = f.width.max(f.height).max(1);
    let k = (most as f64 / long as f64).min(1.0);
    let mut small = frame::shrink_rgb(f, (f.width as f64 * k) as usize, (f.height as f64 * k) as usize);
    if let Some((x, y)) = pointer {
        hotspot(&mut small, x * k, y * k);
    }
    frame::jpeg(&small, FRAME_QUALITY).ok()
}

/// Yui's pointer in the frame the model sees: a red ring with a white
/// edge around the exact spot, and a dot on it. The real cursor is not in
/// captured frames, so this is the only pointer the model sees.
fn hotspot(img: &mut Rgb, x: f64, y: f64) {
    let (w, h) = (img.width as i64, img.height as i64);
    let mut put = |px: i64, py: i64, c: [u8; 3]| {
        if px >= 0 && py >= 0 && px < w && py < h {
            let i = ((py * w + px) * 3) as usize;
            img.data[i..i + 3].copy_from_slice(&c);
        }
    };
    let (cx, cy) = (x.round() as i64, y.round() as i64);
    for dy in -9i64..=9 {
        for dx in -9i64..=9 {
            let d = ((dx * dx + dy * dy) as f64).sqrt();
            if (6.5..=8.5).contains(&d) {
                put(cx + dx, cy + dy, [255, 255, 255]);
            } else if (5.0..6.5).contains(&d) {
                put(cx + dx, cy + dy, [235, 30, 30]);
            }
        }
    }
    for dy in -1i64..=1 {
        for dx in -1i64..=1 {
            put(cx + dx, cy + dy, [235, 30, 30]);
        }
    }
}

pub fn main(args: &Args) -> ExitCode {
    let bar = args.bar;
    let out = Out { bar };
    let brain = match Gemini::from_env() {
        Ok(g) => Arc::new(g),
        Err(e) => {
            out.line('E', &e);
            return ExitCode::from(1);
        }
    };
    if let Err(e) = exec::init() {
        out.line('M', &format!("fallback không khởi động được tay: {e}"));
        return ExitCode::from(5);
    }
    let keys = brain.keys();
    let mem = memory::default_path()
        .ok_or_else(|| "không có thư mục LOCALAPPDATA".to_string())
        .and_then(|p| {
            let work = format!(
                "live-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            );
            Memory::open(&p, &work)
        });
    let mut mem = match mem {
        Ok(m) => Some(m),
        Err(e) => {
            out.line(
                'N',
                &format!("không mở được bộ nhớ, Yui vẫn chạy nhưng không ghi nhớ: {e}"),
            );
            None
        }
    };
    // Crash recovery (design 8.7 part 4): a work a Yui left running when it
    // died is offered back, never carried on without the user.
    let mut recovery_note: Option<String> = None;
    let mut recovered: Option<String> = None;
    if let Some(m) = mem.as_mut() {
        let me = std::process::id();
        let paused = m.recover(|pid| pid != me && yui_alive(pid)).unwrap_or_default();
        if let Some(p) = paused.first() {
            for older in &paused[1..] {
                let _ = m.drop_work(&older.work);
            }
            m.set_work(&p.work);
            recovery_note = Some(recovery_text(p));
            recovered = Some(p.snapshot.clone());
        }
        if let Err(e) = m.claim(me) {
            out.line('N', &format!("bộ nhớ: không nhận được việc: {e}"));
        } else if recovered.is_none() {
            // Nothing under way yet: a Yui closed now left nothing undone.
            let _ = m.finish("idle");
        }
    }
    let remember = |kind: Kind, req: Option<i64>, text: &str, img: Option<&[u8]>| -> Option<i64> {
        mem.as_ref().and_then(|m| m.log(req, kind, text, img).ok())
    };

    // The microphone.
    let (atx, arx) = mpsc::channel::<Vec<i16>>();
    let (ntx, nrx) = mpsc::channel::<MicNews>();
    // A WAV file instead of the microphone (for testing): one second of
    // silence, the file, then silence for 40 s while Yui answers and acts.
    let file_test = args.arg.is_some();
    let _mic = match &args.arg {
        Some(path) => {
            let samples = match crate::listen::read_wav(path) {
                Ok(s) => s,
                Err(e) => {
                    out.line('E', &e);
                    return ExitCode::from(3);
                }
            };
            let _ = ntx.send(MicNews::Opened);
            std::thread::spawn(move || {
                let lead = vec![0i16; voice::RATE as usize];
                let tail = vec![0i16; voice::RATE as usize * 40];
                for c in lead
                    .chunks(voice::FRAME)
                    .chain(samples.chunks(voice::FRAME))
                    .chain(tail.chunks(voice::FRAME))
                {
                    if atx.send(c.to_vec()).is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            });
            None
        }
        None if args.no_mic => {
            // Typed talk only: keep the channel, hear nothing.
            std::mem::forget(atx);
            None
        }
        None => Some(mic::start(
            move |s| {
                let _ = atx.send(s.to_vec());
            },
            move |n| {
                let _ = ntx.send(n);
            },
        )),
    };
    let ctl = controls(bar);

    // The hands.
    let target0 = args.hwnd.unwrap_or_else(|| {
        let fg = focus::foreground();
        if not_a_target(fg) { 0 } else { fg.0 }
    });
    // Every request and order, and nothing about them anywhere else.
    let ledger = Shared::default();
    let seen: Arc<Mutex<Option<Arc<Rgb>>>> = Arc::new(Mutex::new(None));
    let (jtx, jrx) = mpsc::channel::<Job>();
    let (htx, hrx) = mpsc::channel::<FromHands>();
    {
        let (brain, ledger, seen) = (Arc::clone(&brain), Arc::clone(&ledger), Arc::clone(&seen));
        std::thread::Builder::new()
            .name("yui-hands".into())
            .spawn(move || hands(jrx, htx, brain, ledger, target0, seen))
            .ok();
    }
    let (ttx, trx) = mpsc::channel::<String>();
    // Frames are shrunk and encoded off the main loop: a JPEG takes tens of
    // milliseconds, and the loop must keep up with the microphone.
    let (etx, erx) = mpsc::channel::<(Arc<Rgb>, Option<(f64, f64)>, Ms)>();
    let (jpeg_tx, jpeg_rx) = mpsc::channel::<(Vec<u8>, Ms)>();
    let mut turns = args.turns;
    let sharp = Arc::new(AtomicBool::new(turns));
    let sharp_frames = Arc::clone(&sharp);
    std::thread::Builder::new()
        .name("yui-frames".into())
        .spawn(move || {
            while let Ok(mut f) = erx.recv() {
                // Only the newest frame matters.
                while let Ok(n) = erx.try_recv() {
                    f = n;
                }
                let most = if sharp_frames.load(Ordering::SeqCst) {
                    SHARP_LONG
                } else {
                    FRAME_LONG
                };
                if let Some(j) = frame_jpeg(&f.0, f.1, most)
                    && jpeg_tx.send((j, f.2)).is_err()
                {
                    return;
                }
            }
        })
        .ok();

    out.line('M', if turns { "live turns" } else { "live" });
    if let Some(d) = memory::home() {
        let dir = d.join("logs");
        match trace::start(&dir, "live", 30) {
            Ok(p) => out.line('N', &format!("nhật ký luồng: {}", p.display())),
            Err(e) => out.line('N', &format!("không ghi được nhật ký luồng: {e}")),
        }
    }
    trace::note(
        L::Core,
        L::Core,
        "Yui Live khởi động",
        &format!("{} khoá API, cửa sổ đích {target0}", keys.len()),
    );
    if let Some(snap) = recovered {
        trace::note(L::Memory, L::Core, "khôi phục sau khi Yui bị tắt ngang", &snap);
        // Last of the start-up notes, so the bar keeps showing it.
        out.line(
            'N',
            "Lần trước Yui bị tắt ngang khi đang làm dở. Nói \"làm tiếp\" để Yui làm tiếp, hoặc nói việc mới.",
        );
    }
    // Drawings fade by themselves, as in Freefall: the screen stays clean.
    // The fade time from the settings (0: drawings stay until erased).
    let ttl = std::env::var("YUI_DRAW_TTL_MS")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .unwrap_or(DRAW_TTL_MS);
    layer1::set_draw_ttl((ttl > 0.0).then_some(ttl));
    if !bar {
        println!("🎤 Yui Live: cứ nói chuyện (Ctrl+C để thoát)...");
    }

    let mut vad = Vad::new();
    let mut hearing = false;
    let mut target = target0;
    let mut conn: Option<Conn> = None;
    let mut connecting: Option<Receiver<Result<(Live, bool), String>>> = None;
    let mut handle: Option<String> = None;
    let mut fails = 0u32;
    let mut ever_ready = false;
    // A fresh (not resumed) session gets the pack first.
    let mut need_pack = false;
    let mut since: Instant = Instant::now();
    let mut conversation_start = Instant::now();
    let mut checkpoint_asked = false;
    let mut rotate = false;

    // Speech going up.
    let mut speaking = false;
    let mut outbuf: Vec<i16> = Vec::new();
    let mut start_pending = false;
    let mut end_pending = false;
    let mut heard = Transcript::default();
    let mut request: Option<i64> = None;
    // Words are taken only between the user starting to speak and their
    // sentence being handed on: a transcription that comes later belongs to
    // a sentence already shown and must not land in the next one.
    let mut heard_open = false;
    // What this session already heard: some sessions repeat every earlier
    // sentence at the head of each new transcription.
    let mut prior_user = String::new();
    // The newest window and table, for the model: sent with the next tool
    // result or when the user starts speaking (never in the middle of the
    // model's answer: a client turn would cut it off).
    let mut pending_screen: Option<String> = None;
    // Typed while the session was not up.
    let mut pending_text: Option<String> = None;
    // What is on the drawing board, for the model (with the next tool
    // result, or before the user's next turn).
    let mut pending_board: Option<String> = None;
    // The board order under way, until the bar has answered every line.
    let mut board: Option<BoardWork> = None;
    // The painter at work, and what lies on the board (for it to go on from).
    let (ptx, prx) = mpsc::channel::<(u64, FromStudio)>();
    let mut painting: Option<(u64, Studio, String)> = None;
    let mut paintings = 0u64;
    let mut on_board: Vec<String> = Vec::new();
    let mut board_open = false;
    // Lines the bar got before the hands said they were done.
    let mut owed_early = 0usize;

    // Receipts on their way to the model, and those it no longer waits for
    // (told as news once nobody is talking).
    let mut post: Vec<Reply> = Vec::new();
    let mut news: Vec<String> = Vec::new();
    // The model owes an answer.
    let mut awaiting = false;

    // Yui's words.
    let mut said = String::new();

    let mut last_act = Instant::now() - AFTER_ACT;
    let mut task: Option<Task> = None;
    let mut working_shown = false;
    let mut job_shown = String::new();

    // Frames.
    let mut ring: Option<Arc<Ring<Arc<Rgb>>>> = None;
    let mut region: Option<Rect> = None;
    let mut last_frame_seq = 0u64;
    let mut last_frame = Instant::now() - FRAME_IDLE;
    // When the newest picture the model has was taken, and the oldest one a
    // receipt may go with.
    let mut shown: Ms = 0;
    let mut picture_from: Ms = 0;
    let mut last_speech = Instant::now() - AFTER_SPEECH;

    let mut last_level = Instant::now();
    // For the flow log.
    let mut connect_at = Instant::now();
    let mut speech_at = Instant::now();
    let mut audio_sent = 0usize;
    let mut first_heard = true;
    let mut first_said = true;
    // The whole of Yui's current turn, and whether it called a tool: a turn
    // that only says what it will do gets one reminder to do it.
    let mut turn_said = String::new();
    // The last tool that finished, kept in the snapshot taken when the
    // next one starts.
    let mut last_done = (String::new(), String::new());
    let mut called_in_turn = false;
    let mut nudged = false;
    let mut frames_sent = 0u32;
    let mut vout = Vec::new();
    let mut raw = Vec::new();

    loop {
        // ---- orders from the bar
        loop {
            match ctl.try_recv() {
                Ok(Ctl::On) => {
                    if !hearing {
                        trace::note(L::Bar, L::Core, "bật nghe", "");
                        hearing = true;
                        vad.reset();
                        since = Instant::now();
                    }
                }
                Ok(Ctl::Off) => {
                    if hearing {
                        trace::note(L::Bar, L::Core, "tắt nghe", "");
                        hearing = false;
                        vad.reset();
                        out.level([0.0; 4], false);
                        if speaking {
                            speaking = false;
                            end_pending = true;
                        }
                    }
                }
                Ok(Ctl::Quit) | Err(TryRecvError::Disconnected) => {
                    trace::note(L::Bar, L::Core, "thoát", "");
                    if let Some(m) = &mem {
                        let _ = m.finish("idle");
                    }
                    if let Some(t) = &task {
                        t.stop();
                    }
                    if let Some(c) = conn.take() {
                        c.live.close();
                    }
                    return ExitCode::SUCCESS;
                }
                Ok(Ctl::Target(h)) => {
                    if h != 0 && h != target {
                        target = h;
                        trace::note(
                            L::Bar,
                            L::Core,
                            "đổi cửa sổ đích",
                            &format!("{h} \"{}\"", focus::title(Win(h))),
                        );
                        let _ = jtx.send(Job::Target(h));
                    }
                }
                Ok(Ctl::Turns(t)) => {
                    if t != turns {
                        turns = t;
                        sharp.store(t, Ordering::SeqCst);
                        trace::note(
                            L::Bar,
                            L::Core,
                            "đổi cách nói chuyện",
                            if t { "giả live" } else { "Live" },
                        );
                        // The new one starts with what was said so far; what
                        // still runs is told to it as news.
                        if let Some(c) = conn.take() {
                            c.live.close();
                        }
                        connecting = None;
                        handle = None;
                        conversation_start = Instant::now();
                        checkpoint_asked = false;
                        forget_calls(&ledger, &mut post);
                        last_frame_seq = 0;
                        out.line('M', if turns { "live turns" } else { "live" });
                    }
                }
                Ok(Ctl::Bar(h)) => {
                    let _ = jtx.send(Job::Bar(h));
                }
                Ok(Ctl::BoardState(j)) => {
                    let _ = jtx.send(Job::BoardView(board_view(&j)));
                    if let Ok(v) = serde_json::from_str::<Value>(&j) {
                        board_open = v["open"].as_bool() == Some(true);
                        // The sheet was closed under the painter's hand.
                        if v["note"].as_str().is_some_and(|n| n.contains("đóng bảng"))
                            && let Some((_, s, _)) = painting.take()
                        {
                            s.stop();
                        }
                        on_board = v["shapes"].as_array().map_or(Vec::new(), |a| {
                            a.iter()
                                .filter_map(|s| s.as_str()?.split_once(' ').map(|(_, l)| l.to_string()))
                                .collect()
                        });
                    }
                    let note = board_note(&j);
                    trace::note(L::Bar, L::Core, "trạng thái bảng vẽ", &note);
                    pending_board = Some(note);
                    let said = serde_json::from_str::<Value>(&j)
                        .ok()
                        .and_then(|v| v["note"].as_str().map(str::to_string))
                        .unwrap_or_default();
                    // A note without words is a moved window, one about the
                    // user is their own stroke.
                    if !said.is_empty()
                        && !said.starts_with("người dùng:")
                        && let Some(b) = &mut board
                    {
                        b.owed = b.owed.saturating_sub(1);
                        if said.starts_with("lỗi") {
                            b.bad.push(said);
                        }
                    }
                }
                Ok(Ctl::Text(t)) => {
                    // A new request: Yui has not acted on it yet.
                    called_in_turn = false;
                    nudged = false;
                    // Typing this request is not "the user took over".
                    yui_win::hook::forget_touch();
                    trace::next_turn();
                    first_heard = true;
                    first_said = true;
                    trace::hop(L::User, L::Bar, "gõ chữ", None, Some(t.len()), &t);
                    out.line('U', &t);
                    request = remember(Kind::User, None, &t, None);
                    ledger.lock().unwrap().talking(true);
                    hear(&ledger, &t, clock(), &task, &mut post);
                    ledger.lock().unwrap().talking(false);
                    awaiting = true;
                    if let Some(c) = &mut conn {
                        let _ = c.live.send(realtime::text_turn(&t, true));
                        trace::hop(L::Core, L::Live, "gửi câu chữ", None, Some(t.len()), &t);
                    } else {
                        trace::note(L::Core, L::Core, "giữ câu chữ, chờ phiên Live mở", &t);
                        // Say it when the session is up.
                        pending_text = Some(match pending_text.take() {
                            Some(p) => format!("{p}\n{t}"),
                            None => t,
                        });
                    }
                    since = Instant::now();
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        while let Ok(n) = nrx.try_recv() {
            match n {
                MicNews::Opened => {
                    trace::note(L::Mic, L::Core, "micro sẵn sàng", "");
                    out.line('N', "micro sẵn sàng")
                }
                MicNews::Trouble(e) => {
                    trace::note(L::Mic, L::Core, "micro lỗi", &e);
                    out.line('E', &e)
                }
            }
        }

        // ---- the painter
        if ledger.lock().unwrap().locked()
            && let Some((_, s, what)) = painting.take()
        {
            // "Dừng" is for the painter too: what is not drawn stays off.
            s.stop();
            out.line('B', "halt");
            trace::note(L::Core, L::Task, "dừng vẽ", &what);
        }
        while let Ok((n, m)) = prx.try_recv() {
            if painting.as_ref().is_none_or(|p| p.0 != n) {
                continue;
            }
            match m {
                FromStudio::Line(l) => {
                    if !board_open {
                        board_open = true;
                        out.line('B', "open");
                    }
                    out.line('B', &format!("draw {l}"));
                }
                FromStudio::Status(s) => out.line('T', &s),
                FromStudio::Done { ok, text } => {
                    let Some((_, _, what)) = painting.take() else { continue };
                    trace::note(L::Task, L::Core, if ok { "vẽ xong" } else { "không vẽ được" }, &text);
                    remember(Kind::Result, request, &format!("picture: {text}"), None);
                    news.push(if ok {
                        format!("[Yui] The picture \"{what}\" is on the board: {text}. Tell the user in one short warm sentence.")
                    } else {
                        painter::YOURSELF.to_string()
                    });
                }
            }
        }

        // ---- a board order is over once the bar has answered
        if board
            .as_ref()
            .is_some_and(|b| (pending_board.is_some() && b.owed == 0) || Instant::now() >= b.until)
            && let Some(b) = board.take()
        {
            let mut text = b.text;
            if b.owed > 0 {
                text.push_str(&format!(
                    "; bảng chưa trả lời {} dòng, số hình có thể còn thiếu",
                    b.owed
                ));
            }
            if !b.bad.is_empty() {
                text.push_str(&format!("\n{}", b.bad.join("\n")));
            }
            let receipt = Receipt {
                end: match (b.bad.is_empty(), b.owed) {
                    (false, _) => End::Failed,
                    (_, 0) => End::Reached,
                    _ => End::Unclear,
                },
                text,
                tried: Default::default(),
            };
            post.extend(ledger.lock().unwrap().finish(b.no, receipt, false, clock()));
        }

        // ---- the session: up while there is something to do
        let working = ledger.lock().unwrap().working() || task.is_some() || painting.is_some();
        let want = hearing || working || speaking || start_pending;
        if let Some(rx) = &connecting {
            match rx.try_recv() {
                Ok(Ok((l, resumed))) => {
                    connecting = None;
                    if let Some(old) = conn.take() {
                        old.live.close();
                    }
                    conn = Some(Conn {
                        live: Talker::Live(Box::new(l)),
                    });
                    trace::hop(
                        L::Live,
                        L::Core,
                        if resumed {
                            "phiên Live mở (nối tiếp)"
                        } else {
                            "phiên Live mở (mới)"
                        },
                        Some(connect_at.elapsed().as_secs_f64() * 1000.0),
                        None,
                        "",
                    );
                    prior_user.clear();
                    fails = 0;
                    ever_ready = true;
                    if !resumed {
                        need_pack = true;
                        forget_calls(&ledger, &mut post);
                    }
                }
                Ok(Err(e)) => {
                    connecting = None;
                    fails += 1;
                    trace::hop(
                        L::Live,
                        L::Core,
                        "mở phiên Live lỗi",
                        Some(connect_at.elapsed().as_secs_f64() * 1000.0),
                        None,
                        &e,
                    );
                    out.line('N', &format!("chưa mở được phiên Live: {e}"));
                    if !ever_ready && fails >= GIVE_UP {
                        out.line('M', &format!("fallback {e}"));
                        return ExitCode::from(5);
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => connecting = None,
            }
        }
        if rotate && !ledger.lock().unwrap().working() && !speaking && connecting.is_none() {
            // After a handoff: a fresh session with the pack.
            rotate = false;
            handle = None;
            if let Some(c) = conn.take() {
                c.live.close();
            }
            trace::note(L::Core, L::Live, "đóng phiên để mở phiên mới (sau handoff)", "");
            conversation_start = Instant::now();
            checkpoint_asked = false;
        }
        if turns && want && conn.is_none() {
            trace::note(L::Core, L::Live, "bắt đầu nói chuyện theo lượt (giả live)", "");
            conn = Some(Conn {
                live: Talker::Turns(Box::new(Turns::new(Arc::clone(&brain)))),
            });
            prior_user.clear();
            ever_ready = true;
            need_pack = true;
            forget_calls(&ledger, &mut post);
        }
        if !turns && want && conn.is_none() && connecting.is_none() && !keys.is_empty() {
            connect_at = Instant::now();
            trace::note(
                L::Core,
                L::Live,
                "mở phiên Live",
                if handle.is_some() {
                    "nối tiếp phiên cũ"
                } else {
                    "phiên mới"
                },
            );
            connecting = Some(connect(keys.clone(), fails as usize, handle.clone()));
        }
        if !want
            && since.elapsed() > IDLE_CLOSE
            && let Some(c) = conn.take()
        {
            trace::note(L::Core, L::Live, "đóng phiên vì rảnh lâu", "");
            c.live.close();
        }

        // ---- send what waited for the session
        if let Some(c) = &mut conn
            && c.live.ready()
        {
            let mut broke = None;
            if need_pack {
                need_pack = false;
                let recent = mem.as_ref().and_then(|m| m.recent_talk(400).ok()).unwrap_or_default();
                let handoff = mem.as_ref().and_then(|m| m.last_checkpoint().ok().flatten());
                let state_md = mem.as_ref().and_then(|m| m.read("state.md").ok().flatten());
                // Again for each new session until Yui acts on it.
                if let Some(note) = recovery_note.clone() {
                    trace::hop(
                        L::Memory,
                        L::Live,
                        "báo việc dở sau khi bị tắt ngang",
                        None,
                        Some(note.len()),
                        &note,
                    );
                    if let Err(e) = c.live.send(realtime::text_turn(&note, false)) {
                        broke = Some(e);
                    }
                }
                if !recent.is_empty() || handoff.is_some() {
                    let pack = realtime::fresh_pack(
                        handoff.as_deref(),
                        state_md.as_deref(),
                        &recent,
                        realtime::RECENT_BUDGET_CHARS,
                    );
                    trace::hop(
                        L::Memory,
                        L::Live,
                        "gửi gói nhớ (phiên mới)",
                        None,
                        Some(pack.len()),
                        &pack,
                    );
                    if let Err(e) = c.live.send(realtime::text_turn(&pack, false)) {
                        broke = Some(e);
                    }
                }
            }
            if broke.is_none()
                && let Some(t) = pending_text.take()
            {
                for note in [pending_screen.take(), pending_board.take()]
                    .into_iter()
                    .flatten()
                    .chain(news.drain(..))
                {
                    trace::hop(
                        L::Core,
                        L::Live,
                        "ghi chú màn hình/bảng vẽ",
                        None,
                        Some(note.len()),
                        &note,
                    );
                    let _ = c.live.send(realtime::text_turn(&note, false));
                }
                trace::hop(L::Core, L::Live, "gửi câu chữ đã giữ", None, Some(t.len()), &t);
                if let Err(e) = c.live.send(realtime::text_turn(&t, true)) {
                    broke = Some(e);
                }
            }
            if broke.is_none() && start_pending {
                start_pending = false;
                for note in [pending_screen.take(), pending_board.take()]
                    .into_iter()
                    .flatten()
                    .chain(news.drain(..))
                {
                    trace::hop(
                        L::Core,
                        L::Live,
                        "ghi chú màn hình/bảng vẽ",
                        None,
                        Some(note.len()),
                        &note,
                    );
                    let _ = c.live.send(realtime::text_turn(&note, false));
                }
                trace::note(L::Core, L::Live, "báo bắt đầu nói (activityStart)", "");
                if let Err(e) = c.live.send(live::activity_start()) {
                    broke = Some(e);
                }
            }
            while broke.is_none() && !start_pending && (outbuf.len() >= CHUNK || (end_pending && !outbuf.is_empty())) {
                let n = outbuf.len().min(CHUNK);
                let part: Vec<i16> = outbuf.drain(..n).collect();
                audio_sent += part.len() * 2;
                if let Err(e) = c.live.send_audio(&part) {
                    broke = Some(e);
                }
            }
            if broke.is_none() && end_pending && !start_pending && outbuf.is_empty() {
                end_pending = false;
                trace::hop(
                    L::Core,
                    L::Live,
                    "gửi hết âm thanh + báo ngừng nói (activityEnd)",
                    Some(audio_sent as f64 / 2.0 / voice::RATE as f64 * 1000.0),
                    Some(audio_sent),
                    "ms = độ dài giọng nói đã gửi",
                );
                audio_sent = 0;
                if let Err(e) = c.live.end_audio() {
                    broke = Some(e);
                }
            }
            // Frames.
            if broke.is_none()
                && let Some(r) = &ring
                && let Some(k) = r.latest()
            {
                let active =
                    speaking || last_speech.elapsed() < AFTER_SPEECH || working || last_act.elapsed() < AFTER_ACT;
                let pace = if active { FRAME_ACTIVE } else { FRAME_IDLE };
                let changed = k.seq != last_frame_seq && last_frame.elapsed() >= pace;
                let keepalive = last_frame.elapsed() >= FRAME_KEEPALIVE;
                // A frame held for the approval pill is not sent.
                let held = state::confirm() == state::Confirm::Waiting;
                if (changed || keepalive) && !held && (hearing || working) {
                    last_frame_seq = k.seq;
                    last_frame = Instant::now();
                    *seen.lock().unwrap() = Some(Arc::clone(&k.frame));
                    // Yui's pointer, drawn into the frame (button_plan 4).
                    let at = region.map(|r| {
                        let (cx, cy) = yui_win::desktop::cursor();
                        (
                            (cx as f64 - r.x as f64) * k.frame.width as f64 / r.w.max(1) as f64,
                            (cy as f64 - r.y as f64) * k.frame.height as f64 / r.h.max(1) as f64,
                        )
                    });
                    let _ = etx.send((Arc::clone(&k.frame), at, clock()));
                }
            }
            // Only the newest: an older one would show what is gone.
            if broke.is_none()
                && let Some((j, taken)) = jpeg_rx.try_iter().last()
                && state::confirm() != state::Confirm::Waiting
            {
                frames_sent += 1;
                shown = taken;
                trace::hop(
                    L::Screen,
                    L::Live,
                    "gửi khung hình",
                    None,
                    Some(j.len()),
                    &format!("khung thứ {frames_sent}"),
                );
                if let Err(e) = c.live.send(realtime::video(&j)) {
                    broke = Some(e);
                }
            }
            // ---- receipts, with the picture of what they tell
            if broke.is_none() && !post.is_empty() && (shown >= picture_from || clock() > picture_from + PICTURE_WAIT) {
                for r in std::mem::take(&mut post) {
                    let mut body = json!({ "result": r.receipt.text, "ok": r.receipt.end == End::Reached });
                    if let Some(st) = mem.as_ref().and_then(|m| m.read("state.md").ok().flatten()) {
                        body["state_md"] = json!(st);
                    }
                    if let Some(sc) = pending_screen.take() {
                        body["screen"] = json!(sc);
                    }
                    if let Some(b) = pending_board.take() {
                        body["board"] = json!(b);
                    }
                    if r.news {
                        news.push(format!(
                            "[Yui] RESULT of your {} from before the user spoke (do not call it again for this): {body}",
                            r.tool
                        ));
                        continue;
                    }
                    let when = match r.receipt.end {
                        End::Failed => Scheduling::Interrupt,
                        _ => Scheduling::WhenIdle,
                    };
                    let said = body.to_string();
                    trace::hop(
                        L::Core,
                        L::Live,
                        &format!("trả kết quả {}", r.tool),
                        None,
                        Some(said.len()),
                        &said,
                    );
                    if let Err(e) = c.live.send(realtime::tool_response(&r.call, &r.tool, body, when)) {
                        broke = Some(e);
                    }
                }
            }
            if let Some(e) = broke {
                trace::note(L::Live, L::Core, "mất kết nối Live", &e);
                out.line('N', &format!("mất kết nối Live, nối lại: {e}"));
                conn = None;
            }
        }

        // ---- the microphone
        // Everything the microphone gave since the last turn of the loop: one
        // chunk per turn let a backlog grow while the loop sent frames or
        // waited on the socket, and the wave and the words came late.
        let mut chunks = Vec::new();
        let mut mic_gone = false;
        match arx.recv_timeout(Duration::from_millis(10)) {
            Ok(c) => chunks.push(c),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => mic_gone = true,
        }
        while let Ok(c) = arx.try_recv() {
            chunks.push(c);
        }
        for chunk in chunks {
            vout.clear();
            vad.push(&chunk, &mut vout);
            if hearing {
                for o in vout.drain(..) {
                    match o {
                        VadOut::Start(pre) => {
                            speaking = true;
                            called_in_turn = false;
                            nudged = false;
                            trace::next_turn();
                            first_heard = true;
                            first_said = true;
                            speech_at = Instant::now();
                            trace::hop(
                                L::Mic,
                                L::Core,
                                "bắt đầu nói (VAD)",
                                None,
                                Some(pre.len() * 2),
                                "kèm đoạn âm thanh ngay trước đó",
                            );
                            // Waiting out the idle pace: the frame goes now.
                            last_frame = Instant::now() - FRAME_IDLE;
                            last_speech = Instant::now();
                            since = Instant::now();
                            awaiting = true;
                            if !heard.is_empty() {
                                finish_heard(
                                    &mut heard,
                                    &ledger,
                                    &mut post,
                                    &task,
                                    &out,
                                    &mut request,
                                    &remember,
                                    &mut prior_user,
                                );
                            }
                            // The hands wait before the next thing they
                            // touch, until the words are known: speech alone
                            // does not cancel the work.
                            ledger.lock().unwrap().talking(true);
                            heard_open = true;
                            out.line('S', "");
                            start_pending = true;
                            end_pending = false;
                            outbuf.clear();
                            outbuf.extend_from_slice(&pre);
                        }
                        VadOut::Audio(a) => {
                            if speaking {
                                last_speech = Instant::now();
                                outbuf.extend_from_slice(&a);
                            }
                        }
                        VadOut::End { .. } => {
                            if speaking {
                                speaking = false;
                                end_pending = true;
                                trace::hop(
                                    L::Mic,
                                    L::Core,
                                    "ngừng nói (VAD)",
                                    Some(speech_at.elapsed().as_secs_f64() * 1000.0),
                                    None,
                                    "ms = thời gian nói",
                                );
                            }
                        }
                    }
                }
            }
        }
        if hearing && last_level.elapsed() >= Duration::from_millis(33) {
            last_level = Instant::now();
            out.level(vad.bands(), vad.speaking());
        }
        if mic_gone {
            if file_test {
                if let Some(c) = conn.take() {
                    c.live.close();
                }
                if let Some(m) = &mem {
                    let _ = m.finish("idle");
                }
                return ExitCode::SUCCESS;
            }
            trace::note(L::Mic, L::Core, "micro đã tắt", "");
            out.line('E', "micro đã tắt");
            return ExitCode::from(1);
        }

        // ---- the user finished
        if !speaking && last_speech.elapsed() >= if heard.is_empty() { NO_WORDS } else { WORDS_LATE } {
            ledger.lock().unwrap().talking(false);
        }

        // ---- the hands report
        while let Ok(m) = hrx.try_recv() {
            match m {
                FromHands::Frames(r) => ring = Some(r),
                FromHands::Screen(note) => pending_screen = Some(note),
                FromHands::Board(l) => {
                    trace::hop(L::Core, L::Bar, "gửi dòng lên bảng vẽ", None, Some(l.len()), &l);
                    if let Some(b) = &mut board {
                        b.owed += 1;
                    } else {
                        owed_early += 1;
                    }
                    out.line('B', &l);
                }
                FromHands::Line(l) => {
                    trace::note(L::Hands, L::Core, "tay báo", &l);
                    out.line('T', &l)
                }
                FromHands::Region(r) => region = Some(r),
                FromHands::Replies(r) => post.extend(r),
                FromHands::Done {
                    no,
                    out: did,
                    image,
                    crop,
                } => {
                    last_act = Instant::now();
                    let mut l = ledger.lock().unwrap();
                    let Some(o) = l.running().filter(|o| o.no == no).cloned() else {
                        continue;
                    };
                    let tool = o.call.tool.as_str();
                    trace::hop(
                        L::Hands,
                        L::Core,
                        &format!("{tool} xong: {:?}", did.end),
                        Some(clock().saturating_sub(o.written) as f64),
                        None,
                        &did.text,
                    );
                    let owed = std::mem::take(&mut owed_early);
                    if tool == "board" && did.end == End::Reached {
                        // The bar answers each line in a moment: the receipt
                        // goes with its last word.
                        board = Some(BoardWork {
                            no,
                            text: did.text,
                            owed,
                            bad: Vec::new(),
                            until: Instant::now() + BOARD_WAIT,
                        });
                        continue;
                    }
                    // The model sees the result of what it did at once.
                    last_frame_seq = 0;
                    last_frame = last_frame.checked_sub(FRAME_IDLE).unwrap_or(last_frame);
                    if did.touched {
                        picture_from = clock();
                    }
                    if let (Some(j), Some(c)) = (&crop, &mut conn) {
                        trace::hop(L::Core, L::Live, "gửi ảnh soi cận cảnh", None, Some(j.len()), "");
                        let _ = c.live.send(realtime::image_turn(&did.text, j));
                    }
                    remember(
                        Kind::Result,
                        request,
                        &format!("{tool}: {}", did.text),
                        image.as_deref(),
                    );
                    if let Some(m) = &mem {
                        last_done = (tool.to_string(), did.text.clone());
                        let snap = json!({
                            "recent": m.recent_talk(8).unwrap_or_default(),
                            "last_tool": tool,
                            "last_result": did.text,
                            "ok": did.end == End::Reached,
                        });
                        let _ = m.snapshot(&snap.to_string());
                    }
                    out.line('T', did.text.lines().next().unwrap_or(""));
                    let receipt = Receipt {
                        end: did.end,
                        text: did.text,
                        tried: did.tried,
                    };
                    post.extend(l.finish(no, receipt, did.touched, clock()));
                }
            }
        }
        // ---- the background task
        while let Ok(l) = trx.try_recv() {
            trace::note(L::Task, L::Core, "việc nền báo", &l);
            out.line('T', &l);
        }
        if let Some(t) = &task
            && let Some(code) = t.finished()
        {
            let last = t.last.lock().unwrap().clone();
            let how = if code == 0 { "đã xong" } else { "đã dừng/lỗi" };
            let note = format!(
                "[Yui] Việc nền \"{}\" {how} sau {} giây. Dòng cuối: {last}. Hãy báo người dùng ngắn gọn.",
                t.text,
                t.started.elapsed().as_secs()
            );
            remember(Kind::Result, request, &note, None);
            trace::hop(
                L::Task,
                L::Live,
                "việc nền kết thúc",
                Some(t.started.elapsed().as_secs_f64() * 1000.0),
                None,
                &note,
            );
            if let Some(c) = &mut conn {
                let _ = c.live.send(realtime::text_turn(&note, true));
            }
            task = None;
        }

        // ---- results the server forgot, once nobody is talking
        if !news.is_empty()
            && !speaking
            && !start_pending
            && !end_pending
            && !ledger.lock().unwrap().working()
            && turn_said.is_empty()
            && (!awaiting || last_speech.elapsed() > Duration::from_secs(6))
            && let Some(c) = &mut conn
            && c.live.ready()
        {
            let note = std::mem::take(&mut news).join("\n");
            trace::hop(
                L::Core,
                L::Live,
                "báo kết quả của việc trước khi bạn nói",
                None,
                Some(note.len()),
                &note,
            );
            let _ = c.live.send(realtime::text_turn(&note, true));
        }

        // ---- the next order
        let next = if task.is_none() && board.is_none() {
            ledger.lock().unwrap().start()
        } else {
            None
        };
        if let Some(o) = next {
            let (tool, body) = (o.call.tool.clone(), o.call.body.clone());
            remember(Kind::Action, request, &format!("{tool} {body}"), None);
            trace::hop(L::Core, L::Hands, &format!("giao {tool}"), None, None, &body);
            // If Yui dies now, the next one knows this was under way.
            if let Some(m) = &mem {
                let snap = json!({
                    "recent": m.recent_talk(8).unwrap_or_default(),
                    "running_tool": tool,
                    "running_args": body,
                    "last_tool": (!last_done.0.is_empty()).then_some(&last_done.0),
                    "last_result": (!last_done.0.is_empty()).then_some(&last_done.1),
                });
                let _ = m.snapshot(&snap.to_string());
                let _ = m.finish("running");
            }
            recovery_note = None;
            if tool == "board" {
                pending_board = None;
            }
            if tool == "picture" {
                // Painted in the background: the hands stay free, and a new
                // wish takes the place of the old one.
                paintings += 1;
                let (n, tx) = (paintings, ptx.clone());
                let (stx, srx) = mpsc::channel();
                std::thread::spawn(move || {
                    for m in srx {
                        if tx.send((n, m)).is_err() {
                            return;
                        }
                    }
                });
                if painting.take().is_some() {
                    out.line('B', "halt");
                }
                let there = if board_open { on_board.clone() } else { Vec::new() };
                painting = Some((n, Studio::begin(body.clone(), there, Box::new(board_jpeg), stx), body));
                let receipt = Receipt {
                    end: End::Reached,
                    text: "đã giao cho người vẽ, đang vẽ lên bảng; sẽ có ghi chú khi xong. Đừng gọi lại, cứ nói chuyện tiếp.".into(),
                    tried: Default::default(),
                };
                post.extend(ledger.lock().unwrap().finish(o.no, receipt, false, clock()));
            } else if let Some(line) = o.call.key.strip_prefix(BOARD_OP) {
                // The bar does this one, and answers with the board's state.
                trace::hop(L::Core, L::Bar, "lệnh bảng vẽ", None, None, line);
                out.line('B', line);
                board = Some(BoardWork {
                    no: o.no,
                    text: format!("đã gửi \"{line}\" cho bảng vẽ"),
                    owed: 1,
                    bad: Vec::new(),
                    until: Instant::now() + BOARD_WAIT,
                });
            } else {
                let _ = jtx.send(Job::Do(Box::new(o)));
            }
        }
        let now_working = ledger.lock().unwrap().working() || task.is_some() || painting.is_some();
        if now_working != working_shown {
            working_shown = now_working;
            out.line('W', if now_working { "1" } else { "0" });
        }
        // The bar says what it is Yui works on, and nothing after that.
        let job = if now_working {
            let l = ledger.lock().unwrap();
            // A picture or a long task goes on without an order: it keeps
            // the name it began with.
            let kept = Some(&job_shown).filter(|j| !j.is_empty()).cloned();
            l.title().or(kept).or_else(|| l.asked()).unwrap_or_default()
        } else {
            String::new()
        };
        if job != job_shown {
            out.line('J', &job);
            job_shown = job;
        }

        // ---- the session talks
        let Some(c) = &mut conn else { continue };
        raw.clear();
        let polled = c.live.poll_raw(&mut raw);
        let mut events: Vec<AgentEvent> = raw.iter().flat_map(|r| realtime::parse(r)).collect();
        if let Err(e) = polled {
            trace::note(L::Live, L::Core, "phiên Live đóng", &e);
            out.line('N', &format!("phiên Live đóng: {e}"));
            conn = None;
            events.push(AgentEvent::TurnDone);
        }
        for e in events {
            match e {
                AgentEvent::Ready => {}
                AgentEvent::Heard { text, final_ } => {
                    if !heard_open {
                        continue;
                    }
                    // In turns each sentence comes by itself already.
                    let text = if turns {
                        text.as_str()
                    } else {
                        voice::strip_said(&prior_user, &text)
                    };
                    if text.trim().is_empty() {
                        continue;
                    }
                    if first_heard {
                        first_heard = false;
                        trace::note(L::Live, L::Core, "chữ nghe được đầu tiên", text);
                    }
                    if final_ {
                        trace::note(L::Live, L::Core, "nghe được (chốt)", text);
                        heard.commit(text);
                    } else {
                        heard.interim(text);
                    }
                    let now = heard.text();
                    out.line('I', &now);
                    if final_ {
                        let said = hear(&ledger, &now, clock(), &task, &mut post);
                        trace::note(L::Core, L::Core, "câu này là", &format!("{said:?}"));
                        continue;
                    }
                    // From the first word, here on the machine: no waiting
                    // for the end of the sentence or the model.
                    let mut l = ledger.lock().unwrap();
                    let was = l.locked();
                    if let Some(r) = l.hearing(&now, clock()) {
                        if !was {
                            trace::note(L::Core, L::Hands, "người dùng bảo dừng", &now);
                            out.line('T', "■ Đã dừng theo lời bạn");
                        }
                        brake(&task);
                        post.extend(r);
                    }
                }
                AgentEvent::Said(t) => {
                    // Yui answers: the user's sentence is complete.
                    if !heard.is_empty() && !speaking {
                        finish_heard(
                            &mut heard,
                            &ledger,
                            &mut post,
                            &task,
                            &out,
                            &mut request,
                            &remember,
                            &mut prior_user,
                        );
                        heard_open = false;
                    }
                    if first_said {
                        first_said = false;
                        trace::note(L::Live, L::Core, "Yui bắt đầu trả lời", &t);
                    }
                    said.push_str(&t);
                    turn_said.push_str(&t);
                    out.line('Y', said.trim());
                    // Long answers: show each finished sentence.
                    let s = said.trim_end();
                    if s.len() > 90 && s.ends_with(['.', '!', '?']) {
                        layer1::say(s.trim());
                        remember(Kind::Yui, request, s.trim(), None);
                        said.clear();
                    }
                }
                AgentEvent::TurnDone | AgentEvent::Interrupted => {
                    trace::note(
                        L::Live,
                        L::Core,
                        if matches!(e, AgentEvent::Interrupted) {
                            "Yui bị ngắt lời"
                        } else {
                            "Yui xong lượt"
                        },
                        said.trim(),
                    );
                    first_said = true;
                    if matches!(e, AgentEvent::TurnDone) && !speaking && (!turn_said.is_empty() || called_in_turn) {
                        awaiting = false;
                    }
                    let promised = !called_in_turn
                        && matches!(e, AgentEvent::TurnDone)
                        && !ledger.lock().unwrap().working()
                        && promises_action(&turn_said);
                    if promised
                        && !nudged
                        && let Some(c) = conn.as_mut()
                    {
                        nudged = true;
                        let note = "[Yui] You said what you will do but called no tool, so nothing happened. \
                                    Do it now with your tools (look first if you need to), or tell the user why you cannot.";
                        trace::hop(
                            L::Core,
                            L::Live,
                            "nhắc: Yui hứa làm mà chưa gọi tool",
                            None,
                            None,
                            turn_said.trim(),
                        );
                        let _ = c.live.send(realtime::text_turn(note, true));
                    }
                    // Yui finished its turn with nothing left to do: a Yui
                    // closed from here on left no work undone.
                    if !promised
                        && !ledger.lock().unwrap().working()
                        && task.is_none()
                        && let Some(m) = &mem
                    {
                        let _ = m.finish("idle");
                    }
                    turn_said.clear();
                    if !heard.is_empty() && !speaking {
                        finish_heard(
                            &mut heard,
                            &ledger,
                            &mut post,
                            &task,
                            &out,
                            &mut request,
                            &remember,
                            &mut prior_user,
                        );
                        heard_open = false;
                    }
                    let s = said.trim().to_string();
                    if !s.is_empty() {
                        layer1::say(&s);
                        remember(Kind::Yui, request, &s, None);
                        said.clear();
                    }
                }
                AgentEvent::Call(call) => {
                    since = Instant::now();
                    called_in_turn = true;
                    nudged = false;
                    trace::hop(
                        L::Live,
                        L::Core,
                        &format!("gọi tool {}", call.name),
                        None,
                        None,
                        &call.args.to_string(),
                    );
                    if !heard.is_empty() && !speaking {
                        finish_heard(
                            &mut heard,
                            &ledger,
                            &mut post,
                            &task,
                            &out,
                            &mut request,
                            &remember,
                            &mut prior_user,
                        );
                        heard_open = false;
                    }
                    let Some(c) = conn.as_mut() else { break };
                    let reply = |c: &mut Conn, r: Value, when| {
                        let body = r.to_string();
                        trace::hop(
                            L::Core,
                            L::Live,
                            &format!("trả kết quả {}", call.name),
                            None,
                            Some(body.len()),
                            &body,
                        );
                        let _ = c.live.send(realtime::tool_response(&call.id, &call.name, r, when));
                    };
                    if ledger.lock().unwrap().locked() && call.name != "notes" && call.name != "handoff" {
                        reply(
                            c,
                            json!({ "result": "bị từ chối: người dùng vừa bảo dừng; chờ họ nói yêu cầu mới", "ok": false }),
                            Scheduling::Silent,
                        );
                        continue;
                    }
                    match call.name.as_str() {
                        "act" | "draw" | "find" | "check" | "inspect" | "board" | "picture" => {
                            if task.is_some() && matches!(call.name.as_str(), "act" | "draw" | "find") {
                                reply(
                                    c,
                                    json!({ "result": "đang có việc nền chạy; đợi nó xong hoặc task stop", "ok": false }),
                                    Scheduling::WhenIdle,
                                );
                                continue;
                            }
                            let order = match as_order(&call, shown) {
                                Ok(o) => o,
                                Err(e) => {
                                    reply(c, json!({ "result": e, "ok": false }), Scheduling::WhenIdle);
                                    continue;
                                }
                            };
                            let r = ledger.lock().unwrap().call(order, clock());
                            if !r.is_empty() {
                                // Answered from the book: with a fresh look.
                                last_frame_seq = 0;
                            }
                            post.extend(r);
                        }
                        "say" => {
                            let t = call.arg("text");
                            trace::note(L::Core, L::Overlay, "hiện chữ (say)", &t);
                            layer1::say(&t);
                            remember(Kind::Yui, request, &t, None);
                            reply(c, json!({ "result": "đã hiện", "ok": true }), Scheduling::Silent);
                        }
                        "task" => {
                            let r = match call.arg("op").as_str() {
                                "delegate" => {
                                    if task.is_some() || ledger.lock().unwrap().working() {
                                        json!({ "result": "đang có việc khác chạy", "ok": false })
                                    } else {
                                        match start_task(&call.arg("text"), target, ttx.clone()) {
                                            Ok(t) => {
                                                task = Some(t);
                                                json!({ "result": "đã giao cho Yui làm nền; Yui sẽ báo khi xong", "ok": true })
                                            }
                                            Err(e) => json!({ "result": format!("lỗi: {e}"), "ok": false }),
                                        }
                                    }
                                }
                                "stop" => match &task {
                                    Some(t) => {
                                        t.stop();
                                        json!({ "result": "đang dừng việc nền", "ok": true })
                                    }
                                    None => json!({ "result": "không có việc nền nào", "ok": true }),
                                },
                                _ => match &task {
                                    Some(t) => json!({
                                        "result": format!("đang chạy {} giây; dòng cuối: {}", t.started.elapsed().as_secs(), t.last.lock().unwrap()),
                                        "ok": true
                                    }),
                                    None => json!({ "result": "không có việc nền nào", "ok": true }),
                                },
                            };
                            reply(c, r, Scheduling::WhenIdle);
                        }
                        "notes" => {
                            let r = notes(mem.as_ref(), &call);
                            reply(c, r, Scheduling::Silent);
                        }
                        "handoff" => {
                            let summary = call.arg("summary");
                            if let Some(m) = &mem {
                                let _ = m.save_checkpoint(&summary);
                            }
                            reply(c, json!({ "result": "đã lưu", "ok": true }), Scheduling::Silent);
                            rotate = true;
                        }
                        other => reply(
                            c,
                            json!({ "result": format!("không có tool {other}"), "ok": false }),
                            Scheduling::Silent,
                        ),
                    }
                }
                AgentEvent::Cancel(ids) => {
                    trace::note(L::Live, L::Core, "huỷ tool", &format!("{ids:?}"));
                    // The server drops its open calls whenever the user
                    // speaks. What was asked is still wanted unless their
                    // words say otherwise; the receipts are told as news.
                    ledger.lock().unwrap().forget(&ids);
                    for r in post.iter_mut().filter(|r| ids.contains(&r.call)) {
                        r.news = true;
                    }
                }
                AgentEvent::GoAway(left) => {
                    trace::note(L::Live, L::Core, "phiên sắp đóng (GoAway)", &left.to_string());
                    out.line('N', &format!("phiên Live sắp đóng ({left}), nối lại"));
                    if connecting.is_none() {
                        connecting = Some(connect(keys.clone(), 0, handle.clone()));
                    }
                }
                AgentEvent::Handle(h) => handle = Some(h),
                AgentEvent::Tokens(n) => {
                    let old = conversation_start.elapsed().as_secs() > realtime::CHECKPOINT_SECS;
                    if (n > realtime::CHECKPOINT_TOKENS || old) && !checkpoint_asked {
                        checkpoint_asked = true;
                        trace::note(L::Core, L::Live, "nhắc lưu handoff (phiên dài)", &format!("{n} token"));
                        if let Some(c) = conn.as_mut() {
                            let _ = c.live.send(realtime::text_turn(realtime::CHECKPOINT_ASK, true));
                        }
                    }
                }
                AgentEvent::Error(m) => {
                    trace::note(L::Live, L::Core, "Live báo lỗi", &m);
                    out.line('N', &format!("Live báo lỗi: {m}"))
                }
            }
        }
    }
}

/// Writes one event to memory; returns its id.
type Remember<'a> = dyn Fn(Kind, Option<i64>, &str, Option<&[u8]>) -> Option<i64> + 'a;

/// The user's sentence is complete: show it and remember it. The model
/// answers it already: if its last words never came, this is the request.
#[allow(clippy::too_many_arguments)]
fn finish_heard(
    heard: &mut Transcript,
    ledger: &Shared,
    post: &mut Vec<Reply>,
    task: &Option<Task>,
    out: &Out,
    request: &mut Option<i64>,
    remember: &Remember,
    prior: &mut String,
) {
    let t = heard.finish();
    heard.clear();
    if t.is_empty() {
        return;
    }
    if !ledger.lock().unwrap().counted() {
        hear(ledger, &t, clock().saturating_sub(BEFORE_HEARD), task, post);
    }
    if !prior.is_empty() {
        prior.push(' ');
    }
    prior.push_str(&t);
    ledger.lock().unwrap().worded(&t);
    out.line('U', &t);
    *request = remember(Kind::User, None, &t, None).or(*request);
}

/// A sentence of the user for the ledger. When it ends what the hands are
/// doing they stop at once, in the middle of a flight or a word; the ledger
/// has the reason.
fn hear(ledger: &Shared, text: &str, now: Ms, task: &Option<Task>, post: &mut Vec<Reply>) -> Said {
    let mut l = ledger.lock().unwrap();
    let (said, r) = l.heard(text, now);
    post.extend(r);
    if said == Said::Stop {
        brake(task);
    } else if l.cut() {
        state::stop();
    }
    said
}

fn brake(task: &Option<Task>) {
    state::stop();
    if let Some(t) = task {
        t.stop();
    }
}

/// Another session answers from now on: it knows none of the old calls.
fn forget_calls(ledger: &Shared, post: &mut [Reply]) {
    ledger.lock().unwrap().forget_all();
    for r in post {
        r.news = true;
    }
}

/// The board as the painter sees it when it looks again.
fn board_jpeg(b: &Board) -> Option<Vec<u8>> {
    let (w, h) = (1200usize, 750usize);
    let mut c = Canvas::new(w, h);
    let mut s = BoardSurface {
        fit: Fit::new(w, h),
        scale: 1.0,
        text: |t: &str, px: f64, bold: bool| yui_win::overlay::text_mask(t, px, bold),
    };
    b.render(&mut c, &mut s);
    let data =
        c.px.iter()
            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
            .collect();
    frame::jpeg(
        &Rgb {
            width: w,
            height: h,
            data,
        },
        88,
    )
    .ok()
}

/// A board order that the bar carries out by itself.
const BOARD_OP: &str = "board op ";

/// A board order waiting for the bar.
struct BoardWork {
    no: u64,
    text: String,
    /// Lines it has not answered yet.
    owed: usize,
    bad: Vec<String>,
    until: Instant,
}

/// A tool call as an order for the ledger. `shown`: when the newest picture
/// the model has was taken.
fn as_order(call: &ToolCall, shown: Ms) -> Result<Call, String> {
    let lines = call.arg("lines");
    let tool = call.name.clone();
    Ok(match tool.as_str() {
        "act" => Call {
            place: place(),
            ..deed::call(&call.id, &lines, shown)
        },
        "draw" => Call {
            id: call.id.clone(),
            key: format!("draw\n{}", deed::key(&lines)),
            tool,
            body: lines,
            seen: shown,
            ..Call::default()
        },
        "picture" => {
            let what = call.arg("what");
            if what.trim().is_empty() {
                return Err("picture: cần what, nói rõ vẽ gì".into());
            }
            Call {
                id: call.id.clone(),
                key: format!("picture\n{}", what.trim().to_lowercase()),
                tool,
                body: what.trim().to_string(),
                seen: shown,
                ..Call::default()
            }
        }
        "board" => {
            let op = call.arg("op");
            let key = match op.as_str() {
                "draw" => format!("board\n{}", deed::key(&lines)),
                "open" | "close" | "list" | "new" => format!("{BOARD_OP}{op}"),
                "save" | "load" => format!("{BOARD_OP}{op} {}", call.arg("name")),
                other => return Err(format!("board: không có op {other}")),
            };
            Call {
                id: call.id.clone(),
                key,
                tool,
                body: lines,
                seen: shown,
                // Opening twice is opening once; the bar says how it is.
                safe: op != "draw" && op != "new",
                ..Call::default()
            }
        }
        _ => Call {
            id: call.id.clone(),
            key: format!("{tool} {}", call.args),
            tool,
            body: call.args.to_string(),
            looks: true,
            seen: shown,
            ..Call::default()
        },
    })
}

/// The board paper's place on screen from the bar's state, if open.
fn board_view(j: &str) -> Option<(f64, f64, f64, f64)> {
    let v = serde_json::from_str::<Value>(j).ok()?;
    if v["open"].as_bool() != Some(true) {
        return None;
    }
    let a = v["view"].as_array()?;
    let n: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
    (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0).then(|| (n[0], n[1], n[2], n[3]))
}

/// The bar's board state (JSON) as a note for the model.
fn board_note(j: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(j) else {
        return format!("[Yui] BOARD: {j}");
    };
    let mut shapes: Vec<String> = Vec::new();
    // A picture is told by its things and their parts, not by its curves.
    let mut pictures: Vec<(String, Vec<String>)> = Vec::new();
    for l in v["shapes"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let mut w = l.splitn(3, ' ');
        let (id, verb) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
        if yui_core::pic::VERBS.contains(&verb) {
            let name = l.split('"').nth(1).unwrap_or("");
            let (thing, part) = name.split_once('/').unwrap_or((name, ""));
            let at = pictures.iter().position(|p| p.0 == thing).unwrap_or_else(|| {
                pictures.push((thing.to_string(), Vec::new()));
                pictures.len() - 1
            });
            if !part.is_empty() && pictures[at].1.len() < 14 {
                pictures[at].1.push(part.to_string());
            }
            continue;
        }
        // "@3 pen 1 2 3 4" -> "@3 pen"; keep labels.
        let label = l.split_once('"').map(|(_, t)| format!(" \"{t}")).unwrap_or_default();
        shapes.push(format!("{id} {verb}{label}"));
    }
    shapes.extend(
        pictures
            .into_iter()
            .map(|(n, p)| format!("picture \"{n}\" ({})", p.join(", "))),
    );
    format!(
        "[Yui] BOARD: {} {}; {} shapes{}{}. Saved boards: {}. Last: {}",
        if v["open"].as_bool() == Some(true) {
            "open"
        } else {
            "closed"
        },
        v["name"]
            .as_str()
            .map(|n| format!("\"{n}\""))
            .unwrap_or_else(|| "(unsaved)".into()),
        shapes.len(),
        if shapes.is_empty() { "" } else { ": " },
        shapes.join(", "),
        v["files"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
            .unwrap_or_default(),
        v["note"].as_str().unwrap_or(""),
    )
}

/// Whether `pid` is a running Yui (a PID reused by another program does
/// not count).
fn yui_alive(pid: u32) -> bool {
    focus::exe_name(pid).is_some_and(|n| n.eq_ignore_ascii_case("yui.exe"))
}

/// Whether Yui's words say it is about to do something on the computer
/// ("Để mình bấm…", "Mình sẽ mở…").
fn promises_action(said: &str) -> bool {
    let t = said.to_lowercase();
    [
        "để mình",
        "mình sẽ",
        "mình làm tiếp",
        "mình bấm",
        "mình mở",
        "mình gõ",
        "mình khoanh",
        "mình vẽ",
        "let me",
        "i'll",
        "i will",
    ]
    .iter()
    .any(|w| t.contains(w))
        && !t.trim_end().ends_with('?')
}

/// What the model is told about work a Yui left when it was killed.
fn recovery_text(p: &memory::Paused) -> String {
    let when = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64 - p.updated)
        .unwrap_or(0);
    let mut t = format!(
        "[Yui] RECOVERY: the last Yui was killed {} minutes ago while working; the work is paused. \
         Do not carry it on by yourself. In your first answer tell the user in one short sentence what was left \
         unfinished and ask if they want to continue. If they say continue (\"làm tiếp\"): read plan.md and state.md \
         with notes, look at the screen first, and go on from the unfinished step; never repeat steps blindly. \
         Call your tools in that same answer: saying what you will do does nothing. If the snapshot has running_tool, \
         Yui died while that tool ran: part of it may already have happened, so check the screen before redoing any of it.",
        when / 60
    );
    if let Some(h) = &p.handoff {
        t.push_str(&format!("\nLast handoff: {h}"));
    }
    if let Some(s) = &p.state_md {
        t.push_str(&format!("\nstate.md: {s}"));
    }
    if let Ok(v) = serde_json::from_str::<Value>(&p.snapshot) {
        if let (Some(tool), Some(res)) = (v["last_tool"].as_str(), v["last_result"].as_str()) {
            t.push_str(&format!(
                "\nAlready DONE before the kill (do not do it again): {tool}: {}",
                res.chars().take(600).collect::<String>()
            ));
        }
        if let Some(tool) = v["running_tool"].as_str() {
            t.push_str(&format!(
                "\nUnder way at the kill (may be partly done; check the screen): {tool} {}",
                v["running_args"]
            ));
        }
    }
    t.push_str("\nBefore you tell the user a result, read it off the screen (check) and say what it shows.");
    if !p.snapshot.is_empty() {
        let snap: String = p.snapshot.chars().take(4000).collect();
        t.push_str(&format!("\nLast snapshot: {snap}"));
    }
    t
}

fn notes(mem: Option<&Memory>, call: &ToolCall) -> Value {
    let Some(m) = mem else {
        return json!({ "result": "bộ nhớ không mở được", "ok": false });
    };
    let path = call.arg("path");
    let r = match call.arg("op").as_str() {
        "read" => m.read(&path).map(|b| b.unwrap_or_else(|| "(trống)".into())),
        "write" => m.write(&path, &call.arg("text")).map(|_| "đã ghi".to_string()),
        "patch" => m
            .patch(&path, &call.arg("find"), &call.arg("text"))
            .map(|_| "đã sửa".to_string()),
        _ => m.list().map(|v| {
            if v.is_empty() {
                "(chưa có file nào)".to_string()
            } else {
                v.iter()
                    .map(|(p, n)| format!("{p} ({n} ký tự)"))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        }),
    };
    match r {
        Ok(t) => json!({ "result": t, "ok": true }),
        Err(e) => json!({ "result": format!("lỗi: {e}"), "ok": false }),
    }
}
