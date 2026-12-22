//! Which window Yui works on, and getting it in front (design 4.7): focus
//! first, type after. SetForegroundWindow is often refused; Yui tries it,
//! then with one empty Alt press, then attached to the foreground thread's
//! input, and checks GetForegroundWindow afterwards. Wrong window: no typing.
//! A window of a higher integrity level (admin, UAC) cannot take Yui's
//! input: that is detected and reported instead of clicking blindly.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcess, GetCurrentThreadId, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, FindWindowW, GA_ROOT, GA_ROOTOWNER, GUITHREADINFO, GetAncestor, GetClassNameW,
    GetClipCursor, GetForegroundWindow, GetGUIThreadInfo, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SMTO_ABORTIFHUNG, SW_RESTORE, SendMessageTimeoutW,
    SetForegroundWindow, ShowWindow, WM_NULL, WindowFromPoint,
};
use windows::core::{BOOL, PWSTR};

use crate::input;
use yui_core::coords::Rect;

/// A window handle that can cross threads (it is only an id).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Win(pub isize);

impl Win {
    pub fn hwnd(self) -> HWND {
        HWND(self.0 as *mut _)
    }

    pub fn from(h: HWND) -> Win {
        Win(h.0 as isize)
    }

    pub fn is_null(self) -> bool {
        self.0 == 0
    }
}

/// The top-level window in front.
pub fn foreground() -> Win {
    // SAFETY: plain reads.
    unsafe {
        let h = GetForegroundWindow();
        if h.0.is_null() {
            return Win(0);
        }
        Win::from(GetAncestor(h, GA_ROOT))
    }
}

/// The top-level window under a physical point.
pub fn window_at(x: i32, y: i32) -> Win {
    // SAFETY: plain queries.
    unsafe {
        let h = WindowFromPoint(POINT { x, y });
        let root = GetAncestor(h, GA_ROOT);
        Win(if root.is_invalid() {
            h.0 as isize
        } else {
            root.0 as isize
        })
    }
}

/// Whether the window is shown (and not minimized).
/// The window a dialog or a menu belongs to, all the way up; an ordinary
/// window is its own.
pub fn root_of(w: Win) -> Win {
    // SAFETY: a plain query on a window handle.
    let r = Win::from(unsafe { GetAncestor(w.hwnd(), GA_ROOTOWNER) });
    if r.is_null() { w } else { r }
}

pub fn visible(w: Win) -> bool {
    // SAFETY: plain queries; any value is safe to pass.
    exists(w) && unsafe { IsWindowVisible(w.hwnd()).as_bool() && !IsIconic(w.hwnd()).as_bool() }
}

/// Whether the handle still names a window.
pub fn exists(w: Win) -> bool {
    // SAFETY: a plain query; any value is safe to pass.
    !w.is_null() && unsafe { IsWindow(Some(w.hwnd())) }.as_bool()
}

pub fn title(w: Win) -> String {
    // SAFETY: reading the title into a buffer of the reported length.
    unsafe {
        let n = GetWindowTextLengthW(w.hwnd());
        if n <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(w.hwnd(), &mut buf);
        String::from_utf16_lossy(&buf[..got.max(0) as usize])
    }
}

pub fn pid_of(w: Win) -> u32 {
    let mut pid = 0u32;
    // SAFETY: plain read.
    unsafe {
        GetWindowThreadProcessId(w.hwnd(), Some(&mut pid));
    }
    pid
}

fn open_process(pid: u32) -> Option<HANDLE> {
    // SAFETY: limited query rights only.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok() }
}

/// The executable's file name (`notepad.exe`), if readable.
pub fn exe_name(pid: u32) -> Option<String> {
    let h = open_process(pid)?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: buffer and its length; handle closed below.
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.is_ok();
    // SAFETY: our handle.
    unsafe {
        let _ = CloseHandle(h);
    }
    if !ok {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    path.rsplit(['\\', '/']).next().map(|s| s.to_string())
}

fn token_elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    // SAFETY: query-only token of a process handle we hold.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let r = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut e as *mut _ as *mut _),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        let _ = CloseHandle(token);
        r.ok()?;
        Some(e.TokenIsElevated != 0)
    }
}

