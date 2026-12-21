//! `open "..."`: ShellExecute on a URL, a path, a Start menu shortcut or a
//! command name (`yui_core::apps::resolve` decides which), then wait for a
//! new window to come to the front.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

use crate::focus::{self, Win};
use yui_core::apps::{self, Launch};

fn walk(dir: &Path, depth: usize, out: &mut Vec<(String, String)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 4 {
                walk(&p, depth + 1, out);
            }
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
            && let Some(stem) = p.file_stem()
        {
            out.push((stem.to_string_lossy().into_owned(), p.to_string_lossy().into_owned()));
        }
    }
}

/// Start menu shortcuts of this user and of all users.
pub fn shortcuts() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for var in ["APPDATA", "ProgramData"] {
        if let Ok(base) = std::env::var(var) {
            let dir = PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs");
            walk(&dir, 0, &mut out);
        }
    }
    out
}

fn expand(s: &str) -> String {
    // %VAR% in paths.
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        let Some(b) = rest[a + 1..].find('%') else { break };
        out.push_str(&rest[..a]);
        let name = &rest[a + 1..a + 1 + b];
        out.push_str(&std::env::var(name).unwrap_or_else(|_| format!("%{name}%")));
        rest = &rest[a + 2 + b..];
    }
    out.push_str(rest);
    out
}

fn shell_open(target: &str) -> Result<(), String> {
    let t = HSTRING::from(target);
    // SAFETY: plain strings; no window owner.
    let h = unsafe { ShellExecuteW(None, w!("open"), &t, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    if h.0 as isize <= 32 {
        return Err(format!("Windows không mở được \"{target}\" (mã {})", h.0 as isize));
    }
    Ok(())
}

/// Open `what`; returns what was launched and the window that came to the
/// front (None if nothing new showed up within a few seconds).
pub fn open(what: &str) -> Result<(String, Option<Win>), String> {
    let before = focus::foreground();
    let launch = apps::resolve(what, &shortcuts());
    let (target, label) = match &launch {
        Launch::Url(u) => (u.clone(), format!("mở web {u}")),
        Launch::Path(p) => {
            let p = expand(p);
            if !Path::new(&p).exists() {
                return Err(format!("không có đường dẫn {p}"));
            }
            (p.clone(), format!("mở {p}"))
        }
        Launch::Shortcut(s) => (s.clone(), format!("mở shortcut {s}")),
        Launch::Command(c) => (c.clone(), format!("chạy {c}")),
    };
    shell_open(&target).map_err(|e| {
        if matches!(launch, Launch::Command(_)) {
            format!("không tìm thấy app \"{what}\" trong Start menu, và {e}")
        } else {
            e
        }
    })?;
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(100));
        let fg = focus::foreground();
        if !fg.is_null() && fg != before && !focus::is_terminal(fg) {
            // Let the window finish drawing before it is read.
            std::thread::sleep(Duration::from_millis(400));
            return Ok((label, Some(focus::foreground())));
        }
    }
    Ok((label, None))
}
