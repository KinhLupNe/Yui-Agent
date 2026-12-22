//! Talking in turns behind the same door as a Live session: the user's
//! words become text, a picture model gets the talk so far, the tools and
//! one sharp screenshot, and streams back words and calls. It takes the very
//! messages [`crate::realtime`] writes and answers with the ones it reads,
//! so everything around it (hands, approval, receipts, memory) is one and
//! the same for both ways of talking.
//!
//! [`Book`] is the pure part: the conversation as generateContent wants it.
//! `Turns` (in `turns_wire`) adds the network and the ears, on Windows.

use serde_json::{Value, json};

/// The models that see and decide, best first; the second is for when the
/// first is overloaded (override with YUI_TURNS_MODEL, comma separated).
pub const TURNS_MODELS: [&str; 2] = ["gemini-3.5-flash-lite", "gemini-3.1-flash-lite"];
/// Answers in a row (one per tool result) for one request of the user.
pub const MAX_ROUNDS: u32 = 25;
/// About how much talk is kept, in characters; the oldest goes first.
const KEEP_CHARS: usize = 60_000;

pub fn models() -> Vec<String> {
    let v = std::env::var("YUI_TURNS_MODEL").unwrap_or_default();
    let v: Vec<String> = v
        .split([',', ';', ' '])
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(String::from)
        .collect();
    if v.is_empty() {
        TURNS_MODELS.iter().map(|m| m.to_string()).collect()
    } else {
        v
    }
}

/// The order to ask in, two keys of a model at a time: a model that is
/// overloaded is so for every key.
pub fn mixed(slots: &[String]) -> Vec<String> {
    let model = |s: &str| crate::gemini::split_slot(s).0.to_string();
    let mut left: Vec<Vec<String>> = Vec::new();
    for s in slots {
        match left.iter_mut().find(|g| model(&g[0]) == model(s)) {
            Some(g) => g.push(s.clone()),
            None => left.push(vec![s.clone()]),
        }
    }
    let mut out = Vec::new();
    while !left.is_empty() {
        for g in &mut left {
            out.extend(g.drain(..g.len().min(2)));
        }
        left.retain(|g| !g.is_empty());
    }
    out
}

/// How this way of talking differs, after the common instructions.
pub const HERE: &str = "\nHOW YOU SEE AND SPEAK HERE\n- With every message comes ONE sharp screenshot of the whole screen, taken just now: that is \"the newest frame\". Earlier ones are gone.\n- What you write is shown to the user as it comes: plain short text, no markdown. When a tool is needed, call it in the same answer.\n- After a tool result you are asked again, with a new screenshot: go on until the request is done, then say so in one short sentence and call nothing.\n";

/// A call the model made, until its result is back.
#[derive(Debug, Clone)]
struct Open {
    /// The id the rest of Yui knows it by.
    id: String,
    /// The id the model gave, when it gave one.
    given: Option<String>,
    name: String,
    answer: Option<Value>,
    /// The model should hear about the result now.
    go_on: bool,
}

/// The conversation, as the model is to read it.
#[derive(Debug, Default)]
pub struct Book {
    contents: Vec<Value>,
    /// Calls of the last answer.
    open: Vec<Open>,
    /// The answer coming in now.
    answer: Option<Vec<Value>>,
    /// Notes that came between a call and its result: they follow it.
    after: Vec<Value>,
    rounds: u32,
    calls: u64,
    /// The last answer was cut short by the model's own mistake.
    broken: bool,
}

fn user(parts: Vec<Value>) -> Value {
    json!({ "role": "user", "parts": parts })
}

fn is_user_words(c: &Value) -> bool {
    c["role"] == "user" && c.pointer("/parts/0/text").is_some()
}

impl Book {
    /// Something the model should know with its next answer.
    pub fn note(&mut self, text: &str) {
        self.put(json!({ "text": text }));
    }

    /// A close-up; the one before it goes.
    pub fn closeup(&mut self, text: &str, jpeg64: &str) {
        self.drop_images();
        self.put(json!({ "text": text }));
        self.put(json!({ "inlineData": { "mimeType": "image/jpeg", "data": jpeg64 } }));
    }

    fn put(&mut self, part: Value) {
        if self.answer.is_some() || !self.open.is_empty() {
            self.after.push(part);
        } else {
            self.contents.push(user(vec![part]));
        }
    }

