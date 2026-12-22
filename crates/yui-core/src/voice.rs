//! Listening to the user (plan 3.1–3.3, UI plan 4.2), the pure part.
//!
//! The microphone gives 16 kHz mono 16-bit samples. [`Vad`] cuts them in
//! 20 ms frames and decides, on the machine and without the network, when
//! the user starts and stops speaking: the frame energy must stand a few
//! decibels above a noise floor that keeps adapting (slowly even while the
//! user speaks), for a few frames in a row; a run of quiet frames ends the
//! speech. The last few hundred milliseconds before the start are kept, so
//! the first syllable is not lost. It also gives four band levels with
//! attack and release, for the four-bar wave of the command bar.
//!
//! [`Transcript`] joins what the speech-to-text service sends back: early
//! (interim) guesses while the user speaks, and final pieces.

use std::collections::VecDeque;

/// Samples per second.
pub const RATE: u32 = 16_000;
/// Samples per frame (20 ms).
pub const FRAME: usize = 320;
/// Frame energy above the noise floor (dB) that counts as voice.
pub const VOICE_DB: f32 = 11.0;
/// Below this absolute level (dBFS) nothing counts as voice.
pub const MIN_DB: f32 = -52.0;
/// The floor taken from the first frame is at most this (dBFS).
pub const FIRST_FLOOR_DB: f32 = -40.0;
/// Voiced frames in a row before speech starts (60 ms).
pub const START_FRAMES: u32 = 3;
/// Quiet frames in a row that end the speech (700 ms).
pub const END_FRAMES: u32 = 35;
/// Audio kept from before the start (400 ms).
pub const PREROLL_FRAMES: usize = 20;
/// Band edges in DFT bins of 50 Hz: ~100–300, 300–800, 800–2000, 2000–5000 Hz.
const BANDS: [(usize, usize); 4] = [(2, 6), (6, 16), (16, 40), (40, 100)];

/// What one push of samples produced, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum VadOut {
    /// The user started speaking: the pre-roll and the frames that
    /// confirmed the start.
    Start(Vec<i16>),
    /// More of the speech (including the quiet tail before it ends).
    Audio(Vec<i16>),
    /// The speech ended. `voiced_ms` is how long it was voiced.
    End { voiced_ms: u32 },
}

#[derive(Debug, Clone)]
pub struct Vad {
    floor_db: f32,
    band_floor: [f32; 4],
    voiced_run: u32,
    quiet_run: u32,
    voiced_frames: u32,
    speaking: bool,
    level: f32,
    bands: [f32; 4],
    partial: Vec<i16>,
    pre: VecDeque<i16>,
    /// Frames seen (the floor settles during the first second).
    frames: u64,
    window: Vec<f32>,
    cos: Vec<f32>,
    sin: Vec<f32>,
}

impl Default for Vad {
    fn default() -> Self {
        Self::new()
    }
}

/// Energy of samples in dBFS.
pub fn db(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return -100.0;
    }
    let sum: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    let mean = sum / samples.len() as f64 / (32768.0 * 32768.0);
    (10.0 * (mean + 1e-10).log10()) as f32
}

fn approach(v: f32, target: f32, up: f32, down: f32) -> f32 {
    let k = if target > v { up } else { down };
    v + (target - v) * k
}

