//! The `#N` table (design 4.2): the elements of the focused window that can
//! be acted on and are visible, at most about 150, menus, popups and dialogs
//! first. Built from a UI Automation tree read in one cached request by
//! `yui-win`; this module only decides what goes in and how it reads.

use crate::coords::{Frame, Rect};
use serde::Serialize;

/// UI Automation control type ids (UIA_*ControlTypeId). Fixed by Windows;
/// `yui-win` asserts them against the SDK at compile time.
pub mod role {
    pub const BUTTON: i32 = 50000;
    pub const CALENDAR: i32 = 50001;
    pub const CHECK_BOX: i32 = 50002;
    pub const COMBO_BOX: i32 = 50003;
    pub const EDIT: i32 = 50004;
    pub const HYPERLINK: i32 = 50005;
    pub const IMAGE: i32 = 50006;
    pub const LIST_ITEM: i32 = 50007;
    pub const LIST: i32 = 50008;
    pub const MENU: i32 = 50009;
    pub const MENU_BAR: i32 = 50010;
    pub const MENU_ITEM: i32 = 50011;
    pub const PROGRESS_BAR: i32 = 50012;
    pub const RADIO_BUTTON: i32 = 50013;
    pub const SCROLL_BAR: i32 = 50014;
    pub const SLIDER: i32 = 50015;
    pub const SPINNER: i32 = 50016;
    pub const STATUS_BAR: i32 = 50017;
    pub const TAB: i32 = 50018;
    pub const TAB_ITEM: i32 = 50019;
    pub const TEXT: i32 = 50020;
    pub const TOOL_BAR: i32 = 50021;
    pub const TOOL_TIP: i32 = 50022;
    pub const TREE: i32 = 50023;
    pub const TREE_ITEM: i32 = 50024;
    pub const CUSTOM: i32 = 50025;
    pub const GROUP: i32 = 50026;
    pub const THUMB: i32 = 50027;
    pub const DATA_GRID: i32 = 50028;
    pub const DATA_ITEM: i32 = 50029;
    pub const DOCUMENT: i32 = 50030;
    pub const SPLIT_BUTTON: i32 = 50031;
    pub const WINDOW: i32 = 50032;
    pub const PANE: i32 = 50033;
    pub const HEADER: i32 = 50034;
    pub const HEADER_ITEM: i32 = 50035;
    pub const TABLE: i32 = 50036;
    pub const TITLE_BAR: i32 = 50037;
    pub const SEPARATOR: i32 = 50038;
    pub const SEMANTIC_ZOOM: i32 = 50039;
    pub const APP_BAR: i32 = 50040;
}

/// Short role names, as the model reads them.
pub fn role_name(id: i32) -> &'static str {
    use role::*;
    match id {
        BUTTON => "button",
        CALENDAR => "calendar",
        CHECK_BOX => "checkbox",
        COMBO_BOX => "combobox",
        EDIT => "edit",
        HYPERLINK => "link",
        IMAGE => "image",
        LIST_ITEM => "listitem",
        LIST => "list",
        MENU => "menu",
        MENU_BAR => "menubar",
        MENU_ITEM => "menuitem",
        PROGRESS_BAR => "progress",
        RADIO_BUTTON => "radio",
        SCROLL_BAR => "scrollbar",
        SLIDER => "slider",
        SPINNER => "spinner",
        STATUS_BAR => "statusbar",
        TAB => "tabs",
        TAB_ITEM => "tab",
        TEXT => "text",
        TOOL_BAR => "toolbar",
        TOOL_TIP => "tooltip",
        TREE => "tree",
        TREE_ITEM => "treeitem",
        CUSTOM => "custom",
        GROUP => "group",
        THUMB => "thumb",
        DATA_GRID => "grid",
        DATA_ITEM => "cell",
        DOCUMENT => "document",
        SPLIT_BUTTON => "splitbutton",
        WINDOW => "window",
        PANE => "pane",
        HEADER => "header",
        HEADER_ITEM => "headeritem",
        TABLE => "table",
        TITLE_BAR => "titlebar",
        SEPARATOR => "separator",
        SEMANTIC_ZOOM => "zoom",
        APP_BAR => "appbar",
        _ => "unknown",
    }
}

/// Roles a person acts on directly.
pub fn actionable(id: i32) -> bool {
    use role::*;
    matches!(
        id,
        BUTTON
            | CHECK_BOX
            | COMBO_BOX
            | EDIT
            | HYPERLINK
            | LIST_ITEM
            | MENU_ITEM
            | RADIO_BUTTON
            | SLIDER
            | SPINNER
            | TAB_ITEM
            | TREE_ITEM
            | DATA_ITEM
            | DOCUMENT
            | SPLIT_BUTTON
            | HEADER_ITEM
    )
}

