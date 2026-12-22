//! Layer 1 (design 7.1): the shapes Yui draws over the screen. One
//! click-through layered window covering the monitor of the target, never
//! activated, hidden from screen capture so the model never sees its own
//! drawings. The scene (ids, limit, fades) and the drawing are in
//! `yui_core::draw`; this thread only renders when something changed or is
//! fading, and pushes the pixels with UpdateLayeredWindow.
//!
//! Units: the model draws in image pixels of the frame it saw. The view
//! (frame + table) maps them to physical pixels at render time, so `box #N`
//! follows the element when the table is read again.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow,
};
use windows::core::w;

use crate::overlay::{self, Surface};
use yui_core::art::Canvas;
use yui_core::coords::{Frame, Rect};
use yui_core::draw::{self, Backdrop, Mask, Scene, Shape};
use yui_core::frame::{Rgb, Ring};
use yui_core::note::Area;

type Frames = std::sync::Arc<Ring<std::sync::Arc<Rgb>>>;

/// The eyes' frames of the monitor, for frosted glass.
static SCREEN: Mutex<Option<Frames>> = Mutex::new(None);

/// Where to look for what is under a glass panel (the eyes' frames).
pub fn set_screen(frames: Option<Frames>) {
    *SCREEN.lock().unwrap_or_else(|e| e.into_inner()) = frames;
}

/// How the image the model saw sits on screen, and where elements are.
#[derive(Debug, Clone)]
pub struct View {
    pub frame: Frame,
    /// The monitor's DPI scale.
    pub scale: f64,
    /// `#N` rectangles in physical pixels.
    pub elements: Vec<(u32, Rect)>,
}

struct Layer {
    scene: Scene,
    /// What shows around the things notes are about, in image pixels.
    things: Vec<Area>,
    view: Option<View>,
    /// Bumped on every change, so the thread knows to draw again.
    version: u64,
}

static LAYER: Mutex<Option<Layer>> = Mutex::new(None);
static STARTED: std::sync::Once = std::sync::Once::new();
static CLOCK: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

fn now_ms() -> f64 {
    CLOCK.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

fn with<R>(f: impl FnOnce(&mut Layer) -> R) -> R {
    let mut g = LAYER.lock().unwrap_or_else(|e| e.into_inner());
    let layer = g.get_or_insert_with(|| Layer {
        scene: Scene::new(),
        things: Vec::new(),
        view: None,
        version: 0,
    });
    f(layer)
}

fn start() {
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("yui-draw-layer".into()).spawn(run);
    });
}

/// Where image pixels go from now on (after a new table or frame).
pub fn set_view(view: View) {
    with(|l| {
        l.view = Some(view);
        l.version += 1;
    });
}

/// What the next notes must not cover: the controls the app says are there,
/// in image pixels.
pub fn set_things(things: Vec<Area>) {
    with(|l| l.things = things);
}

/// The buttons that close a note, for the mouse hook, which may only touch
/// atomics: the id (0: none), then left, top, right, bottom on the screen in
/// 16 bits each.
static CLOSERS: [(AtomicU32, AtomicU64); draw::MAX_SHAPES] =
    [const { (AtomicU32::new(0), AtomicU64::new(0)) }; draw::MAX_SHAPES];
/// The note the user closed, taken off by the drawing thread.
static CLOSED: AtomicU32 = AtomicU32::new(0);

/// A click of the user at this place of the screen: whether it closed a note.
pub fn close_at(x: i32, y: i32) -> bool {
    for (id, r) in &CLOSERS {
        let id = id.load(Ordering::SeqCst);
        if id == 0 {
            continue;
        }
        let r = r.load(Ordering::SeqCst);
        let at = |n: u32| (r >> (16 * n)) as u16 as i16 as i32;
        if x >= at(0) && y >= at(1) && x <= at(2) && y <= at(3) {
            CLOSED.store(id, Ordering::SeqCst);
            return true;
        }
    }
    false
}

/// Tell the hook where the buttons are now.
fn keep_closers(found: &[(u32, Rect)]) {
    for (i, (id, r)) in CLOSERS.iter().enumerate() {
        match found.get(i) {
            Some(&(n, b)) => {
                let p = |v: i32, n: u32| (v.clamp(i16::MIN as i32, i16::MAX as i32) as i16 as u16 as u64) << (16 * n);
                id.store(0, Ordering::SeqCst);
                let sides = p(b.x, 0) | p(b.y, 1) | p(b.right(), 2) | p(b.bottom(), 3);
                r.store(sides, Ordering::SeqCst);
                id.store(n, Ordering::SeqCst);
            }
            None => id.store(0, Ordering::SeqCst),
        }
    }
}