impl Vad {
    pub fn new() -> Vad {
        let n = FRAME;
        let window = (0..n)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (n - 1) as f32).cos())
            .collect();
        // One table of n entries serves every bin: index (k * i) mod n.
        let cos = (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos())
            .collect();
        let sin = (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * i as f32 / n as f32).sin())
            .collect();
        Vad {
            floor_db: -60.0,
            band_floor: [-70.0; 4],
            voiced_run: 0,
            quiet_run: 0,
            voiced_frames: 0,
            speaking: false,
            level: 0.0,
            bands: [0.0; 4],
            partial: Vec::with_capacity(FRAME),
            pre: VecDeque::with_capacity(FRAME * (PREROLL_FRAMES + START_FRAMES as usize)),
            frames: 0,
            window,
            cos,
            sin,
        }
    }

    pub fn speaking(&self) -> bool {
        self.speaking
    }

    /// Overall level, 0..1.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// The four bars, 0..1 (low to high pitch).
    pub fn bands(&self) -> [f32; 4] {
        self.bands
    }

    pub fn floor_db(&self) -> f32 {
        self.floor_db
    }

    /// Forget the speech in progress (the listener was turned off).
    pub fn reset(&mut self) {
        self.speaking = false;
        self.voiced_run = 0;
        self.quiet_run = 0;
        self.voiced_frames = 0;
        self.pre.clear();
        self.partial.clear();
    }

    /// Band energies of one frame in dB.
    fn band_db(&self, frame: &[i16]) -> [f32; 4] {
        let n = FRAME;
        let x: Vec<f32> = frame
            .iter()
            .zip(&self.window)
            .map(|(&s, w)| s as f32 / 32768.0 * w)
            .collect();
        let mut out = [0.0f32; 4];
        for (b, &(lo, hi)) in BANDS.iter().enumerate() {
            let mut e = 0.0f32;
            for k in lo..hi {
                let (mut re, mut im) = (0.0f32, 0.0f32);
                let mut idx = 0usize;
                for &v in &x {
                    re += v * self.cos[idx];
                    im -= v * self.sin[idx];
                    idx += k;
                    if idx >= n {
                        idx -= n;
                    }
                }
                e += re * re + im * im;
            }
            out[b] = 10.0 * (e / (hi - lo) as f32 + 1e-10).log10();
        }
        out
    }

    /// One frame: levels, then the speech state.
    fn frame(&mut self, frame: &[i16], out: &mut Vec<VadOut>) {
        self.frames += 1;
        let e = db(frame);
        // The first frame sets the floor (capped, in case the user is
        // already speaking): speech right when the mic opens still counts.
        if self.frames == 1 {
            self.floor_db = e.min(FIRST_FLOOR_DB);
            let bd = self.band_db(frame);
            for (f, d) in self.band_floor.iter_mut().zip(bd) {
                *f = d.min(FIRST_FLOOR_DB - 10.0);
            }
        }
        let voiced = e > MIN_DB && e > self.floor_db + VOICE_DB;

        // The floor: quick down, slow up; very slow while speaking, so a
        // fan that starts mid-sentence is learned too.
        let (up, down) = if self.speaking || voiced {
            (0.002, 0.05)
        } else {
            (0.02, 0.2)
        };
        self.floor_db = approach(self.floor_db, e, up, down).max(-90.0);

        // The wave.
        let bd = self.band_db(frame);
        for (i, &d) in bd.iter().enumerate() {
            // A band of a few bins jumps a lot frame to frame: its floor
            // follows the mean (not the dips) and the bar needs a margin.
            let (up, down) = if voiced || self.speaking {
                (0.002, 0.02)
            } else {
                (0.05, 0.05)
            };
            self.band_floor[i] = approach(self.band_floor[i], d, up, down).max(-100.0);
            let target = ((d - self.band_floor[i] - 7.0) / 28.0).clamp(0.0, 1.0);
            self.bands[i] = approach(self.bands[i], target, 0.6, 0.18);
        }
        let target = ((e - self.floor_db - 3.0) / 30.0).clamp(0.0, 1.0);
        self.level = approach(self.level, target, 0.6, 0.15);

        if voiced {
            self.voiced_run += 1;
            self.quiet_run = 0;
        } else {
            self.voiced_run = 0;
            self.quiet_run += 1;
        }

        if !self.speaking {
            self.pre.extend(frame.iter().copied());
            let keep = FRAME * (PREROLL_FRAMES + START_FRAMES as usize);
            while self.pre.len() > keep {
                self.pre.pop_front();
            }
            if self.voiced_run >= START_FRAMES {
                self.speaking = true;
                self.voiced_frames = self.voiced_run;
                self.quiet_run = 0;
                out.push(VadOut::Start(self.pre.drain(..).collect()));
            }
            return;
        }

        if voiced {
            self.voiced_frames += 1;
        }
        out.push(VadOut::Audio(frame.to_vec()));
        if self.quiet_run >= END_FRAMES {
            self.speaking = false;
            out.push(VadOut::End {
                voiced_ms: self.voiced_frames * 20,
            });
            self.voiced_frames = 0;
        }
    }

    /// Feed samples (any length); whole frames are processed.
    pub fn push(&mut self, samples: &[i16], out: &mut Vec<VadOut>) {
        let mut rest = samples;
        while !rest.is_empty() {
            let take = (FRAME - self.partial.len()).min(rest.len());
            self.partial.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.partial.len() == FRAME {
                let f = std::mem::take(&mut self.partial);
                self.frame(&f, out);
                self.partial = f;
                self.partial.clear();
            }
        }
    }
}