/// One node as read from UI Automation, in physical pixels.
#[derive(Debug, Clone, Default)]
pub struct RawNode {
    /// Index of the live element kept by `yui-win`.
    pub handle: usize,
    pub role: i32,
    pub name: String,
    pub automation_id: String,
    pub class_name: String,
    pub rect: Rect,
    pub enabled: bool,
    pub offscreen: bool,
    pub password: bool,
    pub dialog: bool,
    /// The field's value; `yui-win` never reads it for a password field,
    /// and the table drops it again under one.
    pub value: Option<String>,
    /// Row and column, for a cell of a grid (a spreadsheet, a file list).
    pub grid: Option<(i32, i32)>,
    pub children: Vec<RawNode>,
}

/// One row of the table.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Element {
    pub id: u32,
    pub role: &'static str,
    pub role_id: i32,
    pub name: String,
    pub automation_id: String,
    pub value: Option<String>,
    /// Physical pixels.
    pub rect: Rect,
    /// Nearest ancestor with a name.
    pub ancestor: Option<String>,
    /// Name of the dialog, menu or popup that contains it.
    pub dialog: Option<String>,
    pub password: bool,
    #[serde(skip)]
    pub handle: usize,
}

pub const MAX_ELEMENTS: usize = 150;
const MAX_NAME: usize = 80;
const MAX_VALUE: usize = 60;

pub fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// Whether a node opens a container that goes first: dialog, menu, popup.
fn is_popup(n: &RawNode) -> bool {
    n.dialog || n.role == role::MENU || n.class_name == "#32768" || n.class_name == "#32770"
}

struct Ctx<'a> {
    ancestor: Option<&'a str>,
    popup: Option<&'a str>,
    under_password: bool,
}

/// Build the table. `screen` limits it to what is on some monitor.
pub fn build(roots: &[RawNode], screen: Option<&dyn Fn(&Rect) -> bool>, limit: usize) -> Vec<Element> {
    let mut first = Vec::new();
    let mut rest = Vec::new();
    for root in roots {
        walk(
            root,
            &Ctx {
                ancestor: None,
                popup: None,
                under_password: false,
            },
            screen,
            &mut first,
            &mut rest,
        );
    }
    let mut all: Vec<Element> = first.into_iter().chain(rest).take(limit).collect();
    // Every row carries its nearest named ancestor, so two "Open" buttons
    // read as "Open in Row 1" and "Open in Row 2".
    for (i, e) in all.iter_mut().enumerate() {
        e.id = i as u32 + 1;
    }
    all
}

fn walk<'a>(
    n: &'a RawNode,
    ctx: &Ctx<'a>,
    screen: Option<&dyn Fn(&Rect) -> bool>,
    first: &mut Vec<Element>,
    rest: &mut Vec<Element>,
) {
    let secret = ctx.under_password || n.password;
    let popup = if is_popup(n) {
        Some(n.name.as_str()).filter(|s| !s.is_empty()).or(Some("popup"))
    } else {
        ctx.popup
    };
    if actionable(n.role) && n.enabled && !n.offscreen && !n.rect.is_empty() && screen.is_none_or(|on| on(&n.rect)) {
        let e = Element {
            id: 0,
            role: role_name(n.role),
            role_id: n.role,
            name: clip(&n.name, MAX_NAME),
            automation_id: n.automation_id.clone(),
            value: if secret {
                None
            } else {
                n.value.as_deref().map(|v| clip(v, MAX_VALUE))
            },
            rect: n.rect,
            ancestor: ctx.ancestor.map(|a| clip(a, 40)),
            dialog: popup.map(|p| clip(p, 40)),
            password: n.password,
            handle: n.handle,
        };
        if popup.is_some() { first.push(e) } else { rest.push(e) }
    }
    let name = n.name.trim();
    let child_ctx = Ctx {
        ancestor: if name.is_empty() { ctx.ancestor } else { Some(name) },
        popup,
        under_password: secret,
    };
    for c in &n.children {
        walk(c, &child_ctx, screen, first, rest);
    }
}

/// One line of the table as the model reads it, rectangle in image pixels.
pub fn format_line(e: &Element, frame: &Frame) -> String {
    let r = frame.rect_to_image(&e.rect);
    let mut s = format!("#{} {} \"{}\"", e.id, e.role, e.name);
    if e.password {
        s.push_str(" [mật khẩu]");
    } else if let Some(v) = &e.value
        && !v.is_empty()
    {
        s.push_str(&format!(" = \"{v}\""));
    }
    s.push_str(&format!(" @{},{} {}x{}", r.x, r.y, r.w, r.h));
    if let Some(a) = &e.ancestor {
        s.push_str(&format!(" in \"{a}\""));
    }
    if let Some(d) = &e.dialog {
        s.push_str(&format!(" [{d}]"));
    }
    s
}

