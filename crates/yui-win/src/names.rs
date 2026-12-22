//! What an app calls the things on screen, read on a thread of its own so
//! a slow or hung app never holds Yui's hands: a question not answered in
//! time counts as "no name", and the picture is used instead.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use crate::focus::Win;
use crate::uia::{self, Passage, Uia};
use yui_core::aim::{self, Node};
use yui_core::coords::Rect;

/// Text to look for in the window's documents.
#[derive(Debug, Clone)]
pub struct Words {
    pub text: String,
    /// The full line it stands on.
    pub whole: bool,
    /// Its paragraph.
    pub para: bool,
}

/// What a window answered.
#[derive(Debug, Clone, Default)]
pub struct Names {
    pub nodes: Vec<Node>,
    /// Places on screen where the asked text is.
    pub hits: Vec<Passage>,
    /// Lines of text in the asked box.
    pub lines: Vec<Passage>,
    /// What is at the asked point, from the innermost thing outwards.
    pub under: Vec<Node>,
}

struct Ask {
    w: Win,
    words: Option<Words>,
    near: Option<Rect>,
    /// Only what is at this point of the desktop; the window is not read.
    at: Option<(i32, i32)>,
    back: Sender<Names>,
}

pub struct Finder {
    tx: Sender<Ask>,
    busy: Arc<AtomicBool>,
}

impl Finder {
    pub fn start() -> Finder {
        let (tx, rx) = mpsc::channel::<Ask>();
        let busy = Arc::new(AtomicBool::new(false));
        let mine = Arc::clone(&busy);
        let _ = std::thread::Builder::new().name("yui-names".into()).spawn(move || {
            let mut u: Option<Uia> = uia::init_com().and_then(|_| Uia::new()).ok();
            while let Ok(a) = rx.recv() {
                let mut out = Names::default();
                if let (Some(u), Some((x, y))) = (u.as_ref(), a.at) {
                    out.under = u.at(x, y);
                } else if let Some(u) = u.as_mut()
                    && let Ok(roots) = u.read(a.w)
                {
                    if let Some(t) = &a.words {
                        out.hits = u.find_text(&roots, &t.text, t.whole, t.para);
                    }
                    if let Some(b) = a.near {
                        out.lines = u.lines_in(&roots, b);
                    }
                    out.nodes = aim::flatten(&roots);
                }
                mine.store(false, Ordering::SeqCst);
                let _ = a.back.send(out);
            }
        });
        Finder { tx, busy }
    }

    /// Ask window `w`; None when it does not answer within `wait` (or is
    /// still busy with the last question). A zero `wait` only wakes the
    /// app's accessibility, which browsers build on the first question.
    pub fn ask(&self, w: Win, words: Option<Words>, near: Option<Rect>, wait: Duration) -> Option<Names> {
        self.send(w, words, near, None, wait)
    }

    /// What is at a point of the desktop.
    pub fn at(&self, x: i32, y: i32, wait: Duration) -> Option<Vec<Node>> {
        self.send(Win(0), None, None, Some((x, y)), wait).map(|n| n.under)
    }

    fn send(
        &self,
        w: Win,
        words: Option<Words>,
        near: Option<Rect>,
        at: Option<(i32, i32)>,
        wait: Duration,
    ) -> Option<Names> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return None;
        }
        let (back, rx) = mpsc::channel();
        if self
            .tx
            .send(Ask {
                w,
                words,
                near,
                at,
                back,
            })
            .is_err()
        {
            return None;
        }
        if wait.is_zero() {
            return None;
        }
        rx.recv_timeout(wait).ok()
    }

    /// Wait until the last question is over, at most `wait`.
    pub fn free(&self, wait: Duration) -> bool {
        let t0 = std::time::Instant::now();
        while self.busy.load(Ordering::SeqCst) {
            if t0.elapsed() >= wait {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }
}
