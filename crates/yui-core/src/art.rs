//! Software drawing for the Yui pointer layer (design 7.1, layer 2): the
//! Yui cursor (ring, trail when flying fast, ripple on click, squish while a
//! button is held) and the "Yui is in control" pill. Pixels are
//! premultiplied BGRA (`0xAARRGGBB`), what `UpdateLayeredWindow` wants.
//! Pure, so the look is tested on any OS.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8, a: f32) -> Rgba {
        Rgba {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a,
        }
    }

    pub fn with_alpha(self, a: f32) -> Rgba {
        Rgba { a, ..self }
    }
}

pub const ACCENT: Rgba = Rgba::rgb(139, 92, 246, 1.0);
pub const WHITE: Rgba = Rgba::rgb(255, 255, 255, 1.0);
pub const PILL_BG: Rgba = Rgba::rgb(24, 20, 38, 0.88);
/// Approval pill dot.
pub const AMBER: Rgba = Rgba::rgb(245, 158, 11, 1.0);
/// Block pill dot.
pub const RED: Rgba = Rgba::rgb(239, 68, 68, 1.0);

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Canvas {
        Canvas {
            w,
            h,
            px: vec![0; w * h],
        }
    }

    pub fn alpha_at(&self, x: usize, y: usize) -> u8 {
        (self.px[y * self.w + x] >> 24) as u8
    }

    /// Source-over one colour at `coverage` (0..1) onto a premultiplied pixel.
    pub fn blend(&mut self, x: usize, y: usize, c: Rgba, coverage: f32) {
        let a = (c.a * coverage).clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let i = y * self.w + x;
        let d = self.px[i];
        let da = ((d >> 24) & 0xFF) as f32 / 255.0;
        let dr = ((d >> 16) & 0xFF) as f32 / 255.0;
        let dg = ((d >> 8) & 0xFF) as f32 / 255.0;
        let db = (d & 0xFF) as f32 / 255.0;
        let k = 1.0 - a;
        let to8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        self.px[i] =
            to8(a + da * k) << 24 | to8(c.r * a + dr * k) << 16 | to8(c.g * a + dg * k) << 8 | to8(c.b * a + db * k);
    }

    /// Fill by a signed distance function (negative inside), anti-aliased,
    /// visiting only the box `[x0, x1) x [y0, y1)`.
    pub(crate) fn fill_sdf(&mut self, bx: (f64, f64, f64, f64), c: Rgba, sdf: impl Fn(f64, f64) -> f64) {
        let x0 = bx.0.floor().max(0.0) as usize;
        let y0 = bx.1.floor().max(0.0) as usize;
        let x1 = (bx.2.ceil().max(0.0) as usize).min(self.w);
        let y1 = (bx.3.ceil().max(0.0) as usize).min(self.h);
        for y in y0..y1 {
            for x in x0..x1 {
                let d = sdf(x as f64 + 0.5, y as f64 + 0.5);
                let cov = (0.5 - d).clamp(0.0, 1.0) as f32;
                if cov > 0.0 {
                    self.blend(x, y, c, cov);
                }
            }
        }
    }

    /// Like fill_sdf, with a colour per pixel.
    pub(crate) fn paint_sdf(
        &mut self,
        bx: (f64, f64, f64, f64),
        sdf: impl Fn(f64, f64) -> f64,
        mut color: impl FnMut(f64, f64) -> Rgba,
    ) {
        let x0 = bx.0.floor().max(0.0) as usize;
        let y0 = bx.1.floor().max(0.0) as usize;
        let x1 = (bx.2.ceil().max(0.0) as usize).min(self.w);
        let y1 = (bx.3.ceil().max(0.0) as usize).min(self.h);
        for y in y0..y1 {
            for x in x0..x1 {
                let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
                let cov = (0.5 - sdf(fx, fy)).clamp(0.0, 1.0) as f32;
                if cov > 0.0 {
                    self.blend(x, y, color(fx, fy), cov);
                }
            }
        }
    }

    pub fn disc(&mut self, cx: f64, cy: f64, r: f64, c: Rgba) {
        self.fill_sdf((cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0), c, |x, y| {
            ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - r
        });
    }

    pub fn ring(&mut self, cx: f64, cy: f64, r: f64, width: f64, c: Rgba) {
        let o = r + width / 2.0 + 1.0;
        self.fill_sdf((cx - o, cy - o, cx + o, cy + o), c, |x, y| {
            (((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - r).abs() - width / 2.0
        });
    }

    pub fn round_rect(&mut self, x: f64, y: f64, w: f64, h: f64, radius: f64, c: Rgba) {
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let (hx, hy) = (w / 2.0 - radius, h / 2.0 - radius);
        self.fill_sdf((x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0), c, |px, py| {
            let qx = (px - cx).abs() - hx;
            let qy = (py - cy).abs() - hy;
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            outside + qx.max(qy).min(0.0) - radius
        });
    }

    /// Composite a text coverage mask (one byte per pixel, same size as the
    /// canvas, as rendered white-on-black by GDI) in colour `c`.
    pub fn text_mask(&mut self, mask: &[u8], c: Rgba) {
        for y in 0..self.h {
            for x in 0..self.w {
                let m = mask[y * self.w + x];
                if m > 0 {
                    self.blend(x, y, c, m as f32 / 255.0);
                }
            }
        }
    }
}

/// The Yui cursor window's side, in physical pixels, for a monitor scale.
pub fn cursor_size(scale: f64) -> usize {
    let s = (96.0 * scale).round() as usize;
    s + s % 2
}

/// What the cursor looks like at one frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CursorLook {
    pub scale: f64,
    /// Pointer velocity, physical pixels per second.
    pub velocity: (f64, f64),
    pub pressed: bool,
    /// Click ripple progress 0..1, if one is playing.
    pub ripple: Option<f64>,
}

