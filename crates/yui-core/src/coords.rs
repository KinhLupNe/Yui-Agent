//! Coordinates (design 4.3, 4.4). Everything is turned into **physical
//! pixels of the virtual desktop** here, and only here:
//!
//! - `#N`: the element's rectangle, already physical (Yui is per-monitor
//!   DPI aware v2, so UI Automation reports physical pixels);
//! - `X,Y`: a pixel of the image frame the model saw, mapped onto the
//!   monitor region that image shows;
//! - `+dx,-dy`: physical pixels from the pointer.
//!
//! SendInput wants absolute positions normalized to 0..65535 over the
//! virtual desktop (`MOUSEEVENTF_VIRTUALDESK`), so a monitor left of or above
//! the primary one (negative coordinates) still works.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn from_ltrb(l: i32, t: i32, r: i32, b: i32) -> Rect {
        Rect {
            x: l,
            y: t,
            w: r - l,
            h: b - t,
        }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x as f64 && y >= self.y as f64 && x < self.right() as f64 && y < self.bottom() as f64
    }

    pub fn center(&self) -> (f64, f64) {
        // The middle pixel: (x + (w-1)/2), so a 1-px element is hit exactly.
        (
            self.x as f64 + (self.w - 1).max(0) as f64 / 2.0,
            self.y as f64 + (self.h - 1).max(0) as f64 / 2.0,
        )
    }

    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        Rect::from_ltrb(
            self.x.min(o.x),
            self.y.min(o.y),
            self.right().max(o.right()),
            self.bottom().max(o.bottom()),
        )
    }

    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

/// One monitor: its rectangle in physical pixels and its scale (DPI / 96).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Monitor {
    pub rect: Rect,
    pub scale: f64,
    pub primary: bool,
}

/// All monitors. The virtual desktop is their bounding box.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Desktop {
    pub monitors: Vec<Monitor>,
}

impl Desktop {
    pub fn bounds(&self) -> Rect {
        self.monitors.iter().fold(Rect::default(), |acc, m| acc.union(&m.rect))
    }

    pub fn monitor_at(&self, x: f64, y: f64) -> Option<&Monitor> {
        self.monitors.iter().find(|m| m.rect.contains(x, y))
    }

    /// The monitor containing the point, or the nearest one.
    pub fn nearest(&self, x: f64, y: f64) -> Option<&Monitor> {
        self.monitor_at(x, y).or_else(|| {
            self.monitors.iter().min_by(|a, b| {
                let da = gap(&a.rect, x, y);
                let db = gap(&b.rect, x, y);
                da.total_cmp(&db)
            })
        })
    }

    pub fn primary(&self) -> Option<&Monitor> {
        self.monitors.iter().find(|m| m.primary).or(self.monitors.first())
    }

    /// The scale at a point (1.0 when no monitor is known).
    pub fn scale_at(&self, x: f64, y: f64) -> f64 {
        self.nearest(x, y).map_or(1.0, |m| m.scale)
    }

    /// Whether a physical point is on some monitor.
    pub fn on_screen(&self, x: f64, y: f64) -> bool {
        self.monitor_at(x, y).is_some()
    }

    /// A physical pixel to SendInput's normalized absolute coordinates.
    /// Windows maps a normalized value `n` back to `left + n * width / 65536`
    /// (rounded down), so the pixel's centre is aimed at.
    pub fn to_absolute(&self, x: i32, y: i32) -> (i32, i32) {
        let b = self.bounds();
        (normalize(x - b.x, b.w), normalize(y - b.y, b.h))
    }
}

fn normalize(offset: i32, size: i32) -> i32 {
    if size <= 0 {
        return 0;
    }
    let n = ((offset as f64 + 0.5) * 65536.0 / size as f64).floor() as i64;
    n.clamp(0, 65535) as i32
}

/// What Windows does with a normalized value (for tests and logs).
pub fn denormalize(n: i32, origin: i32, size: i32) -> i32 {
    origin + ((n as i64 * size as i64) / 65536) as i32
}

fn gap(r: &Rect, x: f64, y: f64) -> f64 {
    let dx = (r.x as f64 - x).max(0.0).max(x - (r.right() - 1) as f64);
    let dy = (r.y as f64 - y).max(0.0).max(y - (r.bottom() - 1) as f64);
    dx * dx + dy * dy
}

