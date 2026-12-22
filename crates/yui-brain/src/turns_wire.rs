//! The live half of [`crate::turns`]: hearing the user as text, asking the
//! model with a fresh screenshot, and the messages in between. Used exactly
//! like a [`crate::live::Live`] session.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use yui_core::trace::{self, Lane as L};
use yui_core::voice::{self, Transcript};

use crate::gemini::Gemini;
use crate::live::{self, Live, LiveEvent};
use crate::turns::{Book, HERE, mixed, models, tools};

/// After a tool: how long to wait for a screenshot that shows what it did,
/// before the one at hand is taken.
const FRESH: Duration = Duration::from_millis(900);
/// Audio goes to the transcriber in pieces of 100 ms.
const PIECE: usize = 1600;
/// The words after the user stopped: once some came and no more follow, and
/// at most.
const WORDS_SETTLE: Duration = Duration::from_millis(250);
const WORDS_MOST: Duration = Duration::from_millis(2500);
/// No sign of an answer for this long: another key is asked as well, and
/// whichever speaks first is listened to.
const HEDGE: Duration = Duration::from_millis(2000);
/// Asked at the same time, at most.
const AT_ONCE: usize = 3;
/// A key out of quota is left alone this long.
const REST: Duration = Duration::from_secs(60);

enum Got {
    Chunk(Value),
    End(Result<(), String>),
}

/// One answer, asked of one or more slots.
struct Stream {
    body: Arc<Value>,
    rx: Receiver<(usize, Got)>,
    tx: mpsc::Sender<(usize, Got)>,
    /// Slots in the order they are asked, and how many were.
    slots: Vec<String>,
    asked: usize,
    running: usize,
    /// The one that spoke first; the others are not listened to.
    winner: Option<usize>,
    stop: Arc<AtomicBool>,
    last_ask: Instant,
    since: Instant,
    errors: Vec<String>,
}

impl Stream {
    fn ask_next(&mut self, brain: &Arc<Gemini>) {
        let n = self.asked;
        let Some(slot) = self.slots.get(n).cloned() else { return };
        self.asked += 1;
        self.running += 1;
        self.last_ask = Instant::now();
        let (tx, stop) = (self.tx.clone(), Arc::clone(&self.stop));
        let (brain, body) = (Arc::clone(brain), Arc::clone(&self.body));
        std::thread::spawn(move || {
            let r = brain.stream_raw(&slot, &body, &mut |v| {
                !stop.load(Ordering::SeqCst) && tx.send((n, Got::Chunk(v.clone()))).is_ok()
            });
            let _ = tx.send((n, Got::End(r.map(|_| ()))));
        });
    }
}

enum Heard {
    Soon(String),
    Sure(String),
    /// The sentence is complete (empty: no words in it).
    Done(String),
}

/// The user's voice as text, while they speak: the transcribing Live model,
/// or the whole sentence at once when that cannot be used.
struct Ear {
    brain: Arc<Gemini>,
    live: Option<Live>,
    opening: Option<Receiver<Result<Live, String>>>,
    /// The sentence being heard: all of it, and how much was sent.
    audio: Vec<i16>,
    sent: usize,
    on: bool,
    started: bool,
    ended: Option<Instant>,
    end_sent: bool,
    turn_over: bool,
    words: Transcript,
    last_word: Instant,
    broke: bool,
    whole: Option<Receiver<Result<String, String>>>,
    /// What this session heard last (some repeat it).
    said: String,
    last_final: String,
}

/// Open a transcribing session: keys in turn.
fn open_ear(keys: &[String]) -> Result<Live, String> {
    let mut last = String::from("không có khoá");
    let one = |key: &str| -> Result<Live, String> {
        let mut l = Live::connect(key, &live::model(), &live::languages())?;
        let t0 = Instant::now();
        let mut ev = Vec::new();
        while !l.ready() {
            l.poll(&mut ev)?;
            if let Some(LiveEvent::Error(m)) = ev.iter().find(|e| matches!(e, LiveEvent::Error(_))) {
                return Err(m.clone());
            }
            if t0.elapsed() > Duration::from_secs(4) {
                return Err("máy chủ nghe không trả lời".to_string());
            }
        }
        Ok(l)
    };
    for key in keys {
        match one(key) {
            Ok(l) => return Ok(l),
            Err(e) => last = e,
        }
    }
    Err(last)
}

