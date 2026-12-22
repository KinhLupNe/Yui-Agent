//! Yui's settings (phase 7): a small JSON file in `%LOCALAPPDATA%\Yui`,
//! a settings window, and starting with Windows. API keys are never here:
//! they stay in the user's environment variables, and the window only
//! says how many Yui found.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

/// How the user talks with Yui.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Talk {
    /// One Live session: hears, sees and answers all the time.
    Live,
    /// Feels the same, works in turns: words to text, then a picture model
    /// with a sharp screenshot.
    Turns,
    /// Hold a key to speak.
    Hold,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// The key that opens the bar ("Ctrl+Alt+Y"); None: the defaults.
    pub hotkey: Option<String>,
    /// Listen as soon as Yui starts.
    pub voice_on_start: bool,
    /// None in a file from before there were three ways: `live` says it.
    pub talk: Option<Talk>,
    /// The old switch, kept for a Yui from before: off is holding a key.
    pub live: bool,
    /// Seconds before a drawing fades on screen (0: never).
    pub draw_fade_s: u32,
    /// Show Yui's bar and drawings in screenshots, recordings and screen
    /// sharing (they are hidden by default).
    pub show_in_capture: bool,
    /// Start Yui when Windows starts.
    pub start_with_windows: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: None,
            voice_on_start: true,
            talk: None,
            live: true,
            draw_fade_s: 20,
            show_in_capture: false,
            start_with_windows: false,
        }
    }
}

impl Settings {
    pub fn talk(&self) -> Talk {
        self.talk.unwrap_or(if self.live { Talk::Live } else { Talk::Hold })
    }
}

fn path() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Yui");
    std::fs::create_dir_all(&d).ok()?;
    Some(d.join("settings.json"))
}

pub fn load() -> Settings {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save(s: &Settings) -> Result<(), String> {
    let p = path().ok_or("không có thư mục LOCALAPPDATA")?;
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(p, text).map_err(|e| format!("không lưu được cài đặt: {e}"))
}

/// Start with Windows: the per-user Run key, nothing that needs admin.
#[cfg(windows)]
fn set_autostart(on: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new("reg");
    if on {
        cmd.args(["add", KEY, "/v", "Yui", "/t", "REG_SZ", "/f", "/d"])
            .arg(format!("\"{}\"", exe.display()));
    } else {
        cmd.args(["delete", KEY, "/v", "Yui", "/f"]);
    }
    let out = cmd.creation_flags(0x0800_0000).output().map_err(|e| e.to_string())?;
    // Deleting a value that is not there is fine.
    if out.status.success() || !on {
        Ok(())
    } else {
        Err("không ghi được mục khởi động cùng Windows".into())
    }
}

#[cfg(not(windows))]
fn set_autostart(_on: bool) -> Result<(), String> {
    Ok(())
}

/// The environment for `yui.exe`, from the settings.
pub fn child_env(s: &Settings) -> Vec<(&'static str, String)> {
    let mut v = vec![("YUI_DRAW_TTL_MS", (s.draw_fade_s as u64 * 1000).to_string())];
    if s.show_in_capture {
        v.push(("YUI_OVERLAY_IN_CAPTURE", "1".into()));
    }
    v
}

pub fn open_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let _ = tauri::WebviewWindowBuilder::new(app, "settings", tauri::WebviewUrl::App("settings.html".into()))
        .title("Yui: cài đặt")
        .inner_size(560.0, 640.0)
        .resizable(false)
        .build();
}

#[derive(Serialize)]
pub struct View {
    settings: Settings,
    /// How many Gemini keys Yui found in the environment (never the keys).
    keys: usize,
    /// The key that opened the bar this time.
    hotkey_now: Option<String>,
    version: &'static str,
    log_dir: String,
    boards_dir: String,
}

/// How many keys yui.exe will find: this process's environment, else the
/// user's registry environment (a key set after the bar started), the same
/// two places yui.exe reads. Only counted, never kept or shown.
fn key_count() -> usize {
    let mut seen: Vec<String> = Vec::new();
    for name in ["GEMINI_API_KEYS", "GEMINI_API_KEY"] {
        let Some(list) = env_var(name) else { continue };
        for k in list.split([',', ';', ' ', '\n', '\r', '\t']) {
            let k = k.trim().trim_matches('"');
            if !k.is_empty() && !seen.iter().any(|o| o == k) {
                seen.push(k.to_string());
            }
        }
    }
    seen.len()
}