/// What is read again just before acting on `#N`.
#[derive(Debug, Clone, PartialEq)]
pub struct Recheck {
    pub role_id: i32,
    pub name: String,
    pub rect: Rect,
    pub enabled: bool,
    pub offscreen: bool,
}

/// How far an element may have moved and still be the same target.
pub const STALE_TOLERANCE_PX: i32 = 2;

/// `stale_target` (design 4.5): role, name or position changed since the
/// table was read.
pub fn check_stale(e: &Element, now: &Recheck) -> Result<(), String> {
    if now.role_id != e.role_id {
        return Err(format!("stale_target: #{} không còn là {}", e.id, e.role));
    }
    if clip(&now.name, MAX_NAME) != e.name {
        return Err(format!(
            "stale_target: #{} đổi tên thành \"{}\"",
            e.id,
            clip(&now.name, 40)
        ));
    }
    let r = now.rect;
    let moved = (r.x - e.rect.x).abs().max((r.y - e.rect.y).abs());
    let resized = (r.w - e.rect.w).abs().max((r.h - e.rect.h).abs());
    if moved > STALE_TOLERANCE_PX || resized > STALE_TOLERANCE_PX {
        return Err(format!("stale_target: #{} đã dời chỗ", e.id));
    }
    if !now.enabled {
        return Err(format!("stale_target: #{} đang bị vô hiệu", e.id));
    }
    if now.offscreen || r.is_empty() {
        return Err(format!("stale_target: #{} không còn hiện", e.id));
    }
    Ok(())
}

/// Locating by image (design 4.1 step D): a point the model picked on the
/// screenshot is pulled onto the smallest element of the table that holds
/// it, so the click lands on the control's centre rather than its edge.
/// Large elements (a document, a pane) are not snapped to: clicking their
/// centre would land somewhere else entirely. Sizes are physical pixels;
/// `max` is the largest (w, h) that still counts as one control.
pub fn snap(elements: &[Element], x: f64, y: f64, max: (i32, i32)) -> Option<&Element> {
    elements
        .iter()
        .filter(|e| e.rect.contains(x, y) && e.rect.w <= max.0 && e.rect.h <= max.1 && !e.rect.is_empty())
        .min_by_key(|e| e.rect.w as i64 * e.rect.h as i64)
}

