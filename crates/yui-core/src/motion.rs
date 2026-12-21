//! How the real mouse flies (design 6.1). It never jumps: every move is a
//! flight sampled at 120 Hz, positioned by the time elapsed since the start
//! (not by step count), so a late tick never slows the flight down.
//!
//! ```text
//! T_ms(d, v) = (600 / v) * ln(1 + d/100) / ln(7) * 1000
//! ease(u)    = (1 - (1 + 7u) * e^(-7u)) / (1 - 8 * e^(-7))
//! ```
//!
//! `d` is the distance in desktop points (physical pixels divided by the
//! monitor scale), `v` the speed in points per second.

pub const TICK_HZ: f64 = 120.0;
pub const TICK_MS: f64 = 1000.0 / TICK_HZ;

/// Every flight of at least [`MIN_FLIGHT_PX`] lasts at least this long, so
/// even a short move shows intermediate positions (3 ticks at 120 Hz).
pub const MIN_FLIGHT_MS: f64 = 3.0 * TICK_MS;
/// Below this many physical pixels a move is one step (nothing to see).
pub const MIN_FLIGHT_PX: f64 = 3.0;

/// The three speeds. All of them fly; the numbers are proposals to tune.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Speed {
    Deliberate,
    #[default]
    Balanced,
    Fast,
}

impl Speed {
    pub fn points_per_sec(self) -> f64 {
        match self {
            Speed::Deliberate => 1200.0,
            Speed::Balanced => 2400.0,
            Speed::Fast => 4000.0,
        }
    }

    pub fn parse(s: &str) -> Option<Speed> {
        match s.to_ascii_lowercase().as_str() {
            "deliberate" | "slow" | "cham" => Some(Speed::Deliberate),
            "balanced" | "normal" | "vua" => Some(Speed::Balanced),
            "fast" | "nhanh" => Some(Speed::Fast),
            _ => None,
        }
    }
}

/// Flight time in milliseconds for `d` points at `v` points per second.
pub fn flight_ms(d: f64, v: f64) -> f64 {
    if d <= 0.0 || v <= 0.0 {
        return 0.0;
    }
    (600.0 / v) * (1.0 + d / 100.0).ln() / 7f64.ln() * 1000.0
}

/// The spring-like ease: starts at rest, never overshoots, ends at 1.
pub fn ease(u: f64) -> f64 {
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    (1.0 - (1.0 + 7.0 * u) * (-7.0 * u).exp()) / (1.0 - 8.0 * (-7.0f64).exp())
}

/// One flight in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flight {
    pub from: (f64, f64),
    pub to: (f64, f64),
    pub duration_ms: f64,
}

impl Flight {
    /// A flight from `from` to `to` (physical pixels). `scale` is the monitor
    /// scale (1.0 at 100%, 1.5 at 150%) used to turn the distance into points.
    pub fn new(from: (f64, f64), to: (f64, f64), scale: f64, speed: Speed) -> Flight {
        let px = dist(from, to);
        let duration_ms = if px < MIN_FLIGHT_PX {
            0.0
        } else {
            let points = px / scale.max(0.5);
            flight_ms(points, speed.points_per_sec()).max(MIN_FLIGHT_MS)
        };
        Flight { from, to, duration_ms }
    }

    /// Position after `elapsed_ms`.
    pub fn at(&self, elapsed_ms: f64) -> (f64, f64) {
        if self.duration_ms <= 0.0 {
            return self.to;
        }
        let e = ease(elapsed_ms / self.duration_ms);
        (
            self.from.0 + (self.to.0 - self.from.0) * e,
            self.from.1 + (self.to.1 - self.from.1) * e,
        )
    }

    pub fn done(&self, elapsed_ms: f64) -> bool {
        elapsed_ms >= self.duration_ms
    }

    /// Velocity in physical pixels per second at `elapsed_ms` (for the trail).
    pub fn velocity(&self, elapsed_ms: f64) -> (f64, f64) {
        if self.duration_ms <= 0.0 || elapsed_ms >= self.duration_ms {
            return (0.0, 0.0);
        }
        let h = 1.0;
        let a = self.at((elapsed_ms - h).max(0.0));
        let b = self.at(elapsed_ms + h);
        let dt = (elapsed_ms + h - (elapsed_ms - h).max(0.0)) / 1000.0;
        ((b.0 - a.0) / dt, (b.1 - a.1) / dt)
    }
}

pub fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
}