/// Whether Yui itself runs elevated.
pub fn self_elevated() -> bool {
    // SAFETY: the pseudo handle of this process needs no closing.
    token_elevated(unsafe { GetCurrentProcess() }).unwrap_or(false)
}

/// Refuse a window Yui's input cannot reach (design 4.7).
pub fn check_access(w: Win) -> Result<(), String> {
    if self_elevated() {
        return Ok(());
    }
    let pid = pid_of(w);
    let elevated = match open_process(pid) {
        Some(h) => {
            let e = token_elevated(h);
            // SAFETY: our handle.
            unsafe {
                let _ = CloseHandle(h);
            }
            // Unreadable token: a protected or elevated process.
            e.unwrap_or(true)
        }
        None => true,
    };
    if elevated {
        return Err(format!(
            "cửa sổ \"{}\" chạy quyền quản trị nên Yui không bấm hay gõ vào được. Nói với người dùng và nhờ họ tự làm bước này",
            title(w)
        ));
    }
    Ok(())
}

const TERMINAL_CLASSES: [&str; 3] = [
    "ConsoleWindowClass",
    "CASCADIA_HOSTING_WINDOW_CLASS",
    "PseudoConsoleWindow",
];

/// A window's class name.
/// The taskbar, the tray and its overflow flyout, and menus: never a
/// window to work on (they come to the front when the tray menu opens).
/// The main taskbar's rectangle (physical pixels), if it is showing.
pub fn taskbar_rect() -> Option<Rect> {
    // SAFETY: a class name lookup; no window is touched.
    let h = unsafe { FindWindowW(windows::core::w!("Shell_TrayWnd"), None) }.ok()?;
    let w = Win::from(h);
    if !visible(w) {
        return None;
    }
    let r = window_rect(w);
    (r.w > 0 && r.h > 0).then_some(r)
}

/// A window to look at the screen through when nothing else is open in
/// front: the taskbar (always there).
pub fn shell_window() -> Option<Win> {
    // SAFETY: a class name lookup.
    let h = unsafe { FindWindowW(windows::core::w!("Shell_TrayWnd"), None) }.ok()?;
    Some(Win::from(h))
}

pub fn is_shell_surface(w: Win) -> bool {
    [
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "NotifyIconOverflowWindow",
        "TopLevelWindowForOverflowXamlIsland",
        "Xaml_WindowedPopupClass",
        "#32768",
    ]
    .contains(&class_of(w).as_str())
}

