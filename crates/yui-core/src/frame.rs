//! Screen frames for the model (design 3.3, 3.4): shrink, compare, keep.
//!
//! - `shrink`: BGRA from the capture to RGB at most 1280 px on the long side
//!   (area average, so text stays readable), then `jpeg` at quality ~70.
//! - `Thumb`: a 64 x 36 grey thumbnail; two thumbs say how much changed.
//! - `Gate`: keep a frame only when it changed enough, at most 4 per second
//!   while Yui works and one every 2 s when idle, and at least one every 2 s.
//! - `Ring`: the last 8 kept frames with timestamps. The planner takes the
//!   newest at once; after an action, `wait_change_after` waits for the
//!   first frame that changed after the action was sent.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

pub const JPEG_QUALITY: u8 = 70;
pub const RING_FRAMES: usize = 8;
pub const THUMB_W: usize = 64;
pub const THUMB_H: usize = 36;
/// A thumb cell counts as changed past this grey difference (0..255).
const CELL_DELTA: u8 = 6;
/// Fraction of cells that must change for a frame to count as changed.
pub const CHANGED_FRACTION: f64 = 0.002;
/// Fastest keeping while Yui works (4 per second) and when idle.
pub const ACTIVE_MS: f64 = 250.0;
pub const IDLE_MS: f64 = 2000.0;
/// A frame is kept at least this often even without change.
pub const HEARTBEAT_MS: f64 = 2000.0;

/// A BGRA image as the capture hands it over (rows may be padded).
pub struct Bgra<'a> {
    pub data: &'a [u8],
    pub width: usize,
    pub height: usize,
    /// Bytes per row.
    pub stride: usize,
}

impl Bgra<'_> {
    fn px(&self, x: usize, y: usize) -> (u32, u32, u32) {
        let i = y * self.stride + x * 4;
        (self.data[i + 2] as u32, self.data[i + 1] as u32, self.data[i] as u32)
    }
}

/// RGB, 3 bytes per pixel, no padding.
#[derive(Debug, Clone, PartialEq)]
pub struct Rgb {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

/// Shrink to `w` x `h` (never larger than the source) by area average.
pub fn shrink(src: &Bgra, w: usize, h: usize) -> Rgb {
    let (w, h) = (w.clamp(1, src.width.max(1)), h.clamp(1, src.height.max(1)));
    let mut data = Vec::with_capacity(w * h * 3);
    for oy in 0..h {
        let y0 = oy * src.height / h;
        let y1 = ((oy + 1) * src.height / h).max(y0 + 1);
        for ox in 0..w {
            let x0 = ox * src.width / w;
            let x1 = ((ox + 1) * src.width / w).max(x0 + 1);
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = src.px(x, y);
                    r += p.0;
                    g += p.1;
                    b += p.2;
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            data.extend_from_slice(&[(r / n) as u8, (g / n) as u8, (b / n) as u8]);
        }
    }
    Rgb {
        width: w,
        height: h,
        data,
    }
}

/// Shrink an RGB image to `w` x `h` (never larger) by area average.
pub fn shrink_rgb(src: &Rgb, w: usize, h: usize) -> Rgb {
    let bgra: Vec<u8> = src
        .data
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0], 255])
        .collect();
    shrink(
        &Bgra {
            data: &bgra,
            width: src.width,
            height: src.height,
            stride: src.width * 4,
        },
        w,
        h,
    )
}

/// JPEG bytes of an RGB image.
pub fn jpeg(img: &Rgb, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let enc = jpeg_encoder::Encoder::new(&mut out, quality);
    enc.encode(
        &img.data,
        img.width as u16,
        img.height as u16,
        jpeg_encoder::ColorType::Rgb,
    )
    .map_err(|e| format!("jpeg: {e}"))?;
    Ok(out)
}

/// A small grey thumbnail for change detection.
#[derive(Debug, Clone, PartialEq)]
pub struct Thumb(pub Vec<u8>);

impl Thumb {
    pub fn of(src: &Bgra) -> Thumb {
        let small = shrink(src, THUMB_W, THUMB_H);
        Thumb(
            small
                .data
                .chunks(3)
                .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
                .collect(),
        )
    }

