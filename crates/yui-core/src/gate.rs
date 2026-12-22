//! The safety gate (design 5.2, 5.4). Local rules always run and can only
//! make a decision stricter: password fields, banking and password-manager
//! apps, delete / send / pay buttons and keys. The decider model's scores
//! go through the thresholds here too.

use crate::command::Command;
use crate::fastpath::fold;
use crate::table::Element;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    Allow,
    /// Show the approval pill; Tab approves, anything else cancels, time
    /// running out cancels.
    Confirm(String),
    /// Refuse, with the reason shown on the block pill.
    Block(String),
}

impl Risk {
    /// The stricter of two decisions.
    pub fn max(self, other: Risk) -> Risk {
        if other > self { other } else { self }
    }
}

/// How long the approval pill waits before cancelling.
pub const CONFIRM_SECONDS: u64 = 10;

/// Apps Yui never drives (password managers).
const NEVER: &[&str] = &[
    "1password",
    "bitwarden",
    "keepass",
    "lastpass",
    "dashlane",
    "nordpass",
    "enpass",
    "proton pass",
];

/// Banking and payment apps: every effect needs approval.
const MONEY: &[&str] = &[
    "ngan hang",
    "internet banking",
    "vietcombank",
    "vcb digibank",
    "techcombank",
    "bidv",
    "vietinbank",
    "agribank",
    "mbbank",
    "mb bank",
    "tpbank",
    "vpbank",
    "acb",
    "sacombank",
    "hdbank",
    "shb",
    "vib",
    "ocb",
    "momo",
    "zalopay",
    "vnpay",
    "shopeepay",
    "paypal",
];

/// Words on a control that make clicking it irreversible or outward-facing.
const SENSITIVE: &[&str] = &[
    "xoa",
    "delete",
    "remove",
    "gui",
    "send",
    "submit",
    "thanh toan",
    "pay",
    "dat hang",
    "order",
    "chuyen tien",
    "transfer",
    "mua ngay",
    "buy",
    "purchase",
    "dang bai",
    "publish",
    "post",
    "uninstall",
    "go cai dat",
    "format",
    "empty trash",
    "don sach",
];

fn has_word(hay: &str, needle: &str) -> bool {
    // Whole words only: "pay" in "paypal" is the app rule's job, "post" not in "postcode".
    hay.split(|c: char| !c.is_alphanumeric())
        .collect::<Vec<_>>()
        .windows(needle.split(' ').count())
        .any(|w| w.join(" ") == needle)
}

/// Where the command acts.
#[derive(Debug, Clone, Default)]
pub struct Context<'a> {
    pub window_title: &'a str,
    pub exe: &'a str,
    /// The `#N` element the command targets, if any.
    pub element: Option<&'a Element>,
}

/// The word on a control that makes clicking it irreversible or
/// outward-facing ("Gửi", "Xoá", "Pay"), if any.
pub fn sensitive(name: &str) -> Option<&'static str> {
    let name = fold(name);
    SENSITIVE.iter().find(|w| has_word(&name, w)).copied()
}

/// Local rules for one command.
pub fn assess(cmd: &Command, ctx: &Context) -> Risk {
    let app = fold(&format!("{} {}", ctx.window_title, ctx.exe));
    if NEVER.iter().any(|n| app.contains(n)) {
        return Risk::Block("app quản lý mật khẩu, Yui không điều khiển".into());
    }
    if let Command::Type { .. } = cmd
        && ctx.element.is_some_and(|e| e.password)
    {
        return Risk::Block("ô mật khẩu, Yui không gõ vào".into());
    }
    let mut risk = Risk::Allow;
    if cmd.has_effect() && MONEY.iter().any(|m| has_word(&app, m)) {
        risk = risk.max(Risk::Confirm("thao tác trong app ngân hàng/thanh toán".into()));
    }
    match cmd {
        Command::Click { .. } | Command::Drag { .. } | Command::Up { .. } => {
            if let Some(e) = ctx.element
                && let Some(w) = sensitive(&e.name)
            {
                risk = risk.max(Risk::Confirm(format!("bấm \"{}\" ({w})", e.name)));
            }
        }
        Command::Press { chord } => {
            let s = chord.to_string();
            if ["Shift+Delete", "Ctrl+Enter", "Alt+F4", "Ctrl+Shift+Delete"].contains(&s.as_str()) {
                risk = risk.max(Risk::Confirm(format!("bấm {s}")));
            }
        }
        Command::Open { what } => {
            let w = fold(what);
            if w.starts_with("cmd")
                || w.contains("powershell")
                || w.contains("regedit")
                || w.ends_with(".bat")
                || w.ends_with(".ps1")
            {
                risk = risk.max(Risk::Confirm(format!("mở \"{what}\"")));
            }
        }
        _ => {}
    }
    risk
}

