//! `yui listen`: hear the user (plan 3.1–3.3).
//!
//! The microphone is opened once and stays open. Yui's own voice detector
//! (yui_core::voice::Vad) runs on every frame on this machine; only the
//! speech itself, from a little before it starts until it ends, goes to
//! Gemini's live transcription, which sends early guesses while the user
//! speaks and the final text when they pause. If the live model cannot be
//! used, the whole utterance goes as one WAV to a small model instead.
//!
//! Alone (`yui listen`) it prints what it hears and stops after one
//! sentence (`--keep` to go on). For the command bar (`yui listen --bar`)
//! it speaks a line protocol on stdout and takes `on` / `off` / `quit` on
//! stdin:
//!
//! ```text
//! L b0 b1 b2 b3 s   the four bars 0..1 and 1 while speaking (about 30/s)
//! S                 the user started speaking
//! I <text>          what has been heard so far (early, may change)
//! F <text>          the sentence, final
//! X                 the sound was not speech (nothing to do)
//! N <note>          for the user: the microphone is ready, fallback, ...
//! E <error>         the microphone is missing or failed
//! ```

use std::io::{BufRead, Write};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

use yui_brain::gemini::Gemini;
use yui_brain::live::{self, Live, LiveEvent};
use yui_core::voice::{self, Transcript, Vad, VadOut};
use yui_win::mic::{self, MicNews};

use crate::Args;

/// Shorter voiced sound than this, with nothing heard, is a cough or a
/// click, not a command.
const MIN_VOICED_MS: u32 = 240;
/// Audio goes up in chunks of this many samples (100 ms).
const CHUNK: usize = 1600;
/// After the speech ends (700 ms of quiet), hold this long more for the
/// user to go on: about 1.2 s of quiet in all ends a sentence.
const HOLD_MS: u64 = 500;
/// After the speech ends: wait this long with no new text before taking
/// what has been heard...
const SETTLE_MS: u64 = 500;
/// ...and never longer than this for the final text.
const FINAL_WAIT_MS: u64 = 2500;
/// A live session lasts at most 10 minutes: renew it before.
const SESSION_MAX: Duration = Duration::from_secs(9 * 60);
/// Close an idle session after this long without the bar listening.
const IDLE_CLOSE: Duration = Duration::from_secs(90);
/// Connection failures in a row before the fallback is used for good.
const LIVE_GIVE_UP: u32 = 3;

enum Ctl {
    On,
    Off,
    Quit,
}

struct Out {
    bar: bool,
    last_interim: String,
}

impl Out {
    fn line(&mut self, kind: char, text: &str) {
        let text = text.replace(['\n', '\r'], " ");
        let mut o = std::io::stdout().lock();
        if self.bar {
            let _ = writeln!(o, "{kind} {text}");
        } else {
            match kind {
                'S' => {
                    let _ = writeln!(o, "🎤 ...");
                }
                'I' => {
                    if text != self.last_interim {
                        let _ = writeln!(o, "   … {text}");
                        self.last_interim = text;
                    }
                }
                'F' => {
                    let _ = writeln!(o, "✅ Nghe được: {text}");
                    self.last_interim.clear();
                }
                'X' => {
                    let _ = writeln!(o, "   (không phải tiếng nói)");
                }
                'N' => {
                    let _ = writeln!(o, "ℹ {text}");
                }
                'E' => {
                    let _ = writeln!(o, "✗ {text}");
                }
                _ => {}
            }
        }
        let _ = o.flush();
    }

    fn level(&mut self, b: [f32; 4], speaking: bool) {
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

/// One sentence being heard.
struct Utter {
    audio: Vec<i16>,
    /// Not yet sent to the live session.
    unsent: Vec<i16>,
    ended_at: Option<Instant>,
    /// activityStart sent for the part being spoken.
    start_sent: bool,
    end_sent: bool,
    turn_done: bool,
    voiced_ms: u32,
    last_text: Instant,
    transcript: Transcript,
    /// The live session broke during this sentence: use the fallback.
    live_broke: bool,
}

impl Utter {
    fn new(pre: Vec<i16>) -> Utter {
        Utter {
            unsent: pre.clone(),
            audio: pre,
            ended_at: None,
            start_sent: false,
            end_sent: false,
            turn_done: false,
            voiced_ms: 0,
            last_text: Instant::now(),
            transcript: Transcript::default(),
            live_broke: false,
        }
    }
}

fn controls(bar: bool) -> Receiver<Ctl> {
    let (tx, rx) = mpsc::channel();
    if bar {
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                let c = match line.trim() {
                    "on" => Ctl::On,
                    "off" => Ctl::Off,
                    "quit" => Ctl::Quit,
                    _ => continue,
                };
                if tx.send(c).is_err() {
                    return;
                }
            }
            // The bar is gone.
            let _ = tx.send(Ctl::Quit);
        });
    } else {
        let _ = tx.send(Ctl::On);
        // Keep the sender alive.
        std::mem::forget(tx);
    }
    rx
}

