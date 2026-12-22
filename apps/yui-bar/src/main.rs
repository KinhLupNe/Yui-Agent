//! Yui's command bar (design 7.5).
//!
//! A hotkey (Ctrl+Alt+Y by default, `YUI_BAR_HOTKEY` to change) opens a
//! small bar over the window you were using. Enter hands the request to
//! `yui ask --hwnd <that window>`; the bar then stops taking focus, shows
//! what Yui is doing line by line, and fades out when it is done. Stopping
//! stays with Yui itself: Esc twice, or touching the mouse to pause.
//!
//! The bar is hidden from screen capture like the rest of Yui's overlay.
//!
//! Voice: `yui listen --bar` runs for as long as the bar does, so the
//! microphone is already open when the user starts to speak. It listens
//! (sends speech to the transcriber) only while the bar is open or Yui is
//! working; the four-bar wave, the early text and the final sentence come
//! back as events. A sentence said while Yui works stops the run (barge-in):
//! "dừng lại" just stops, anything else becomes the next request, with the
//! one it cut off as context.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod board;
mod settings;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewWindow};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

/// Tried in order until one registers. Ctrl+Alt+Space is taken by other
/// assistants' quick-entry boxes, so it is not offered.
const HOTKEYS: [&str; 3] = ["Ctrl+Alt+Y", "Super+Alt+Y", "Ctrl+Shift+Y"];

#[derive(Default)]
struct Bar {
    /// The window that was in front when the bar opened: Yui's target.
    target: Mutex<isize>,
    /// A request is running.
    busy: Mutex<bool>,
    /// The running `yui ask` and its request.
    run: Mutex<Option<(Arc<Mutex<Child>>, String)>>,
    /// Said over the running request: run it next.
    next: Mutex<Option<(String, String)>>,
    /// The listener's stdin (on / off / quit).
    ears: Mutex<Option<ChildStdin>>,
    /// The user wants voice (tray toggle; YUI_VOICE=0 starts it off).
    voice: AtomicBool,
    /// What the listener was last told.
    hearing: Mutex<Option<bool>>,
    /// The ears are `yui live` (Live mode, design 8), not `yui listen`.
    live: AtomicBool,
    /// Live in turns ("giả live").
    turns: AtomicBool,
    /// Live could not be used: run `yui listen` from now on.
    live_failed: AtomicBool,
}

/// The tray's voice item, to update its text.
struct VoiceItem(MenuItem<tauri::Wry>);

/// The key that opens the bar this run (None: none could be taken).
pub(crate) struct HotkeyNow(pub Option<String>);

/// Show or hide Yui's own windows in screenshots and recordings.
pub(crate) fn apply_capture(app: &AppHandle, show: bool) {
    #[cfg(windows)]
    if let Some(h) = app.get_webview_window("bar").as_ref().and_then(win::hwnd) {
        win::set_capture(h, show);
    }
    #[cfg(not(windows))]
    let _ = (app, show);
}

/// Restart yui.exe so it takes new settings (the ears loop starts it again).
pub(crate) fn restart_ears(app: &AppHandle) {
    let bar = app.state::<Bar>();
    bar.live_failed.store(false, Ordering::SeqCst);
    if let Some(stdin) = bar.ears.lock().unwrap().as_mut() {
        let _ = writeln!(stdin, "quit");
        let _ = stdin.flush();
    }
}

/// The tray's tooltip says what Yui is doing (design 7.5).
fn tray_status(app: &AppHandle) {
    let bar = app.state::<Bar>();
    let key = app
        .try_state::<HotkeyNow>()
        .and_then(|h| h.0.clone())
        .map(|k| format!(" · {k} để mở"))
        .unwrap_or_default();
    let what = if *bar.busy.lock().unwrap() {
        "đang làm việc, gửi màn hình cho Google Gemini"
    } else if !bar.voice.load(Ordering::SeqCst) {
        "tắt nghe"
    } else if bar.live.load(Ordering::SeqCst) {
        if bar.turns.load(Ordering::SeqCst) {
            "sẵn sàng (giả live)"
        } else {
            "sẵn sàng (Live)"
        }
    } else {
        "sẵn sàng (giữ phím để nói)"
    };
    if let Some(t) = app.tray_by_id("yui") {
        let _ = t.set_tooltip(Some(format!("Yui: {what}{key}")));
    }
}

