//! The real mouse flies (design 6.1): a thread of its own ticking at
//! 120 Hz on a high-resolution waitable timer. Each tick places the pointer
//! where the flight should be at the time elapsed (not the tick count), so a
//! late tick never slows it down. No move is ever a jump: even the last
//! correction after reading the pointer back is at most a couple of pixels.

use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer, TIMER_ALL_ACCESS,
    WaitForSingleObject,
};
use windows::core::PCWSTR;

use crate::desktop;
use crate::input;
use crate::state::{self, Halt};
use yui_core::coords::Desktop;
use yui_core::motion::{Flight, Speed, TICK_MS, pixel};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlyError {
    Halted(Halt),
    Failed(String),
}

/// After the flight the pointer may be this far off (rounding of absolute
/// coordinates) and gets a final nudge; further off is an error.
const READBACK_SLOP_PX: i32 = 2;

struct Timer(Option<HANDLE>);

impl Timer {
    fn new() -> Timer {
        // SAFETY: creates a private, unnamed timer.
        let h = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        };
        Timer(h.ok())
    }

    /// Sleep until `deadline` (high resolution when available).
    fn wait_until(&self, deadline: Instant) {
        let now = Instant::now();
        if deadline <= now {
            return;
        }
        let d = deadline - now;
        match self.0 {
            Some(h) => {
                // Relative due time, in 100 ns units, negative.
                let due: i64 = -((d.as_nanos() / 100) as i64).max(1);
                // SAFETY: a timer handle we own; no completion routine.
                unsafe {
                    if SetWaitableTimer(h, &due, 0, None, None, false).is_ok() {
                        WaitForSingleObject(h, INFINITE);
                    } else {
                        std::thread::sleep(d);
                    }
                }
            }
            None => std::thread::sleep(d),
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(h) = self.0 {
            // SAFETY: closing the handle we created.
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}

/// A flight in progress on the mover thread.
pub struct FlightJob {
    pub flight: Flight,
    handle: JoinHandle<Result<(), FlyError>>,
}

impl FlightJob {
    /// Wait for the flight to land.
    pub fn wait(self) -> Result<(), FlyError> {
        self.handle
            .join()
            .unwrap_or_else(|_| Err(FlyError::Failed("luồng bay chuột bị panic".into())))
    }
}

/// Start flying the real pointer to `to` (physical pixels). Returns at once;
/// the caller checks things in parallel and then [`FlightJob::wait`]s.
pub fn launch(desk: &Desktop, to: (i32, i32), speed: Speed) -> FlightJob {
    let (fx, fy) = desktop::cursor();
    let from = (fx as f64, fy as f64);
    let target = (to.0 as f64, to.1 as f64);
    let scale = desk.scale_at(target.0, target.1).max(desk.scale_at(from.0, from.1));
    let flight = Flight::new(from, target, scale, speed);
    let desk = desk.clone();
    let handle = std::thread::Builder::new()
        .name("yui-mover".into())
        .spawn(move || run(&desk, flight, to))
        .expect("spawn mover thread");
    FlightJob { flight, handle }
}

fn run(desk: &Desktop, flight: Flight, to: (i32, i32)) -> Result<(), FlyError> {
    let timer = Timer::new();
    let start = Instant::now();
    {
        let mut p = state::pointer();
        p.flight = Some((flight, start));
    }
    let result = (|| {
        let mut last = pixel(flight.from);
        let mut tick: u32 = 0;
        loop {
            if let Some(h) = state::halted() {
                return Err(FlyError::Halted(h));
            }
            let elapsed = start.elapsed().as_secs_f64() * 1000.0;
            let p = pixel(flight.at(elapsed));
            if p != last {
                input::move_to(desk, p.0, p.1).map_err(FlyError::Failed)?;
                last = p;
            }
            if flight.done(elapsed) {
                break;
            }
            tick += 1;
            timer.wait_until(start + Duration::from_secs_f64(tick as f64 * TICK_MS / 1000.0));
        }
        if last != to {
            input::move_to(desk, to.0, to.1).map_err(FlyError::Failed)?;
        }
        Ok(())
    })();
    let mut p = state::pointer();
    p.flight = None;
    p.pos = (to.0 as f64, to.1 as f64);
    drop(p);
    result
}

/// Fly and read the pointer back (design 4.7). Returns where it really is.
pub fn fly(desk: &Desktop, to: (i32, i32), speed: Speed) -> Result<(i32, i32), FlyError> {
    launch(desk, to, speed).wait()?;
    settle(desk, to)
}

/// Read back after a flight; nudge a pixel or two if absolute rounding left
/// the pointer just off; refuse if it is far off (clipped, captured, or the
/// user moved it).
pub fn settle(desk: &Desktop, to: (i32, i32)) -> Result<(i32, i32), FlyError> {
    if let Some(h) = state::halted() {
        return Err(FlyError::Halted(h));
    }
    let at = desktop::cursor();
    let off = (at.0 - to.0).abs().max((at.1 - to.1).abs());
    if off == 0 {
        return Ok(at);
    }
    if off <= READBACK_SLOP_PX {
        input::move_to(desk, to.0, to.1).map_err(FlyError::Failed)?;
        std::thread::sleep(Duration::from_millis(2));
        return Ok(desktop::cursor());
    }
    Err(FlyError::Failed(format!(
        "chuột dừng ở {},{} thay vì {},{} (bị giam vùng hoặc ngoài màn hình)",
        at.0, at.1, to.0, to.1
    )))
}