/// What the speech-to-text service has heard so far in one utterance.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Transcript {
    committed: String,
    interim: String,
}

fn join(a: &str, b: &str) -> String {
    let b = b.trim();
    if a.is_empty() {
        return b.to_string();
    }
    if b.is_empty() {
        return a.to_string();
    }
    if b.starts_with([',', '.', '!', '?', ';', ':']) {
        format!("{a}{b}")
    } else {
        format!("{a} {b}")
    }
}

impl Transcript {
    /// An early guess for the part not final yet (replaces the last one).
    /// Services differ: some send the whole text so far, some only the
    /// new part; both are handled.
    pub fn interim(&mut self, text: &str) {
        let t = text.trim();
        self.interim = match t.strip_prefix(self.committed.as_str()) {
            Some(rest) if !self.committed.is_empty() => rest.trim().to_string(),
            _ => t.to_string(),
        };
    }

    /// A final piece.
    pub fn commit(&mut self, text: &str) {
        let t = text.trim();
        if t.is_empty() {
            return;
        }
        self.committed = if !self.committed.is_empty() && t.starts_with(self.committed.as_str()) {
            t.to_string()
        } else {
            join(&self.committed, t)
        };
        self.interim.clear();
    }

    /// What to show now.
    pub fn text(&self) -> String {
        join(&self.committed, &self.interim)
    }

    /// The final text: the committed pieces, else the last guess.
    pub fn finish(&self) -> String {
        clean(&self.text())
    }

    pub fn is_empty(&self) -> bool {
        self.committed.is_empty() && self.interim.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Transcript::default();
    }
}

/// `text` without a leading `said` (compared ignoring case, spaces and
/// punctuation). A live session may repeat every earlier sentence in each
/// new final text; what was already handed on is cut off.
pub fn strip_said<'a>(said: &str, text: &'a str) -> &'a str {
    let key = |c: char| c.is_alphanumeric();
    let want: Vec<char> = said.chars().filter(|&c| key(c)).flat_map(char::to_lowercase).collect();
    if want.is_empty() {
        return text;
    }
    let mut i = 0;
    for (pos, c) in text.char_indices() {
        if i == want.len() {
            return text[pos..].trim_start_matches(|c: char| !c.is_alphanumeric());
        }
        if !key(c) {
            continue;
        }
        let mut lc = c.to_lowercase();
        if lc.next() != Some(want[i]) {
            return text;
        }
        i += 1;
    }
    if i == want.len() { "" } else { text }
}

/// Tidy a transcript into a request: trim, drop a trailing full stop,
/// drop noise markers such as "[tiếng ồn]" or "(cười)".
pub fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '[' | '(' | '<' => depth += 1,
            ']' | ')' | '>' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let t = out.split_whitespace().collect::<Vec<_>>().join(" ");
    t.trim_end_matches(['.', '。']).trim().to_string()
}

fn stop_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| match w {
            // "huỷ" and "hủy" are the same word.
            "huỷ" => "hủy".to_string(),
            w => w.to_string(),
        })
        .collect()
}