/// Physical pixels to points (logical, DPI-independent) and back.
pub fn to_points(px: f64, scale: f64) -> f64 {
    px / scale
}

pub fn to_physical(points: f64, scale: f64) -> f64 {
    points * scale
}

/// The long side of the image sent to the model (design 3.3).
pub const IMAGE_LONG_SIDE: u32 = 1280;

/// The image the model saw: which physical region it shows, and its size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Frame {
    pub region: Rect,
    pub width: u32,
    pub height: u32,
}

impl Frame {
    /// A monitor shrunk so its long side is at most `long_side` (never enlarged).
    pub fn scaled(region: Rect, long_side: u32) -> Frame {
        let long = region.w.max(region.h).max(1) as f64;
        let k = (long_side as f64 / long).min(1.0);
        Frame {
            region,
            width: ((region.w as f64 * k).round() as u32).max(1),
            height: ((region.h as f64 * k).round() as u32).max(1),
        }
    }

    /// One image pixel per physical pixel.
    pub fn native(region: Rect) -> Frame {
        Frame {
            region,
            width: region.w.max(1) as u32,
            height: region.h.max(1) as u32,
        }
    }

    /// Image pixel to physical pixel (the image pixel's centre).
    pub fn to_physical(&self, x: u32, y: u32) -> Result<(f64, f64), String> {
        if x >= self.width || y >= self.height {
            return Err(format!("{x},{y} nằm ngoài ảnh {}x{}", self.width, self.height));
        }
        let kx = self.region.w as f64 / self.width as f64;
        let ky = self.region.h as f64 / self.height as f64;
        Ok((
            (self.region.x as f64 + (x as f64 + 0.5) * kx - 0.5).round(),
            (self.region.y as f64 + (y as f64 + 0.5) * ky - 0.5).round(),
        ))
    }

    /// Physical point to image pixel (clamped to the image).
    pub fn to_image(&self, x: f64, y: f64) -> (u32, u32) {
        let kx = self.width as f64 / self.region.w.max(1) as f64;
        let ky = self.height as f64 / self.region.h.max(1) as f64;
        let ix = ((x - self.region.x as f64 + 0.5) * kx - 0.5).round();
        let iy = ((y - self.region.y as f64 + 0.5) * ky - 0.5).round();
        (
            ix.clamp(0.0, (self.width - 1) as f64) as u32,
            iy.clamp(0.0, (self.height - 1) as f64) as u32,
        )
    }

