//! SendInput, tagged. Every record Yui sends carries [`YUI_TAG`] in
//! `dwExtraInfo`, so the hooks tell Yui's input from the user's (the
//! LLMHF_INJECTED flag alone is not enough: IMEs and remote desktop inject
//! too). Everything held down is tracked in `state::held` and let go by the
//! single [`cleanup`].

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_MOVE_NOCOALESCE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEEVENTF_WHEEL, MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};

use crate::state;
use yui_core::command::Button;
use yui_core::coords::Desktop;
use yui_core::held::Release;
use yui_core::keys::{MODIFIER_VKS, is_extended};

/// `dwExtraInfo` of every record Yui sends ("YUIA").
pub const YUI_TAG: usize = 0x5955_4941;
const WHEEL_DELTA: i32 = 120;
const VK_ESCAPE: u16 = 0x1B;

fn mouse(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: YUI_TAG,
            },
        },
    }
}

fn key_record(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: YUI_TAG,
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> Result<(), String> {
    // SAFETY: fully initialized INPUT records.
    let n = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) } as usize;
    if n < inputs.len() {
        return Err("Windows không nhận phím chuột của Yui: cửa sổ này chạy quyền quản trị, hoặc màn hình đang khoá hay hỏi UAC. Nhờ người dùng tự làm bước này".into());
    }
    Ok(())
}

/// Move the real pointer to a physical pixel (absolute, virtual desktop).
pub fn move_to(desk: &Desktop, x: i32, y: i32) -> Result<(), String> {
    let (nx, ny) = desk.to_absolute(x, y);
    send(&[mouse(
        nx,
        ny,
        0,
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | MOUSEEVENTF_MOVE_NOCOALESCE,
    )])?;
    state::held().moved_to((x, y));
    Ok(())
}

fn button_flags(b: Button) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
    match b {
        Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    }
}

/// Press or release a mouse button where the pointer is.
pub fn button(b: Button, down: bool, at: (i32, i32)) -> Result<(), String> {
    let (dn, up) = button_flags(b);
    // Record first: if the send half-fails, cleanup still lets go.
    if down {
        state::held().button_down(b, at);
    }
    let r = send(&[mouse(0, 0, 0, if down { dn } else { up })]);
    if !down {
        state::held().button_up(b);
    }
    let pressed = !state::held().buttons().is_empty();
    state::pointer().pressed = pressed;
    r
}

fn scan_of(vk: u16) -> u16 {
    // SAFETY: a pure mapping call.
    unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 }
}

/// Press or release one virtual key.
pub fn key(vk: u16, down: bool) -> Result<(), String> {
    let mut flags = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
    if is_extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if down {
        state::held().key_down(vk);
    }
    let r = send(&[key_record(vk, scan_of(vk), flags)]);
    if !down {
        state::held().key_up(vk);
    }
    r
}

/// One character as KEYEVENTF_UNICODE records, in one call (a surrogate
/// pair stays together).
pub fn unicode(units: &[u16]) -> Result<(), String> {
    let mut recs = Vec::with_capacity(units.len() * 2);
    for &u in units {
        recs.push(key_record(0, u, KEYEVENTF_UNICODE));
    }
    for &u in units {
        recs.push(key_record(0, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
    }
    send(&recs)
}

/// One wheel notch; positive scrolls up (away from the user).
pub fn wheel_notch(up: bool) -> Result<(), String> {
    send(&[mouse(
        0,
        0,
        if up { WHEEL_DELTA } else { -WHEEL_DELTA },
        MOUSEEVENTF_WHEEL,
    )])
}

/// Refuse to send keys while the user physically holds Shift, Ctrl, Alt or
/// Win: Yui's keys would combine with theirs into another shortcut.
pub fn modifier_guard() -> Result<(), String> {
    let ours: Vec<u16> = state::held().keys().to_vec();
    for vk in MODIFIER_VKS {
        // SAFETY: GetAsyncKeyState only reads key state.
        if !ours.contains(&vk) && unsafe { GetAsyncKeyState(vk as i32) } < 0 {
            return Err(
                "người dùng đang giữ Shift, Ctrl, Alt hoặc Win nên Yui chưa bấm gì; nhờ họ thả ra rồi gọi lại".into(),
            );
        }
    }
    Ok(())
}

/// Yui is holding the left button (a drag is under way).
pub fn left_held() -> bool {
    state::held().buttons().contains(&Button::Left)
}

/// THE clean-up (design 5.5): let go of every key and button Yui holds.
/// Called on every error, interruption, timeout, Ctrl+C and panic. Safe to
/// call any number of times from any thread. `interrupted` is true when the
/// user took over: a drag in progress is cancelled with Esc first.
/// Returns what was released, for the log.
pub fn cleanup(interrupted: bool) -> Vec<String> {
    let plan = {
        let h = state::held();
        h.release_plan(interrupted)
    };
    let mut done = Vec::new();
    for r in plan {
        let res = match r {
            Release::CancelDrag => {
                let _ = send(&[key_record(VK_ESCAPE, scan_of(VK_ESCAPE), KEYBD_EVENT_FLAGS(0))]);
                send(&[key_record(VK_ESCAPE, scan_of(VK_ESCAPE), KEYEVENTF_KEYUP)])
            }
            Release::Button(b) => send(&[mouse(0, 0, 0, button_flags(b).1)]),
            Release::Key(vk) => {
                let mut f = KEYEVENTF_KEYUP;
                if is_extended(vk) {
                    f |= KEYEVENTF_EXTENDEDKEY;
                }
                send(&[key_record(vk, scan_of(vk), f)])
            }
        };
        done.push(match (r, res) {
            (r, Ok(())) => format!("{r:?}"),
            (r, Err(e)) => format!("{r:?} lỗi: {e}"),
        });
    }
    state::held().clear();
    let mut p = state::pointer();
    p.pressed = false;
    p.flight = None;
    done
}