/// Where in the words an order to stop is, if there is one. "đừng dừng" is
/// none, nor is a thing that is called so ("bấm nút Dừng", "gõ chữ thôi"),
/// nor "thôi" at the end of a request ("một cái thôi").
fn stop_at(w: &[String]) -> Option<usize> {
    let is = |i: usize, any: &[&str]| w.get(i).is_some_and(|x| any.contains(&x.as_str()));
    let named = |i: usize| {
        const NAMES: [&str; 16] = [
            "nút", "chữ", "từ", "ô", "tab", "mục", "menu", "phím", "icon", "dòng", "lệnh", "cụm", "tên", "link",
            "biểu", "tượng",
        ];
        (1..=2).any(|k| i >= k && is(i - k, &NAMES))
    };
    let not = |i: usize| i > 0 && is(i - 1, &["đừng", "không", "ko", "chưa", "chớ", "don", "t"]);
    (0..w.len()).find(|&i| {
        if named(i) || not(i) {
            return false;
        }
        if is(i, &["dừng", "ngừng", "stop", "hủy", "khoan"]) {
            return true;
        }
        if is(i, &["thôi"]) {
            // Said first, or next to another word of the kind.
            return i == 0
                || is(
                    i + 1,
                    &["dừng", "ngừng", "stop", "thôi", "đủ", "khoan", "không", "đừng"],
                )
                || is(i - 1, &["thôi", "yui", "ơi", "à", "ê"]);
        }
        // "đừng làm nữa", "không cần nữa", "đủ rồi".
        let more = (i + 1..(i + 5).min(w.len())).any(|k| is(k, &["nữa"]));
        is(i, &["đừng"]) && more
            || is(i, &["không", "ko"]) && is(i + 1, &["cần", "làm"]) && more
            || is(i, &["đủ"]) && is(i + 1, &["rồi"])
    })
}

/// Somewhere in the words the user says to stop. While Yui works this ends
/// the work at once, from the first word heard: a stop too many costs a
/// sentence, one too few costs whatever Yui does next.
pub fn wants_stop(text: &str) -> bool {
    stop_at(&stop_words(text)).is_some()
}

/// Longest title of a task, in letters.
const TITLE_MAX: usize = 48;