    /// A physical rectangle in image pixels (for the `#N` table).
    pub fn rect_to_image(&self, r: &Rect) -> Rect {
        let kx = self.width as f64 / self.region.w.max(1) as f64;
        let ky = self.height as f64 / self.region.h.max(1) as f64;
        let l = ((r.x - self.region.x) as f64 * kx).round() as i32;
        let t = ((r.y - self.region.y) as f64 * ky).round() as i32;
        let rr = ((r.right() - self.region.x) as f64 * kx).round() as i32;
        let b = ((r.bottom() - self.region.y) as f64 * ky).round() as i32;
        Rect::from_ltrb(l, t, rr, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Primary 1920x1080 at 100% and, left of it, a 4K monitor at the given
    /// scale (negative coordinates).
    fn desk(scale: f64) -> Desktop {
        Desktop {
            monitors: vec![
                Monitor {
                    rect: Rect::new(0, 0, 1920, 1080),
                    scale: 1.0,
                    primary: true,
                },
                Monitor {
                    rect: Rect::new(-3840, -400, 3840, 2160),
                    scale,
                    primary: false,
                },
            ],
        }
    }

    #[test]
    fn virtual_desktop_bounds_and_lookup() {
        let d = desk(1.5);
        assert_eq!(d.bounds(), Rect::from_ltrb(-3840, -400, 1920, 1760));
        assert_eq!(d.monitor_at(-1.0, 0.0).unwrap().scale, 1.5);
        assert_eq!(d.monitor_at(0.0, 0.0).unwrap().scale, 1.0);
        assert!(
            d.monitor_at(1500.0, 1500.0).is_none(),
            "below the primary is off-screen"
        );
        assert_eq!(d.nearest(1500.0, 1500.0).unwrap().scale, 1.0);
        assert_eq!(d.nearest(100.0, 1700.0).unwrap().scale, 1.5);
        assert!(d.primary().unwrap().primary);
    }

    #[test]
    fn absolute_round_trips_on_every_pixel_even_negative() {
        for d in [desk(1.0), desk(2.0)] {
            let b = d.bounds();
            for x in (b.x..b.right()).step_by(7).chain([b.x, b.right() - 1, -1, 0]) {
                let (nx, _) = d.to_absolute(x, 0);
                assert_eq!(denormalize(nx, b.x, b.w), x, "x={x}");
            }
            for y in (b.y..b.bottom()).step_by(5).chain([b.y, b.bottom() - 1]) {
                let (_, ny) = d.to_absolute(0, y);
                assert_eq!(denormalize(ny, b.y, b.h), y, "y={y}");
            }
        }
        let single = Desktop {
            monitors: vec![Monitor {
                rect: Rect::new(0, 0, 1920, 1080),
                scale: 1.0,
                primary: true,
            }],
        };
        assert_eq!(single.to_absolute(0, 0), (17, 30));
        assert_eq!(single.to_absolute(1919, 1079).0, 65518);
    }

    #[test]
    fn image_pixels_at_every_scale() {
        // A monitor of the same logical size (1536x864 points) at each scale.
        for (scale, w, h) in [
            (1.0, 1536, 864),
            (1.25, 1920, 1080),
            (1.5, 2304, 1296),
            (2.0, 3072, 1728),
        ] {
            let region = Rect::new(-w, 0, w, h); // a secondary monitor left of the primary
            let f = Frame::scaled(region, IMAGE_LONG_SIDE);
            assert_eq!(f.width, 1280, "scale {scale}");
            assert_eq!(f.height, 720);
            // Image centre is the monitor centre.
            let (x, y) = f.to_physical(640, 360).unwrap();
            assert!((x - (-w as f64 / 2.0)).abs() <= 1.0, "scale {scale}: x={x}");
            assert!((y - h as f64 / 2.0).abs() <= 1.0);
            // Corners stay on the monitor.
            let (x0, y0) = f.to_physical(0, 0).unwrap();
            let (x1, y1) = f.to_physical(1279, 719).unwrap();
            assert!(region.contains(x0, y0) && region.contains(x1, y1));
            // And back.
            assert_eq!(f.to_image(x, y), (640, 360));
            assert!(f.to_physical(1280, 0).is_err());
            assert!(f.to_physical(0, 720).is_err());
            // Points scale with DPI.
            assert!((to_points(w as f64, scale) - 1536.0).abs() < 1e-9);
            assert!((to_physical(1536.0, scale) - w as f64).abs() < 1e-9);
        }
    }

    #[test]
    fn small_monitors_are_not_enlarged_and_native_is_one_to_one() {
        let f = Frame::scaled(Rect::new(0, 0, 1024, 768), IMAGE_LONG_SIDE);
        assert_eq!((f.width, f.height), (1024, 768));
        assert_eq!(f.to_physical(10, 20).unwrap(), (10.0, 20.0));
        let n = Frame::native(Rect::new(-1920, 0, 1920, 1080));
        assert_eq!(n.to_physical(0, 0).unwrap(), (-1920.0, 0.0));
        assert_eq!(n.to_image(-1.0, 5.0), (1919, 5));
    }

    #[test]
    fn rects_map_to_the_image() {
        let f = Frame::scaled(Rect::new(0, 0, 2560, 1440), IMAGE_LONG_SIDE);
        assert_eq!(
            f.rect_to_image(&Rect::new(100, 200, 50, 30)),
            Rect::new(50, 100, 25, 15)
        );
    }

    #[test]
    fn rect_helpers() {
        let r = Rect::new(10, 10, 11, 5);
        assert_eq!(r.center(), (15.0, 12.0));
        assert!(r.contains(10.0, 10.0) && !r.contains(21.0, 10.0));
        assert!(r.intersects(&Rect::new(20, 14, 5, 5)));
        assert!(!r.intersects(&Rect::new(21, 10, 5, 5)));
        assert!(Rect::new(0, 0, 0, 5).is_empty());
    }
}