    /// Fraction of cells that differ (1.0 when the sizes differ).
    pub fn changed(&self, other: &Thumb) -> f64 {
        if self.0.len() != other.0.len() || self.0.is_empty() {
            return 1.0;
        }
        let n = self
            .0
            .iter()
            .zip(&other.0)
            .filter(|(a, b)| a.abs_diff(**b) > CELL_DELTA)
            .count();
        n as f64 / self.0.len() as f64
    }
}

/// Decides which captured frames to keep (design 3.3).
#[derive(Debug, Default)]
pub struct Gate {
    last_ms: Option<f64>,
    last: Option<Thumb>,
    /// A change seen too soon after the last kept frame: it is kept as soon
    /// as the pace allows, even if the screen goes still meanwhile.
    pending: Option<Thumb>,
}

/// What the gate decided about one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Keep {
    /// Keep it; `changed` says whether it differs from the last kept frame.
    Yes {
        changed: bool,
    },
    No,
}

impl Gate {
    pub fn decide(&mut self, thumb: &Thumb, now_ms: f64, active: bool) -> Keep {
        let since = self.last_ms.map_or(f64::MAX, |t| now_ms - t);
        let changed = self.last.as_ref().is_none_or(|l| thumb.changed(l) >= CHANGED_FRACTION);
        let min = if active { ACTIVE_MS } else { IDLE_MS };
        if (changed && since >= min) || since >= HEARTBEAT_MS {
            self.last_ms = Some(now_ms);
            self.last = Some(thumb.clone());
            self.pending = None;
            Keep::Yes { changed }
        } else {
            if changed {
                self.pending = Some(thumb.clone());
            }
            Keep::No
        }
    }

    /// With no new frame arriving: keep the held-back change once the pace
    /// allows (the caller then reads the last frame again).
    pub fn decide_pending(&mut self, now_ms: f64, active: bool) -> Keep {
        let since = self.last_ms.map_or(f64::MAX, |t| now_ms - t);
        let min = if active { ACTIVE_MS } else { IDLE_MS };
        match self.pending.take() {
            Some(t) if since >= min => {
                self.last_ms = Some(now_ms);
                self.last = Some(t);
                Keep::Yes { changed: true }
            }
            other => {
                self.pending = other;
                Keep::No
            }
        }
    }
}

/// One kept frame.
#[derive(Debug, Clone)]
pub struct Kept<T> {
    pub seq: u64,
    pub at: Instant,
    /// Differs from the frame kept before it.
    pub changed: bool,
    pub frame: T,
}

/// The last frames, shared between the capture thread and the planner.
pub struct Ring<T> {
    inner: Mutex<(VecDeque<Kept<T>>, u64)>,
    cv: Condvar,
}

impl<T: Clone> Default for Ring<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone> Ring<T> {
    pub fn new() -> Ring<T> {
        Ring {
            inner: Mutex::new((VecDeque::with_capacity(RING_FRAMES), 0)),
            cv: Condvar::new(),
        }
    }

    pub fn push(&self, frame: T, changed: bool, at: Instant) -> u64 {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.1 += 1;
        let seq = g.1;
        if g.0.len() == RING_FRAMES {
            g.0.pop_front();
        }
        g.0.push_back(Kept {
            seq,
            at,
            changed,
            frame,
        });
        drop(g);
        self.cv.notify_all();
        seq
    }