fn env_var(name: &str) -> Option<String> {
    if let Ok(v) = std::env::var(name)
        && !v.trim().is_empty()
    {
        return Some(v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("reg")
            .args(["query", "HKCU\\Environment", "/v", name])
            .creation_flags(0x0800_0000)
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let line = line.trim_start();
            if let Some(rest) = line.strip_prefix(name)
                && rest.starts_with(char::is_whitespace)
            {
                let rest = rest.trim_start();
                let value = rest.split_once(char::is_whitespace).map_or("", |(_, v)| v.trim());
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

#[tauri::command]
pub fn settings_get(app: AppHandle) -> View {
    let la = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    View {
        settings: load(),
        keys: key_count(),
        hotkey_now: app.try_state::<crate::HotkeyNow>().and_then(|h| h.0.clone()),
        version: env!("CARGO_PKG_VERSION"),
        log_dir: format!(r"{la}\Yui\logs"),
        boards_dir: format!(r"{home}\Documents\Yui\Boards"),
    }
}

/// Save; what takes effect now and what after a restart of Yui.
#[tauri::command]
pub fn settings_set(app: AppHandle, settings: Settings) -> Result<String, String> {
    let old = load();
    let mut s = settings;
    s.draw_fade_s = s.draw_fade_s.min(600);
    if let Some(h) = &s.hotkey
        && h.trim().is_empty()
    {
        s.hotkey = None;
    }
    if s.hotkey
        .as_deref()
        .is_some_and(|h| h.parse::<tauri_plugin_global_shortcut::Shortcut>().is_err())
    {
        return Err("phím tắt không hợp lệ (ví dụ: Ctrl+Alt+Y)".into());
    }
    let (now, before) = (s.talk(), old.talk());
    s.talk = Some(now);
    s.live = now != Talk::Hold;
    save(&s)?;
    if s.start_with_windows != old.start_with_windows {
        set_autostart(s.start_with_windows)?;
    }
    if s.show_in_capture != old.show_in_capture {
        crate::apply_capture(&app, s.show_in_capture);
    }
    let restart_ears = s.live != (before != Talk::Hold)
        || s.draw_fade_s != old.draw_fade_s
        || s.show_in_capture != old.show_in_capture;
    if restart_ears {
        crate::restart_ears(&app);
    } else if now != before {
        // The same yui.exe goes on, with what was said so far.
        crate::tell_ears(&app, if now == Talk::Turns { "talk turns" } else { "talk live" });
    }
    let mut note = String::from("Đã lưu.");
    if s.hotkey != old.hotkey {
        note.push_str(" Phím tắt mới có hiệu lực khi mở lại Yui.");
    }
    if restart_ears {
        note.push_str(" Phần nghe đã khởi động lại với cài đặt mới.");
    } else if now != before {
        note.push_str(" Đã đổi cách nói chuyện, Yui vẫn nhớ câu chuyện đang nói.");
    }
    Ok(note)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_files_fill_in_defaults() {
        let s: Settings = serde_json::from_str(r#"{"live": false}"#).unwrap();
        assert!(!s.live);
        assert_eq!(s.talk(), Talk::Hold);
        let s: Settings = serde_json::from_str(r#"{"live": true}"#).unwrap();
        assert_eq!(s.talk(), Talk::Live);
        let s: Settings = serde_json::from_str(r#"{"live": true, "talk": "turns"}"#).unwrap();
        assert_eq!(s.talk(), Talk::Turns);
        assert_eq!(s.draw_fade_s, 20);
        assert!(s.voice_on_start);
    }

    #[test]
    fn the_child_gets_the_fade_and_capture() {
        let s = Settings {
            draw_fade_s: 5,
            show_in_capture: true,
            ..Settings::default()
        };
        let env = child_env(&s);
        assert!(env.contains(&("YUI_DRAW_TTL_MS", "5000".into())));
        assert!(env.contains(&("YUI_OVERLAY_IN_CAPTURE", "1".into())));
    }
}