    /// The user (or Yui itself) says something to be answered. Calls still
    /// under way are closed first: their ids, so their results are told
    /// later as news.
    pub fn say(&mut self, text: &str) -> Vec<String> {
        let gone = self.interrupt();
        self.rounds = 0;
        self.contents.push(user(vec![json!({ "text": text })]));
        gone
    }

    /// Cut the answer that is coming in and let go of the calls under way.
    pub fn interrupt(&mut self) -> Vec<String> {
        self.close_answer();
        let gone: Vec<String> = self
            .open
            .iter()
            .filter(|o| o.answer.is_none())
            .map(|o| o.id.clone())
            .collect();
        for o in &mut self.open {
            o.answer
                .get_or_insert_with(|| json!({ "result": "người dùng vừa nói thêm; kết quả sẽ báo sau", "ok": false }));
        }
        self.settle();
        gone
    }

    /// Whether the model may be asked again for this request.
    pub fn may_ask(&mut self) -> bool {
        self.rounds += 1;
        self.rounds <= MAX_ROUNDS
    }

    pub fn begin_answer(&mut self) {
        self.answer = Some(Vec::new());
        self.broken = false;
    }

    /// One piece of the stream, as the messages a Live server would send.
    pub fn chunk(&mut self, v: &Value) -> Vec<String> {
        let mut out = Vec::new();
        let Some(answer) = &mut self.answer else { return out };
        let parts = v.pointer("/candidates/0/content/parts").and_then(Value::as_array);
        for p in parts.into_iter().flatten() {
            if p["thought"] == true {
                continue;
            }
            let signed = p.get("thoughtSignature").is_some();
            if let Some(c) = p.get("functionCall") {
                self.calls += 1;
                let id = format!("turn-{}", self.calls);
                let name = c["name"].as_str().unwrap_or("").to_string();
                let args = c.get("args").cloned().unwrap_or(json!({}));
                let call = json!({ "id": id, "name": name, "args": args });
                out.push(json!({ "toolCall": { "functionCalls": [call] } }).to_string());
                self.open.push(Open {
                    id,
                    given: c["id"].as_str().filter(|s| !s.is_empty()).map(String::from),
                    name,
                    answer: None,
                    go_on: true,
                });
                answer.push(p.clone());
            } else if let Some(t) = p["text"].as_str() {
                if !t.is_empty() {
                    out.push(json!({ "serverContent": { "outputTranscription": { "text": t } } }).to_string());
                }
                // Signed parts go back exactly as they came.
                match answer.last_mut() {
                    Some(l) if !signed && l.get("text").is_some() && l.get("thoughtSignature").is_none() => {
                        let joined = format!("{}{t}", l["text"].as_str().unwrap_or(""));
                        l["text"] = json!(joined);
                    }
                    _ if signed || !t.is_empty() => answer.push(p.clone()),
                    _ => {}
                }
            }
        }
        if v.pointer("/candidates/0/finishReason")
            .and_then(Value::as_str)
            .is_some_and(|r| r.contains("FUNCTION_CALL") || r.contains("TOOL_CALL"))
        {
            self.broken = true;
        }
        if let Some(n) = v.pointer("/usageMetadata/totalTokenCount") {
            out.push(json!({ "usageMetadata": { "totalTokenCount": n } }).to_string());
        }
        out
    }

    fn close_answer(&mut self) {
        if let Some(parts) = self.answer.take()
            && !parts.is_empty()
        {
            self.contents.push(json!({ "role": "model", "parts": parts }));
        }
    }

    /// The stream is over. True: ask again at once (every result is back
    /// already, or the model garbled its call).
    pub fn end_answer(&mut self) -> bool {
        self.close_answer();
        if self.broken && self.open.is_empty() {
            self.broken = false;
            self.contents.push(user(vec![json!({
                "text": "[Yui] Your tool call was garbled and nothing ran. Call it again, plainly."
            })]));
            return true;
        }
        self.settle()
    }

    /// The result of a call. True: the model should be asked now.
    pub fn result(&mut self, id: &str, response: Value, go_on: bool) -> bool {
        let Some(o) = self.open.iter_mut().find(|o| o.id == id) else {
            return false;
        };
        o.answer = Some(response);
        o.go_on = go_on;
        self.settle()
    }