/// Open a live session in the background: keys in turn, from `first`.
fn connect(keys: Vec<String>, first: usize) -> Receiver<Result<Live, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let model = live::model();
        let langs = live::languages();
        let mut last = String::from("không có khóa");
        for i in 0..keys.len() {
            let key = &keys[(first + i) % keys.len()];
            match Live::connect(key, &model, &langs) {
                Ok(mut l) => {
                    // Wait for setupComplete (or an error).
                    let t0 = Instant::now();
                    let mut ev = Vec::new();
                    let mut err = None;
                    while !l.ready() && t0.elapsed() < Duration::from_secs(5) {
                        ev.clear();
                        if let Err(e) = l.poll(&mut ev) {
                            err = Some(e);
                            break;
                        }
                        if let Some(LiveEvent::Error(m)) = ev.iter().find(|e| matches!(e, LiveEvent::Error(_))) {
                            err = Some(m.clone());
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    if l.ready() {
                        let _ = tx.send(Ok(l));
                        return;
                    }
                    last = err.unwrap_or_else(|| "máy chủ không trả lời cấu hình".into());
                }
                Err(e) => last = e,
            }
        }
        let _ = tx.send(Err(last));
    });
    rx
}

/// A 16 kHz mono 16-bit WAV file's samples.
pub(crate) fn read_wav(path: &str) -> Result<Vec<i16>, String> {
    let b = std::fs::read(path).map_err(|e| format!("không đọc được {path}: {e}"))?;
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(format!("{path} không phải WAV"));
    }
    let mut i = 12;
    let mut fmt_ok = false;
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let len = u32::from_le_bytes([b[i + 4], b[i + 5], b[i + 6], b[i + 7]]) as usize;
        let body = &b[i + 8..(i + 8 + len).min(b.len())];
        if id == b"fmt " && body.len() >= 16 {
            let ch = u16::from_le_bytes([body[2], body[3]]);
            let rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            let bits = u16::from_le_bytes([body[14], body[15]]);
            if ch != 1 || rate != voice::RATE || bits != 16 {
                return Err(format!(
                    "{path}: cần WAV 16 kHz, mono, 16 bit (đang là {rate} Hz, {ch} kênh, {bits} bit)"
                ));
            }
            fmt_ok = true;
        }
        if id == b"data" && fmt_ok {
            return Ok(body.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect());
        }
        i += 8 + len + (len & 1);
    }
    Err(format!("{path}: không có dữ liệu âm thanh"))
}