impl Ear {
    fn new(brain: Arc<Gemini>) -> Ear {
        Ear {
            brain,
            live: None,
            opening: None,
            audio: Vec::new(),
            sent: 0,
            on: false,
            started: false,
            ended: None,
            end_sent: false,
            turn_over: false,
            words: Transcript::default(),
            last_word: Instant::now(),
            broke: false,
            whole: None,
            said: String::new(),
            last_final: String::new(),
        }
    }

    fn start(&mut self) {
        // The last sentence is being written out as a whole: this is a new
        // one, and its words are not waited for any more.
        if !self.on || self.whole.is_some() {
            self.on = true;
            self.audio.clear();
            self.sent = 0;
            self.words = Transcript::default();
            self.broke = false;
            self.whole = None;
        }
        // Speaking again before the last words were taken: the same
        // sentence goes on.
        self.started = false;
        self.ended = None;
        self.end_sent = false;
        self.turn_over = false;
        if self.live.is_none() && self.opening.is_none() {
            let (tx, rx) = mpsc::channel();
            let keys = self.brain.keys();
            std::thread::spawn(move || {
                let _ = tx.send(open_ear(&keys));
            });
            self.opening = Some(rx);
        }
    }

    fn opened(&mut self) {
        let Some(rx) = &self.opening else { return };
        match rx.try_recv() {
            Ok(Ok(l)) => {
                self.live = Some(l);
                self.said.clear();
                self.opening = None;
            }
            Ok(Err(e)) => {
                trace::note(L::Live, L::Core, "nghe trực tiếp không mở được, chép cả câu", &e);
                self.broke = true;
                self.opening = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.opening = None,
        }
    }

    /// Send what was said since the last time.
    fn up(&mut self) -> Result<(), String> {
        let Some(l) = &mut self.live else { return Ok(()) };
        if !self.started && self.sent < self.audio.len() {
            l.start_activity()?;
            self.started = true;
        }
        while self.started
            && (self.audio.len() - self.sent >= PIECE || self.ended.is_some() && self.sent < self.audio.len())
        {
            let to = (self.sent + PIECE).min(self.audio.len());
            l.send_audio(&self.audio[self.sent..to])?;
            self.sent = to;
        }
        if self.started && self.ended.is_some() && !self.end_sent {
            l.end_audio()?;
            self.end_sent = true;
        }
        Ok(())
    }

    fn down(&mut self, out: &mut Vec<Heard>) {
        let Some(l) = &mut self.live else { return };
        let mut ev = Vec::new();
        let alive = l.poll(&mut ev);
        for e in ev {
            match e {
                LiveEvent::Interim(t) if self.on => {
                    let t = voice::strip_said(&self.said, &t).to_string();
                    self.words.interim(&t);
                    self.last_word = Instant::now();
                    out.push(Heard::Soon(t));
                }
                LiveEvent::Final(t) if self.on => {
                    let new = voice::strip_said(&self.said, &t).to_string();
                    self.last_final = t;
                    self.words.commit(&new);
                    self.last_word = Instant::now();
                    out.push(Heard::Sure(new));
                }
                LiveEvent::TurnDone => self.turn_over = true,
                LiveEvent::Error(_) => self.broke = true,
                _ => {}
            }
        }
        if alive.is_err() {
            self.live = None;
            self.broke |= self.on;
        }
    }

    fn poll(&mut self) -> Vec<Heard> {
        let mut out = Vec::new();
        self.opened();
        if self.on && !self.broke && self.up().is_err() {
            self.broke = true;
            self.live = None;
        }
        self.down(&mut out);
        if let Some(rx) = &self.whole {
            let text = match rx.try_recv() {
                Err(TryRecvError::Empty) => return out,
                Ok(Ok(t)) => voice::clean(&t),
                Ok(Err(e)) => {
                    trace::note(L::Live, L::Core, "không chép được lời", &e);
                    String::new()
                }
                Err(TryRecvError::Disconnected) => String::new(),
            };
            self.whole = None;
            self.on = false;
            if !text.is_empty() {
                out.push(Heard::Sure(text.clone()));
            }
            out.push(Heard::Done(text));
            return out;
        }
        let Some(end) = self.ended.filter(|_| self.on) else {
            return out;
        };
        let have = !self.words.is_empty();
        let quiet = self.last_word.elapsed() > WORDS_SETTLE && end.elapsed() > WORDS_SETTLE;
        if have && (self.turn_over || quiet) {
            self.said = self.last_final.clone();
            self.on = false;
            out.push(Heard::Done(self.words.finish()));
        } else if !have && (self.broke || end.elapsed() > WORDS_MOST) {
            if self.end_sent && !self.broke {
                // It listened and heard no words.
                self.on = false;
                out.push(Heard::Done(String::new()));
            } else {
                let (tx, rx) = mpsc::channel();
                let (brain, wav) = (Arc::clone(&self.brain), voice::wav(&self.audio));
                std::thread::spawn(move || {
                    let _ = tx.send(brain.transcribe(&wav));
                });
                self.whole = Some(rx);
            }
        }
        out
    }
}

pub struct Turns {
    brain: Arc<Gemini>,
    book: Book,
    ear: Ear,
    system: String,
    tools: Value,
    /// The newest screenshot (base64) and when it came.
    screen: Option<(String, Instant)>,
    /// Ask as soon as the screenshot is newer than this.
    ask: Option<Instant>,
    stream: Option<Stream>,
    out: Vec<String>,
    /// Slots out of quota, and until when.
    resting: HashMap<String, Instant>,
    /// The slot that answered last goes first.
    good: Option<String>,
}

impl Turns {
    pub fn new(brain: Arc<Gemini>) -> Turns {
        Turns {
            ear: Ear::new(Arc::clone(&brain)),
            brain,
            book: Book::default(),
            system: format!("{}{HERE}", crate::realtime::live_system()),
            tools: tools(),
            screen: None,
            ask: None,
            stream: None,
            out: vec![json!({ "setupComplete": {} }).to_string()],
            resting: HashMap::new(),
            good: None,
        }
    }