    pub fn latest(&self) -> Option<Kept<T>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).0.back().cloned()
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The first changed frame taken after `t`, waiting up to `timeout`.
    pub fn wait_change_after(&self, t: Instant, timeout: Duration) -> Option<Kept<T>> {
        let deadline = Instant::now() + timeout;
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(k) = g.0.iter().find(|k| k.at > t && k.changed) {
                return Some(k.clone());
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            g = self
                .cv
                .wait_timeout(g, deadline - now)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn solid(w: usize, h: usize, v: u8) -> Vec<u8> {
        vec![v; w * h * 4]
    }

    #[test]
    fn shrink_averages_areas() {
        // 4x2: left half black, right half white.
        let mut d = solid(4, 2, 0);
        for y in 0..2 {
            for x in 2..4 {
                let i = (y * 4 + x) * 4;
                d[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let img = shrink(
            &Bgra {
                data: &d,
                width: 4,
                height: 2,
                stride: 16,
            },
            2,
            1,
        );
        assert_eq!(img.data, vec![0, 0, 0, 255, 255, 255]);
        // Never larger than the source.
        let same = shrink(
            &Bgra {
                data: &d,
                width: 4,
                height: 2,
                stride: 16,
            },
            100,
            100,
        );
        assert_eq!((same.width, same.height), (4, 2));
    }

    #[test]
    fn honours_row_padding_and_channel_order() {
        // 1x1 pixel, stride 8: B=10 G=20 R=30.
        let d = [10, 20, 30, 255, 99, 99, 99, 99];
        let img = shrink(
            &Bgra {
                data: &d,
                width: 1,
                height: 1,
                stride: 8,
            },
            1,
            1,
        );
        assert_eq!(img.data, vec![30, 20, 10]);
    }

    #[test]
    fn jpeg_is_a_jpeg() {
        let img = Rgb {
            width: 16,
            height: 8,
            data: vec![128; 16 * 8 * 3],
        };
        let j = jpeg(&img, JPEG_QUALITY).unwrap();
        assert_eq!(&j[..2], &[0xFF, 0xD8]);
        assert_eq!(&j[j.len() - 2..], &[0xFF, 0xD9]);
    }

    fn thumb(v: u8) -> Thumb {
        Thumb(vec![v; THUMB_W * THUMB_H])
    }

    #[test]
    fn thumbs_measure_change() {
        let a = thumb(100);
        let mut b = a.clone();
        assert_eq!(a.changed(&b), 0.0);
        b.0[0] = 200;
        assert!(
            a.changed(&b) > 0.0 && a.changed(&b) < CHANGED_FRACTION,
            "one cell is noise"
        );
        for v in b.0.iter_mut().take(20) {
            *v = 200;
        }
        assert!(a.changed(&b) >= CHANGED_FRACTION);
        b.0.iter_mut().for_each(|v| *v = 103);
        assert_eq!(a.changed(&b), 0.0, "small brightness drift is not a change");
    }

    #[test]
    fn gate_paces_frames() {
        let mut g = Gate::default();
        assert_eq!(
            g.decide(&thumb(1), 0.0, true),
            Keep::Yes { changed: true },
            "first frame"
        );
        assert_eq!(g.decide(&thumb(1), 100.0, true), Keep::No, "same picture");
        assert_eq!(g.decide(&thumb(90), 100.0, true), Keep::No, "changed but too soon");
        assert_eq!(g.decide(&thumb(90), 260.0, true), Keep::Yes { changed: true });
        assert_eq!(g.decide(&thumb(180), 600.0, false), Keep::No, "idle: 2 s between");
        assert_eq!(
            g.decide(&thumb(90), 2300.0, false),
            Keep::Yes { changed: false },
            "heartbeat"
        );
    }

    #[test]
    fn a_change_held_back_is_kept_when_the_screen_goes_still() {
        let mut g = Gate::default();
        g.decide(&thumb(1), 0.0, true);
        assert_eq!(g.decide(&thumb(90), 100.0, true), Keep::No, "too soon");
        assert_eq!(g.decide_pending(200.0, true), Keep::No, "still too soon");
        assert_eq!(g.decide_pending(260.0, true), Keep::Yes { changed: true });
        assert_eq!(g.decide_pending(600.0, true), Keep::No, "only once");
        assert_eq!(g.decide(&thumb(90), 700.0, true), Keep::No, "same as the kept one");
    }

    #[test]
    fn ring_keeps_eight_and_waits_for_change() {
        let r: Arc<Ring<u32>> = Arc::new(Ring::new());
        let t0 = Instant::now();
        for i in 0..10 {
            r.push(i, false, t0);
        }
        assert_eq!(r.len(), RING_FRAMES);
        assert_eq!(r.latest().unwrap().frame, 9);
        assert!(
            r.wait_change_after(t0, Duration::from_millis(20)).is_none(),
            "nothing changed"
        );

        let sent = Instant::now();
        let w = Arc::clone(&r);
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            w.push(77, true, Instant::now());
        });
        let got = r
            .wait_change_after(sent, Duration::from_secs(2))
            .expect("a changed frame");
        assert_eq!(got.frame, 77);
        h.join().unwrap();
    }
}