/// Draw a shape; its id (`@id`) or why not (`draw_limit`).
pub fn add(shape: Shape) -> Result<u32, String> {
    start();
    with(|l| {
        let on = match &shape {
            Shape::Box {
                at: draw::Anchor::Element(n),
                ..
            }
            | Shape::Step { on: Some(n), .. }
            | Shape::Oval { on: n, .. } => Some(n),
            _ => None,
        };
        if let Some(n) = on
            && l.view
                .as_ref()
                .is_some_and(|v| !v.elements.iter().any(|(id, _)| id == n))
        {
            return Err(format!("không có #{n} trong bảng"));
        }
        let shape = match &l.view {
            Some(view) if matches!(shape, Shape::Note { .. }) => {
                let f = &view.frame;
                // Yui's other marks are in the way too.
                let marks = l
                    .scene
                    .shapes()
                    .iter()
                    .filter(|p| p.dying_ms.is_none())
                    .filter_map(|p| {
                        if let Shape::Note { lay, .. } = &p.shape {
                            return lay.map(|l| l.words);
                        }
                        let (x0, y0, x1, y1) = p.shape.bounds()?;
                        Some(Area::new(x0, y0, x1 - x0, y1 - y0))
                    });
                let things: Vec<Area> = l.things.iter().copied().chain(marks).collect();
                let mut t = Target {
                    view,
                    origin: (f.region.x, f.region.y),
                    cache: &mut MaskCache::new(),
                    backdrops: &mut BackdropCache::new(),
                };
                draw::settled(shape, &mut t, &things, (f.width as f64, f.height as f64))
            }
            _ => shape,
        };
        let id = l.scene.add(shape, now_ms())?;
        l.version += 1;
        Ok(id)
    })
}

/// Shapes fade by themselves this long after they appear (None: they stay).
pub fn set_draw_ttl(ms: Option<f64>) {
    with(|l| l.scene.draw_ttl_ms = ms);
}

pub fn erase(id: u32) -> Result<(), String> {
    with(|l| {
        l.scene.erase(id, now_ms())?;
        l.version += 1;
        Ok(())
    })
}

/// Show what Yui says as a caption at the bottom of the screen.
pub fn say(text: &str) {
    start();
    with(|l| {
        l.scene.caption(text, now_ms());
        l.version += 1;
    });
}

/// Whether only captions are on screen (or nothing).
pub fn only_captions() -> bool {
    with(|l| l.scene.only_captions())
}

/// Erase by sweeping, lasso, copy, cut or paste; what changed.
pub fn edit(e: &draw::Edit) -> Result<String, String> {
    start();
    with(|l| {
        let r = l.scene.edit(e, now_ms())?;
        l.version += 1;
        Ok(r)
    })
}

/// Move the shapes drawn around `(x, y)` by `(dx, dy)`; how many moved.
pub fn shift_at(x: f64, y: f64, dx: i32, dy: i32) -> usize {
    with(|l| {
        let n = l.scene.shift_at(x, y, dx, dy);
        if n > 0 {
            l.version += 1;
        }
        n
    })
}

pub fn clear() {
    with(|l| {
        l.scene.clear(now_ms());
        l.version += 1;
    });
}

/// Lines for the model: `@id <shape>` for each shape on screen.
pub fn describe() -> Vec<String> {
    with(|l| l.scene.describe())
}

/// Whether any shape is on screen (or still fading out).
pub fn busy() -> bool {
    with(|l| !l.scene.is_empty())
}

/// A screen frame with Yui's drawings (not the captions) put on it. None
/// when nothing is drawn or the frame is not the one drawn on.
pub fn onto(f: &Rgb) -> Option<Rgb> {
    let view = with(|l| {
        let any = l
            .scene
            .shapes()
            .iter()
            .any(|p| !matches!(p.shape, Shape::Caption { .. }));
        l.view.clone().filter(|_| any)
    })?;
    let r = view.frame.region;
    if f.width != r.w.max(1) as usize || f.height != r.h.max(1) as usize {
        return None;
    }
    let mut c = Canvas::new(f.width, f.height);
    let (mut cache, mut backdrops) = (MaskCache::new(), BackdropCache::new());
    let mut t = Target {
        view: &view,
        origin: (r.x, r.y),
        cache: &mut cache,
        backdrops: &mut backdrops,
    };
    // A while later, so a shape drawn just now is already whole.
    let at = now_ms() + 60_000.0;
    with(|l| draw::render_part(&mut c, &mut t, &l.scene, at, Some(false)));
    let mut out = f.clone();
    for (p, d) in c.px.iter().zip(out.data.as_chunks_mut::<3>().0) {
        let a = p >> 24;
        if a > 0 {
            for (i, v) in d.iter_mut().enumerate() {
                let s = (p >> (16 - 8 * i)) & 0xFF;
                *v = (s + *v as u32 * (255 - a) / 255).min(255) as u8;
            }
        }
    }
    Some(out)
}

