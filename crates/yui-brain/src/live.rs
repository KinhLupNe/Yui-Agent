//! Hearing the user (plan 3.2): Gemini's live transcription over one
//! WebSocket. Audio goes up in 100 ms chunks of 16 kHz PCM while the user
//! speaks; early guesses (`interimInputTranscription`) come back while
//! they are still speaking, and the final text (`inputTranscription`)
//! when they pause. Yui's own voice detector marks the start and end of
//! each sentence (`activityStart` / `activityEnd`): the server's detector
//! is off, as it starts late and drops the first words.
//!
//! If the live model cannot be used (no access on this key, network), the
//! listener falls back to [`crate::gemini::Gemini::transcribe`]: the whole
//! utterance as one WAV to a small model, after the user stops.
//!
//! The JSON helpers are pure and tested on any OS; the socket is Windows
//! only, like the HTTPS client.

use serde_json::{Value, json};

/// The live transcription model (override with YUI_STT_MODEL).
pub const LIVE_MODEL: &str = "gemini-3.5-transcribe-live";
pub const LIVE_URL: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
/// Language hint (override with YUI_VOICE_LANG, comma separated; empty for
/// automatic detection).
pub const LANG: &str = "vi-VN";
/// Words the transcriber should spell the way apps spell them.
pub const VOCABULARY: [&str; 24] = [
    "Yui",
    "Chrome",
    "Edge",
    "Notepad",
    "Excel",
    "Word",
    "PowerPoint",
    "Zalo",
    "Facebook",
    "YouTube",
    "Google",
    "Gmail",
    "File Explorer",
    "Settings",
    "Paint",
    "Calculator",
    "Spotify",
    "Teams",
    "Outlook",
    "Discord",
    "Telegram",
    "Visual Studio Code",
    "Ctrl",
    "Enter",
];

#[derive(Debug, Clone, PartialEq)]
pub enum LiveEvent {
    /// The session is set up: audio may flow.
    Ready,
    Interim(String),
    Final(String),
    /// The server considers the turn over.
    TurnDone,
    /// The server is closing the session soon.
    GoAway,
    Error(String),
}