    /// The same messages a Live session takes.
    pub fn send(&mut self, msg: String) -> Result<(), String> {
        let mut v: Value = serde_json::from_str(&msg).map_err(|e| e.to_string())?;
        if let Some(d) = v.pointer_mut("/realtimeInput/video/data") {
            if let Value::String(s) = d.take() {
                self.screen = Some((s, Instant::now()));
            }
        } else if v.pointer("/realtimeInput/activityStart").is_some() {
            self.ear.start();
        } else if v.pointer("/realtimeInput/activityEnd").is_some() {
            self.ear.ended = Some(Instant::now());
        } else if let Some(c) = v.get("clientContent") {
            let text = c.pointer("/turns/0/parts/0/text").and_then(Value::as_str).unwrap_or("");
            let image = c.pointer("/turns/0/parts/1/inlineData/data").and_then(Value::as_str);
            if let Some(i) = image {
                self.book.closeup(text, i);
            } else if c["turnComplete"] == true {
                let text = text.to_string();
                self.said(&text);
            } else {
                self.book.note(text);
            }
        } else if let Some(r) = v.pointer_mut("/toolResponse/functionResponses/0") {
            let id = r["id"].as_str().unwrap_or("").to_string();
            let reads = r["name"] == "notes";
            let mut body = r["response"].take();
            let quiet = body["scheduling"] == "SILENT" && !reads;
            if let Some(o) = body.as_object_mut() {
                o.remove("scheduling");
            }
            if self.book.result(&id, body, !quiet) {
                self.ask = Some(Instant::now());
            }
        }
        Ok(())
    }

    pub fn send_audio(&mut self, samples: &[i16]) -> Result<(), String> {
        self.ear.audio.extend_from_slice(samples);
        Ok(())
    }