/// What a request is called while Yui works on it: its own words, without
/// the calling and the politeness around them. None when nothing is left.
pub fn title(text: &str) -> Option<String> {
    const LEAD: [&str; 34] = [
        "yui", "ơi", "ê", "này", "à", "ờ", "ừ", "ừm", "rồi", "ok", "bây", "giờ", "bạn", "em", "hãy", "giúp", "hộ",
        "giùm", "làm", "ơn", "tôi", "tớ", "mình", "tao", "cho", "thử", "có", "thể", "muốn", "cần", "được", "không",
        "please", "nhờ",
    ];
    const TAIL: [&str; 14] = [
        "đi", "nhé", "nha", "nhá", "ạ", "với", "giúp", "tôi", "mình", "hộ", "giùm", "cái", "được", "không",
    ];
    let bare = |w: &str| {
        w.to_lowercase()
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_string()
    };
    let t = clean(text);
    let mut w: Vec<&str> = t.split_whitespace().collect();
    // "làm bài tập" is the work itself, "làm ơn" is not.
    while let Some(x) = w.first().map(|x| bare(x))
        && LEAD.contains(&x.as_str())
        && (x != "làm" || w.get(1).is_some_and(|y| bare(y) == "ơn"))
    {
        w.remove(0);
    }
    while w.len() > 2 && w.last().is_some_and(|x| TAIL.contains(&bare(x).as_str())) {
        w.pop();
    }
    let mut out = String::new();
    for x in w {
        if !out.is_empty() && out.chars().count() + 1 + x.chars().count() > TITLE_MAX {
            out = format!("{}…", out.trim_end_matches([',', '.', ';', ':']));
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(x);
    }
    let out: String = out
        .trim_end_matches([',', '.', ';', ':', '?', '!'])
        .chars()
        .take(TITLE_MAX + 1)
        .collect();
    let mut c = out.chars();
    let first = c.next()?;
    Some(first.to_uppercase().chain(c).collect())
}

/// The user says to stop and nothing else ("dừng", "thôi dừng dừng dừng",
/// "đừng làm nữa"): nothing is done until they ask for something new.
pub fn is_stop(text: &str) -> bool {
    const REST: [&str; 48] = [
        "dừng", "ngừng", "stop", "hủy", "khoan", "thôi", "đừng", "không", "ko", "cần", "đủ", "rồi", "nữa", "lại", "đi",
        "ngay", "luôn", "hết", "bỏ", "yui", "ơi", "ê", "này", "nha", "nhé", "nào", "đã", "làm", "gõ", "bấm", "viết",
        "vẽ", "điền", "mà", "tao", "tôi", "mình", "bảo", "cái", "coi", "xem", "ạ", "à", "a", "ừ", "ok", "it", "please",
    ];
    let w = stop_words(text);
    stop_at(&w).is_some() && w.iter().all(|x| REST.contains(&x.as_str()))
}

/// The user changes what they asked for while Yui works ("không phải, dòng
/// dưới cơ", "khoan đã"): what is not done yet must not go on. Anything
/// else they say does not stop the work. Accents matter here: "nhầm" is a
/// correction, "nhắm" is not.
pub fn is_change(text: &str) -> bool {
    const WORDS: [&str; 22] = [
        "không phải",
        "ko phải",
        "nhầm",
        "sai rồi",
        "à không",
        "ý tôi là",
        "ý mình là",
        "ý tao là",
        "sửa lại",
        "đổi lại",
        "thay vì",
        "thay vào đó",
        "đừng",
        "khoan",
        "đợi đã",
        "chờ đã",
        "đợi chút",
        "chờ chút",
        "bỏ qua",
        "wait",
        "no no",
        "not that",
    ];
    let words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    let t = format!(" {} ", words.join(" "));
    WORDS.iter().any(|w| t.contains(&format!(" {w} ")))
}

/// A WAV file (16-bit mono PCM) of the samples.
pub fn wav(samples: &[i16]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut v = Vec::with_capacity(44 + data as usize);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&RATE.to_le_bytes());
    v.extend_from_slice(&(RATE * 2).to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        v.extend_from_slice(&s.to_le_bytes());
    }
    v
}