pub fn languages() -> Vec<String> {
    let v = std::env::var("YUI_VOICE_LANG").unwrap_or_else(|_| LANG.to_string());
    v.split([',', ';', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

pub fn model() -> String {
    std::env::var("YUI_STT_MODEL")
        .ok()
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| LIVE_MODEL.to_string())
}

/// The first message of a session.
pub fn setup(model: &str, langs: &[String]) -> Value {
    json!({
        "setup": {
            "model": format!("models/{model}"),
            "generationConfig": { "responseModalities": ["TEXT"] },
            // Yui's own voice detector says when speech starts, with the
            // audio from just before it: the server's detector starts late
            // and drops the first words.
            "realtimeInputConfig": { "automaticActivityDetection": { "disabled": true } },
            "inputAudioTranscription": {
                "languageCodes": langs,
                "mode": "SMART",
                "customVocabulary": VOCABULARY,
            }
        }
    })
}

/// One chunk of 16 kHz mono PCM.
pub fn audio(samples: &[i16]) -> String {
    json!({
        "realtimeInput": {
            "audio": {
                "data": crate::gemini::base64(&yui_core::voice::pcm_bytes(samples)),
                "mimeType": "audio/pcm;rate=16000",
            }
        }
    })
    .to_string()
}

/// The user started speaking (sent before the pre-roll).
pub fn activity_start() -> String {
    json!({ "realtimeInput": { "activityStart": {} } }).to_string()
}

/// The user stopped speaking.
pub fn audio_end() -> String {
    json!({ "realtimeInput": { "activityEnd": {} } }).to_string()
}

fn text_of(v: &Value) -> Option<String> {
    v.get("text").and_then(Value::as_str).map(str::to_string)
}

/// What one server message says.
pub fn parse(msg: &str) -> Vec<LiveEvent> {
    let Ok(v) = serde_json::from_str::<Value>(msg) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if v.get("setupComplete").is_some() {
        out.push(LiveEvent::Ready);
    }
    if v.get("goAway").is_some() {
        out.push(LiveEvent::GoAway);
    }
    if let Some(e) = v.get("error") {
        let m = e
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| e.to_string());
        out.push(LiveEvent::Error(m));
    }
    if let Some(c) = v.get("serverContent") {
        let pick = |a: &str, b: &str| c.get(a).or_else(|| c.get(b)).and_then(text_of);
        if let Some(t) = pick("interimInputTranscription", "interim_input_transcription") {
            out.push(LiveEvent::Interim(t));
        }
        if let Some(t) = pick("inputTranscription", "input_transcription") {
            out.push(LiveEvent::Final(t));
        }
        if c.get("turnComplete").and_then(Value::as_bool) == Some(true)
            || c.get("generationComplete").and_then(Value::as_bool) == Some(true)
        {
            out.push(LiveEvent::TurnDone);
        }
    }
    out
}

#[cfg(windows)]
pub use socket::Live;

#[cfg(windows)]
mod socket {
    use std::net::TcpStream;
    use std::time::Duration;

    use tungstenite::stream::MaybeTlsStream;
    use tungstenite::{Message, WebSocket};

    use super::*;

    pub struct Live {
        ws: WebSocket<MaybeTlsStream<TcpStream>>,
        ready: bool,
    }

    fn tcp(ws: &WebSocket<MaybeTlsStream<TcpStream>>) -> Option<&TcpStream> {
        match ws.get_ref() {
            MaybeTlsStream::Plain(s) => Some(s),
            MaybeTlsStream::NativeTls(t) => Some(t.get_ref()),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    impl Live {
        /// Connect and send the setup. Audio is accepted once
        /// [`LiveEvent::Ready`] has come (see [`Live::ready`]).
        pub fn connect(key: &str, model: &str, langs: &[String]) -> Result<Live, String> {
            Self::open(key, &setup(model, langs))
        }

        /// Connect and send any setup message (the Live agent's too).
        pub fn open(key: &str, setup_msg: &Value) -> Result<Live, String> {
            let host = "generativelanguage.googleapis.com:443";
            let addr = std::net::ToSocketAddrs::to_socket_addrs(host)
                .map_err(|e| format!("không tìm được máy chủ: {e}"))?
                .next()
                .ok_or("không tìm được máy chủ")?;
            let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(|e| format!("mạng: {e}"))?;
            let _ = stream.set_nodelay(true);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
            let url = format!("{LIVE_URL}?key={key}");
            let (mut ws, _) = tungstenite::client_tls(url, stream).map_err(|e| {
                // Never print the URL: it holds the key.
                let s = match &e {
                    tungstenite::HandshakeError::Failure(tungstenite::Error::Http(r)) => {
                        let body = r
                            .body()
                            .as_deref()
                            .map(|b| crate::gemini::error_message(&String::from_utf8_lossy(b)))
                            .unwrap_or_default();
                        format!("HTTP {} {body}", r.status().as_u16())
                    }
                    other => other.to_string(),
                };
                let s = s.split("key=").next().unwrap_or("lỗi").to_string();
                format!("không mở được kết nối nghe: {s}")
            })?;
            ws.send(Message::text(setup_msg.to_string()))
                .map_err(|e| format!("gửi cấu hình: {e}"))?;
            if let Some(s) = tcp(&ws) {
                let _ = s.set_read_timeout(Some(Duration::from_millis(5)));
            }
            Ok(Live { ws, ready: false })
        }

        pub fn ready(&self) -> bool {
            self.ready
        }

        /// Send one message as is.
        pub fn send(&mut self, msg: String) -> Result<(), String> {
            self.ws.send(Message::text(msg)).map_err(|e| format!("gửi: {e}"))
        }

        /// Raw server messages that have arrived (waits at most a few ms).
        /// Err when the session is closed. Marks the session ready on
        /// setupComplete.
        pub fn poll_raw(&mut self, out: &mut Vec<String>) -> Result<(), String> {
            loop {
                let text = match self.ws.read() {
                    Ok(Message::Text(t)) => t.as_str().to_string(),
                    Ok(Message::Binary(b)) => match String::from_utf8(b.to_vec()) {
                        Ok(t) => t,
                        Err(_) => continue,
                    },
                    Ok(Message::Close(f)) => {
                        let why = f
                            .map(|f| format!("{} {}", u16::from(f.code), f.reason))
                            .unwrap_or_default();
                        return Err(format!("máy chủ đóng phiên: {why}"));
                    }
                    Ok(_) => continue,
                    Err(tungstenite::Error::Io(e))
                        if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
                    {
                        return Ok(());
                    }
                    Err(e) => return Err(format!("phiên: {e}")),
                };
                if std::env::var_os("YUI_STT_DEBUG").is_some() {
                    // Audio chunks are long and useless in a log.
                    if text.contains("\"inlineData\"") {
                        eprintln!("[live] (audio {} bytes)", text.len());
                    } else {
                        eprintln!("[live] {text}");
                    }
                }
                if text.contains("\"setupComplete\"") {
                    self.ready = true;
                }
                out.push(text);
            }
        }

        pub fn send_audio(&mut self, samples: &[i16]) -> Result<(), String> {
            self.ws
                .send(Message::text(audio(samples)))
                .map_err(|e| format!("gửi âm thanh: {e}"))
        }

        pub fn start_activity(&mut self) -> Result<(), String> {
            self.ws
                .send(Message::text(activity_start()))
                .map_err(|e| format!("gửi âm thanh: {e}"))
        }

        pub fn end_audio(&mut self) -> Result<(), String> {
            self.ws
                .send(Message::text(audio_end()))
                .map_err(|e| format!("gửi âm thanh: {e}"))
        }

        /// Read what has arrived (waits at most a few ms). Err when the
        /// session is closed.
        pub fn poll(&mut self, out: &mut Vec<LiveEvent>) -> Result<(), String> {
            loop {
                match self.ws.read() {
                    Ok(Message::Text(t)) => self.take(t.as_str(), out),
                    Ok(Message::Binary(b)) => {
                        if let Ok(t) = std::str::from_utf8(&b) {
                            self.take(t, out);
                        }
                    }
                    Ok(Message::Close(f)) => {
                        let why = f
                            .map(|f| format!("{} {}", u16::from(f.code), f.reason))
                            .unwrap_or_default();
                        return Err(format!("máy chủ đóng phiên nghe: {why}"));
                    }
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(e))
                        if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
                    {
                        return Ok(());
                    }
                    Err(e) => return Err(format!("phiên nghe: {e}")),
                }
            }
        }

        fn take(&mut self, text: &str, out: &mut Vec<LiveEvent>) {
            // YUI_STT_DEBUG=1: every server message on stderr (they hold no key).
            if std::env::var_os("YUI_STT_DEBUG").is_some() {
                eprintln!("[live] {text}");
            }
            for e in parse(text) {
                if e == LiveEvent::Ready {
                    self.ready = true;
                }
                out.push(e);
            }
        }

        pub fn close(mut self) {
            let _ = self.ws.close(None);
            let _ = self.ws.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_shape() {
        let s = setup("m", &["vi-VN".into()]);
        assert_eq!(s["setup"]["model"], "models/m");
        assert_eq!(s["setup"]["inputAudioTranscription"]["languageCodes"][0], "vi-VN");
        assert_eq!(s["setup"]["generationConfig"]["responseModalities"][0], "TEXT");
    }

    #[test]
    fn audio_shape() {
        let v: Value = serde_json::from_str(&audio(&[1, -1])).unwrap();
        assert_eq!(v["realtimeInput"]["audio"]["mimeType"], "audio/pcm;rate=16000");
        assert_eq!(v["realtimeInput"]["audio"]["data"], "AQD//w==");
        let e: Value = serde_json::from_str(&audio_end()).unwrap();
        assert!(e["realtimeInput"]["activityEnd"].is_object());
        let s: Value = serde_json::from_str(&activity_start()).unwrap();
        assert!(s["realtimeInput"]["activityStart"].is_object());
    }

    #[test]
    fn parse_messages() {
        assert_eq!(parse(r#"{"setupComplete":{}}"#), vec![LiveEvent::Ready]);
        assert_eq!(
            parse(r#"{"serverContent":{"interimInputTranscription":{"text":"mở"}}}"#),
            vec![LiveEvent::Interim("mở".into())]
        );
        assert_eq!(
            parse(r#"{"serverContent":{"inputTranscription":{"text":"Mở Chrome."},"turnComplete":true}}"#),
            vec![LiveEvent::Final("Mở Chrome.".into()), LiveEvent::TurnDone]
        );
        assert_eq!(parse(r#"{"server_content":{}}"#), Vec::<LiveEvent>::new());
        assert_eq!(
            parse(r#"{"error":{"message":"bad"}}"#),
            vec![LiveEvent::Error("bad".into())]
        );
        assert!(parse("not json").is_empty());
    }
}
