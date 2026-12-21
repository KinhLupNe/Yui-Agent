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

/// Draw a shape; its id (`@id`) or why not (`draw_limit`).
pub fn add(shape: Shape) -> Result<u32, String> {
    start();
    with(|l| {
        let on = match &shape {
            Shape::Box {
                at: draw::Anchor::Element(n),
                ..
            }
            | Shape::Step { on: Some(n), .. } => Some(n),
            _ => None,
        };
        if let Some(n) = on
            && l.view
                .as_ref()
                .is_some_and(|v| !v.elements.iter().any(|(id, _)| id == n))
        {
            return Err(format!("không có #{n} trong bảng"));
        }
        let id = l.scene.add(shape, now_ms())?;
        l.version += 1;
        Ok(id)
    })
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

type MaskCache = std::collections::HashMap<(String, u64, bool), Mask>;

struct Target<'a> {
    view: &'a View,
    origin: (i32, i32),
    /// Text masks by (text, size bits, bold): a caption types out over
    /// many frames and wrapping measures every word.
    cache: &'a mut MaskCache,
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
        let img = frames.latest()?.frame;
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
        Some(Backdrop::blurred(&crop, cw, ch, 2))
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
    let mut drawn: Option<(u64, Rect)> = None;
    let mut surface: Option<Surface> = None;
    let mut shown = false;
    let mut topmost_at = Instant::now();
    let mut cache = MaskCache::new();
    loop {
        overlay::pump();
        let now = now_ms();
        // Take what is needed under the lock, draw outside it.
        let job = with(|l| {
            let animating = l.scene.tick(now);
            let empty = l.scene.is_empty();
            let view = l.view.clone();
            let dirty = animating || drawn.is_none_or(|(v, _)| v != l.version);
            (empty, view, dirty, l.version)
        });
        let (empty, view, dirty, version) = job;
        match (empty, view) {
            (true, _) | (_, None) => {
                if shown {
                    hide(hwnd);
                    shown = false;
                    drawn = None;
                }
                std::thread::sleep(Duration::from_millis(40));
                continue;
            }
            (false, Some(view)) if dirty => {
                let region = view.frame.region;
                let mut canvas = Canvas::new(region.w.max(1) as usize, region.h.max(1) as usize);
                let mut t = Target {
                    view: &view,
                    origin: (region.x, region.y),
                    cache: &mut cache,
                };
                with(|l| draw::render(&mut canvas, &mut t, &l.scene, now));
                if surface.as_ref().is_none_or(|s| s.w != canvas.w || s.h != canvas.h) {
                    surface = Surface::new(canvas.w, canvas.h);
                }
                if let Some(s) = surface.as_mut() {
                    s.put(&canvas);
                    s.present(hwnd, region.x, region.y);
                }
                drawn = Some((version, region));
                if !shown {
                    show(hwnd);
                    shown = true;
                }
            }
            _ => {}
        }
        if shown && topmost_at.elapsed() > Duration::from_secs(1) {
            show(hwnd);
            topmost_at = Instant::now();
        }
        // ~30 frames a second while fading, slower when still.
        std::thread::sleep(Duration::from_millis(if dirty { 33 } else { 60 }));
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