/// How long a click ripple plays.
pub const RIPPLE_MS: f64 = 420.0;

/// Draw the cursor. The hotspot (the real pointer's position) is the
/// canvas centre.
pub fn draw_cursor(look: &CursorLook) -> Canvas {
    let s = look.scale.max(0.5);
    let size = cursor_size(s);
    let mut c = Canvas::new(size, size);
    let (cx, cy) = (size as f64 / 2.0, size as f64 / 2.0);
    let squish = if look.pressed { 0.8 } else { 1.0 };

    // Trail: ghosts behind the pointer along its velocity, only when fast.
    let (vx, vy) = look.velocity;
    let speed = (vx * vx + vy * vy).sqrt();
    if speed > 300.0 * s {
        let max_len = size as f64 * 0.42;
        for k in 1..=4 {
            let t = k as f64 * 0.010;
            let mut dx = -vx * t;
            let mut dy = -vy * t;
            let len = (dx * dx + dy * dy).sqrt();
            if len > max_len * k as f64 / 4.0 {
                let f = max_len * k as f64 / 4.0 / len;
                dx *= f;
                dy *= f;
            }
            let alpha = 0.30 * (1.0 - k as f32 / 5.0);
            c.disc(
                cx + dx,
                cy + dy,
                (7.0 - k as f64) * s * squish,
                ACCENT.with_alpha(alpha),
            );
        }
    }

    if let Some(q) = look.ripple {
        let q = q.clamp(0.0, 1.0);
        let r = (10.0 + 26.0 * q) * s;
        c.ring(
            cx,
            cy,
            r,
            (2.5 * (1.0 - q) + 0.6) * s,
            ACCENT.with_alpha(0.85 * (1.0 - q as f32)),
        );
    }

    let r = 10.0 * s * squish;
    c.disc(cx, cy, r + 4.0 * s, ACCENT.with_alpha(0.16));
    c.ring(cx, cy, r + 1.6 * s, 1.2 * s, WHITE.with_alpha(0.85));
    c.ring(cx, cy, r, 2.6 * s, ACCENT.with_alpha(0.95));
    c
}