#[derive(Clone, Serialize)]
struct LevelEvent {
    b: [f32; 4],
    s: bool,
}

#[derive(Clone, Serialize)]
struct LineEvent {
    text: String,
    error: bool,
}

#[derive(Clone, Serialize)]
struct DoneEvent {
    code: i32,
}

/// yui.exe next to this program, else from PATH.
fn yui_exe() -> PathBuf {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    {
        let p = dir.join(if cfg!(windows) { "yui.exe" } else { "yui" });
        if p.exists() {
            return p;
        }
    }
    PathBuf::from("yui")
}

/// Where Yui Live writes its flow log (one file per run).
fn trace_dir() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("Yui")
            .join("logs"),
    )
}

#[derive(serde::Serialize)]
struct TraceFile {
    name: String,
    size: u64,
}

/// The flow logs, newest first.
#[tauri::command]
fn trace_list() -> Vec<TraceFile> {
    let Some(dir) = trace_dir() else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<TraceFile> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            if !name.ends_with(".jsonl") {
                return None;
            }
            Some(TraceFile {
                name,
                size: e.metadata().ok()?.len(),
            })
        })
        .collect();
    v.sort_by(|a, b| b.name.cmp(&a.name));
    v
}

/// The part of a flow log from byte `from` on (the viewer follows a
/// running log by asking for what came after what it has).
#[tauri::command]
fn trace_read(name: String, from: u64) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom};
    if name.contains(['/', '\\']) || name.contains("..") || !name.ends_with(".jsonl") {
        return Err("tên file không hợp lệ".into());
    }
    let dir = trace_dir().ok_or("không có thư mục LOCALAPPDATA")?;
    let mut f = std::fs::File::open(dir.join(&name)).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(from)).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.take(8 << 20).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    // Only whole lines: a line being written stays for the next read.
    let end = buf.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    buf.truncate(end);
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Open the flow-log viewer (tray menu).
fn open_trace(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("log") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let _ = tauri::WebviewWindowBuilder::new(app, "log", tauri::WebviewUrl::App("log.html".into()))
        .title("Yui: nhật ký luồng")
        .inner_size(1360.0, 860.0)
        .min_inner_size(900.0, 500.0)
        .build();
}

fn log_path() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Yui");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("yui-log.jsonl"))
}

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongPtrW,
        WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    pub fn hwnd(w: &tauri::WebviewWindow) -> Option<HWND> {
        w.hwnd().ok().map(|h| HWND(h.0))
    }

    /// Show (true) or hide (false) the window in captures.
    pub fn set_capture(h: HWND, show: bool) {
        // SAFETY: our own top-level window.
        unsafe {
            let _ = SetWindowDisplayAffinity(h, if show { WDA_NONE } else { WDA_EXCLUDEFROMCAPTURE });
        }
    }

    /// While Yui works the bar must not take focus from the target.
    pub fn set_no_activate(h: HWND, on: bool) {
        // SAFETY: reading and writing our own window's extended style.
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let flag = WS_EX_NOACTIVATE.0 as isize;
            let ex = if on { ex | flag } else { ex & !flag };
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
        }
    }

    /// Never a taskbar button, even after a hide and show (Tauri's skip
    /// taskbar is undone by those): a button coming and going makes a
    /// centred taskbar shift, and Yui's rings with it.
    pub fn set_tool_window(h: HWND) {
        // SAFETY: reading and writing our own window's extended style.
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let ex = (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
        }
    }

    /// The window in front, unless it is the taskbar or the tray (when the
    /// bar is opened from the tray menu).
    pub fn foreground() -> isize {
        let w = yui_win::focus::foreground();
        if yui_win::focus::is_shell_surface(w) {
            return 0;
        }
        w.0
    }

    pub fn activate(target: isize) {
        if target != 0 {
            // SAFETY: the bar is in front, so Windows lets it hand focus on.
            unsafe {
                let _ = SetForegroundWindow(HWND(target as *mut _));
            }
        }
    }
}