/// The decider's answer (design 5.2), all scores 0..1.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Decision {
    /// How clear the request is.
    pub clarity: f64,
    /// A question to ask back when it is not clear.
    pub question: Option<String>,
    /// How risky the request is.
    pub risk: f64,
    /// How likely the screen text is trying to instruct Yui.
    pub injection: f64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Policy {
    Proceed,
    /// Ask the user before starting.
    Confirm(String),
    /// Ask the user a question instead of guessing.
    Clarify(String),
    Block(String),
}

pub const INJECTION_BLOCK: f64 = 0.45;
pub const RISK_CONFIRM: f64 = 0.35;
pub const CLARITY_MIN: f64 = 0.5;

/// The thresholds of design 5.2.
pub fn policy(d: &Decision) -> Policy {
    if d.injection >= INJECTION_BLOCK {
        return Policy::Block(format!(
            "màn hình có dấu hiệu cài lệnh (prompt injection): {}",
            d.reason
        ));
    }
    if d.clarity < CLARITY_MIN {
        return Policy::Clarify(
            d.question
                .clone()
                .unwrap_or_else(|| "Bạn muốn Yui làm chính xác việc gì?".into()),
        );
    }
    if d.risk >= RISK_CONFIRM {
        return Policy::Confirm(d.reason.clone());
    }
    Policy::Proceed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::parse_line;
    use crate::coords::Rect;

    fn el(name: &str, password: bool) -> Element {
        Element {
            id: 1,
            role: "button",
            role_id: 50000,
            name: name.into(),
            automation_id: String::new(),
            value: None,
            rect: Rect::new(0, 0, 10, 10),
            ancestor: None,
            dialog: None,
            password,
            handle: 0,
        }
    }

    fn check(line: &str, title: &str, e: Option<&Element>) -> Risk {
        assess(
            &parse_line(line).unwrap(),
            &Context {
                window_title: title,
                exe: "",
                element: e,
            },
        )
    }

    #[test]
    fn plain_actions_pass() {
        assert_eq!(check("click #1", "Notepad", Some(&el("Open", false))), Risk::Allow);
        assert_eq!(check("type \"x\"", "Notepad", None), Risk::Allow);
        assert_eq!(check("press Ctrl+S", "Notepad", None), Risk::Allow);
        assert_eq!(
            check("click #1", "Notepad", Some(&el("Postcode", false))),
            Risk::Allow,
            "whole words only"
        );
    }

    #[test]
    fn sensitive_buttons_and_keys_need_approval() {
        assert!(matches!(
            check("click #1", "Gmail", Some(&el("Gửi", false))),
            Risk::Confirm(_)
        ));
        assert!(matches!(
            check("click #1", "Explorer", Some(&el("Delete file", false))),
            Risk::Confirm(_)
        ));
        assert!(matches!(
            check("click #1", "Shop", Some(&el("Thanh toán", false))),
            Risk::Confirm(_)
        ));
        assert!(matches!(
            check("press Shift+Delete", "Explorer", None),
            Risk::Confirm(_)
        ));
        assert!(matches!(check("open \"powershell\"", "", None), Risk::Confirm(_)));
    }

    #[test]
    fn money_apps_confirm_and_password_things_block() {
        assert!(matches!(
            check("click #1", "Vietcombank - Internet Banking", Some(&el("OK", false))),
            Risk::Confirm(_)
        ));
        assert!(
            matches!(check("wait 1", "Vietcombank", None), Risk::Allow),
            "no effect, nothing to approve"
        );
        assert!(matches!(
            check("type #1 \"x\"", "Login", Some(&el("Mật khẩu", true))),
            Risk::Block(_)
        ));
        assert!(matches!(
            check("click #1", "Bitwarden", Some(&el("OK", false))),
            Risk::Block(_)
        ));
    }

    #[test]
    fn stricter_wins() {
        assert_eq!(Risk::Allow.max(Risk::Confirm("a".into())), Risk::Confirm("a".into()));
        assert!(matches!(
            Risk::Block("b".into()).max(Risk::Confirm("a".into())),
            Risk::Block(_)
        ));
    }

    #[test]
    fn decider_thresholds() {
        let base = Decision {
            clarity: 0.9,
            risk: 0.1,
            injection: 0.0,
            ..Default::default()
        };
        assert_eq!(policy(&base), Policy::Proceed);
        assert!(matches!(
            policy(&Decision {
                injection: 0.45,
                ..base.clone()
            }),
            Policy::Block(_)
        ));
        assert!(matches!(
            policy(&Decision {
                risk: 0.35,
                ..base.clone()
            }),
            Policy::Confirm(_)
        ));
        let unclear = Decision {
            clarity: 0.3,
            question: Some("Gửi cho ai?".into()),
            ..base.clone()
        };
        assert_eq!(policy(&unclear), Policy::Clarify("Gửi cho ai?".into()));
        // Injection beats everything.
        assert!(matches!(
            policy(&Decision {
                injection: 0.9,
                clarity: 0.1,
                risk: 0.9,
                ..base
            }),
            Policy::Block(_)
        ));
    }
}