/// Little-endian bytes of the samples (the streaming format).
pub fn pcm_bytes(samples: &[i16]) -> Vec<u8> {
    let mut v = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        v.extend_from_slice(&s.to_le_bytes());
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Quiet noise around -65 dBFS.
    fn noise(n: usize, seed: &mut u32) -> Vec<i16> {
        (0..n)
            .map(|_| {
                *seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                ((*seed >> 16) as i16 % 40) - 20
            })
            .collect()
    }

    /// A "voice": a 220 Hz tone with harmonics at about -15 dBFS.
    fn voice(n: usize, start: usize) -> Vec<i16> {
        (0..n)
            .map(|i| {
                let t = (start + i) as f32 / RATE as f32;
                let v = (2.0 * std::f32::consts::PI * 220.0 * t).sin() * 0.5
                    + (2.0 * std::f32::consts::PI * 660.0 * t).sin() * 0.2
                    + (2.0 * std::f32::consts::PI * 1500.0 * t).sin() * 0.1;
                (v * 8000.0) as i16
            })
            .collect()
    }

    fn run(v: &mut Vad, s: &[i16]) -> Vec<VadOut> {
        let mut out = Vec::new();
        // Odd chunk sizes, like a sound card.
        for c in s.chunks(173) {
            v.push(c, &mut out);
        }
        out
    }

    #[test]
    fn silence_never_starts() {
        let mut seed = 1;
        let mut v = Vad::new();
        let out = run(&mut v, &noise(RATE as usize * 3, &mut seed));
        assert!(out.is_empty(), "{:?}", out.len());
        assert!(!v.speaking());
        assert!(v.floor_db() < -50.0, "{}", v.floor_db());
    }

    #[test]
    fn speech_starts_and_ends_with_preroll() {
        let mut seed = 7;
        let mut v = Vad::new();
        let mut s = noise(RATE as usize, &mut seed);
        s.extend(voice(RATE as usize / 2, 0));
        s.extend(noise(RATE as usize * 2, &mut seed));
        let out = run(&mut v, &s);
        let starts: Vec<_> = out.iter().filter(|o| matches!(o, VadOut::Start(_))).collect();
        assert_eq!(starts.len(), 1);
        if let VadOut::Start(pre) = starts[0] {
            assert!(pre.len() >= FRAME * PREROLL_FRAMES, "{}", pre.len());
        }
        let ends: Vec<_> = out
            .iter()
            .filter_map(|o| match o {
                VadOut::End { voiced_ms } => Some(*voiced_ms),
                _ => None,
            })
            .collect();
        assert_eq!(ends.len(), 1);
        assert!((400..=620).contains(&ends[0]), "{}", ends[0]);
        assert!(!v.speaking());
        // Audio flows only between start and end.
        let first_end = out.iter().position(|o| matches!(o, VadOut::End { .. })).unwrap();
        assert_eq!(first_end, out.len() - 1);
    }

    #[test]
    fn speech_at_once_is_not_lost() {
        let mut seed = 5;
        let mut v = Vad::new();
        // Speech 100 ms after the mic opens.
        let mut s = noise(FRAME * 5, &mut seed);
        s.extend(voice(RATE as usize / 2, 0));
        s.extend(noise(RATE as usize * 2, &mut seed));
        let out = run(&mut v, &s);
        match &out[0] {
            VadOut::Start(pre) => assert!(pre.len() >= FRAME * 5, "{}", pre.len()),
            o => panic!("{o:?}"),
        }
        assert!(out.iter().any(|o| matches!(o, VadOut::End { .. })));
        // Even speech in the very first frame.
        let mut v = Vad::new();
        let mut s = voice(RATE as usize / 2, 0);
        s.extend(noise(RATE as usize * 2, &mut seed));
        let out = run(&mut v, &s);
        assert!(matches!(out[0], VadOut::Start(_)), "{:?}", out.len());
    }

    #[test]
    fn wave_moves_with_voice() {
        let mut seed = 3;
        let mut v = Vad::new();
        run(&mut v, &noise(RATE as usize, &mut seed));
        let quiet = v.bands();
        assert!(quiet.iter().all(|&b| b < 0.15), "{quiet:?}");
        run(&mut v, &voice(RATE as usize / 5, 0));
        assert!(v.level() > 0.5, "{}", v.level());
        let b = v.bands();
        assert!(b[0] > 0.4 && b[1] > 0.3, "{b:?}");
    }

    #[test]
    fn transcript_joins_pieces() {
        let mut t = Transcript::default();
        t.interim("mở");
        t.interim("mở note");
        assert_eq!(t.text(), "mở note");
        t.commit("Mở Notepad");
        assert_eq!(t.text(), "Mở Notepad");
        t.interim("rồi gõ");
        assert_eq!(t.text(), "Mở Notepad rồi gõ");
        // Cumulative style.
        t.interim("Mở Notepad rồi gõ chào");
        assert_eq!(t.text(), "Mở Notepad rồi gõ chào");
        t.commit("rồi gõ chào.");
        assert_eq!(t.finish(), "Mở Notepad rồi gõ chào");
        t.commit("Mở Notepad rồi gõ chào. Xong");
        assert_eq!(t.text(), "Mở Notepad rồi gõ chào. Xong");
        t.clear();
        assert!(t.is_empty());
        t.interim("chỉ đoán");
        assert_eq!(t.finish(), "chỉ đoán");
    }

    #[test]
    fn clean_and_stop_words() {
        assert_eq!(clean(" [tiếng ồn] mở   Chrome. "), "mở Chrome");
        assert_eq!(clean("(cười)"), "");
        assert!(is_stop("Dừng lại!"));
        assert!(is_stop("thôi"));
        assert!(is_stop("Hủy"));
        assert!(is_stop("huỷ đi"));
        assert!(is_stop("Stop."));
        assert!(!is_stop("dừng nhạc trên YouTube"));
        assert!(!is_stop("mở Chrome"));
    }

    #[test]
    fn a_stop_is_heard_however_it_is_said() {
        for t in [
            "Thôi dừng dừng dừng.",
            "Thôi dừng dừng dừng dừng dừng.",
            "dừng dừng",
            "dừng lại ngay",
            "Yui ơi dừng lại đi",
            "thôi thôi thôi",
            "thôi đủ rồi",
            "đủ rồi",
            "đừng làm nữa",
            "đừng gõ nữa",
            "không cần nữa",
            "khoan đã",
            "khoan khoan",
            "stop stop",
            "tôi bảo dừng mà",
            "ngừng ngay",
            "hủy bỏ hết đi",
            "ê thôi",
        ] {
            assert!(is_stop(t), "{t}");
            assert!(wants_stop(t), "{t}");
        }
        // A stop, and then something new to do.
        for t in [
            "dừng lại, mở Chrome cho tôi",
            "thôi không cần nữa, tô vàng dòng này đi",
            "khoan, bấm ô B3 cơ",
            "dừng nhạc trên YouTube",
        ] {
            assert!(wants_stop(t) && !is_stop(t), "{t}");
        }
        for t in [
            "đừng dừng",
            "đừng dừng lại, làm tiếp đi",
            "bấm nút Dừng",
            "bấm vào nút dừng ghi âm",
            "gõ chữ dừng lại",
            "tô vàng một dòng thôi",
            "điền ba ô thôi nhé",
            "mở Excel",
            "chọn ô B2",
            "không phải, ô B3",
            "",
        ] {
            assert!(!wants_stop(t), "{t}");
            assert!(!is_stop(t), "{t}");
        }
    }

    #[test]
    fn only_a_correction_changes_the_work_under_way() {
        for t in [
            "Không phải, dòng dưới cơ",
            "à không, tô màu xanh",
            "nhầm rồi",
            "khoan đã",
            "đừng gửi",
            "thay vì Chrome thì mở Edge",
        ] {
            assert!(is_change(t), "{t}");
        }
        for t in [
            "tô thêm dòng dưới nữa nhé",
            "nhắm vào giữa",
            "ừ đúng rồi",
            "xong thì mở Notepad",
            "",
        ] {
            assert!(!is_change(t), "{t}");
        }
    }

    #[test]
    fn strip_what_was_said() {
        assert_eq!(strip_said("Mở Notepad.", "Mở Notepad. Gõ chào"), "Gõ chào");
        assert_eq!(strip_said("mở notepad", "Mở Notepad, gõ chào"), "gõ chào");
        assert_eq!(strip_said("", "abc"), "abc");
        assert_eq!(strip_said("Mở Chrome", "Mở Notepad"), "Mở Notepad");
        assert_eq!(strip_said("Mở Chrome", "Mở Chrome."), "");
    }

    #[test]
    fn wav_header() {
        let w = wav(&[1, -1, 300]);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes([w[24], w[25], w[26], w[27]]), RATE);
        assert_eq!(u32::from_le_bytes([w[40], w[41], w[42], w[43]]), 6);
        assert_eq!(w.len(), 50);
        assert_eq!(pcm_bytes(&[1, -1]), vec![1, 0, 255, 255]);
    }

    #[test]
    fn a_task_is_called_by_its_own_words() {
        let t = |s: &str| title(s).unwrap_or_default();
        assert_eq!(
            t("Yui ơi, giúp tôi mở Excel rồi điền bảng lương nhé."),
            "Mở Excel rồi điền bảng lương"
        );
        assert_eq!(t("làm ơn vẽ cho mình con gà với"), "Vẽ cho mình con gà");
        assert_eq!(t("làm bài tập số 3"), "Làm bài tập số 3");
        assert_eq!(t("bạn có thể gửi thư được không?"), "Gửi thư");
        assert_eq!(title("yui ơi"), None);
        let long = t("mở trình duyệt tìm giá vé máy bay từ Hà Nội đi Đà Nẵng ngày mai rồi so sánh");
        assert!(long.ends_with('…') && long.chars().count() <= TITLE_MAX + 1, "{long}");
    }
}