type MaskCache = std::collections::HashMap<(String, u64, bool), Mask>;

/// Blurred backdrops by panel rectangle: (frame seq, made at, backdrop).
type BackdropCache = std::collections::HashMap<(i64, i64, i64, i64), (u64, Instant, Backdrop)>;

/// A backdrop is blurred again at most this often (the screen under a
/// panel rarely matters frame by frame).
const BACKDROP_REFRESH: Duration = Duration::from_millis(700);

struct Target<'a> {
    view: &'a View,
    origin: (i32, i32),
    /// Text masks by (text, size bits, bold): a caption types out over
    /// many frames and wrapping measures every word.
    cache: &'a mut MaskCache,
    backdrops: &'a mut BackdropCache,
}

impl draw::Surface for Target<'_> {
    fn map(&self, x: f64, y: f64) -> (f64, f64) {
        let f = &self.view.frame;
        let px = f.region.x as f64 + x * f.region.w as f64 / f.width as f64;
        let py = f.region.y as f64 + y * f.region.h as f64 / f.height as f64;
        (px - self.origin.0 as f64, py - self.origin.1 as f64)
    }

    fn zoom(&self) -> f64 {
        self.view.frame.region.w as f64 / self.view.frame.width.max(1) as f64
    }

    fn scale(&self) -> f64 {
        self.view.scale
    }

    fn element(&self, n: u32) -> Option<(f64, f64, f64, f64)> {
        self.view.elements.iter().find(|(id, _)| *id == n).map(|(_, r)| {
            (
                (r.x - self.origin.0) as f64,
                (r.y - self.origin.1) as f64,
                r.w as f64,
                r.h as f64,
            )
        })
    }

    fn backdrop(&mut self, (x, y, w, h): (f64, f64, f64, f64)) -> Option<Backdrop> {
        let frames = SCREEN.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        let kept = frames.latest()?;
        let key = (x.round() as i64, y.round() as i64, w.round() as i64, h.round() as i64);
        if let Some((seq, at, b)) = self.backdrops.get(&key)
            && (*seq == kept.seq || at.elapsed() < BACKDROP_REFRESH)
        {
            return Some(b.clone());
        }
        if self.backdrops.len() > 64 {
            self.backdrops.clear();
        }
        let seq = kept.seq;
        let img = kept.frame;
        let f = &self.view.frame;
        if img.width != f.width as usize || img.height != f.height as usize {
            return None;
        }
        // Canvas pixels to image pixels.
        let sx = f.width as f64 / f.region.w.max(1) as f64;
        let sy = f.height as f64 / f.region.h.max(1) as f64;
        let ix0 = (((x + self.origin.0 as f64 - f.region.x as f64) * sx).floor().max(0.0)) as usize;
        let iy0 = (((y + self.origin.1 as f64 - f.region.y as f64) * sy).floor().max(0.0)) as usize;
        let ix1 = ((((x + w) + self.origin.0 as f64 - f.region.x as f64) * sx).ceil() as usize).min(img.width);
        let iy1 = ((((y + h) + self.origin.1 as f64 - f.region.y as f64) * sy).ceil() as usize).min(img.height);
        if ix1 <= ix0 + 1 || iy1 <= iy0 + 1 {
            return None;
        }
        let (cw, ch) = (ix1 - ix0, iy1 - iy0);
        let mut crop = Vec::with_capacity(cw * ch * 3);
        for row in iy0..iy1 {
            let start = (row * img.width + ix0) * 3;
            crop.extend_from_slice(img.data.get(start..start + cw * 3)?);
        }
        let b = Backdrop::blurred(&crop, cw, ch, 2);
        self.backdrops.insert(key, (seq, Instant::now(), b.clone()));
        Some(b)
    }

    fn text(&mut self, s: &str, px: f64, bold: bool) -> Mask {
        let key = (s.to_string(), px.to_bits(), bold);
        if let Some(m) = self.cache.get(&key) {
            return m.clone();
        }
        if self.cache.len() > 600 {
            self.cache.clear();
        }
        let m = overlay::text_mask(s, px, bold);
        self.cache.insert(key, m.clone());
        m
    }
}