    pub fn end_audio(&mut self) -> Result<(), String> {
        self.ear.ended = Some(Instant::now());
        Ok(())
    }

    fn cancelled(&mut self, gone: Vec<String>) {
        if !gone.is_empty() {
            self.out
                .push(json!({ "toolCallCancellation": { "ids": gone } }).to_string());
        }
    }

    /// Words to be answered: what is under way gives way to them.
    fn said(&mut self, text: &str) {
        self.hush();
        let gone = self.book.say(text);
        self.cancelled(gone);
        // Any screenshot will do: nothing was done meanwhile.
        self.ask = Instant::now()
            .checked_sub(Duration::from_secs(60))
            .or(Some(Instant::now()));
    }

    /// Stop the answer that is coming in.
    fn hush(&mut self) {
        self.ask = None;
        if let Some(s) = self.stream.take() {
            s.stop.store(true, Ordering::SeqCst);
            let gone = self.book.interrupt();
            self.out
                .push(json!({ "serverContent": { "interrupted": true } }).to_string());
            self.cancelled(gone);
        }
    }

    /// Slots to try: the one that answered last first, those out of quota
    /// only when there is nothing else.
    fn slots(&mut self) -> Vec<String> {
        let now = Instant::now();
        self.resting.retain(|_, t| *t > now);
        let mut slots = mixed(&self.brain.slots(&models()));
        if slots.iter().any(|s| !self.resting.contains_key(s)) {
            slots.retain(|s| !self.resting.contains_key(s));
        }
        if let Some(i) = self.good.as_ref().and_then(|g| slots.iter().position(|s| s == g)) {
            let g = slots.remove(i);
            slots.insert(0, g);
        }
        slots
    }

    fn start(&mut self) {
        self.ask = None;
        if !self.book.may_ask() {
            let stop = "Việc này dài quá nên mình tạm dừng ở đây. Bạn bảo \"làm tiếp\" thì mình làm tiếp nhé.";
            self.out
                .push(json!({ "serverContent": { "outputTranscription": { "text": stop } } }).to_string());
            self.out
                .push(json!({ "serverContent": { "turnComplete": true } }).to_string());
            return;
        }
        let screen = self.screen.as_ref().map(|s| s.0.as_str());
        let body = self.book.request(&self.system, &self.tools, screen);
        let slots = self.slots();
        trace::hop(
            L::Core,
            L::Live,
            "hỏi model (giả live)",
            None,
            Some(body.to_string().len()),
            "",
        );
        self.book.begin_answer();
        let (tx, rx) = mpsc::channel();
        let mut s = Stream {
            body: Arc::new(body),
            rx,
            tx,
            slots,
            asked: 0,
            running: 0,
            winner: None,
            stop: Arc::new(AtomicBool::new(false)),
            last_ask: Instant::now(),
            since: Instant::now(),
            errors: Vec::new(),
        };
        s.ask_next(&self.brain);
        self.stream = Some(s);
    }

