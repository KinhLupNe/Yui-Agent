//! The Gemini adapter (design 9.1): `streamGenerateContent?alt=sse` for the
//! planner, so each command line is read the moment it arrives, and a plain
//! JSON call for the decider. One HTTP agent is kept for the whole session
//! and warmed at start, so the TLS connection is already open (design 3.2).
//!
//! The API keys come from the GEMINI_API_KEYS (several, separated by
//! commas, semicolons or spaces) and GEMINI_API_KEY environment variables
//! (on Windows also read from the user's registry environment, so a
//! terminal opened before a key was set still finds it). A key is never
//! logged: a model "slot" is named "<model>#<fingerprint>", the
//! fingerprint being a short hash of the key.

use std::io::{BufRead, BufReader, Read};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const BASE: &str = "https://generativelanguage.googleapis.com/v1beta";
/// Planner model (override with YUI_PLANNER_MODEL).
pub const PLANNER_MODEL: &str = "gemini-3.5-flash-lite";
/// Decider model: small and fast (override with YUI_DECIDER_MODEL).
pub const DECIDER_MODEL: &str = "gemini-3.5-flash-lite";
/// Tried in order when the planner model fails on every key. Each model
/// has its own free quota per key.
pub const PLANNER_FALLBACKS: [&str; 3] = ["gemini-3.1-flash-lite", "gemini-3.5-flash", "gemini-3.8-flash"];

/// Models for the fallback transcription, in order.
pub const STT_MODELS: [&str; 2] = ["gemini-3.5-flash-lite", "gemini-3.1-flash-lite"];

/// The request that turns one utterance (WAV) into text.
pub fn stt_body(wav: &[u8]) -> Value {
    json!({
        "system_instruction": { "parts": [{ "text": "Transcribe the audio verbatim: a short voice command to a Windows assistant. Output the words exactly as spoken, in the language they were spoken in. Never translate: English words stay English, Vietnamese words stay Vietnamese with full diacritics. Normal punctuation; app names spelled as the apps spell them. Output only the transcript, no quotes or notes. If there is no speech, output nothing." }] },
        "contents": [{ "role": "user", "parts": [
            { "inline_data": { "mime_type": "audio/wav", "data": base64(wav) } },
            { "text": "Transcript (same language as spoken, not translated):" }
        ] }],
        "generationConfig": { "maxOutputTokens": 200, "temperature": 0.0, "thinkingConfig": { "thinkingLevel": "minimal" } }
    })
}

/// Statuses worth trying another model for: overloaded, rate limited,
/// server error, model gone.
fn retryable(status: u16) -> bool {
    matches!(status, 404 | 429 | 500 | 502 | 503 | 504)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub system: String,
    /// The user's turn (one turn: the observation carries the history).
    pub user: String,
    /// thinkingLevel ("minimal", "low", ...), None to leave the default.
    pub thinking: Option<String>,
    /// Ask for a JSON response.
    pub json: bool,
    pub max_tokens: u32,
    /// A screenshot (JPEG) sent with the user's turn.
    pub image: Option<Vec<u8>>,
}

/// Standard base64 with padding.
pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// The REST body.
pub fn body(r: &Request) -> Value {
    let mut config = json!({ "maxOutputTokens": r.max_tokens, "temperature": 0.2 });
    if let Some(t) = &r.thinking {
        config["thinkingConfig"] = json!({ "thinkingLevel": t });
    }
    if r.json {
        config["responseMimeType"] = json!("application/json");
    }
    let mut parts = vec![json!({ "text": r.user })];
    if let Some(img) = &r.image {
        parts.push(json!({ "inline_data": { "mime_type": "image/jpeg", "data": base64(img) } }));
    }
    json!({
        "system_instruction": { "parts": [{ "text": r.system }] },
        "contents": [{ "role": "user", "parts": parts }],
        "generationConfig": config,
    })
}

/// The answer text in one response chunk (thought parts left out).
pub fn chunk_text(v: &Value) -> String {
    let mut out = String::new();
    if let Some(parts) = v.pointer("/candidates/0/content/parts").and_then(|p| p.as_array()) {
        for p in parts {
            if p.get("thought").and_then(|t| t.as_bool()) == Some(true) {
                continue;
            }
            if let Some(t) = p.get("text").and_then(|t| t.as_str()) {
                out.push_str(t);
            }
        }
    }
    out
}

