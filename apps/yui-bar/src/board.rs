//! The drawing board window (design 7.3, phase 6). The board itself lives
//! here, in the bar, so it works in every mode: the person draws on it with
//! the mouse (board.js), and Yui draws on it through yui.exe, which prints
//! `B ...` lines in board units. The bar draws them and tells yui.exe what is
//! on the board, once for every line.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager, State};
use yui_core::art::Canvas;
use yui_core::board::{self, Board, BoardSurface, Fit};
use yui_core::frame::{self, Rgb};

#[derive(Default)]
pub struct Boards {
    pub board: Mutex<Board>,
    /// Where the board's picture is inside its window, in physical pixels
    /// (x, y, w, h), as the window last told.
    pub view: Mutex<Option<(f64, f64, f64, f64)>>,
}

/// Where the board's picture is on screen now, in physical pixels: the
/// window may have moved since it last told.
fn view(app: &AppHandle) -> Option<(f64, f64, f64, f64)> {
    let (x, y, w, h) = (*app.state::<Boards>().view.lock().unwrap())?;
    let pos = app.get_webview_window("board")?.inner_position().ok()?;
    Some((pos.x as f64 + x, pos.y as f64 + y, w, h))
}

/// `Documents\Yui\Boards`.
fn dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")?;
    let d = PathBuf::from(home).join("Documents").join("Yui").join("Boards");
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

pub fn open_window(app: &AppHandle) {
    OPEN.store(true, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("board") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let Ok(w) = tauri::WebviewWindowBuilder::new(app, "board", tauri::WebviewUrl::App("board.html".into()))
        .title("Yui: bảng vẽ")
        .inner_size(1200.0, 820.0)
        .min_inner_size(640.0, 460.0)
        .build()
    else {
        OPEN.store(false, Ordering::SeqCst);
        return;
    };
    // A moved window moves its paper: tell yui.exe once the move settles.
    let handle = app.clone();
    w.on_window_event(move |e| {
        if let tauri::WindowEvent::Moved(_) = e {
            let seq = MOVES.fetch_add(1, Ordering::SeqCst) + 1;
            let app = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(300));
                if MOVES.load(Ordering::SeqCst) == seq {
                    tell_yui(&app, "");
                }
            });
        }
    });
}

static MOVES: AtomicU64 = AtomicU64::new(0);

/// Whether the board shows: the window itself is still there for a moment
/// after it was told to close, and Yui was told it was still open.
static OPEN: AtomicBool = AtomicBool::new(false);

fn close_window(app: &AppHandle) {
    OPEN.store(false, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("board") {
        let _ = w.close();
    }
    *app.state::<Boards>().view.lock().unwrap() = None;
}

#[derive(Serialize, Clone)]
pub struct Info {
    name: Option<String>,
    count: usize,
    version: u64,
    dirty: bool,
    files: Vec<String>,
    open: bool,
}

fn files() -> Vec<String> {
    let Some(d) = dir() else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(d) else {
        return Vec::new();
    };
    let mut v: Vec<String> = rd
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".yuiboard").map(String::from))
        .collect();
    v.sort();
    v
}

fn info(app: &AppHandle) -> Info {
    let b = app.state::<Boards>();
    let b = b.board.lock().unwrap();
    Info {
        name: b.name.clone(),
        count: b.len(),
        version: b.version,
        dirty: b.dirty,
        files: files(),
        open: OPEN.load(Ordering::SeqCst) && app.get_webview_window("board").is_some(),
    }
}

/// Tell the window to redraw and yui.exe what is on the board.
fn changed(app: &AppHandle, note: &str) {
    let _ = app.emit_to("board", "board-changed", info(app));
    tell_yui(app, note);
}

/// yui.exe's copy of the board state: what is on it and where its paper is.
fn tell_yui(app: &AppHandle, note: &str) {
    let i = info(app);
    let shapes = app.state::<Boards>().board.lock().unwrap().describe();
    let state = serde_json::json!({
        "open": i.open,
        "name": i.name,
        "shapes": shapes,
        "files": i.files,
        "view": view(app).map(|(x, y, w, h)| [x.round(), y.round(), w.round(), h.round()]),
        "note": note,
    });
    crate::tell_ears(app, &format!("boardstate {state}"));
}

fn save(app: &AppHandle, name: &str) -> Result<String, String> {
    let file = board::file_name(name).ok_or("tên bảng không hợp lệ")?;
    let d = dir().ok_or("không có thư mục Documents")?;
    let b = app.state::<Boards>();
    let mut b = b.board.lock().unwrap();
    std::fs::write(d.join(&file), b.to_text()).map_err(|e| format!("không lưu được: {e}"))?;
    b.name = Some(file.trim_end_matches(".yuiboard").to_string());
    b.dirty = false;
    Ok(format!("đã lưu \"{}\" vào Documents\\Yui\\Boards", file))
}

fn load(app: &AppHandle, name: &str) -> Result<String, String> {
    let file = board::file_name(name).ok_or("tên bảng không hợp lệ")?;
    let d = dir().ok_or("không có thư mục Documents")?;
    let text = std::fs::read_to_string(d.join(&file)).map_err(|_| format!("không có bảng \"{name}\""))?;
    let (mut nb, bad) = Board::from_text(&text);
    nb.name = Some(file.trim_end_matches(".yuiboard").to_string());
    let b = app.state::<Boards>();
    let mut b = b.board.lock().unwrap();
    nb.version = b.version + 1;
    *b = nb;
    Ok(if bad > 0 {
        format!("đã mở \"{name}\" ({bad} dòng hỏng bị bỏ qua)")
    } else {
        format!("đã mở \"{name}\"")
    })
}