fn run() {
    let Some(hwnd) = overlay::make_window(w!("Yui drawings")) else {
        return;
    };
    let mut drawn: Option<(u64, usize)> = None;
    let mut surface: Option<Surface> = None;
    // Everything but the caption, and the frame as last shown.
    let mut base: Option<Canvas> = None;
    let mut work: Option<Canvas> = None;
    let mut shown = false;
    let mut topmost_at = Instant::now();
    let mut cache = MaskCache::new();
    let mut backdrops = BackdropCache::new();
    loop {
        overlay::pump();
        let now = now_ms();
        match CLOSED.swap(0, Ordering::SeqCst) {
            0 => {}
            id => {
                let _ = erase(id);
            }
        }
        let (empty, view, version, static_anim, caption_anim, count) = with(|l| {
            l.scene.tick(now);
            (
                l.scene.is_empty(),
                l.view.clone(),
                l.version,
                l.scene.static_animating(now),
                l.scene.caption_animating(now),
                l.scene.shapes().len(),
            )
        });
        let Some(view) = view.filter(|_| !empty) else {
            if shown {
                keep_closers(&[]);
                hide(hwnd);
                shown = false;
                drawn = None;
                base = None;
            }
            std::thread::sleep(Duration::from_millis(40));
            continue;
        };
        let region = view.frame.region;
        // A shape that finished fading and left also needs a fresh frame.
        let full = static_anim || drawn != Some((version, count)) || base.is_none();
        if full || caption_anim {
            let (cw, ch) = (region.w.max(1) as usize, region.h.max(1) as usize);
            let mut t = Target {
                view: &view,
                origin: (region.x, region.y),
                cache: &mut cache,
                backdrops: &mut backdrops,
            };
            if full || base.as_ref().is_none_or(|b| b.w != cw || b.h != ch) {
                let mut b = Canvas::new(cw, ch);
                with(|l| draw::render_part(&mut b, &mut t, &l.scene, now, Some(false)));
                base = Some(b);
                let found: Vec<_> = with(|l| {
                    let live = l.scene.shapes().iter().filter(|p| p.dying_ms.is_none());
                    live.filter_map(|p| {
                        let (x, y, r) = draw::close_button(&t, &p.shape)?;
                        // Easier to hit than it looks.
                        let r = r * 1.35;
                        let at = |v: f64, o: i32| v.round() as i32 + o;
                        let b = Rect::from_ltrb(
                            at(x - r, region.x),
                            at(y - r, region.y),
                            at(x + r, region.x),
                            at(y + r, region.y),
                        );
                        Some((p.id, b))
                    })
                    .collect()
                });
                keep_closers(&found);
            }
            let Some(b) = base.as_ref() else { continue };
            let band = if full { 0 } else { draw::caption_band(ch, view.scale) };
            let w = work.get_or_insert_with(|| Canvas::new(cw, ch));
            if w.w != cw || w.h != ch {
                *w = Canvas::new(cw, ch);
            }
            w.px[band * cw..].copy_from_slice(&b.px[band * cw..]);
            with(|l| draw::render_part(w, &mut t, &l.scene, now, Some(true)));
            if surface.as_ref().is_none_or(|s| s.w != cw || s.h != ch) {
                surface = Surface::new(cw, ch);
            }
            if let Some(s) = surface.as_mut() {
                if full {
                    s.put(w);
                    s.present(hwnd, region.x, region.y);
                } else {
                    s.put_rows(w, band, ch);
                    s.present_rows(hwnd, region.x, region.y, band, ch);
                }
            }
            drawn = Some((version, count));
            if !shown {
                show(hwnd);
                shown = true;
            }
        }
        if shown && topmost_at.elapsed() > Duration::from_secs(1) {
            show(hwnd);
            topmost_at = Instant::now();
        }
        // ~30 frames a second while shapes fade, 20 while a caption types,
        // slow when still.
        std::thread::sleep(Duration::from_millis(if static_anim {
            33
        } else if caption_anim {
            50
        } else {
            80
        }));
    }
}

fn show(h: HWND) {
    // SAFETY: our own window; never activated.
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

fn hide(h: HWND) {
    // SAFETY: our own window.
    unsafe {
        let _ = ShowWindow(h, SW_HIDE);
    }
}
