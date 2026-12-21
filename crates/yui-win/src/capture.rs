//! Yui's eyes (design 3.3, 3.4): DXGI Desktop Duplication of the monitor the
//! target is on. A thread takes each new desktop frame, lets the change gate
//! (`yui_core::frame::Gate`) decide whether to keep it, shrinks kept frames
//! to the image size the model gets, and puts them in an 8-frame ring. The
//! planner takes the newest frame without waiting; after an action, the
//! session waits for the first frame that changed after it.
//!
//! Yui's own windows are excluded from capture (WDA_EXCLUDEFROMCAPTURE), so
//! the pointer, the pill and the drawings never appear in what the model
//! sees. The mouse cursor is not part of Desktop Duplication frames either.

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11Resource, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1,
    IDXGIOutput5, IDXGIOutputDuplication, IDXGIResource,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::core::Interface;

use yui_core::coords::{Frame, Rect};
use yui_core::frame::{self, Bgra, Gate, Keep, Rgb, Ring, Thumb};

/// One monitor's duplication.
pub struct Duplicator {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    dup: IDXGIOutputDuplication,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    pub monitor: Rect,
}

fn err(what: &str, e: windows::core::Error) -> String {
    format!("chụp màn hình: {what}: {e}")
}

impl Duplicator {
    /// Duplicate the output whose desktop rectangle is `monitor`.
    pub fn new(monitor: Rect) -> Result<Duplicator, String> {
        // SAFETY: COM calls on objects we own; every out-pointer is local.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|e| err("DXGI", e))?;
            let mut i = 0;
            while let Ok(adapter) = factory.EnumAdapters1(i) {
                i += 1;
                let mut j = 0;
                while let Ok(output) = adapter.EnumOutputs(j) {
                    j += 1;
                    let Ok(desc) = output.GetDesc() else { continue };
                    let r = desc.DesktopCoordinates;
                    let rect = Rect::from_ltrb(r.left, r.top, r.right, r.bottom);
                    if rect != monitor {
                        continue;
                    }
                    let (device, ctx) = device_on(&adapter)?;
                    // DuplicateOutput1 is the one that works for per-monitor
                    // DPI aware processes; the older call is the fallback.
                    let dup = match output.cast::<IDXGIOutput5>() {
                        Ok(o5) => o5
                            .DuplicateOutput1(&device, 0, &[DXGI_FORMAT_B8G8R8A8_UNORM])
                            .or_else(|_| output.cast::<IDXGIOutput1>().and_then(|o1| o1.DuplicateOutput(&device))),
                        Err(_) => output.cast::<IDXGIOutput1>().and_then(|o1| o1.DuplicateOutput(&device)),
                    }
                    .map_err(|e| err("DuplicateOutput", e))?;
                    return Ok(Duplicator {
                        device,
                        ctx,
                        dup,
                        staging: None,
                        monitor,
                    });
                }
            }
        }
        Err(format!(
            "chụp màn hình: không thấy màn hình {},{} {}x{}",
            monitor.x, monitor.y, monitor.w, monitor.h
        ))
    }

    /// Wait up to `timeout_ms` for a new desktop frame and hand it to `f`.
    /// Ok(None): nothing new (or only the cursor moved).
    pub fn grab<R>(&mut self, timeout_ms: u32, f: impl FnOnce(&Bgra) -> R) -> Result<Option<R>, String> {
        // SAFETY: the frame is released before return on every path after a
        // successful acquire; the staging texture is unmapped after `f`.
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res: Option<IDXGIResource> = None;
            if let Err(e) = self.dup.AcquireNextFrame(timeout_ms, &mut info, &mut res) {
                if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                    return Ok(None);
                }
                return Err(err("AcquireNextFrame", e));
            }
            let out = (|| {
                if info.LastPresentTime == 0 {
                    return Ok(None);
                }
                let Some(res) = res else { return Ok(None) };
                let tex: ID3D11Texture2D = res.cast().map_err(|e| err("texture", e))?;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                tex.GetDesc(&mut desc);
                if self
                    .staging
                    .as_ref()
                    .is_none_or(|(_, w, h)| *w != desc.Width || *h != desc.Height)
                {
                    let sd = D3D11_TEXTURE2D_DESC {
                        Width: desc.Width,
                        Height: desc.Height,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: desc.Format,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Usage: D3D11_USAGE_STAGING,
                        BindFlags: 0,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        MiscFlags: 0,
                    };
                    let mut st: Option<ID3D11Texture2D> = None;
                    self.device
                        .CreateTexture2D(&sd, None, Some(&mut st))
                        .map_err(|e| err("staging", e))?;
                    self.staging = st.map(|t| (t, desc.Width, desc.Height));
                }
                let Some((staging, w, h)) = self.staging.as_ref() else {
                    return Err("chụp màn hình: không tạo được vùng đệm".into());
                };
                let src: ID3D11Resource = tex.cast().map_err(|e| err("resource", e))?;
                let dst: ID3D11Resource = staging.cast().map_err(|e| err("resource", e))?;
                self.ctx.CopyResource(&dst, &src);
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                self.ctx
                    .Map(&dst, 0, D3D11_MAP_READ, 0, Some(&mut m))
                    .map_err(|e| err("Map", e))?;
                let len = m.RowPitch as usize * *h as usize;
                let data = std::slice::from_raw_parts(m.pData as *const u8, len);
                let r = f(&Bgra {
                    data,
                    width: *w as usize,
                    height: *h as usize,
                    stride: m.RowPitch as usize,
                });
                self.ctx.Unmap(&dst, 0);
                Ok(Some(r))
            })();
            let _ = self.dup.ReleaseFrame();
            out
        }
    }
}