pub fn class_of(w: Win) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: a buffer of known size.
    let n = unsafe { GetClassNameW(w.hwnd(), &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// A terminal window (where `yui` itself usually runs), or Yui's own.
pub fn is_terminal(w: Win) -> bool {
    pid_of(w) == std::process::id() || TERMINAL_CLASSES.contains(&class_of(w).as_str())
}

struct Search {
    query: String,
    found: Vec<(Win, String, String)>,
}

unsafe extern "system" fn each_window(h: HWND, data: LPARAM) -> BOOL {
    // SAFETY: data is the Search passed by `find`, alive for the call.
    let s = unsafe { &mut *(data.0 as *mut Search) };
    // SAFETY: plain reads.
    if !unsafe { IsWindowVisible(h) }.as_bool() {
        return BOOL(1);
    }
    let w = Win::from(h);
    let t = title(w);
    if t.is_empty() {
        return BOOL(1);
    }
    let exe = exe_name(pid_of(w)).unwrap_or_default();
    let q = &s.query;
    let by_exe = exe.to_lowercase().trim_end_matches(".exe") == q.trim_end_matches(".exe");
    // A terminal's title often holds the very command line that names the
    // target ("yui run demo.yui --target notepad"): match those by exe only.
    let terminal = TERMINAL_CLASSES.contains(&class_of(w).as_str());
    if by_exe || (!terminal && t.to_lowercase().contains(q)) {
        s.found.push((w, t, exe));
    }
    BOOL(1)
}

/// The top-most visible window whose title contains `query`, or whose
/// executable is `query` (`notepad`, `chrome.exe`). Case-insensitive.
pub fn find(query: &str) -> Result<Win, String> {
    let mut s = Search {
        query: query.to_lowercase(),
        found: Vec::new(),
    };
    // SAFETY: the callback only writes into `s`, alive for the call.
    unsafe {
        let _ = EnumWindows(Some(each_window), LPARAM(&mut s as *mut _ as isize));
    }
    // Skip Yui's own console window when its title matches by accident.
    let me = std::process::id();
    s.found
        .into_iter()
        .find(|(w, _, _)| pid_of(*w) != me)
        .map(|(w, _, _)| w)
        .ok_or_else(|| format!("không thấy cửa sổ nào khớp \"{query}\": mở cửa sổ đó trước (ví dụ: notepad {query}.txt), hoặc bỏ --target để dùng cửa sổ đang ở trước"))
}

fn try_foreground(w: Win) -> bool {
    // SAFETY: plain calls on a window handle.
    unsafe {
        let _ = SetForegroundWindow(w.hwnd());
    }
    std::thread::sleep(Duration::from_millis(30));
    foreground() == w
}

/// Bring `w` to the front and check it got there.
pub fn focus(w: Win) -> Result<(), String> {
    if foreground() == w {
        return Ok(());
    }
    // SAFETY: plain calls on a window handle.
    unsafe {
        if IsIconic(w.hwnd()).as_bool() {
            let _ = ShowWindow(w.hwnd(), SW_RESTORE);
        }
    }
    if try_foreground(w) {
        return Ok(());
    }
    // An empty Alt press lets this process set the foreground window.
    let _ = input::key(0x12, true);
    let _ = input::key(0x12, false);
    if try_foreground(w) {
        return Ok(());
    }
    // Attach to the foreground thread's input, then try again.
    // SAFETY: attach and detach the same pair of threads.
    unsafe {
        let fg_thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let me = GetCurrentThreadId();
        if fg_thread != 0 && fg_thread != me {
            let _ = AttachThreadInput(me, fg_thread, true);
            let _ = BringWindowToTop(w.hwnd());
            let _ = SetForegroundWindow(w.hwnd());
            let _ = AttachThreadInput(me, fg_thread, false);
        }
    }
    std::thread::sleep(Duration::from_millis(30));
    if foreground() == w {
        Ok(())
    } else {
        Err(format!(
            "không đưa được \"{}\" lên trước (đang có \"{}\" ở trên); xử lý cửa sổ ở trên trước rồi gọi lại",
            title(w),
            title(foreground())
        ))
    }
}

/// How long the window takes to answer a no-op message (milliseconds).
/// A hung window reports 500.
pub fn latency_ms(w: Win) -> u64 {
    let t = Instant::now();
    let mut result = 0usize;
    // SAFETY: WM_NULL does nothing; aborts if the window is hung.
    let r = unsafe {
        SendMessageTimeoutW(
            w.hwnd(),
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            500,
            Some(&mut result),
        )
    };
    if r.0 == 0 {
        return 500;
    }
    t.elapsed().as_millis() as u64
}

/// Some window of the foreground thread holds the mouse capture.
pub fn mouse_captured() -> bool {
    // SAFETY: plain reads.
    unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let mut gui = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(thread, &mut gui).is_ok() && !gui.hwndCapture.0.is_null()
    }
}

/// The rectangle the pointer is confined to (the whole desktop if none).
pub fn clip_rect() -> Option<Rect> {
    let mut r = RECT::default();
    // SAFETY: a plain read.
    unsafe { GetClipCursor(&mut r) }.ok()?;
    Some(Rect::from_ltrb(r.left, r.top, r.right, r.bottom))
}

/// The window's rectangle, physical pixels.
pub fn window_rect(w: Win) -> Rect {
    let mut r = RECT::default();
    // SAFETY: a plain read.
    unsafe {
        let _ = GetWindowRect(w.hwnd(), &mut r);
    }
    Rect::from_ltrb(r.left, r.top, r.right, r.bottom)
}

/// Whether a Vietnamese IME that rewrites injected keys is running.
pub fn vietnamese_ime_running() -> bool {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    // SAFETY: a process snapshot walked with a sized entry, then closed.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = false;
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            if yui_core::typing::is_vietnamese_ime(&String::from_utf16_lossy(&e.szExeFile[..n])) {
                found = true;
                break;
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}