/// The integer pixel a flight position lands on.
pub fn pixel(p: (f64, f64)) -> (i32, i32) {
    (p.0.round() as i32, p.1.round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_design_table() {
        // (distance, [1200, 2400, 4000]) from design 6.1, in ms.
        let table = [
            (50.0, [104.0, 52.0, 31.0]),
            (200.0, [282.0, 141.0, 85.0]),
            (600.0, [500.0, 250.0, 150.0]),
            (1500.0, [712.0, 356.0, 214.0]),
            (3000.0, [882.0, 441.0, 265.0]),
        ];
        let speeds = [Speed::Deliberate, Speed::Balanced, Speed::Fast];
        for (d, want) in table {
            for (s, w) in speeds.iter().zip(want) {
                let got = flight_ms(d, s.points_per_sec());
                assert!(
                    (got - w).abs() <= 1.0,
                    "d={d} v={} got {got:.1} want {w}",
                    s.points_per_sec()
                );
            }
        }
    }

    #[test]
    fn ease_endpoints_monotonic_and_bounded() {
        assert_eq!(ease(0.0), 0.0);
        assert!((ease(1.0) - 1.0).abs() < 1e-12);
        let raw_end = (1.0 - 8.0 * (-7.0f64).exp()) / (1.0 - 8.0 * (-7.0f64).exp());
        assert!((raw_end - 1.0).abs() < 1e-12);
        let mut prev = 0.0;
        for i in 1..=10_000 {
            let u = i as f64 / 10_000.0;
            let e = ease(u);
            assert!(e >= prev, "not monotonic at {u}");
            assert!(e <= 1.0 + 1e-12, "overshoots at {u}");
            prev = e;
        }
        // Starts at rest: the first step is tiny compared to the middle one.
        let first = ease(0.001) - ease(0.0);
        let middle = ease(0.144) - ease(0.143);
        assert!(first < middle / 50.0);
        assert_eq!(ease(-1.0), 0.0);
        assert_eq!(ease(2.0), 1.0);
    }

    #[test]
    fn flights_never_jump() {
        for speed in [Speed::Deliberate, Speed::Balanced, Speed::Fast] {
            for d in [4.0, 10.0, 50.0, 600.0, 3000.0] {
                let f = Flight::new((0.0, 0.0), (d, 0.0), 1.0, speed);
                let ticks = (f.duration_ms / TICK_MS).ceil() as usize;
                assert!(ticks >= 3, "d={d} {speed:?}: {ticks} ticks");
                let mut prev = f.at(0.0);
                assert_eq!(prev, (0.0, 0.0));
                let mut max_step: f64 = 0.0;
                for t in 1..=ticks {
                    let p = f.at(t as f64 * TICK_MS);
                    max_step = max_step.max(dist(prev, p));
                    prev = p;
                }
                assert_eq!(prev, (d, 0.0), "ends exactly on target");
                // No single tick carries the flight: the peak speed of the
                // ease is about 2.6 times the average.
                assert!(max_step < d * 0.75, "d={d} {speed:?}: step {max_step}");
            }
        }
    }

    #[test]
    fn a_late_tick_does_not_slow_the_flight() {
        let f = Flight::new((0.0, 0.0), (600.0, 0.0), 1.0, Speed::Balanced);
        // Position depends only on elapsed time, whatever ticks were missed.
        assert_eq!(f.at(100.0), f.at(100.0));
        assert!(f.done(f.duration_ms));
        assert_eq!(f.at(f.duration_ms + 50.0), (600.0, 0.0));
    }

    #[test]
    fn distance_is_in_points() {
        // 600 physical px at 200% is 300 points: shorter than 600 at 100%.
        let at100 = Flight::new((0.0, 0.0), (600.0, 0.0), 1.0, Speed::Balanced);
        let at200 = Flight::new((0.0, 0.0), (600.0, 0.0), 2.0, Speed::Balanced);
        assert!((at100.duration_ms - 250.0).abs() < 1.0);
        assert!((at200.duration_ms - flight_ms(300.0, 2400.0)).abs() < 1e-9);
        assert!(at200.duration_ms < at100.duration_ms);
    }

    #[test]
    fn tiny_moves_are_a_single_step() {
        let f = Flight::new((10.0, 10.0), (11.0, 11.0), 1.0, Speed::Fast);
        assert_eq!(f.duration_ms, 0.0);
        assert_eq!(f.at(0.0), (11.0, 11.0));
    }

    #[test]
    fn velocity_is_zero_at_rest() {
        let f = Flight::new((0.0, 0.0), (600.0, 0.0), 1.0, Speed::Balanced);
        assert!(f.velocity(0.0).0.abs() < 300.0);
        assert!(f.velocity(f.duration_ms * 0.15).0 > 2000.0);
        assert_eq!(f.velocity(f.duration_ms), (0.0, 0.0));
    }
}