/// The pill's background with a coloured dot; text goes on with
/// [`Canvas::text_mask`].
pub fn draw_pill(w: usize, h: usize, dot_color: Rgba) -> Canvas {
    let mut c = Canvas::new(w, h);
    c.round_rect(0.5, 0.5, w as f64 - 1.0, h as f64 - 1.0, h as f64 / 2.0 - 0.5, PILL_BG);
    let dot = h as f64 * 0.16;
    c.disc(h as f64 * 0.5, h as f64 / 2.0, dot, dot_color);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn premultiplied(c: &Canvas) -> bool {
        c.px.iter().all(|p| {
            let a = p >> 24;
            (p >> 16 & 0xFF) <= a && (p >> 8 & 0xFF) <= a && (p & 0xFF) <= a
        })
    }

    #[test]
    fn cursor_is_centred_premultiplied_and_hollow() {
        let c = draw_cursor(&CursorLook {
            scale: 1.0,
            ..Default::default()
        });
        assert_eq!(c.w, 96);
        assert!(premultiplied(&c));
        let mid = c.w / 2;
        // The centre is see-through so the real arrow tip stays visible.
        assert!(c.alpha_at(mid, mid) < 60, "centre alpha {}", c.alpha_at(mid, mid));
        // The ring is solid.
        assert!(c.alpha_at(mid + 10, mid) > 200);
        // Corners are empty.
        assert_eq!(c.alpha_at(0, 0), 0);
    }

    #[test]
    fn scale_grows_the_cursor() {
        assert_eq!(cursor_size(1.0), 96);
        assert_eq!(cursor_size(1.5), 144);
        assert_eq!(cursor_size(1.25), 120);
        assert_eq!(cursor_size(1.75) % 2, 0);
        let c = draw_cursor(&CursorLook {
            scale: 2.0,
            ..Default::default()
        });
        assert!(c.alpha_at(c.w / 2 + 20, c.w / 2) > 200);
    }

    #[test]
    fn trail_ripple_and_squish_show() {
        let still = draw_cursor(&CursorLook {
            scale: 1.0,
            ..Default::default()
        });
        let fast = draw_cursor(&CursorLook {
            scale: 1.0,
            velocity: (3000.0, 0.0),
            ..Default::default()
        });
        let mid = still.w / 2;
        // Behind the pointer (left of it when flying right) the trail shows.
        let behind = |c: &Canvas| (0..mid - 16).map(|x| c.alpha_at(x, mid) as u32).sum::<u32>();
        assert_eq!(behind(&still), 0);
        assert!(behind(&fast) > 0);
        let ripple = draw_cursor(&CursorLook {
            scale: 1.0,
            ripple: Some(0.5),
            ..Default::default()
        });
        assert!(ripple.alpha_at(mid + 23, mid) > still.alpha_at(mid + 23, mid));
        let pressed = draw_cursor(&CursorLook {
            scale: 1.0,
            pressed: true,
            ..Default::default()
        });
        assert!(pressed.alpha_at(mid + 8, mid) > 200, "ring moves in when pressed");
        assert!(premultiplied(&fast) && premultiplied(&ripple) && premultiplied(&pressed));
    }

    #[test]
    fn pill_and_text() {
        let mut p = draw_pill(300, 40, ACCENT);
        assert!(p.alpha_at(150, 20) > 200);
        assert_eq!(p.alpha_at(0, 0), 0, "rounded corner");
        let mut mask = vec![0u8; 300 * 40];
        mask[20 * 300 + 150] = 255;
        p.text_mask(&mask, WHITE);
        assert_eq!(p.px[20 * 300 + 150] & 0xFF, 0xFF);
        assert!(premultiplied(&p));
    }
}
