//! The flow log: one JSONL line for every hop a request makes between the
//! parts of Yui (the user, the microphone, the bar, the core loop, Gemini
//! Live, the hands, the vision model, the screen, the drawing layer, the
//! memory). Each line says when it happened, which request it belongs to,
//! where it came from and went to, how long it took and what it carried,
//! so a person can follow a request end to end without help
//! (docs/nhat-ky-yui.md). The viewer in the bar draws it as a flow chart.
//!
//! Never log a secret: [`clean`] cuts API keys out of every text.

use serde::Serialize;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// The parts of Yui a request passes through, in the viewer's column order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    /// The person (what they typed or said).
    User,
    /// The microphone and the voice detector.
    Mic,
    /// The Yui bar (the window the person types in).
    Bar,
    /// Yui's main loop.
    Core,
    /// The Gemini Live session (the model the person talks to).
    Live,
    /// The hands: the thread that finds, aims, clicks and draws.
    Hands,
    /// The vision model (find, check).
    Vision,
    /// Screen capture.
    Screen,
    /// The drawing layer over the screen (circles, captions).
    Overlay,
    /// Mouse and keyboard input sent to Windows.
    Input,
    /// Long-term memory (SQLite) and notes.
    Memory,
    /// A background task (yui ask).
    Task,
}

#[derive(Debug, Clone, Serialize)]
pub struct Event {
    /// Milliseconds since this log started.
    pub t: f64,
    /// Wall clock, milliseconds since 1970 (the viewer shows local time).
    pub wall: u64,
    /// The request this belongs to (0: before the first one).
    pub turn: u32,
    pub from: Lane,
    pub to: Lane,
    /// What happened, in a few words.
    pub kind: String,
    /// How long the step took, when it is a step with a length.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<f64>,
    /// Bytes carried (audio, a picture, a message).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<usize>,
    /// Milliseconds since this request started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since_turn: Option<f64>,
    /// What it carried (text, a tool's arguments, a result), cleaned.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub info: String,
}

struct Sink {
    out: BufWriter<File>,
    path: PathBuf,
}

struct Clock {
    start: Instant,
    turn_start: Mutex<Option<Instant>>,
}

static SINK: OnceLock<Mutex<Option<Sink>>> = OnceLock::new();
static CLOCK: OnceLock<Clock> = OnceLock::new();
static TURN: AtomicU32 = AtomicU32::new(0);

fn clock() -> &'static Clock {
    CLOCK.get_or_init(|| Clock {
        start: Instant::now(),
        turn_start: Mutex::new(None),
    })
}

fn sink() -> &'static Mutex<Option<Sink>> {
    SINK.get_or_init(|| Mutex::new(None))
}

/// Start logging into `dir` (one new file per run), keeping the newest
/// `keep` files. Returns the file's path.
pub fn start(dir: &Path, prefix: &str, keep: usize) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!("{prefix}-{now}.jsonl"));
    let file = File::create(&path)?;
    clock();
    *sink().lock().unwrap_or_else(|e| e.into_inner()) = Some(Sink {
        out: BufWriter::new(file),
        path: path.clone(),
    });
    prune(dir, prefix, keep);
    Ok(path)
}

/// The file being written, if any.
pub fn path() -> Option<PathBuf> {
    sink()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|s| s.path.clone())
}

fn prune(dir: &Path, prefix: &str, keep: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&format!("{prefix}-")) && n.ends_with(".jsonl"))
        })
        .collect();
    files.sort();
    while files.len() > keep {
        let _ = std::fs::remove_file(files.remove(0));
    }
}

/// A new request starts (the person typed or began to speak).
pub fn next_turn() -> u32 {
    *clock().turn_start.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    TURN.fetch_add(1, Ordering::SeqCst) + 1
}

pub fn turn() -> u32 {
    TURN.load(Ordering::SeqCst)
}

/// Milliseconds since the current request started.
pub fn since_turn() -> Option<f64> {
    clock()
        .turn_start
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .map(|t| t.elapsed().as_secs_f64() * 1000.0)
}

/// Text without secrets, at most `max` characters.
pub fn clean(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max + 8));
    let mut rest = text;
    while !rest.is_empty() {
        // An API key in a URL ("key=...") or a bare Google key ("AIza...").
        let at = [rest.find("key="), rest.find("AIza")].into_iter().flatten().min();
        match at {
            Some(i) => {
                out.push_str(&rest[..i]);
                let keep = if rest[i..].starts_with("key=") { "key=" } else { "" };
                out.push_str(keep);
                out.push_str("[ẩn]");
                let tail = &rest[i + keep.len()..];
                let end = tail
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                    .unwrap_or(tail.len());
                rest = &tail[end..];
            }
            None => {
                out.push_str(rest);
                break;
            }
        }
    }
    if out.chars().count() > max {
        let cut: String = out.chars().take(max).collect();
        format!("{cut}…")
    } else {
        out
    }
}

/// Write one hop. `ms` is the step's length, `bytes` what it carried.
pub fn hop(from: Lane, to: Lane, kind: &str, ms: Option<f64>, bytes: Option<usize>, info: &str) {
    let mut g = sink().lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = g.as_mut() else { return };
    let e = Event {
        t: (clock().start.elapsed().as_secs_f64() * 1000.0 * 10.0).round() / 10.0,
        wall: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
        turn: turn(),
        from,
        to,
        kind: clean(kind, 80),
        ms: ms.map(|m| (m * 10.0).round() / 10.0),
        bytes,
        since_turn: since_turn().map(|m| m.round()),
        info: clean(info, 600),
    };
    if let Ok(line) = serde_json::to_string(&e) {
        // A failed write never stops Yui.
        let _ = writeln!(s.out, "{line}");
        let _ = s.out.flush();
    }
}

/// A hop with no length and nothing counted.
pub fn note(from: Lane, to: Lane, kind: &str, info: &str) {
    hop(from, to, kind, None, None, info);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_never_reach_the_log() {
        let k = format!("AIza{}", "x".repeat(35));
        let t = clean(&format!("wss://h/path?key={k}&alt=1 và {k} nữa"), 500);
        assert!(!t.contains(&k));
        assert!(t.contains("key=[ẩn]&alt=1"));
        assert!(t.contains("và [ẩn] nữa"));
    }

    #[test]
    fn long_text_is_cut() {
        let t = clean(&"á".repeat(50), 10);
        assert_eq!(t.chars().count(), 11);
    }

    #[test]
    fn writes_lines() {
        let dir = std::env::temp_dir().join(format!("yui-trace-{}", std::process::id()));
        let p = start(&dir, "t", 3).unwrap();
        let n = next_turn();
        hop(Lane::User, Lane::Core, "gõ", None, Some(3), "chào");
        let text = std::fs::read_to_string(&p).unwrap();
        let v: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
        assert_eq!(v["turn"], n);
        assert_eq!(v["from"], "user");
        assert_eq!(v["info"], "chào");
        let _ = std::fs::remove_dir_all(dir);
    }
}