/// Put the bar a third of the way down the monitor the target is on.
fn place(w: &WebviewWindow) {
    let monitor = w
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| w.primary_monitor().ok().flatten());
    let (Some(m), Ok(size)) = (monitor, w.outer_size()) else {
        return;
    };
    let (mp, ms) = (m.position(), m.size());
    let x = mp.x + (ms.width as i32 - size.width as i32) / 2;
    let y = mp.y + ms.height as i32 / 3 - size.height as i32 / 2;
    let _ = w.set_position(PhysicalPosition::new(x, y));
}

fn open_bar(app: &AppHandle) {
    let Some(w) = app.get_webview_window("bar") else { return };
    let bar = app.state::<Bar>();
    if *bar.busy.lock().unwrap() {
        // Yui is working: just show the progress again.
        let _ = w.show();
        return;
    }
    if w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false) {
        let _ = w.hide();
        return;
    }
    #[cfg(windows)]
    {
        let fg = win::foreground();
        let own = win::hwnd(&w).map(|h| h.0 as isize).unwrap_or(0);
        if fg != own && fg != 0 {
            *bar.target.lock().unwrap() = fg;
        }
        if let Some(h) = win::hwnd(&w) {
            win::set_no_activate(h, false);
        }
    }
    hear(app, true);
    tell_target(app);
    place(&w);
    let _ = w.show();
    let _ = w.set_focus();
    let _ = app.emit_to("bar", "bar-open", ());
}

#[tauri::command]
fn hide(app: AppHandle, window: WebviewWindow) {
    let _ = window.hide();
    let busy = *app.state::<Bar>().busy.lock().unwrap();
    hear(&app, busy);
}

/// Hand the request to `yui ask` and stream what it prints back to the bar.
#[tauri::command]
fn submit(
    app: AppHandle,
    window: WebviewWindow,
    bar: State<Bar>,
    text: String,
    before: Option<String>,
) -> Result<(), String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("Bạn chưa nhập gì".into());
    }
    {
        let mut busy = bar.busy.lock().unwrap();
        if *busy {
            return Err("Yui đang làm việc khác".into());
        }
        *busy = true;
    }
    let before = before.map(|b| b.trim().to_string()).filter(|b| !b.is_empty());
    start_run(&app, &window, text, before).inspect_err(|_| *bar.busy.lock().unwrap() = false)
}

