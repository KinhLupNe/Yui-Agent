//! A dialog in the way: what it says and which buttons it has, told to the
//! model instead of "Windows refused". Pure: `yui-win` reads the window.

use crate::aim::{self, Node};
use crate::fastpath::fold;
use crate::table::role;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dialog {
    pub title: String,
    pub text: String,
    pub buttons: Vec<String>,
    /// Only a message with buttons, nothing to fill in: it blocks the work
    /// until it is answered. A Save dialog is not one.
    pub alert: bool,
}

pub fn read(title: &str, nodes: &[Node]) -> Dialog {
    use role::*;
    let has = |r: &[i32]| nodes.iter().any(|n| r.contains(&n.role));
    let mut text: Vec<&str> = Vec::new();
    for n in nodes.iter().filter(|n| n.role == TEXT) {
        if !text.contains(&n.name.as_str()) && n.name != title {
            text.push(&n.name);
        }
    }
    let chrome = [
        "close", "dong", "minimize", "maximize", "thu nho", "phong to", "help", "tro giup",
    ];
    let all: Vec<&Node> = nodes.iter().filter(|n| n.role == BUTTON).collect();
    let real = |n: &&&Node| !chrome.contains(&fold(&n.name).as_str());
    let mut buttons: Vec<String> = all.iter().filter(real).map(|n| n.name.clone()).collect();
    if buttons.is_empty() {
        // Its only button is called Close.
        buttons = all.iter().map(|n| n.name.clone()).collect();
    }
    buttons.dedup();
    let alert = !buttons.is_empty()
        && buttons.len() <= 5
        && !has(&[EDIT, COMBO_BOX, LIST, TREE, DATA_GRID, TABLE, TAB, DOCUMENT, SLIDER]);
    Dialog {
        title: title.to_string(),
        text: text.join(" ").chars().take(400).collect(),
        buttons,
        alert,
    }
}

impl Dialog {
    /// For the model: what is open and how to go on.
    pub fn note(&self) -> String {
        let mut s = format!("Hộp thoại đang mở: \"{}\"", self.title);
        if !self.text.is_empty() {
            s.push_str(&format!(", nội dung: \"{}\"", self.text));
        }
        if !self.buttons.is_empty() {
            s.push_str(&format!(
                ". Nút: {}",
                self.buttons
                    .iter()
                    .map(|b| format!("\"{b}\""))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if self.alert
            && let Some(b) = self.buttons.first()
        {
            s.push_str(&format!(
                ". Nó chặn cửa sổ bên dưới: đọc nội dung rồi chọn một nút trước, ví dụ click @\"nút {b}\""
            ));
        }
        s
    }
}

fn has_word(expect: &str, words: &[&str]) -> bool {
    let e = format!(" {} ", aim::plain(expect));
    words.iter().any(|w| e.contains(&format!(" {w} ")))
}

/// The expectation is about a dialog or a message.
pub fn about_dialog(expect: &str) -> bool {
    has_word(
        expect,
        &["hop thoai", "thong bao", "canh bao", "dialog", "popup", "message"],
    )
}

/// ... and says it is no longer there.
pub fn wants_gone(expect: &str) -> bool {
    about_dialog(expect)
        && has_word(
            expect,
            &[
                "dong",
                "bien mat",
                "mat",
                "tat",
                "khong con",
                "het",
                "closed",
                "gone",
                "disappeared",
            ],
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coords::Rect;

    fn n(role: i32, name: &str) -> Node {
        Node {
            role,
            name: name.into(),
            rect: Rect {
                x: 0,
                y: 0,
                w: 60,
                h: 20,
            },
            enabled: true,
            grid: None,
        }
    }

    #[test]
    fn a_message_is_told_with_its_buttons() {
        let d = read(
            "Bảng tính",
            &[
                n(role::BUTTON, "Close"),
                n(role::TEXT, "Không dán được."),
                n(role::TEXT, "Không dán được."),
                n(role::BUTTON, "OK"),
                n(role::BUTTON, "Help"),
            ],
        );
        assert!(d.alert);
        assert_eq!(d.buttons, ["OK"]);
        assert_eq!(d.text, "Không dán được.");
        assert!(d.note().contains("click @\"nút OK\""), "{}", d.note());
        // Something to fill in is work, not an obstacle.
        assert!(!read("Lưu thành", &[n(role::EDIT, "Tên tệp"), n(role::BUTTON, "Lưu")]).alert);
        assert_eq!(read("Tin", &[n(role::BUTTON, "Close")]).buttons, ["Close"]);
    }

    #[test]
    fn what_an_expectation_says_of_dialogs() {
        assert!(wants_gone("Hộp thoại lỗi đã biến mất"));
        assert!(wants_gone("Hộp thoại lỗi đã đóng"));
        assert!(!wants_gone("Hộp thoại Lưu thành đang mở"));
        assert!(about_dialog("Hộp thoại Lưu thành đang mở"));
        assert!(!about_dialog("Ô A1 có chữ Sản phẩm"));
    }
}