pub fn main(args: &Args) -> ExitCode {
    let bar = args.bar;
    let keep = args.keep || bar;
    let mut out = Out {
        bar,
        last_interim: String::new(),
    };
    let brain = match Gemini::from_env() {
        Ok(g) => std::sync::Arc::new(g),
        Err(e) => {
            out.line('E', &e);
            return ExitCode::from(1);
        }
    };
    let keys = brain.keys();
    let mut use_live = std::env::var("YUI_STT_MODE")
        .map(|m| m.trim() != "batch")
        .unwrap_or(true);

    let (atx, arx) = mpsc::channel::<Vec<i16>>();
    let (ntx, nrx) = mpsc::channel::<MicNews>();
    // A WAV file instead of the microphone (for testing): played in real
    // time, then two seconds of silence, then the end.
    let _mic = match &args.arg {
        Some(path) => {
            let samples = match read_wav(path) {
                Ok(s) => s,
                Err(e) => {
                    out.line('E', &e);
                    return ExitCode::from(3);
                }
            };
            let _ = ntx.send(MicNews::Opened);
            std::thread::spawn(move || {
                let silence = vec![0i16; voice::RATE as usize * 2];
                for c in samples.chunks(voice::FRAME).chain(silence.chunks(voice::FRAME)) {
                    if atx.send(c.to_vec()).is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                // Keep the channel open a little for the final text.
                std::thread::sleep(Duration::from_secs(8));
            });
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
    if !bar {
        println!("🎤 Yui đang nghe, nói một câu (Ctrl+C để thoát)...");
    }

    let mut vad = Vad::new();
    let mut active = false;
    let mut idle_since = Instant::now();
    let mut live: Option<(Live, Instant)> = None;
    let mut connecting: Option<Receiver<Result<Live, String>>> = None;
    let mut live_fails = 0u32;
    let mut utter: Option<Utter> = None;
    let (ftx, frx) = mpsc::channel::<Result<String, String>>();
    let mut last_level = Instant::now();
    let mut vout = Vec::new();
    let mut events = Vec::new();
    // The session may repeat earlier sentences in each final text: what
    // was handed on already (`said`) is cut off the front.
    let mut said = String::new();
    let mut last_final = String::new();

    loop {
        // Orders from the bar.
        loop {
            match ctl.try_recv() {
                Ok(Ctl::On) => {
                    if !active {
                        active = true;
                        vad.reset();
                    }
                }
                Ok(Ctl::Off) => {
                    if active {
                        active = false;
                        idle_since = Instant::now();
                        utter = None;
                        vad.reset();
                        out.level([0.0; 4], false);
                    }
                }
                Ok(Ctl::Quit) => return ExitCode::SUCCESS,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return ExitCode::SUCCESS,
            }
        }
        while let Ok(n) = nrx.try_recv() {
            match n {
                MicNews::Opened => out.line('N', "micro sẵn sàng"),
                MicNews::Trouble(e) => out.line('E', &e),
            }
        }

        // The live session: keep one ready while listening.
        if use_live {
            if let Some(rx) = &connecting {
                match rx.try_recv() {
                    Ok(Ok(l)) => {
                        live = Some((l, Instant::now()));
                        said.clear();
                        last_final.clear();
                        connecting = None;
                        live_fails = 0;
                    }
                    Ok(Err(e)) => {
                        connecting = None;
                        live_fails += 1;
                        if live_fails >= LIVE_GIVE_UP {
                            use_live = false;
                            out.line(
                                'N',
                                &format!("không dùng được nghe trực tiếp ({e}); chuyển sang nghe cả câu rồi chép"),
                            );
                        }
                        if let Some(u) = &mut utter {
                            u.live_broke = true;
                        }
                    }
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Disconnected) => connecting = None,
                }
            }
            let stale = live
                .as_ref()
                .is_some_and(|(_, t)| t.elapsed() > SESSION_MAX && utter.is_none());
            let idle = !active && idle_since.elapsed() > IDLE_CLOSE && utter.is_none();
            if (stale || idle)
                && let Some((l, _)) = live.take()
            {
                l.close();
            }
            if active && live.is_none() && connecting.is_none() && !keys.is_empty() {
                connecting = Some(connect(keys.clone(), live_fails as usize));
            }
        }

        // Audio.
        match arx.recv_timeout(Duration::from_millis(15)) {
            Ok(chunk) => {
                vout.clear();
                vad.push(&chunk, &mut vout);
                if active && last_level.elapsed() >= Duration::from_millis(33) {
                    last_level = Instant::now();
                    out.level(vad.bands(), vad.speaking());
                }
                if active {
                    for o in vout.drain(..) {
                        match o {
                            VadOut::Start(pre) => match &mut utter {
                                // Speaking again before the last words were
                                // taken: the same sentence goes on.
                                Some(u) => {
                                    u.audio.extend_from_slice(&pre);
                                    u.unsent.extend_from_slice(&pre);
                                    u.ended_at = None;
                                    u.start_sent = false;
                                    u.end_sent = false;
                                    u.turn_done = false;
                                }
                                None => {
                                    utter = Some(Utter::new(pre));
                                    out.line('S', "");
                                }
                            },
                            VadOut::Audio(a) => {
                                if let Some(u) = &mut utter {
                                    u.audio.extend_from_slice(&a);
                                    u.unsent.extend_from_slice(&a);
                                }
                            }
                            VadOut::End { voiced_ms } => {
                                if let Some(u) = &mut utter {
                                    u.voiced_ms += voiced_ms;
                                    u.ended_at = Some(Instant::now());
                                    u.last_text = Instant::now();
                                }
                            }
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                if args.arg.is_some() {
                    // The test file is over.
                    return ExitCode::SUCCESS;
                }
                out.line('E', "micro đã tắt");
                return ExitCode::from(1);
            }
        }

        // Up to the live session, and back.
        if let (Some(u), Some((l, _))) = (&mut utter, &mut live)
            && l.ready()
            && !u.live_broke
        {
            let mut broke = None;
            if !u.start_sent && !u.unsent.is_empty() {
                match l.start_activity() {
                    Ok(()) => u.start_sent = true,
                    Err(e) => broke = Some(e),
                }
            }
            while broke.is_none()
                && u.start_sent
                && (u.unsent.len() >= CHUNK || (u.ended_at.is_some() && !u.unsent.is_empty()))
                || (u.ended_at.is_some() && !u.unsent.is_empty())
            {
                let n = u.unsent.len().min(CHUNK);
                let part: Vec<i16> = u.unsent.drain(..n).collect();
                if let Err(e) = l.send_audio(&part) {
                    broke = Some(e);
                    break;
                }
            }
            if broke.is_none() && u.start_sent && u.ended_at.is_some() && !u.end_sent {
                match l.end_audio() {
                    Ok(()) => u.end_sent = true,
                    Err(e) => broke = Some(e),
                }
            }
            if let Some(e) = broke {
                u.live_broke = true;
                out.line('N', &format!("mất kết nối nghe: {e}"));
                live = None;
            }
        }
        if let Some((l, _)) = &mut live {
            events.clear();
            let r = l.poll(&mut events);
            for e in events.drain(..) {
                let Some(u) = &mut utter else { continue };
                match e {
                    LiveEvent::Interim(t) => {
                        u.transcript.interim(voice::strip_said(&said, &t));
                        u.last_text = Instant::now();
                        out.line('I', &u.transcript.text());
                    }
                    LiveEvent::Final(t) => {
                        u.transcript.commit(voice::strip_said(&said, &t));
                        last_final = t;
                        u.last_text = Instant::now();
                        out.line('I', &u.transcript.text());
                    }
                    LiveEvent::TurnDone => u.turn_done = true,
                    LiveEvent::Error(m) => {
                        u.live_broke = true;
                        out.line('N', &format!("lỗi nghe trực tiếp: {m}"));
                    }
                    LiveEvent::Ready | LiveEvent::GoAway => {}
                }
            }
            if let Err(e) = r {
                if let Some(u) = &mut utter {
                    u.live_broke = true;
                    out.line('N', &e);
                }
                live = None;
            }
        }

        // The sentence is over: hand it on.
        let finished = utter.as_ref().is_some_and(|u| {
            let Some(end) = u.ended_at else { return false };
            let waited = end.elapsed().as_millis() as u64;
            // A pause in the middle of a sentence: give the user a moment
            // to go on before the sentence is taken.
            if waited < HOLD_MS {
                return false;
            }
            let no_live = !use_live || u.live_broke || (live.is_none() && connecting.is_none());
            if no_live {
                return true;
            }
            if !u.end_sent {
                // Still connecting: give it the same patience.
                return waited > FINAL_WAIT_MS * 2;
            }
            u.turn_done && !u.transcript.is_empty()
                || (!u.transcript.is_empty() && u.last_text.elapsed().as_millis() as u64 > SETTLE_MS)
                || waited > FINAL_WAIT_MS
        });
        if finished && let Some(u) = utter.take() {
            said = last_final.clone();
            let heard = u.transcript.finish();
            if !heard.is_empty() {
                out.line('F', &heard);
                if !keep {
                    return ExitCode::SUCCESS;
                }
            } else if u.voiced_ms < MIN_VOICED_MS {
                out.line('X', "");
            } else if use_live && !u.live_broke && u.end_sent {
                // The live model heard no words.
                out.line('X', "");
            } else {
                // Fallback: the whole sentence to a small model.
                let brain = std::sync::Arc::clone(&brain);
                let tx = ftx.clone();
                let wav = voice::wav(&u.audio);
                std::thread::spawn(move || {
                    let _ = tx.send(brain.transcribe(&wav));
                });
            }
        }
        while let Ok(r) = frx.try_recv() {
            match r {
                Ok(t) if !voice::clean(&t).is_empty() => {
                    out.line('F', &voice::clean(&t));
                    if !keep {
                        return ExitCode::SUCCESS;
                    }
                }
                Ok(_) => out.line('X', ""),
                Err(e) => out.line('N', &format!("không chép được lời: {e}")),
            }
        }
    }
}