/// Run `yui ask` (busy is already set).
fn start_run(app: &AppHandle, window: &WebviewWindow, text: String, before: Option<String>) -> Result<(), String> {
    let bar = app.state::<Bar>();
    let target = *bar.target.lock().unwrap();
    // Yui is working: listen for a barge-in.
    hear(app, true);

    let mut cmd = Command::new(yui_exe());
    cmd.arg("ask").arg(&text);
    if let Some(b) = &before {
        cmd.arg("--before").arg(b);
    }
    if target != 0 {
        cmd.arg("--hwnd").arg(target.to_string());
    } else {
        cmd.arg("--delay").arg("0");
    }
    match log_path() {
        Some(p) => cmd.arg("--log").arg(p),
        None => cmd.arg("--no-log"),
    };
    // No stdin: after a pause Yui stops instead of waiting for an answer
    // nobody can type.
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    no_window(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("không chạy được yui.exe: {e}"))?;

    // Give the target its focus back; the bar keeps showing progress.
    #[cfg(windows)]
    {
        if let Some(h) = win::hwnd(window) {
            win::set_no_activate(h, true);
        }
        win::activate(target);
    }
    #[cfg(not(windows))]
    let _ = &window;

    let pipe = |r: Box<dyn Read + Send>, error: bool, app: AppHandle| {
        std::thread::spawn(move || {
            for line in BufReader::new(r).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    let _ = app.emit_to("bar", "yui-line", LineEvent { text: line, error });
                }
            }
        })
    };
    let out = child.stdout.take().map(|o| pipe(Box::new(o), false, app.clone()));
    let err = child.stderr.take().map(|e| pipe(Box::new(e), true, app.clone()));
    let child = Arc::new(Mutex::new(child));
    *bar.run.lock().unwrap() = Some((Arc::clone(&child), text));
    let app = app.clone();
    let window = window.clone();
    std::thread::spawn(move || {
        let code = loop {
            if let Ok(Some(s)) = child.lock().unwrap().try_wait() {
                break s.code().unwrap_or(-1);
            }
            std::thread::sleep(Duration::from_millis(40));
        };
        for t in [out, err].into_iter().flatten() {
            let _ = t.join();
        }
        let bar = app.state::<Bar>();
        *bar.run.lock().unwrap() = None;
        // Said over the run: the next request starts at once.
        if let Some((next, before)) = bar.next.lock().unwrap().take() {
            let _ = app.emit_to("bar", "yui-restart", next.clone());
            if start_run(&app, &window, next, Some(before)).is_ok() {
                return;
            }
        }
        *bar.busy.lock().unwrap() = false;
        let _ = app.emit_to("bar", "yui-done", DoneEvent { code });
    });
    Ok(())
}