    /// Once the answer is whole and every call in it has its result, write
    /// them down. True when one of them is to be heard now.
    fn settle(&mut self) -> bool {
        if self.answer.is_some() || self.open.iter().any(|o| o.answer.is_none()) {
            return false;
        }
        let done = std::mem::take(&mut self.open);
        let go_on = done.iter().any(|o| o.go_on);
        if !done.is_empty() {
            let parts = done
                .into_iter()
                .map(|o| {
                    let mut r = json!({ "name": o.name, "response": o.answer });
                    if let Some(id) = o.given {
                        r["id"] = json!(id);
                    }
                    json!({ "functionResponse": r })
                })
                .collect();
            self.contents.push(user(parts));
        }
        if !self.after.is_empty() {
            let parts = std::mem::take(&mut self.after);
            self.contents.push(user(parts));
        }
        go_on
    }

    /// Pictures stay for one answer; then a line of text stands for them.
    fn drop_images(&mut self) {
        for c in &mut self.contents {
            if let Some(parts) = c["parts"].as_array_mut() {
                for p in parts.iter_mut().filter(|p| p.get("inlineData").is_some()) {
                    *p = json!({ "text": "[ảnh cũ đã bỏ]" });
                }
            }
        }
    }

    /// Keep the newest talk, cut where the user starts to say something.
    fn trim(&mut self) {
        fn size(c: &Value) -> usize {
            let picture = |p: &Value| p.get("inlineData").is_some();
            match c["parts"].as_array() {
                Some(p) if p.iter().any(picture) => 200,
                _ => c.to_string().len(),
            }
        }
        let mut total: usize = self.contents.iter().map(size).sum();
        while total > KEEP_CHARS {
            let Some(next) = (1..self.contents.len()).find(|&i| is_user_words(&self.contents[i])) else {
                return;
            };
            let gone: usize = self.contents.drain(..next).map(|c| size(&c)).sum();
            total = total.saturating_sub(gone);
        }
    }

    /// The body of the next request, the newest screenshot last.
    pub fn request(&mut self, system: &str, tools: &Value, screen64: Option<&str>) -> Value {
        self.trim();
        let mut contents = self.contents.clone();
        if let Some(s) = screen64 {
            contents.push(user(vec![
                json!({ "text": "[Yui] The screen now:" }),
                json!({ "inlineData": { "mimeType": "image/jpeg", "data": s } }),
            ]));
        }
        // A close-up has been seen once it was sent.
        self.drop_images();
        json!({
            "systemInstruction": { "parts": [{ "text": system }] },
            "contents": contents,
            "tools": tools,
            "generationConfig": {
                "temperature": 0.3,
                "maxOutputTokens": 4000,
                "thinkingConfig": { "thinkingLevel": "minimal" },
            },
        })
    }
}