/// A `B ...` line from yui.exe (the model's board tool).
pub fn from_yui(app: &AppHandle, rest: &str) {
    let (op, arg) = rest.split_once(' ').unwrap_or((rest, ""));
    let arg = arg.trim();
    let note = match op {
        "open" => {
            open_window(app);
            "đã mở bảng vẽ".to_string()
        }
        "close" => {
            close_window(app);
            "đã đóng bảng vẽ".to_string()
        }
        "new" => {
            let b = app.state::<Boards>();
            let mut b = b.board.lock().unwrap();
            let v = b.version;
            *b = Board::new();
            b.version = v + 1;
            "bảng mới".to_string()
        }
        "save" => save(app, arg).unwrap_or_else(|e| format!("lỗi: {e}")),
        "load" => {
            open_window(app);
            load(app, arg).unwrap_or_else(|e| format!("lỗi: {e}"))
        }
        "list" => format!("các bảng đã lưu: {}", files().join(", ")),
        "draw" => draw_units(app, arg),
        "halt" => {
            let n = app.state::<Boards>().board.lock().unwrap().halt();
            format!("đã ngừng vẽ, bỏ {n} phần chưa vẽ tới")
        }
        _ => return,
    };
    changed(app, &note);
}

/// Whether somebody already keeps the picture moving.
static MOVING: AtomicBool = AtomicBool::new(false);

/// The board's own steady clock, for the hand that draws.
fn clock() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// While Yui draws a picture: a new look at the board every moment.
fn keep_moving(app: &AppHandle) {
    if MOVING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(40));
            let on = {
                let b = app.state::<Boards>();
                let mut b = b.board.lock().unwrap();
                b.pass(clock());
                b.showing()
            };
            let _ = app.emit_to("board", "board-frame", ());
            if !on {
                break;
            }
        }
        MOVING.store(false, Ordering::SeqCst);
        // A part that came in between the last look and the end.
        if app.state::<Boards>().board.lock().unwrap().showing() {
            keep_moving(&app);
        }
    });
}

/// A draw line in board units, put on the board.
fn draw_units(app: &AppHandle, line: &str) -> String {
    if !OPEN.load(Ordering::SeqCst) {
        return "lỗi: bảng vẽ chưa mở; gọi board op open trước rồi vẽ lại".into();
    }
    let b = app.state::<Boards>();
    let r = b.board.lock().unwrap().draw_shown(line);
    keep_moving(app);
    match r {
        Ok(r) => r,
        Err(e) => format!("lỗi: {e}"),
    }
}

// ---------------------------------------------------------------- commands

#[tauri::command]
pub fn board_info(app: AppHandle) -> Info {
    info(&app)
}

/// The board drawn at `w` x `h` pixels, as a JPEG data URL.
#[tauri::command]
pub fn board_image(app: AppHandle, w: u32, h: u32, scale: f64) -> Result<String, String> {
    let (w, h) = (w.clamp(64, 3840) as usize, h.clamp(40, 2400) as usize);
    let mut c = Canvas::new(w, h);
    let mut s = BoardSurface {
        fit: Fit::new(w, h),
        scale: scale.clamp(0.5, 4.0),
        text: |t: &str, px: f64, bold: bool| text_mask(t, px, bold),
    };
    app.state::<Boards>()
        .board
        .lock()
        .unwrap()
        .render_at(&mut c, &mut s, clock());
    let mut rgb = Vec::with_capacity(w * h * 3);
    for p in &c.px {
        rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    let jpeg = frame::jpeg(
        &Rgb {
            width: w,
            height: h,
            data: rgb,
        },
        92,
    )?;
    Ok(format!("data:image/jpeg;base64,{}", base64(&jpeg)))
}

#[cfg(windows)]
fn text_mask(t: &str, px: f64, bold: bool) -> yui_core::draw::Mask {
    yui_win::overlay::text_mask(t, px, bold)
}

#[cfg(not(windows))]
fn text_mask(_t: &str, _px: f64, _bold: bool) -> yui_core::draw::Mask {
    yui_core::draw::Mask::default()
}

/// Where the board's picture is in the window (CSS pixels); the bar turns
/// it into physical screen pixels for Yui's drawings.
#[tauri::command]
pub fn board_view(window: tauri::WebviewWindow, boards: State<Boards>, x: f64, y: f64, w: f64, h: f64) {
    let Ok(k) = window.scale_factor() else {
        return;
    };
    let v = Some((x * k, y * k, w * k, h * k));
    let new = {
        let mut cur = boards.view.lock().unwrap();
        let new = *cur != v;
        *cur = v;
        new
    };
    if new {
        tell_yui(window.app_handle(), "");
    }
}

/// A line the person drew with the mouse, in board units.
#[tauri::command]
pub fn board_user(app: AppHandle, line: String) -> Result<String, String> {
    let r = app.state::<Boards>().board.lock().unwrap().apply(&line);
    changed(&app, &format!("người dùng: {line}"));
    r
}

#[tauri::command]
pub fn board_save(app: AppHandle, name: String) -> Result<String, String> {
    let r = save(&app, &name);
    changed(&app, r.as_deref().unwrap_or("lưu lỗi"));
    r
}

#[tauri::command]
pub fn board_open(app: AppHandle, name: String) -> Result<String, String> {
    let r = load(&app, &name);
    changed(&app, r.as_deref().unwrap_or("mở lỗi"));
    r
}

#[tauri::command]
pub fn board_new(app: AppHandle) {
    from_yui(&app, "new");
}

/// The window closed: Yui must stop drawing on it.
#[tauri::command]
pub fn board_closed(app: AppHandle) {
    OPEN.store(false, Ordering::SeqCst);
    *app.state::<Boards>().view.lock().unwrap() = None;
    changed(&app, "người dùng đóng bảng vẽ");
}

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"M"), "TQ==");
    }
}