/// Why the model stopped, if this chunk says.
pub fn finish_reason(v: &Value) -> Option<String> {
    v.pointer("/candidates/0/finishReason")
        .and_then(|f| f.as_str())
        .map(String::from)
}

/// The error message of a non-200 answer.
pub fn error_message(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(String::from))
        .unwrap_or_else(|| body.chars().take(300).collect())
}

/// "retry in 17h30m5s", "retry in 63110.5s", "retryDelay": "52s" → seconds.
fn retry_in(l: &str) -> Option<u64> {
    let at = l
        .find("retry in ")
        .map(|i| i + 9)
        .or_else(|| l.find("retrydelay").map(|i| i + 10))?;
    let rest = l[at..].trim_start_matches(['"', ':', ' ']);
    let mut total = 0.0;
    let mut num = String::new();
    let mut any = false;
    for c in rest.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
            continue;
        }
        let unit = match c {
            'h' => 3600.0,
            'm' => 60.0,
            's' => 1.0,
            _ => break,
        };
        if num.is_empty() {
            break;
        }
        total += num.parse::<f64>().ok()? * unit;
        num.clear();
        any = true;
    }
    any.then(|| total.ceil() as u64)
}

/// 63110 → "17 giờ 32 phút", 90 → "2 phút".
pub fn human_wait(secs: u64) -> String {
    let (h, m) = (secs / 3600, (secs % 3600).div_ceil(60));
    match (h, m) {
        (h, 60) => format!("{} giờ", h + 1),
        (0, m) => format!("{} phút", m.max(1)),
        (h, 0) => format!("{h} giờ"),
        (h, m) => format!("{h} giờ {m} phút"),
    }
}

/// Server-sent events: `data: ...` lines, an empty line ends an event.
#[derive(Debug, Default)]
pub struct Sse {
    data: String,
}

impl Sse {
    /// Feed one line (without its newline). Returns an event's data when the
    /// line ends one.
    pub fn line(&mut self, line: &str) -> Option<String> {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            if self.data.is_empty() {
                return None;
            }
            return Some(std::mem::take(&mut self.data));
        }
        if let Some(d) = line.strip_prefix("data:") {
            if !self.data.is_empty() {
                self.data.push('\n');
            }
            self.data.push_str(d.strip_prefix(' ').unwrap_or(d));
        }
        None
    }

    pub fn end(&mut self) -> Option<String> {
        (!self.data.is_empty()).then(|| std::mem::take(&mut self.data))
    }
}

/// Timing of one call.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Timing {
    /// Until the first answer text.
    pub first_text_ms: Option<f64>,
    pub total_ms: f64,
}

pub struct Gemini {
    agent: ureq::Agent,
    /// (fingerprint, key), in the order given.
    keys: Vec<(String, String)>,
}

/// A short hash of a key, safe to log and to store (FNV-1a, 6 hex digits).
pub fn fingerprint(key: &str) -> String {
    let mut h: u32 = 0x811c9dc5;
    for b in key.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    format!("{:06x}", h & 0xff_ffff)
}

/// Split a list of keys, dropping blanks and repeats.
pub fn split_keys(lists: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for list in lists {
        for k in list.split([',', ';', ' ', '\n', '\r', '\t']) {
            let k = k.trim().trim_matches('"');
            if !k.is_empty() && !out.iter().any(|o| o == k) {
                out.push(k.to_string());
            }
        }
    }
    out
}

