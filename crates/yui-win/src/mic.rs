//! The microphone (plan 3.1): WASAPI shared mode, event driven, opened
//! once and kept open, so the first syllable is never lost to a driver
//! that is still starting. Windows converts whatever the device gives to
//! 16 kHz mono 16-bit (AUTOCONVERTPCM), the format the voice detector
//! and the transcriber use.
//!
//! The capture runs on a thread of its own and hands every packet to a
//! callback. If the device goes away (unplugged, default changed), it
//! opens the new default after a second; a device silent for 30 seconds
//! (no packets at all, not just quiet) is reopened too.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, eCapture, eCommunications,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use yui_core::voice::RATE;

/// No packet for this long: the device is reopened (design 8.5).
const WATCHDOG: Duration = Duration::from_secs(30);

/// The capture thread. Dropping it stops the capture.
pub struct Mic {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What the capture thread tells its owner besides audio.
#[derive(Debug, Clone, PartialEq)]
pub enum MicNews {
    Opened,
    /// The device could not be opened or was lost; retrying.
    Trouble(String),
}

/// Start capturing. `on_audio` gets 16 kHz mono samples; `on_news` hears
/// when the device opens or fails.
pub fn start(
    mut on_audio: impl FnMut(&[i16]) + Send + 'static,
    mut on_news: impl FnMut(MicNews) + Send + 'static,
) -> Mic {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let thread = std::thread::Builder::new()
        .name("yui-mic".into())
        .spawn(move || {
            // SAFETY: this thread's own COM apartment.
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let mut last_err = String::new();
            while !flag.load(Ordering::SeqCst) {
                let r = capture(&flag, &mut on_audio, &mut on_news);
                if let Err(e) = r {
                    if e != last_err {
                        on_news(MicNews::Trouble(e.clone()));
                        last_err = e;
                    }
                    for _ in 0..10 {
                        if flag.load(Ordering::SeqCst) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                } else {
                    last_err.clear();
                }
            }
            if com {
                // SAFETY: paired with the CoInitializeEx above.
                unsafe { CoUninitialize() };
            }
        })
        .ok();
    Mic { stop, thread }
}

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: our own event handle.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// One capture session on the default device, until stopped or lost.
fn capture(
    stop: &AtomicBool,
    on_audio: &mut impl FnMut(&[i16]),
    on_news: &mut impl FnMut(MicNews),
) -> Result<(), String> {
    let fail = |what: &str, e: windows::core::Error| format!("micro: {what}: {}", e.message());
    // SAFETY: plain COM calls on this thread's apartment; every pointer
    // passed lives across the call.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(|e| fail("không mở được danh sách thiết bị", e))?;
        // The "communications" default is the headset mic when there is one.
        let device = devices
            .GetDefaultAudioEndpoint(eCapture, eCommunications)
            .map_err(|e| fail("không có micro", e))?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| fail("không mở được micro", e))?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // 100 ms buffer, in 100 ns units.
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                1_000_000,
                0,
                &format,
                None,
            )
            .map_err(|e| fail("không khởi động được micro", e))?;
        let event = Event(CreateEventW(None, false, false, None).map_err(|e| fail("sự kiện", e))?);
        client.SetEventHandle(event.0).map_err(|e| fail("sự kiện", e))?;
        let cap: IAudioCaptureClient = client.GetService().map_err(|e| fail("không đọc được micro", e))?;
        client.Start().map_err(|e| fail("không bật được micro", e))?;
        on_news(MicNews::Opened);

        let mut buf: Vec<i16> = Vec::with_capacity(RATE as usize / 10);
        let mut last_packet = std::time::Instant::now();
        let result = loop {
            if stop.load(Ordering::SeqCst) {
                break Ok(());
            }
            if WaitForSingleObject(event.0, 200) != WAIT_OBJECT_0 {
                // Watchdog: a device that went quiet for 30 s is reopened.
                if last_packet.elapsed() > WATCHDOG {
                    break Err("micro: không có tiếng từ thiết bị 30 giây, mở lại".into());
                }
                continue;
            }
            last_packet = std::time::Instant::now();
            buf.clear();
            loop {
                let n = match cap.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(e) => return Err(fail("mất micro", e)),
                };
                if n == 0 {
                    break;
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                if let Err(e) = cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None) {
                    return Err(fail("mất micro", e));
                }
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    buf.extend(std::iter::repeat_n(0i16, frames as usize));
                } else {
                    let s = std::slice::from_raw_parts(data as *const i16, frames as usize);
                    buf.extend_from_slice(s);
                }
                let _ = cap.ReleaseBuffer(frames);
            }
            if !buf.is_empty() {
                on_audio(&buf);
            }
        };
        let _ = client.Stop();
        result
    }
}