/// The tools without what only a Live session knows.
pub fn tools() -> Value {
    let mut t = crate::realtime::tools();
    let list = t.pointer_mut("/0/functionDeclarations").and_then(Value::as_array_mut);
    for f in list.into_iter().flatten() {
        if let Some(f) = f.as_object_mut() {
            f.remove("behavior");
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::realtime::{AgentEvent, parse};

    fn piece(parts: Value) -> Value {
        json!({ "candidates": [{ "content": { "role": "model", "parts": parts } }] })
    }

    fn events(raw: Vec<String>) -> Vec<AgentEvent> {
        raw.iter().flat_map(|r| parse(r)).collect()
    }

    #[test]
    fn a_stream_reads_like_a_live_session() {
        let mut b = Book::default();
        assert!(b.say("mở Excel").is_empty());
        b.begin_answer();
        let mut e = events(b.chunk(&piece(json!([{ "text": "Để " }]))));
        e.extend(events(b.chunk(&piece(json!([
            { "text": "mình mở nhé" },
            { "text": "nghĩ", "thought": true },
            { "functionCall": { "name": "act", "args": { "lines": "open \"Excel\"" } }, "thoughtSignature": "S1" },
            { "functionCall": { "id": "x9", "name": "say", "args": { "text": "a" } } },
        ])))));
        let calls: Vec<(String, String)> = e
            .iter()
            .filter_map(|e| match e {
                AgentEvent::Call(c) => Some((c.id.clone(), c.name.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            e[..2],
            [AgentEvent::Said("Để ".into()), AgentEvent::Said("mình mở nhé".into())]
        );
        // Several calls in one answer, one of them without an id.
        assert_eq!(
            calls,
            [("turn-1".into(), "act".into()), ("turn-2".into(), "say".into())]
        );
        // One result back before the stream is over: nothing is asked yet.
        assert!(!b.result("turn-1", json!({ "ok": true }), true));
        assert!(!b.end_answer());
        assert!(b.result("turn-2", json!({ "ok": true }), false));
        let r = b.request("s", &json!([]), Some("PIC"));
        let c = r["contents"].as_array().unwrap();
        assert_eq!(c[1]["parts"][0]["text"], "Để mình mở nhé");
        // The signed call goes back as it came; ids only where given.
        assert_eq!(c[1]["parts"][1]["thoughtSignature"], "S1");
        assert_eq!(c[2]["parts"][0]["functionResponse"]["name"], "act");
        assert!(c[2]["parts"][0]["functionResponse"].get("id").is_none());
        assert_eq!(c[2]["parts"][1]["functionResponse"]["id"], "x9");
        assert_eq!(c[3]["parts"][1]["inlineData"]["data"], "PIC");
    }

    #[test]
    fn only_the_newest_picture_is_sent() {
        let mut b = Book::default();
        b.closeup("i1", "ONE");
        b.say("nút nào?");
        let first = b.request("s", &json!([]), Some("A")).to_string();
        assert!(first.contains("ONE") && first.contains("\"A\""));
        let second = b.request("s", &json!([]), Some("B")).to_string();
        assert!(!second.contains("ONE") && !second.contains("\"A\"") && second.contains("\"B\""));
        assert!(second.contains("ảnh cũ đã bỏ"));
    }

    #[test]
    fn the_user_cutting_in_closes_what_is_open() {
        let mut b = Book::default();
        b.say("gõ một đoạn");
        b.begin_answer();
        b.chunk(&piece(
            json!([{ "text": "Đang" }, { "functionCall": { "name": "act", "args": {} } }]),
        ));
        // A note must not come between a call and its result.
        b.note("[Yui] SCREEN: x");
        assert_eq!(b.say("không phải, gõ về Huế"), ["turn-1"]);
        let c = b.request("s", &json!([]), None)["contents"].clone();
        let c = c.as_array().unwrap();
        let roles: Vec<&str> = c.iter().map(|c| c["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["user", "model", "user", "user", "user"]);
        assert!(c[2]["parts"][0].get("functionResponse").is_some());
        assert_eq!(c[3]["parts"][0]["text"], "[Yui] SCREEN: x");
        // The real result comes too late for the call: not asked about here.
        assert!(!b.result("turn-1", json!({ "ok": true }), true));
    }

    #[test]
    fn quiet_results_do_not_wake_the_model_and_rounds_end() {
        let mut b = Book::default();
        b.say("hiện mã");
        b.begin_answer();
        b.chunk(&piece(json!([{ "functionCall": { "name": "say", "args": {} } }])));
        assert!(!b.end_answer());
        assert!(!b.result("turn-1", json!({ "ok": true }), false));
        let n = (0..100).take_while(|_| b.may_ask()).count();
        assert_eq!(n as u32, MAX_ROUNDS);
        b.say("làm tiếp");
        assert!(b.may_ask());
    }

    #[test]
    fn a_garbled_call_is_asked_for_again_and_old_talk_goes() {
        let mut b = Book::default();
        b.say("x");
        b.begin_answer();
        b.chunk(&json!({ "candidates": [{ "finishReason": "MALFORMED_FUNCTION_CALL" }] }));
        assert!(b.end_answer());
        for i in 0..200 {
            b.say(&format!("câu {i} {}", "a".repeat(1000)));
        }
        let r = b.request("s", &json!([]), None);
        let c = r["contents"].as_array().unwrap();
        assert!(c.len() < 70 && c.last().unwrap().to_string().contains("câu 199"));
        assert!(is_user_words(&c[0]));
    }

    #[test]
    fn another_model_is_asked_before_every_key_was_tried() {
        let s: Vec<String> = ["a#1", "a#2", "a#3", "b#1", "b#2", "b#3"].map(String::from).into();
        assert_eq!(mixed(&s), ["a#1", "a#2", "b#1", "b#2", "a#3", "b#3"]);
        assert_eq!(mixed(&["a".into(), "b".into()]), ["a", "b"]);
    }

    #[test]
    fn the_tools_have_no_live_only_words() {
        assert!(!tools().to_string().contains("behavior"));
        assert!(tools().to_string().contains("inspect"));
    }
}