fn no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// The user said something while Yui works: stop the run, and if it was
/// more than "stop", run it next with the cut-off request as context.
#[tauri::command]
fn barge(app: AppHandle, bar: State<Bar>, text: String) -> Result<bool, String> {
    let text = text.trim().to_string();
    let Some((child, running)) = bar.run.lock().unwrap().clone() else {
        return Err("Yui không làm gì".into());
    };
    let stop_only = yui_core::voice::is_stop(&text);
    if !stop_only {
        *bar.next.lock().unwrap() = Some((text, running));
    }
    let pid = child.lock().unwrap().id();
    #[cfg(windows)]
    let signalled = yui_win::signal::send_stop(pid);
    #[cfg(not(windows))]
    let signalled = {
        let _ = pid;
        false
    };
    // Yui lets go of keys and stops within a moment; if it is stuck in a
    // network call, end it.
    let _ = app;
    std::thread::spawn(move || {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(if signalled { 3000 } else { 0 }) {
            if !matches!(child.lock().unwrap().try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.lock().unwrap().kill();
    });
    Ok(stop_only)
}

/// Live: the window Yui should work on (the one in front when the bar
/// opened).
/// One line to yui.exe (live mode only).
pub(crate) fn tell_ears(app: &AppHandle, line: &str) {
    let bar = app.state::<Bar>();
    if bar.live.load(Ordering::SeqCst)
        && let Some(stdin) = bar.ears.lock().unwrap().as_mut()
    {
        let _ = writeln!(stdin, "{}", line.replace(['\n', '\r'], " "));
        let _ = stdin.flush();
    }
}

fn tell_target(app: &AppHandle) {
    let bar = app.state::<Bar>();
    let target = *bar.target.lock().unwrap();
    // The bar's own window: Yui keeps its drawings off it.
    #[cfg(windows)]
    let own = app
        .get_webview_window("bar")
        .as_ref()
        .and_then(win::hwnd)
        .map(|h| h.0 as isize)
        .unwrap_or(0);
    #[cfg(not(windows))]
    let own = 0isize;
    if bar.live.load(Ordering::SeqCst)
        && let Some(stdin) = bar.ears.lock().unwrap().as_mut()
    {
        if target != 0 {
            let _ = writeln!(stdin, "target {target}");
        }
        if own != 0 {
            let _ = writeln!(stdin, "bar {own}");
        }
        let _ = stdin.flush();
    }
}

/// Live: typed words go into the conversation.
#[tauri::command]
fn live_text(bar: State<Bar>, text: String) -> Result<(), String> {
    let text = text.replace(['\n', '\r'], " ").trim().to_string();
    if text.is_empty() {
        return Err("Bạn chưa nhập gì".into());
    }
    match bar.ears.lock().unwrap().as_mut() {
        Some(stdin) => {
            writeln!(stdin, "text {text}").map_err(|e| e.to_string())?;
            stdin.flush().map_err(|e| e.to_string())
        }
        None => Err("Yui chưa sẵn sàng, thử lại sau vài giây".into()),
    }
}

/// Which way the bar talks to Yui: "live" or "fallback".
#[tauri::command]
fn voice_mode(bar: State<Bar>) -> String {
    if bar.live.load(Ordering::SeqCst) {
        "live".into()
    } else {
        "fallback".into()
    }
}

/// Tell the listener to listen or not (only what changes is sent).
fn hear(app: &AppHandle, on: bool) {
    let bar = app.state::<Bar>();
    let on = on && bar.voice.load(Ordering::SeqCst);
    let mut last = bar.hearing.lock().unwrap();
    if *last == Some(on) {
        return;
    }
    if let Some(stdin) = bar.ears.lock().unwrap().as_mut()
        && writeln!(stdin, "{}", if on { "on" } else { "off" }).is_ok()
    {
        let _ = stdin.flush();
        *last = Some(on);
    }
}

/// The bar asks to listen (open) or not (hidden). While Yui works it
/// always listens.
#[tauri::command]
fn listen(app: AppHandle, bar: State<Bar>, on: bool) -> bool {
    let busy = *bar.busy.lock().unwrap();
    hear(&app, on || busy);
    bar.voice.load(Ordering::SeqCst)
}

/// The mic button and the tray item.
#[tauri::command]
fn toggle_voice(app: AppHandle) -> bool {
    set_voice(&app, !app.state::<Bar>().voice.load(Ordering::SeqCst))
}

fn set_voice(app: &AppHandle, on: bool) -> bool {
    let bar = app.state::<Bar>();
    bar.voice.store(on, Ordering::SeqCst);
    let visible = app
        .get_webview_window("bar")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    let busy = *bar.busy.lock().unwrap();
    // Force a resend.
    *bar.hearing.lock().unwrap() = None;
    hear(app, visible || busy);
    if let Some(item) = app.try_state::<VoiceItem>() {
        let _ = item.0.set_text(voice_label(on));
    }
    let _ = app.emit_to("bar", "voice-state", on);
    tray_status(app);
    on
}

fn voice_label(on: bool) -> &'static str {
    if on {
        "Nghe giọng nói: đang bật (bấm để tắt)"
    } else {
        "Nghe giọng nói: đang tắt (bấm để bật)"
    }
}

/// Start `yui listen --bar` and turn what it says into events. Restarted
/// if it ends, a few times.
fn start_ears(app: AppHandle) {
    std::thread::spawn(move || {
        let mut starts = 0;
        loop {
            starts += 1;
            // Settings are read again at each start: a restart takes changes.
            let set = settings::load();
            let want_live = std::env::var("YUI_LIVE")
                .map(|v| v.trim() != "0")
                .unwrap_or(set.talk() != settings::Talk::Hold);
            let bar = app.state::<Bar>();
            let live = want_live && !bar.live_failed.load(Ordering::SeqCst);
            bar.live.store(live, Ordering::SeqCst);
            tray_status(&app);
            let mut cmd = Command::new(yui_exe());
            for (k, v) in settings::child_env(&set) {
                if std::env::var_os(k).is_none() {
                    cmd.env(k, v);
                }
            }
            cmd.arg(if live { "live" } else { "listen" }).arg("--bar");
            if live && set.talk() == settings::Talk::Turns {
                cmd.arg("--turns");
            }
            let target = *bar.target.lock().unwrap();
            if live && target != 0 {
                cmd.arg("--hwnd").arg(target.to_string());
            }
            cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
            no_window(&mut cmd);
            let Ok(mut child) = cmd.spawn() else {
                let _ = app.emit_to("bar", "voice-error", "không chạy được phần nghe (yui.exe)".to_string());
                return;
            };
            *bar.ears.lock().unwrap() = child.stdin.take();
            *bar.hearing.lock().unwrap() = None;
            let visible = app
                .get_webview_window("bar")
                .and_then(|w| w.is_visible().ok())
                .unwrap_or(false);
            hear(&app, visible || *bar.busy.lock().unwrap());
            if let Some(o) = child.stdout.take() {
                for line in BufReader::new(o).lines().map_while(Result::ok) {
                    ear_line(&app, &line);
                }
            }
            let code = child.wait().ok().and_then(|c| c.code());
            *bar.ears.lock().unwrap() = None;
            // A Live yui.exe that died while working never said "W 0":
            // the bar must not stay stuck on "working" (and unfocusable).
            if live {
                ear_line(&app, "W 0");
            }
            if live && code == Some(5) {
                // Live is not available: the hotkey-and-transcribe mode.
                bar.live_failed.store(true, Ordering::SeqCst);
                let _ = app.emit_to("bar", "voice-mode", "fallback".to_string());
                continue;
            }
            if starts >= 5 {
                let _ = app.emit_to("bar", "voice-error", "phần nghe dừng nhiều lần, đã tắt".to_string());
                return;
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    });
}

fn ear_line(app: &AppHandle, line: &str) {
    let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.to_string();
    let _ = match kind {
        "L" => {
            let v: Vec<f32> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if v.len() < 5 {
                return;
            }
            app.emit_to(
                "bar",
                "voice-level",
                LevelEvent {
                    b: [v[0], v[1], v[2], v[3]],
                    s: v[4] > 0.5,
                },
            )
        }
        "S" => app.emit_to("bar", "voice-start", ()),
        "I" => app.emit_to("bar", "voice-interim", rest),
        "F" => app.emit_to("bar", "voice-final", rest),
        "X" => app.emit_to("bar", "voice-none", ()),
        "N" => app.emit_to("bar", "voice-note", rest),
        "M" => {
            let mode = if rest.starts_with("live") { "live" } else { "fallback" };
            let turns = rest == "live turns";
            app.state::<Bar>().turns.store(turns, Ordering::SeqCst);
            tray_status(app);
            let _ = app.emit_to("bar", "talk-turns", turns);
            app.emit_to("bar", "voice-mode", mode.to_string())
        }
        "U" => app.emit_to("bar", "live-user", rest),
        "Y" => app.emit_to("bar", "live-yui", rest),
        "T" => app.emit_to("bar", "live-tool", rest),
        "J" => app.emit_to("bar", "live-job", rest),
        "W" => {
            let on = rest.trim() == "1";
            // Keeps the ears on while the bar is hidden.
            *app.state::<Bar>().busy.lock().unwrap() = on;
            // While Yui works the bar must not take focus from the target.
            #[cfg(windows)]
            if let Some(h) = app.get_webview_window("bar").as_ref().and_then(win::hwnd) {
                win::set_no_activate(h, on);
            }
            tray_status(app);
            app.emit_to("bar", "live-working", on)
        }
        "E" => app.emit_to("bar", "voice-error", rest),
        "B" => {
            board::from_yui(app, &rest);
            return;
        }
        _ => return,
    };
}

fn main() {
    let set = settings::load();
    let hotkey = std::env::var("YUI_BAR_HOTKEY")
        .ok()
        .filter(|h| !h.trim().is_empty())
        .or(set.hotkey.clone());

    tauri::Builder::default()
        .manage(Bar::default())
        .manage(board::Boards::default())
        // A second start (the shortcut clicked again) opens this bar.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| open_bar(app)))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        open_bar(app);
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            submit,
            hide,
            barge,
            listen,
            toggle_voice,
            live_text,
            voice_mode,
            trace_list,
            trace_read,
            board::board_info,
            board::board_image,
            board::board_view,
            board::board_user,
            board::board_save,
            board::board_open,
            board::board_new,
            board::board_closed,
            settings::settings_get,
            settings::settings_set
        ])
        .setup(move |app| {
            let voice_on = std::env::var("YUI_VOICE")
                .map(|v| v.trim() != "0")
                .unwrap_or(set.voice_on_start);
            app.state::<Bar>().voice.store(voice_on, Ordering::SeqCst);
            #[cfg(windows)]
            if let Some(h) = app.get_webview_window("bar").as_ref().and_then(win::hwnd) {
                win::set_tool_window(h);
            }
            start_ears(app.handle().clone());
            // The user's choice first, then the defaults.
            let mut tried = Vec::new();
            let mut chosen: Option<String> = None;
            for text in hotkey.iter().map(String::as_str).chain(HOTKEYS) {
                if tried.contains(&text) {
                    continue;
                }
                tried.push(text);
                let Ok(shortcut) = text.parse::<Shortcut>() else {
                    continue;
                };
                if app.global_shortcut().register(shortcut).is_ok() {
                    chosen = Some(text.to_string());
                    break;
                }
            }

            #[cfg(windows)]
            if let Some(w) = app.get_webview_window("bar")
                && let Some(h) = win::hwnd(&w)
            {
                win::set_capture(h, set.show_in_capture);
            }

            let open_label = match &chosen {
                Some(k) => format!("Mở thanh lệnh ({k})"),
                None => "Mở thanh lệnh".to_string(),
            };
            let tip = match &chosen {
                Some(k) => format!("Yui: {k} hoặc bấm vào đây để mở thanh lệnh"),
                None => "Yui: bấm vào đây để mở thanh lệnh (chưa đăng ký được phím tắt)".to_string(),
            };
            let open = MenuItem::with_id(app, "open", open_label, true, None::<&str>)?;
            let voice = MenuItem::with_id(app, "voice", voice_label(voice_on), true, None::<&str>)?;
            app.manage(HotkeyNow(chosen.clone()));
            let boardi = MenuItem::with_id(app, "board", "Mở bảng vẽ", true, None::<&str>)?;
            let setti = MenuItem::with_id(app, "settings", "Cài đặt", true, None::<&str>)?;
            let trace = MenuItem::with_id(app, "trace", "Xem nhật ký luồng", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Thoát Yui", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &voice, &boardi, &trace, &setti, &quit])?;
            app.manage(VoiceItem(voice.clone()));
            let mut tray = TrayIconBuilder::with_id("yui")
                .tooltip(tip)
                .menu(&menu)
                // Left click opens the bar; the menu is on the right button.
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = e
                    {
                        open_bar(tray.app_handle());
                    }
                })
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "open" => open_bar(app),
                    "trace" => open_trace(app),
                    "board" => board::open_window(app),
                    "settings" => settings::open_window(app),
                    "voice" => {
                        let on = !app.state::<Bar>().voice.load(Ordering::SeqCst);
                        set_voice(app, on);
                    }
                    "quit" => {
                        if let Some(stdin) = app.state::<Bar>().ears.lock().unwrap().as_mut() {
                            let _ = writeln!(stdin, "quit");
                        }
                        app.exit(0)
                    }
                    _ => {}
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            tray_status(app.handle());

            // Say once which key opens the bar, or that none could be taken.
            let notice = match &chosen {
                Some(k) if hotkey.as_deref().is_some_and(|h| h != k) => Some(format!(
                    "Phím {} đã bị app khác dùng. Mở Yui bằng {k}.",
                    hotkey.as_deref().unwrap_or("")
                )),
                Some(k) => Some(format!("Yui sẵn sàng. Bấm {k} ở bất kỳ cửa sổ nào để mở thanh lệnh.")),
                None => Some("Không đăng ký được phím tắt nào. Bấm icon Yui ở khay hệ thống để mở thanh lệnh.".into()),
            };
            if let Some(text) = notice {
                let handle = app.handle().clone();
                open_bar(&handle);
                // The page may not be listening yet: wait for it to load.
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(800));
                    let _ = handle.emit_to("bar", "bar-notice", text);
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("không khởi động được thanh lệnh Yui");
}
