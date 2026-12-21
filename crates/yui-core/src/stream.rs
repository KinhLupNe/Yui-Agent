//! Stream and run (design 3.1, 5.1): the planner writes one command per
//! line, and each line runs as soon as it is complete. [`LineStream`] cuts
//! the model's text chunks into lines; [`StreamGuard`] makes sure a line runs
//! at most once when a stream repeats itself or reconnects.

use crate::command::{Command, parse_line};

/// One complete line from the stream.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Command {
        index: usize,
        source: String,
        command: Command,
    },
    /// A line that does not parse: everything after it is cancelled.
    Bad {
        index: usize,
        source: String,
        error: String,
    },
}

/// Cuts streamed text into command lines. Blank lines, `//` comments and
/// Markdown code fences are skipped.
#[derive(Debug, Default)]
pub struct LineStream {
    buf: String,
    index: usize,
}

impl LineStream {
    pub fn new() -> LineStream {
        LineStream::default()
    }

    /// Feed a chunk; returns the lines it completed.
    pub fn push(&mut self, chunk: &str) -> Vec<Item> {
        self.buf.push_str(chunk);
        let mut out = Vec::new();
        while let Some(pos) = self.buf.find('\n') {
            let line: String = self.buf.drain(..=pos).collect();
            if let Some(item) = self.item(&line) {
                out.push(item);
            }
        }
        out
    }

    /// The last line, if the stream ended without a newline.
    pub fn finish(&mut self) -> Option<Item> {
        let rest = std::mem::take(&mut self.buf);
        self.item(&rest)
    }

    fn item(&mut self, raw: &str) -> Option<Item> {
        let src = raw.trim();
        if src.is_empty() || src.starts_with("//") || src.starts_with("```") {
            return None;
        }
        let index = self.index;
        self.index += 1;
        Some(match parse_line(src) {
            Ok(command) => Item::Command {
                index,
                source: src.to_string(),
                command,
            },
            Err(error) => Item::Bad {
                index,
                source: src.to_string(),
                error,
            },
        })
    }
}

/// What to do with a line the stream produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Run,
    /// Already ran (the stream repeated it after a reconnect).
    Skip,
    /// The stream now says something else at a line that already ran.
    Diverged(String),
}

/// Remembers the lines of one plan that ran.
#[derive(Debug, Default)]
pub struct StreamGuard {
    ran: Vec<String>,
}

impl StreamGuard {
    pub fn new() -> StreamGuard {
        StreamGuard::default()
    }

    /// Check line `index` with text `source` before running it.
    pub fn check(&self, index: usize, source: &str) -> Verdict {
        match self.ran.get(index) {
            Some(prev) if prev == source => Verdict::Skip,
            Some(prev) => Verdict::Diverged(format!(
                "dòng {} đã chạy là \"{prev}\", nay stream gửi \"{source}\"",
                index + 1
            )),
            None if index > self.ran.len() => Verdict::Diverged(format!("stream nhảy cóc tới dòng {}", index + 1)),
            None => Verdict::Run,
        }
    }

    pub fn ran(&mut self, source: &str) {
        self.ran.push(source.to_string());
    }

    pub fn count(&self) -> usize {
        self.ran.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .map(|i| match i {
                Item::Command { source, .. } | Item::Bad { source, .. } => source.clone(),
            })
            .collect()
    }

    #[test]
    fn lines_are_cut_across_chunks() {
        let mut s = LineStream::new();
        assert!(s.push("```\nclick #").is_empty());
        let a = s.push("3\npress Ctr");
        assert_eq!(sources(&a), vec!["click #3"]);
        let b = s.push("l+L\n\n// note\ntype \"xin");
        assert_eq!(sources(&b), vec!["press Ctrl+L"]);
        let c = s.finish().unwrap();
        assert!(
            matches!(c, Item::Bad { index: 2, .. }),
            "unterminated string is a bad line"
        );
        let mut s = LineStream::new();
        s.push("type \"xin chào\"");
        assert!(matches!(s.finish(), Some(Item::Command { index: 0, .. })));
        assert!(s.finish().is_none());
    }

    #[test]
    fn fences_and_comments_do_not_count_as_lines() {
        let mut s = LineStream::new();
        let items = s.push("```text\nwait 1\n```\n// x\nwait 2\n");
        let idx: Vec<usize> = items
            .iter()
            .map(|i| match i {
                Item::Command { index, .. } => *index,
                Item::Bad { index, .. } => *index,
            })
            .collect();
        assert_eq!(idx, vec![0, 1]);
    }

    #[test]
    fn guard_runs_each_line_once() {
        let mut g = StreamGuard::new();
        assert_eq!(g.check(0, "click #1"), Verdict::Run);
        g.ran("click #1");
        assert_eq!(g.check(1, "press Enter"), Verdict::Run);
        g.ran("press Enter");
        // Reconnect: the stream starts over.
        assert_eq!(g.check(0, "click #1"), Verdict::Skip);
        assert_eq!(g.check(1, "press Enter"), Verdict::Skip);
        assert_eq!(g.check(2, "wait 100"), Verdict::Run);
        assert!(matches!(g.check(1, "press Tab"), Verdict::Diverged(_)));
        assert!(matches!(g.check(5, "wait 1"), Verdict::Diverged(_)));
        assert_eq!(g.count(), 2);
    }
}
