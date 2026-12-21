//! One JSONL line per stage of every command (design 3.6, 11.2 item 10):
//! received, flight start, arrived, acted, verified. Every point says which
//! coordinate space it is in.

use serde::Serialize;
use std::io::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Received,
    FlightStart,
    Arrived,
    Acted,
    Verified,
    Error,
    Interrupted,
    /// A model call (decider, planner) with its timing.
    Model,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Space {
    /// Physical pixels of the virtual desktop.
    Physical,
    /// Pixels of the image frame.
    Image,
}

#[derive(Debug, Clone, Serialize)]
pub struct Event {
    /// Milliseconds since the run started.
    pub t_ms: f64,
    pub run: String,
    pub line: usize,
    pub cmd: String,
    pub stage: Stage,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<(f64, f64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<Space>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Writes events; a failed write never stops a run.
pub struct Log {
    out: Option<Box<dyn Write + Send>>,
}

impl Log {
    pub fn new(out: Box<dyn Write + Send>) -> Log {
        Log { out: Some(out) }
    }

    pub fn off() -> Log {
        Log { out: None }
    }

    pub fn emit(&mut self, e: &Event) {
        if let Some(out) = self.out.as_mut()
            && let Ok(line) = serde_json::to_string(e)
        {
            let _ = writeln!(out, "{line}");
            let _ = out.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);

    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn e2() -> Event {
        Event {
            t_ms: 0.0,
            run: String::new(),
            line: 0,
            cmd: String::new(),
            stage: Stage::Error,
            at: None,
            space: None,
            detail: None,
        }
    }

    #[test]
    fn one_json_object_per_line() {
        let buf = Buf::default();
        let mut log = Log::new(Box::new(buf.clone()));
        let e = Event {
            t_ms: 12.5,
            run: "r1".into(),
            line: 3,
            cmd: "click #2".into(),
            stage: Stage::Arrived,
            at: Some((10.0, -20.0)),
            space: Some(Space::Physical),
            detail: None,
        };
        log.emit(&e);
        log.emit(&Event {
            stage: Stage::Acted,
            at: None,
            space: None,
            ..e
        });
        let text = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let v: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(v["stage"], "arrived");
        assert_eq!(v["space"], "physical");
        assert_eq!(v["at"][1], -20.0);
        assert!(!lines[1].contains("space") && !lines[1].contains("detail"));
        Log::off().emit(&e2());
    }
}