/// The size of a "control" for `snap` at a monitor scale.
pub fn snap_limit(scale: f64) -> (i32, i32) {
    ((360.0 * scale) as i32, (120.0 * scale) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coords::IMAGE_LONG_SIDE;

    #[test]
    fn snapping_to_the_smallest_control() {
        let el = |id: u32, rect: Rect| Element {
            id,
            role: "button",
            role_id: role::BUTTON,
            name: format!("e{id}"),
            automation_id: String::new(),
            value: None,
            rect,
            ancestor: None,
            dialog: None,
            password: false,
            handle: 0,
        };
        let els = vec![
            el(1, Rect::new(0, 0, 1000, 800)),
            el(2, Rect::new(100, 100, 300, 40)),
            el(3, Rect::new(120, 105, 30, 30)),
        ];
        let lim = snap_limit(1.0);
        assert_eq!(snap(&els, 130.0, 110.0, lim).map(|e| e.id), Some(3));
        assert_eq!(snap(&els, 300.0, 110.0, lim).map(|e| e.id), Some(2));
        assert_eq!(
            snap(&els, 600.0, 600.0, lim).map(|e| e.id),
            None,
            "only the big pane holds it"
        );
    }

    fn node(role: i32, name: &str, rect: Rect) -> RawNode {
        RawNode {
            role,
            name: name.into(),
            rect,
            enabled: true,
            ..Default::default()
        }
    }

    fn window() -> RawNode {
        let mut w = node(role::WINDOW, "Notepad", Rect::new(0, 0, 800, 600));
        let mut row1 = node(role::DATA_ITEM, "Row 1", Rect::new(0, 100, 400, 20));
        row1.children
            .push(node(role::BUTTON, "Open", Rect::new(300, 100, 40, 20)));
        let mut row2 = node(role::GROUP, "Row 2", Rect::new(0, 120, 400, 20));
        row2.children
            .push(node(role::BUTTON, "Open", Rect::new(300, 120, 40, 20)));
        let mut edit = node(role::EDIT, "Search", Rect::new(10, 10, 200, 20));
        edit.value = Some("hello".into());
        let mut pw = node(role::EDIT, "Password", Rect::new(10, 40, 200, 20));
        pw.password = true;
        pw.value = Some("secret".into());
        let mut disabled = node(role::BUTTON, "Save", Rect::new(10, 70, 50, 20));
        disabled.enabled = false;
        let mut hidden = node(role::BUTTON, "Hidden", Rect::new(10, 70, 50, 20));
        hidden.offscreen = true;
        let label = node(role::TEXT, "Just text", Rect::new(10, 90, 50, 20));
        let mut dialog = node(role::WINDOW, "Save as", Rect::new(200, 200, 300, 200));
        dialog.dialog = true;
        dialog
            .children
            .push(node(role::BUTTON, "OK", Rect::new(400, 350, 50, 20)));
        w.children = vec![edit, pw, disabled, hidden, label, row1, row2, dialog];
        w
    }

    #[test]
    fn keeps_actionable_visible_and_puts_dialogs_first() {
        let t = build(&[window()], None, MAX_ELEMENTS);
        let names: Vec<&str> = t.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["OK", "Search", "Password", "Row 1", "Open", "Open"]);
        assert_eq!(t.iter().map(|e| e.id).collect::<Vec<_>>(), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(t[0].dialog.as_deref(), Some("Save as"));
        assert_eq!(t[1].value.as_deref(), Some("hello"));
    }

    #[test]
    fn never_shows_a_password() {
        let t = build(&[window()], None, MAX_ELEMENTS);
        let pw = t.iter().find(|e| e.name == "Password").unwrap();
        assert!(pw.value.is_none() && pw.password);
        let f = Frame::native(Rect::new(0, 0, 800, 600));
        assert!(!format_line(pw, &f).contains("secret"));
        // Anything under a password field is not read either.
        let mut p = node(role::EDIT, "PIN", Rect::new(0, 0, 10, 10));
        p.password = true;
        let mut inner = node(role::EDIT, "inner", Rect::new(0, 0, 10, 10));
        inner.value = Some("1234".into());
        p.children.push(inner);
        let t = build(&[p], None, MAX_ELEMENTS);
        assert!(t.iter().all(|e| e.value.is_none()));
    }

    #[test]
    fn duplicate_names_carry_their_row() {
        let t = build(&[window()], None, MAX_ELEMENTS);
        let opens: Vec<_> = t.iter().filter(|e| e.name == "Open").collect();
        assert_eq!(opens[0].ancestor.as_deref(), Some("Row 1"));
        assert_eq!(opens[1].ancestor.as_deref(), Some("Row 2"));
        let f = Frame::native(Rect::new(0, 0, 800, 600));
        assert_eq!(
            format_line(opens[1], &f),
            "#6 button \"Open\" @300,120 40x20 in \"Row 2\""
        );
    }

    #[test]
    fn limit_and_screen_filter() {
        let mut w = node(role::WINDOW, "Big", Rect::new(0, 0, 100, 100));
        for i in 0..300 {
            w.children
                .push(node(role::BUTTON, &format!("b{i}"), Rect::new(i, 0, 1, 1)));
        }
        assert_eq!(build(&[w.clone()], None, MAX_ELEMENTS).len(), 150);
        let on = |r: &Rect| r.x < 10;
        assert_eq!(build(&[w], Some(&on), MAX_ELEMENTS).len(), 10);
    }

    #[test]
    fn table_lines_use_image_pixels() {
        let t = build(&[window()], None, MAX_ELEMENTS);
        let f = Frame::scaled(Rect::new(0, 0, 2560, 1440), IMAGE_LONG_SIDE);
        assert!(format_line(&t[1], &f).starts_with("#2 edit \"Search\" = \"hello\" @5,5 100x10"));
    }

    #[test]
    fn stale_targets_are_refused() {
        let t = build(&[window()], None, MAX_ELEMENTS);
        let e = &t[0];
        let same = Recheck {
            role_id: e.role_id,
            name: "OK".into(),
            rect: e.rect,
            enabled: true,
            offscreen: false,
        };
        assert!(check_stale(e, &same).is_ok());
        let nudged = Recheck {
            rect: Rect::new(e.rect.x + 2, e.rect.y, e.rect.w, e.rect.h),
            ..same.clone()
        };
        assert!(check_stale(e, &nudged).is_ok());
        for bad in [
            Recheck {
                role_id: role::EDIT,
                ..same.clone()
            },
            Recheck {
                name: "Cancel".into(),
                ..same.clone()
            },
            Recheck {
                rect: Rect::new(e.rect.x + 30, e.rect.y, e.rect.w, e.rect.h),
                ..same.clone()
            },
            Recheck {
                rect: Rect::new(e.rect.x, e.rect.y, e.rect.w + 9, e.rect.h),
                ..same.clone()
            },
            Recheck {
                enabled: false,
                ..same.clone()
            },
            Recheck {
                offscreen: true,
                ..same.clone()
            },
        ] {
            assert!(check_stale(e, &bad).unwrap_err().starts_with("stale_target"));
        }
    }

    #[test]
    fn clip_marks_cuts() {
        assert_eq!(clip("  abc ", 5), "abc");
        assert_eq!(clip("abcdefgh", 5), "abcd…");
        assert_eq!(clip("Tiếng Việt có dấu", 6), "Tiếng…");
    }
}