impl Duplicator {
    /// Read the last frame again (it stays in the staging texture).
    pub fn reread<R>(&mut self, f: impl FnOnce(&Bgra) -> R) -> Option<R> {
        let (staging, w, h) = self.staging.as_ref()?;
        // SAFETY: mapping our own staging texture for reading, then unmapping.
        unsafe {
            let dst: ID3D11Resource = staging.cast().ok()?;
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&dst, 0, D3D11_MAP_READ, 0, Some(&mut m)).ok()?;
            let len = m.RowPitch as usize * *h as usize;
            let data = std::slice::from_raw_parts(m.pData as *const u8, len);
            let r = f(&Bgra {
                data,
                width: *w as usize,
                height: *h as usize,
                stride: m.RowPitch as usize,
            });
            self.ctx.Unmap(&dst, 0);
            Some(r)
        }
    }
}

unsafe fn device_on(adapter: &IDXGIAdapter1) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let mut device: Option<ID3D11Device> = None;
    let mut ctx: Option<ID3D11DeviceContext> = None;
    // SAFETY: out-pointers are locals; the adapter outlives the call.
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut ctx),
        )
        .map_err(|e| err("D3D11", e))?;
    }
    match (device, ctx) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err("chụp màn hình: không tạo được thiết bị D3D11".into()),
    }
}

/// The fallback when Desktop Duplication is refused (laptops with two GPUs
/// where Windows lists the screen under the card that does not drive it):
/// BitBlt of the screen. Windows leaves out windows marked
/// WDA_EXCLUDEFROMCAPTURE here too. No change notification, so it is polled.
pub struct GdiGrab {
    screen: HDC,
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub monitor: Rect,
}

// SAFETY: the GDI handles are used only by the capture thread that owns it.
unsafe impl Send for GdiGrab {}

impl GdiGrab {
    pub fn new(monitor: Rect) -> Result<GdiGrab, String> {
        // SAFETY: standard GDI objects, released in Drop.
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err("chụp màn hình: GetDC lỗi".into());
            }
            let mem = CreateCompatibleDC(Some(screen));
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: monitor.w,
                    biHeight: -monitor.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bmp = match CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(mem);
                    ReleaseDC(None, screen);
                    return Err(err("CreateDIBSection", e));
                }
            };
            let old = SelectObject(mem, bmp.into());
            Ok(GdiGrab {
                screen,
                mem,
                bmp,
                old,
                bits: bits as *mut u8,
                monitor,
            })
        }
    }

    pub fn grab<R>(&mut self, f: impl FnOnce(&Bgra) -> R) -> Result<R, String> {
        let (w, h) = (self.monitor.w, self.monitor.h);
        // SAFETY: copying the screen into our own DIB, then reading it.
        unsafe {
            BitBlt(
                self.mem,
                0,
                0,
                w,
                h,
                Some(self.screen),
                self.monitor.x,
                self.monitor.y,
                SRCCOPY,
            )
            .map_err(|e| err("BitBlt", e))?;
            let _ = GdiFlush();
            let stride = w as usize * 4;
            let data = std::slice::from_raw_parts(self.bits, stride * h as usize);
            Ok(f(&Bgra {
                data,
                width: w as usize,
                height: h as usize,
                stride,
            }))
        }
    }
}

impl Drop for GdiGrab {
    fn drop(&mut self) {
        // SAFETY: releasing what `new` created.
        unsafe {
            SelectObject(self.mem, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.mem);
            ReleaseDC(None, self.screen);
        }
    }
}