    fn read_stream(&mut self) {
        let Some(s) = &mut self.stream else { return };
        let mut over: Option<Result<(), String>> = None;
        while let Ok((n, g)) = s.rx.try_recv() {
            match g {
                Got::Chunk(v) if s.winner.is_none_or(|w| w == n) => {
                    if s.winner.is_none() {
                        s.winner = Some(n);
                        self.good = s.slots.get(n).cloned();
                        let ms = s.since.elapsed().as_secs_f64() * 1000.0;
                        trace::hop(
                            L::Live,
                            L::Core,
                            "mẩu trả lời đầu tiên (giả live)",
                            Some(ms),
                            None,
                            &format!("khoá thứ {} được hỏi", n + 1),
                        );
                    }
                    self.out.extend(self.book.chunk(&v));
                }
                Got::Chunk(_) => {}
                Got::End(r) => {
                    s.running -= 1;
                    if s.winner == Some(n) {
                        over = Some(r);
                    } else if let Err(e) = r {
                        let slot = s.slots.get(n).cloned().unwrap_or_default();
                        let model = crate::gemini::split_slot(&slot).0.to_string();
                        trace::note(
                            L::Live,
                            L::Core,
                            "một khoá không trả lời (giả live)",
                            &format!("{model}: {e}"),
                        );
                        if Gemini::quota_wait(&e).is_some() {
                            self.resting.insert(slot, Instant::now() + REST);
                        }
                        s.errors.push(format!("{model}: {e}"));
                    } else if s.winner.is_none() {
                        // It ended without a word: an answer all the same.
                        s.winner = Some(n);
                        over = Some(Ok(()));
                    }
                }
            }
        }
        if s.winner.is_none() && over.is_none() {
            if s.running == 0 && s.asked >= s.slots.len() {
                over = Some(Err(s.errors.join("; ")));
            } else if s.running == 0 || s.running < AT_ONCE && s.last_ask.elapsed() >= HEDGE {
                s.ask_next(&self.brain);
            }
        }
        let Some(r) = over else { return };
        s.stop.store(true, Ordering::SeqCst);
        self.stream = None;
        if let Err(e) = r {
            let m = Gemini::quota_message(&e).unwrap_or(e);
            self.out.push(json!({ "error": { "message": m } }).to_string());
        }
        let again = self.book.end_answer();
        self.out
            .push(json!({ "serverContent": { "turnComplete": true } }).to_string());
        if again {
            self.ask = Some(Instant::now());
        }
    }

    pub fn poll_raw(&mut self, out: &mut Vec<String>) -> Result<(), String> {
        for h in self.ear.poll() {
            match h {
                // Real words, not a cough: now they cut in.
                Heard::Soon(t) => {
                    self.hush();
                    self.out
                        .push(json!({ "serverContent": { "interimInputTranscription": { "text": t } } }).to_string());
                }
                Heard::Sure(t) => {
                    self.hush();
                    self.out
                        .push(json!({ "serverContent": { "inputTranscription": { "text": t } } }).to_string());
                }
                Heard::Done(t) if !t.trim().is_empty() => self.said(&t),
                Heard::Done(_) => {}
            }
        }
        self.read_stream();
        if let Some(since) = self.ask
            && self.stream.is_none()
            && !self.ear.on
            && (self.screen.as_ref().is_some_and(|s| s.1 >= since) || since.elapsed() >= FRESH)
        {
            self.start();
        }
        out.append(&mut self.out);
        Ok(())
    }

    pub fn close(self) {
        if let Some(s) = &self.stream {
            s.stop.store(true, Ordering::SeqCst);
        }
        if let Some(l) = self.ear.live {
            l.close();
        }
    }
}

/// Who is at the other end. Both take and give the same messages; only
/// this tells them apart.
pub enum Talker {
    /// One Live session that hears, sees and speaks.
    Live(Box<Live>),
    /// The same talk in turns: a transcriber and a picture model.
    Turns(Box<Turns>),
}

impl Talker {
    pub fn ready(&self) -> bool {
        match self {
            Talker::Live(l) => l.ready(),
            Talker::Turns(_) => true,
        }
    }

    pub fn send(&mut self, msg: String) -> Result<(), String> {
        match self {
            Talker::Live(l) => l.send(msg),
            Talker::Turns(t) => t.send(msg),
        }
    }

    pub fn send_audio(&mut self, samples: &[i16]) -> Result<(), String> {
        match self {
            Talker::Live(l) => l.send_audio(samples),
            Talker::Turns(t) => t.send_audio(samples),
        }
    }

    pub fn end_audio(&mut self) -> Result<(), String> {
        match self {
            Talker::Live(l) => l.end_audio(),
            Talker::Turns(t) => t.end_audio(),
        }
    }

    pub fn poll_raw(&mut self, out: &mut Vec<String>) -> Result<(), String> {
        match self {
            Talker::Live(l) => l.poll_raw(out),
            Talker::Turns(t) => t.poll_raw(out),
        }
    }

    pub fn close(self) {
        match self {
            Talker::Live(l) => l.close(),
            Talker::Turns(t) => t.close(),
        }
    }
}