/// One variable: from this process, else (Windows) from the user's
/// registry environment, for a variable set after this terminal opened.
fn env_var(name: &str) -> Option<String> {
    if let Ok(k) = std::env::var(name)
        && !k.trim().is_empty()
    {
        return Some(k);
    }
    #[cfg(windows)]
    {
        let out = std::process::Command::new("reg")
            .args(["query", "HKCU\\Environment", "/v", name])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let line = line.trim_start();
            if let Some(rest) = line.strip_prefix(name)
                && rest.starts_with(char::is_whitespace)
            {
                // "<name>    REG_SZ    <value>"
                let rest = rest.trim_start();
                let value = rest.split_once(char::is_whitespace).map_or("", |(_, v)| v.trim());
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

fn keys_from_env() -> Vec<String> {
    let lists: Vec<String> = ["GEMINI_API_KEYS", "GEMINI_API_KEY"]
        .iter()
        .filter_map(|n| env_var(n))
        .collect();
    split_keys(&lists)
}

/// "gemini-3.8-flash#a1b2c3" → ("gemini-3.8-flash", Some("a1b2c3")).
pub fn split_slot(slot: &str) -> (&str, Option<&str>) {
    match slot.split_once('#') {
        Some((m, fp)) => (m, Some(fp)),
        None => (slot, None),
    }
}

/// The pieces of a stream; `on_piece` returns false to stop reading.
fn read_stream(
    resp: &mut ureq::http::Response<ureq::Body>,
    t0: Instant,
    on_piece: &mut dyn FnMut(&Value) -> bool,
) -> Result<Timing, String> {
    let mut timing = Timing::default();
    let reader = BufReader::new(resp.body_mut().as_reader());
    let mut sse = Sse::default();
    let mut handle = |data: String, timing: &mut Timing| -> Result<bool, String> {
        let v: Value = serde_json::from_str(&data).map_err(|e| format!("Gemini: chunk lạ: {e}"))?;
        if let Some(msg) = v.pointer("/error/message").and_then(|m| m.as_str()) {
            return Err(format!("Gemini: {msg}"));
        }
        if !chunk_text(&v).is_empty() {
            timing.first_text_ms.get_or_insert(t0.elapsed().as_secs_f64() * 1000.0);
        }
        Ok(on_piece(&v))
    };
    for line in reader.lines() {
        let line = line.map_err(|e| format!("Gemini: mất kết nối giữa chừng: {e}"))?;
        if let Some(data) = sse.line(&line)
            && !handle(data, &mut timing)?
        {
            timing.total_ms = t0.elapsed().as_secs_f64() * 1000.0;
            return Ok(timing);
        }
    }
    if let Some(data) = sse.end() {
        handle(data, &mut timing)?;
    }
    timing.total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok(timing)
}

impl Gemini {
    pub fn from_env() -> Result<Gemini, String> {
        Self::waiting(Duration::from_secs(8))
    }

    /// The same, for a model that thinks before its first word: `first` is
    /// how long it may take to begin.
    pub fn waiting(first: Duration) -> Result<Gemini, String> {
        let keys = keys_from_env();
        if keys.is_empty() {
            return Err(
                "chưa có khóa: đặt biến môi trường GEMINI_API_KEY (hoặc GEMINI_API_KEYS cho nhiều khóa)".into(),
            );
        }
        let builder = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(8)))
            // An overloaded model can take many seconds to say so.
            .timeout_recv_response(Some(first))
            .timeout_global(Some(Duration::from_secs(120).max(first * 3)));
        #[cfg(windows)]
        let builder = builder.tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                // Windows builds Google's chain up to a root that ureq's
                // bundled list lacks; let Windows verify it.
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        );
        Ok(Gemini {
            agent: builder.build().into(),
            keys: keys.into_iter().map(|k| (fingerprint(&k), k)).collect(),
        })
    }

    /// Every (model, key) slot, model by model: each key's own free quota
    /// on the best model is used before a weaker model. With one key the
    /// slots are the bare model names.
    pub fn slots(&self, models: &[String]) -> Vec<String> {
        if self.keys.len() == 1 {
            return models.to_vec();
        }
        models
            .iter()
            .flat_map(|m| self.keys.iter().map(move |(fp, _)| format!("{m}#{fp}")))
            .collect()
    }

    pub fn key_count(&self) -> usize {
        self.keys.len()
    }

    /// The key for a slot (the first key for a bare model name).
    fn key_for(&self, slot: &str) -> &str {
        let fp = split_slot(slot).1;
        self.keys
            .iter()
            .find(|(f, _)| Some(f.as_str()) == fp)
            .unwrap_or(&self.keys[0])
            .1
            .as_str()
    }

    /// Every key, in order (for the live socket, which cannot use the
    /// HTTP agent). Never log these.
    pub fn keys(&self) -> Vec<String> {
        self.keys.iter().map(|(_, k)| k.clone()).collect()
    }

    /// The fallback way to hear the user: one utterance as WAV to a small
    /// model, key after key, model after model. Returns the text.
    pub fn transcribe(&self, wav: &[u8]) -> Result<String, String> {
        let models: Vec<String> = STT_MODELS.iter().map(|m| m.to_string()).collect();
        let mut last = String::from("không có khóa");
        for slot in self.slots(&models) {
            let model = split_slot(&slot).0;
            let b = stt_body(wav);
            let resp = self
                .agent
                .post(&format!("{BASE}/models/{model}:generateContent"))
                .header("x-goog-api-key", self.key_for(&slot))
                .header("content-type", "application/json")
                .send(b.to_string());
            let mut resp = match resp {
                Ok(r) => r,
                Err(e) => {
                    last = format!("Gemini: không gọi được: {e}");
                    continue;
                }
            };
            if let Err(e) = Self::check(&mut resp) {
                last = e;
                continue;
            }
            let text = resp.body_mut().read_to_string().map_err(|e| format!("Gemini: {e}"))?;
            let v: Value = serde_json::from_str(&text).map_err(|e| format!("Gemini: trả lời lạ: {e}"))?;
            return Ok(chunk_text(&v).trim().to_string());
        }
        Err(last)
    }

    /// Open the connection early (design 3.2). Errors are ignored.
    pub fn warm(&self) {
        let _ = self
            .agent
            .get(&format!("{BASE}/models?pageSize=1"))
            .header("x-goog-api-key", &self.keys[0].1)
            .call()
            .map(|mut r| {
                let _ = r.body_mut().read_to_string();
            });
    }

    /// POST `{BASE}/models/<model>:<method>` with the slot's key.
    fn post(&self, slot: &str, method: &str, r: &Request) -> Result<ureq::http::Response<ureq::Body>, String> {
        self.post_raw(slot, method, &body(r))
    }

    fn post_raw(&self, slot: &str, method: &str, body: &Value) -> Result<ureq::http::Response<ureq::Body>, String> {
        let model = split_slot(slot).0;
        self.agent
            .post(&format!("{BASE}/models/{model}:{method}"))
            .header("x-goog-api-key", self.key_for(slot))
            .header("content-type", "application/json")
            .send(body.to_string())
            .map_err(|e| format!("Gemini: không gọi được: {e}"))
    }

    fn check(resp: &mut ureq::http::Response<ureq::Body>) -> Result<(), String> {
        let status = resp.status().as_u16();
        if status == 200 {
            return Ok(());
        }
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        Err(format!("Gemini HTTP {status}: {}", error_message(&text)))
    }

    /// Stream from the first model in `models` that answers. A model that
    /// is overloaded, rate limited or unreachable before any text arrives
    /// is skipped for the next. `on_fail(model, error, ms)` hears about every
    /// model that failed, skipped or not.
    /// Returns the model that answered.
    pub fn stream_any(
        &self,
        models: &[String],
        r: &Request,
        on_text: &mut dyn FnMut(&str) -> bool,
        on_fail: &mut dyn FnMut(&str, &str, f64),
    ) -> Result<(String, Timing), String> {
        let mut errors = Vec::new();
        for (i, model) in models.iter().enumerate() {
            let last = i + 1 == models.len();
            let mut got = false;
            let t0 = Instant::now();
            match self.stream(model, r, &mut |t| {
                got = true;
                on_text(t)
            }) {
                Ok(t) => return Ok((model.clone(), t)),
                Err(e) => {
                    on_fail(model, &e, t0.elapsed().as_secs_f64() * 1000.0);
                    if got || last || !Self::worth_another(&e) {
                        if errors.is_empty() {
                            return Err(e);
                        }
                        errors.push(format!("{model}: {e}"));
                        return Err(errors.join("; "));
                    }
                    errors.push(format!("{model}: {e}"));
                }
            }
        }
        Err(if errors.is_empty() {
            "chưa chọn model nào".into()
        } else {
            errors.join("; ")
        })
    }

    /// Stream the answer to a whole request body (a conversation with
    /// tools) from one slot, every piece as it is. `on_piece` returns false
    /// to stop.
    pub fn stream_raw(
        &self,
        slot: &str,
        body: &Value,
        on_piece: &mut dyn FnMut(&Value) -> bool,
    ) -> Result<Timing, String> {
        let t0 = Instant::now();
        let mut resp = self.post_raw(slot, "streamGenerateContent?alt=sse", body)?;
        Self::check(&mut resp)?;
        read_stream(&mut resp, t0, on_piece)
    }

    /// A daily or per-minute quota that ran out ("429 ... quota ...
    /// Please retry in 63110.5s"): how long to leave the model alone, in
    /// seconds. One hour when the message names no time.
    pub fn quota_wait(e: &str) -> Option<u64> {
        let l = e.to_lowercase();
        if !(l.contains("429") || l.contains("resource_exhausted")) || !(l.contains("quota") || l.contains("exceeded"))
        {
            return None;
        }
        Some(retry_in(&l).unwrap_or(3600).max(1))
    }

    /// A Vietnamese message when every model is out of quota, or None.
    /// `e` is stream_any's error: "model: error; model: error".
    pub fn quota_message(e: &str) -> Option<String> {
        let parts: Vec<&str> = e.split("; ").collect();
        let waits: Vec<u64> = parts.iter().filter_map(|p| Self::quota_wait(p)).collect();
        // Every model ran out, or all but ones that merely timed out.
        let bare = |p: &str| p.split_once(": ").map_or(p.to_string(), |(_, e)| e.to_string());
        let timeouts = parts
            .iter()
            .filter(|p| Self::quota_wait(p).is_none() && (Self::worth_another(p) || Self::worth_another(&bare(p))))
            .count();
        if waits.is_empty() || waits.len() + timeouts != parts.len() {
            return None;
        }
        let secs = *waits.iter().min().unwrap_or(&3600);
        Some(format!(
            "Khóa Gemini đã hết lượt miễn phí (gói free chỉ có vài chục lượt mỗi ngày). \
             Thử lại sau khoảng {}, hoặc bật thanh toán cho khóa ở aistudio.google.com, hoặc dùng khóa khác.",
            human_wait(secs)
        ))
    }

    pub fn worth_another(e: &str) -> bool {
        let l = e.to_lowercase();
        // An overload reported inside the stream, or a dropped stream.
        if ["high demand", "overloaded", "unavailable", "mất kết nối giữa chừng"]
            .iter()
            .any(|k| l.contains(k))
        {
            return true;
        }
        if let Some(rest) = e.strip_prefix("Gemini HTTP ") {
            return rest.get(..3).and_then(|c| c.parse().ok()).is_some_and(retryable);
        }
        // Transport errors: timeouts, refused or dropped connections.
        e.starts_with("Gemini: không gọi được")
    }

    /// Stream the answer; `on_text` gets each piece and returns false to
    /// stop reading (e.g. the user pressed Esc).
    pub fn stream(&self, model: &str, r: &Request, on_text: &mut dyn FnMut(&str) -> bool) -> Result<Timing, String> {
        let t0 = Instant::now();
        let mut resp = self.post(model, "streamGenerateContent?alt=sse", r)?;
        if let Err(e) = Self::check(&mut resp) {
            // Some models refuse a thinking level: try once without it.
            if r.thinking.is_some() && e.to_lowercase().contains("think") {
                let plain = Request {
                    thinking: None,
                    ..r.clone()
                };
                return self.stream(model, &plain, on_text);
            }
            return Err(e);
        }
        read_stream(&mut resp, t0, &mut |v| {
            let text = chunk_text(v);
            text.is_empty() || on_text(&text)
        })
    }

    /// One whole answer (the decider's JSON).
    pub fn generate(&self, model: &str, r: &Request) -> Result<(String, Timing), String> {
        let t0 = Instant::now();
        let mut resp = self.post(model, "generateContent", r)?;
        if let Err(e) = Self::check(&mut resp) {
            if r.thinking.is_some() && e.to_lowercase().contains("think") {
                let plain = Request {
                    thinking: None,
                    ..r.clone()
                };
                return self.generate(model, &plain);
            }
            return Err(e);
        }
        let mut text = String::new();
        resp.body_mut()
            .as_reader()
            .read_to_string(&mut text)
            .map_err(|e| format!("Gemini: {e}"))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("Gemini: trả lời lạ: {e}"))?;
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok((
            chunk_text(&v),
            Timing {
                first_text_ms: Some(ms),
                total_ms: ms,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_shape() {
        let r = Request {
            system: "sys".into(),
            user: "hi".into(),
            thinking: Some("low".into()),
            json: true,
            max_tokens: 512,
            image: None,
        };
        let b = body(&r);
        assert_eq!(b["system_instruction"]["parts"][0]["text"], "sys");
        assert_eq!(b["contents"][0]["role"], "user");
        assert_eq!(b["contents"][0]["parts"][0]["text"], "hi");
        assert_eq!(b["generationConfig"]["thinkingConfig"]["thinkingLevel"], "low");
        assert_eq!(b["generationConfig"]["responseMimeType"], "application/json");
        assert_eq!(b["generationConfig"]["maxOutputTokens"], 512);
        let plain = body(&Request {
            thinking: None,
            json: false,
            ..r
        });
        assert!(plain["generationConfig"].get("thinkingConfig").is_none());
        assert_eq!(plain["contents"][0]["parts"].as_array().unwrap().len(), 1);
        assert!(plain["generationConfig"].get("responseMimeType").is_none());
    }

    #[test]
    fn images_ride_along_as_base64() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(&[0xFF, 0xD8, 0xFF]), "/9j/");
        let b = body(&Request {
            system: "s".into(),
            user: "u".into(),
            thinking: None,
            json: false,
            max_tokens: 10,
            image: Some(vec![0xFF, 0xD8, 0xFF]),
        });
        assert_eq!(b["contents"][0]["parts"][1]["inline_data"]["mime_type"], "image/jpeg");
        assert_eq!(b["contents"][0]["parts"][1]["inline_data"]["data"], "/9j/");
    }

    #[test]
    fn which_errors_try_another_model() {
        assert!(Gemini::worth_another("Gemini HTTP 503: overloaded"));
        assert!(Gemini::worth_another("Gemini HTTP 429: quota"));
        let daily = "Gemini HTTP 429: You exceeded your current quota. Quota exceeded for metric: \
                     generate_content_free_tier_requests, limit: 20. Please retry in 63110.5s.";
        assert_eq!(Gemini::quota_wait(daily), Some(63111));
        assert_eq!(
            Gemini::quota_wait("Gemini HTTP 429: quota exceeded, retry in 17h30m"),
            Some(63000)
        );
        assert_eq!(Gemini::quota_wait("Gemini HTTP 429: quota exceeded"), Some(3600));
        assert_eq!(Gemini::quota_wait("Gemini HTTP 503: high demand"), None);
        let all = format!("a: {daily}; b: Gemini: không gọi được (timeout)");
        let msg = Gemini::quota_message(&all).unwrap();
        assert!(msg.contains("17 giờ 32 phút"), "{msg}");
        assert_eq!(Gemini::quota_message("a: Gemini HTTP 503: high demand"), None);
        assert_eq!(human_wait(90), "2 phút");
    }

    #[test]
    fn several_keys_take_turns_model_by_model() {
        let keys = split_keys(&["k1, k2;k3 \"k1\"".into(), "k2".into(), String::new()]);
        assert_eq!(keys, ["k1", "k2", "k3"]);
        assert_eq!(fingerprint("k1").len(), 6);
        assert_ne!(fingerprint("k1"), fingerprint("k2"));
        assert_eq!(split_slot("m#abc"), ("m", Some("abc")));
        assert_eq!(split_slot("m"), ("m", None));
        let g = Gemini {
            agent: ureq::Agent::new_with_defaults(),
            keys: keys.iter().map(|k| (fingerprint(k), k.clone())).collect(),
        };
        let slots = g.slots(&["a".into(), "b".into()]);
        assert_eq!(slots.len(), 6);
        assert!(slots[0].starts_with("a#") && slots[2].starts_with("a#") && slots[3].starts_with("b#"));
        assert_eq!(g.key_for(&slots[1]), "k2");
        assert_eq!(g.key_for("a"), "k1");
        assert_eq!(human_wait(3599), "1 giờ");
        assert!(Gemini::worth_another("Gemini: không gọi được: timeout"));
        assert!(Gemini::worth_another(
            "Gemini: This model is currently experiencing high demand."
        ));
        assert!(!Gemini::worth_another("Gemini HTTP 400: bad request"));
        assert!(!Gemini::worth_another("Gemini HTTP 403: key"));
    }

    #[test]
    fn sse_events_and_text() {
        let mut s = Sse::default();
        let stream = "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"click #1\\n\"}]}}]}\r\n\r\n\
                      data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"hidden\",\"thought\":true},{\"text\":\"press Enter\"}]},\"finishReason\":\"STOP\"}]}\n";
        let mut events = Vec::new();
        for line in stream.lines() {
            if let Some(d) = s.line(line) {
                events.push(d);
            }
        }
        if let Some(d) = s.end() {
            events.push(d);
        }
        assert_eq!(events.len(), 2);
        let v0: Value = serde_json::from_str(&events[0]).unwrap();
        let v1: Value = serde_json::from_str(&events[1]).unwrap();
        assert_eq!(chunk_text(&v0), "click #1\n");
        assert_eq!(chunk_text(&v1), "press Enter", "thoughts are left out");
        assert_eq!(finish_reason(&v1).as_deref(), Some("STOP"));
        assert_eq!(finish_reason(&v0), None);
    }

    #[test]
    fn errors_read_well() {
        assert_eq!(
            error_message("{\"error\":{\"code\":400,\"message\":\"API key not valid\"}}"),
            "API key not valid"
        );
        assert_eq!(error_message("plain"), "plain");
    }
}