enum Source {
    Dxgi(Duplicator),
    Gdi(GdiGrab),
}

impl Source {
    fn open(monitor: Rect) -> Result<(Source, Option<String>), String> {
        match Duplicator::new(monitor) {
            Ok(d) => Ok((Source::Dxgi(d), None)),
            Err(e) => GdiGrab::new(monitor).map(|g| (Source::Gdi(g), Some(e))),
        }
    }
}

/// Frames for the model, kept by a capture thread.
pub struct Eyes {
    pub frame: Frame,
    ring: Arc<Ring<Arc<Rgb>>>,
    active: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    /// Desktop Duplication was refused (why); frames come from BitBlt.
    pub via_gdi: Option<String>,
}

impl Eyes {
    /// Start watching the monitor of `frame` (its region), shrinking to
    /// the frame's image size. Fails at once if the monitor cannot be
    /// duplicated.
    pub fn start(frame: Frame) -> Result<Eyes, String> {
        let (src, why_gdi) = Source::open(frame.region)?;
        let ring = Arc::new(Ring::new());
        let active = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let (r, a, s) = (Arc::clone(&ring), Arc::clone(&active), Arc::clone(&stop));
        std::thread::Builder::new()
            .name("yui-eyes".into())
            .spawn(move || watch(src, frame, &r, &a, &s))
            .map_err(|e| format!("chụp màn hình: {e}"))?;
        Ok(Eyes {
            frame,
            ring,
            active,
            stop,
            via_gdi: why_gdi,
        })
    }

    /// Up to 4 frames a second while Yui works, one every 2 s otherwise.
    pub fn set_active(&self, on: bool) {
        self.active.store(on, Ordering::Relaxed);
    }

    /// The newest frame as JPEG and its age, waiting up to `wait` for the
    /// first one.
    pub fn latest_jpeg(&self, wait: Duration) -> Option<(Vec<u8>, Duration)> {
        let deadline = Instant::now() + wait;
        let k = loop {
            if let Some(k) = self.ring.latest() {
                break k;
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(15));
        };
        let jpeg = frame::jpeg(&k.frame, frame::JPEG_QUALITY).ok()?;
        Some((jpeg, k.at.elapsed()))
    }

    /// The kept frames (for drawing frosted glass over the screen).
    pub fn frames(&self) -> Arc<Ring<Arc<Rgb>>> {
        Arc::clone(&self.ring)
    }

    /// Whether the screen changed after `t` (waits up to `timeout`).
    pub fn changed_after(&self, t: Instant, timeout: Duration) -> bool {
        self.ring.wait_change_after(t, timeout).is_some()
    }
}

impl Drop for Eyes {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn watch(mut src: Source, frame: Frame, ring: &Ring<Arc<Rgb>>, active: &AtomicBool, stop: &AtomicBool) {
    let mut gate = Gate::default();
    let t0 = Instant::now();
    let shrink = |img: &Bgra| frame::shrink(img, frame.width as usize, frame.height as usize);
    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        let now_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let on = active.load(Ordering::Relaxed);
        let mut look = |img: &Bgra| match gate.decide(&Thumb::of(img), now_ms, on) {
            Keep::Yes { changed } => Some((shrink(img), changed)),
            Keep::No => None,
        };
        let got = match &mut src {
            Source::Dxgi(d) => d.grab(100, look),
            Source::Gdi(g) => g.grab(&mut look).map(Some),
        };
        match got {
            Ok(Some(Some((img, changed)))) => {
                ring.push(Arc::new(img), changed, Instant::now());
            }
            Ok(None) => {
                // The screen is still: keep a change that came too soon.
                if let Source::Dxgi(d) = &mut src
                    && gate.decide_pending(now_ms, on) != Keep::No
                    && let Some(img) = d.reread(shrink)
                {
                    ring.push(Arc::new(img), true, Instant::now());
                }
            }
            Ok(Some(None)) => {}
            Err(_) => {
                // Access lost (a full-screen app, the secure desktop, a mode
                // change): open the capture again.
                std::thread::sleep(Duration::from_millis(250));
                match Source::open(frame.region) {
                    Ok((s, _)) => src = s,
                    Err(_) => std::thread::sleep(Duration::from_millis(750)),
                }
            }
        }
        // Look at most 20 times a second (4 while idle): each look reads
        // the whole screen once for the thumbnail.
        let pace = Duration::from_millis(if on { 50 } else { 250 });
        if let Some(rest) = pace.checked_sub(started.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}
