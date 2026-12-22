//! The `#N` table from UI Automation (design 4.2): one
//! `ElementFromHandleBuildCache` per window with a cache request for Name,
//! ControlType, AutomationId, ClassName, BoundingRectangle, IsEnabled,
//! IsOffscreen, IsPassword and IsDialog over the control view subtree (the
//! way Freefall's Windows client reads, MIT). Values are read afterwards for
//! edit-like controls only, never for a password field or anything under
//! one. Popup menus and owned dialogs of the same app are read first.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationElement, IUIAutomationExpandCollapsePattern,
    IUIAutomationSelectionItemPattern, IUIAutomationTextPattern, IUIAutomationTextRange, IUIAutomationTogglePattern,
    IUIAutomationValuePattern, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Line,
    TextUnit_Paragraph, TreeScope_Element, TreeScope_Subtree, UIA_AppBarControlTypeId, UIA_AutomationIdPropertyId,
    UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId, UIA_ClassNamePropertyId, UIA_ComboBoxControlTypeId,
    UIA_ControlTypePropertyId, UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_ExpandCollapsePatternId,
    UIA_GridItemColumnPropertyId, UIA_GridItemRowPropertyId, UIA_HyperlinkControlTypeId, UIA_IsDialogPropertyId,
    UIA_IsEnabledPropertyId, UIA_IsGridItemPatternAvailablePropertyId, UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId, UIA_MenuControlTypeId, UIA_MenuItemControlTypeId, UIA_NamePropertyId, UIA_PROPERTY_ID,
    UIA_SelectionItemPatternId, UIA_TabItemControlTypeId, UIA_TextPatternId, UIA_TogglePatternId, UIA_ValuePatternId,
    UIA_WindowControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GW_OWNER, GetWindow, IsWindowVisible};
use windows::core::{BOOL, BSTR};

use crate::focus::{self, Win, class_of};
use yui_core::aim;
use yui_core::coords::{Desktop, Rect};
use yui_core::table::{self, Element, MAX_ELEMENTS, RawNode, Recheck, role};
use yui_core::verify::{Fingerprint, Fnv, hash_str};

// The pure crate's ids are the SDK's: checked when this compiles.
const _: () = {
    assert!(UIA_ButtonControlTypeId.0 == role::BUTTON);
    assert!(UIA_ComboBoxControlTypeId.0 == role::COMBO_BOX);
    assert!(UIA_EditControlTypeId.0 == role::EDIT);
    assert!(UIA_HyperlinkControlTypeId.0 == role::HYPERLINK);
    assert!(UIA_MenuControlTypeId.0 == role::MENU);
    assert!(UIA_MenuItemControlTypeId.0 == role::MENU_ITEM);
    assert!(UIA_TabItemControlTypeId.0 == role::TAB_ITEM);
    assert!(UIA_DocumentControlTypeId.0 == role::DOCUMENT);
    assert!(UIA_WindowControlTypeId.0 == role::WINDOW);
    assert!(UIA_AppBarControlTypeId.0 == role::APP_BAR);
};

const MAX_NODES: usize = 3000;
const MAX_DEPTH: usize = 40;

fn err(what: &'static str) -> impl Fn(windows::core::Error) -> String {
    move |e| format!("uia: {what}: {e}")
}

/// COM for this thread (multithreaded apartment). Call once on the thread
/// that uses [`Uia`].
pub fn init_com() -> Result<(), String> {
    // SAFETY: initializes COM for the calling thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if hr.is_err() {
        return Err(format!("COM: {}", windows::core::Error::from(hr)));
    }
    Ok(())
}

pub struct Uia {
    uia: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    /// The same properties of one element, without what is under it.
    point: IUIAutomationCacheRequest,
    /// Live elements of the last read, by `RawNode::handle`.
    store: Vec<IUIAutomationElement>,
}

fn has_value_role(r: i32) -> bool {
    matches!(
        r,
        role::EDIT | role::COMBO_BOX | role::SPINNER | role::SLIDER | role::DATA_ITEM
    )
}

impl Uia {
    pub fn new() -> Result<Uia, String> {
        // SAFETY: COM is initialized on this thread (init_com).
        unsafe {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(err("CUIAutomation"))?;
            let cache = uia.CreateCacheRequest().map_err(err("cache request"))?;
            for id in [
                UIA_NamePropertyId,
                UIA_ControlTypePropertyId,
                UIA_AutomationIdPropertyId,
                UIA_ClassNamePropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_IsEnabledPropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_IsPasswordPropertyId,
            ] {
                cache.AddProperty(id).map_err(err("cache property"))?;
            }
            // Older systems refuse IsDialog; menus and #32770 still tell.
            let _ = cache.AddProperty(UIA_IsDialogPropertyId);
            for id in [
                UIA_IsGridItemPatternAvailablePropertyId,
                UIA_GridItemRowPropertyId,
                UIA_GridItemColumnPropertyId,
            ] {
                let _ = cache.AddProperty(id);
            }
            let point = cache.Clone().map_err(err("cache request"))?;
            point.SetTreeScope(TreeScope_Element).map_err(err("tree scope"))?;
            cache.SetTreeScope(TreeScope_Subtree).map_err(err("tree scope"))?;
            cache
                .SetTreeFilter(&uia.ControlViewCondition().map_err(err("control view"))?)
                .map_err(err("tree filter"))?;
            Ok(Uia {
                uia,
                cache,
                point,
                store: Vec::new(),
            })
        }
    }

    fn cached_bool(e: &IUIAutomationElement, id: UIA_PROPERTY_ID) -> bool {
        // SAFETY: a cached read on an element of this client.
        unsafe { e.GetCachedPropertyValue(id) }
            .ok()
            .and_then(|v| bool::try_from(&v).ok())
            .unwrap_or(false)
    }

    fn grid_of(e: &IUIAutomationElement) -> Option<(i32, i32)> {
        let n = |id| {
            // SAFETY: a cached read on an element of this client.
            let v = unsafe { e.GetCachedPropertyValue(id) }.ok()?;
            i32::try_from(&v).ok()
        };
        if !Self::cached_bool(e, UIA_IsGridItemPatternAvailablePropertyId) {
            return None;
        }
        Some((n(UIA_GridItemRowPropertyId)?, n(UIA_GridItemColumnPropertyId)?))
    }

    /// What is at a point of the desktop, from the innermost thing out to
    /// its window. Quick: only the way up is read, not the whole window.
    pub fn at(&self, x: i32, y: i32) -> Vec<aim::Node> {
        let mut out = Vec::new();
        // SAFETY: reads on live elements; every failure ends the walk.
        unsafe {
            let Ok(walker) = self.uia.ControlViewWalker() else {
                return out;
            };
            let mut e = self.uia.ElementFromPointBuildCache(POINT { x, y }, &self.point).ok();
            for _ in 0..12 {
                let Some(now) = e else { break };
                let role = now.CachedControlType().map(|c| c.0).unwrap_or(0);
                let r = now.CachedBoundingRectangle().unwrap_or_default();
                out.push(aim::Node {
                    role,
                    name: now
                        .CachedName()
                        .map(|s| s.to_string().trim().to_string())
                        .unwrap_or_default(),
                    rect: Rect::from_ltrb(r.left, r.top, r.right, r.bottom),
                    enabled: now.CachedIsEnabled().map(|b| b.as_bool()).unwrap_or(false),
                    grid: Self::grid_of(&now),
                });
                if role == role::WINDOW {
                    break;
                }
                e = walker.GetParentElementBuildCache(&now, &self.point).ok();
            }
        }
        out
    }

    /// The thing at a point as it is now: the innermost one a person would
    /// name, with what it holds and whether it is chosen, on, or focused.
    pub fn read_at(&self, x: i32, y: i32) -> Option<Reading> {
        // SAFETY: reads on live elements; every failure is "not known".
        unsafe {
            let walker = self.uia.ControlViewWalker().ok()?;
            let mut e = self.uia.ElementFromPointBuildCache(POINT { x, y }, &self.point).ok()?;
            for _ in 0..8 {
                let role = e.CachedControlType().map(|c| c.0).unwrap_or(0);
                let grid = Self::grid_of(&e);
                if grid.is_some() || table::actionable(role) || role == role::DOCUMENT {
                    let secret = e.CachedIsPassword().map(|b| b.as_bool()).unwrap_or(true);
                    let r = e.CachedBoundingRectangle().unwrap_or_default();
                    return Some(Reading {
                        role,
                        name: e
                            .CachedName()
                            .map(|s| s.to_string().trim().to_string())
                            .unwrap_or_default(),
                        cell: grid.is_some(),
                        rect: Rect::from_ltrb(r.left, r.top, r.right, r.bottom),
                        value: if secret { None } else { Self::value_of(&e) },
                        selected: e
                            .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
                            .and_then(|p| p.CurrentIsSelected())
                            .ok()
                            .map(|b| b.as_bool()),
                        on: e
                            .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                            .and_then(|p| p.CurrentToggleState())
                            .ok()
                            .map(|t| t.0 == 1),
                        open: e
                            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
                            .and_then(|p| p.CurrentExpandCollapseState())
                            .ok()
                            .filter(|s| s.0 < 3)
                            .map(|s| s.0 == 1),
                        focused: e.CurrentHasKeyboardFocus().map(|b| b.as_bool()).unwrap_or(false),
                    });
                }
                e = walker.GetParentElementBuildCache(&e, &self.point).ok()?;
            }
        }
        None
    }

    /// What has the keyboard now.
    pub fn focused(&self) -> Option<aim::Node> {
        // SAFETY: reads on the focused element.
        unsafe {
            let e = self.uia.GetFocusedElementBuildCache(&self.point).ok()?;
            let r = e.CachedBoundingRectangle().unwrap_or_default();
            Some(aim::Node {
                role: e.CachedControlType().map(|c| c.0).unwrap_or(0),
                name: e
                    .CachedName()
                    .map(|s| s.to_string().trim().to_string())
                    .unwrap_or_default(),
                rect: Rect::from_ltrb(r.left, r.top, r.right, r.bottom),
                enabled: true,
                grid: Self::grid_of(&e),
            })
        }
    }

    fn value_of(e: &IUIAutomationElement) -> Option<String> {
        // SAFETY: ValuePattern read on a live element (never a password one).
        unsafe {
            let p = e
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok()?;
            p.CurrentValue().ok().map(|v| v.to_string())
        }
    }

    fn node(&mut self, e: &IUIAutomationElement, under_password: bool, depth: usize) -> RawNode {
        // SAFETY: cached reads on an element of this client.
        unsafe {
            let role_id = e.CachedControlType().map(|c| c.0).unwrap_or(0);
            let password = e.CachedIsPassword().map(|b| b.as_bool()).unwrap_or(true);
            let r = e.CachedBoundingRectangle().unwrap_or_default();
            let mut n = RawNode {
                handle: self.store.len(),
                role: role_id,
                name: e.CachedName().map(|s| s.to_string()).unwrap_or_default(),
                automation_id: e.CachedAutomationId().map(|s| s.to_string()).unwrap_or_default(),
                class_name: e.CachedClassName().map(|s| s.to_string()).unwrap_or_default(),
                rect: Rect::from_ltrb(r.left, r.top, r.right, r.bottom),
                enabled: e.CachedIsEnabled().map(|b| b.as_bool()).unwrap_or(false),
                offscreen: e.CachedIsOffscreen().map(|b| b.as_bool()).unwrap_or(false),
                password,
                dialog: Self::cached_bool(e, UIA_IsDialogPropertyId),
                value: None,
                grid: Self::grid_of(e),
                children: Vec::new(),
            };
            self.store.push(e.clone());
            let secret = under_password || password;
            if !secret && has_value_role(role_id) {
                n.value = Self::value_of(e);
            }
            if depth < MAX_DEPTH
                && self.store.len() < MAX_NODES
                && let Ok(children) = e.GetCachedChildren()
            {
                let len = children.Length().unwrap_or(0);
                for i in 0..len {
                    if self.store.len() >= MAX_NODES {
                        break;
                    }
                    if let Ok(c) = children.GetElement(i) {
                        let child = self.node(&c, secret, depth + 1);
                        n.children.push(child);
                    }
                }
            }
            n
        }
    }

    /// Read the window and its visible popups (menus, owned dialogs) as trees.
    pub fn read(&mut self, w: Win) -> Result<Vec<RawNode>, String> {
        self.store.clear();
        let mut roots = Vec::new();
        for h in popups_of(w).into_iter().chain([w]) {
            // SAFETY: a window handle; a failure means it closed meanwhile.
            let Ok(root) = (unsafe { self.uia.ElementFromHandleBuildCache(h.hwnd(), &self.cache) }) else {
                continue;
            };
            let mut n = self.node(&root, false, 0);
            if h != w && class_of(h) == "#32768" {
                n.dialog = true;
            }
            roots.push(n);
        }
        if roots.is_empty() {
            return Err(format!("uia: không đọc được cửa sổ \"{}\"", focus::title(w)));
        }
        Ok(roots)
    }

    /// The `#N` table of a window, limited to what is on some monitor.
    pub fn table(&mut self, w: Win, desk: &Desktop) -> Result<Vec<Element>, String> {
        let roots = self.read(w)?;
        let on = |r: &Rect| desk.monitors.iter().any(|m| m.rect.intersects(r));
        Ok(table::build(&roots, Some(&on), MAX_ELEMENTS))
    }

    fn live(&self, e: &Element) -> Result<&IUIAutomationElement, String> {
        self.store
            .get(e.handle)
            .ok_or_else(|| format!("stale_target: #{} không còn trong bảng", e.id))
    }

    /// Read `#N` again just before acting (design 4.5).
    pub fn recheck(&self, e: &Element) -> Result<Recheck, String> {
        let live = self.live(e)?;
        // SAFETY: current reads on a live element; failure means it is gone.
        unsafe {
            let gone = |_| format!("stale_target: #{} đã biến mất", e.id);
            let r = live.CurrentBoundingRectangle().map_err(gone)?;
            Ok(Recheck {
                role_id: live.CurrentControlType().map_err(gone)?.0,
                name: live.CurrentName().map_err(gone)?.to_string(),
                rect: Rect::from_ltrb(r.left, r.top, r.right, r.bottom),
                enabled: live.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(false),
                offscreen: live.CurrentIsOffscreen().map(|b| b.as_bool()).unwrap_or(false),
            })
        }
    }

    fn value_pattern(&self, e: &Element) -> Option<IUIAutomationValuePattern> {
        if e.password {
            return None;
        }
        let live = self.live(e).ok()?;
        // SAFETY: pattern query on a live element.
        unsafe {
            let p = live
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok()?;
            if p.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(true) {
                return None;
            }
            Some(p)
        }
    }

    /// `#N` has a writable value (and is not a password field).
    pub fn settable(&self, e: &Element) -> bool {
        self.value_pattern(e).is_some()
    }

    /// Set `#N`'s value (ValuePattern.SetValue).
    pub fn set_value(&self, e: &Element, text: &str) -> Result<(), String> {
        let p = self.value_pattern(e).ok_or("ô này không nhận SetValue")?;
        // SAFETY: SetValue on a writable, non-password element.
        unsafe {
            let _ = self.live(e)?.SetFocus();
            p.SetValue(&BSTR::from(text)).map_err(err("SetValue"))
        }
    }

    /// The current value of `#N` (None for a password field).
    pub fn value(&self, e: &Element) -> Option<String> {
        if e.password {
            return None;
        }
        Self::value_of(self.live(e).ok()?)
    }

    /// The text of `#N`, or of the focused element: its value, else its
    /// document text (TextPattern, first 20 000 characters). None for a
    /// password field or when neither is readable.
    pub fn text(&self, field: Option<&Element>) -> Option<String> {
        // SAFETY: reads on a live element; never a password field.
        unsafe {
            let e = match field {
                Some(f) if f.password => return None,
                Some(f) => self.live(f).ok()?.clone(),
                None => {
                    let f = self.uia.GetFocusedElement().ok()?;
                    if f.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(true) {
                        return None;
                    }
                    f
                }
            };
            if let Some(v) = Self::value_of(&e) {
                return Some(v);
            }
            let t = e
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .ok()?;
            t.DocumentRange().ok()?.GetText(20_000).ok().map(|s| s.to_string())
        }
    }

    /// The state compared before and after an action (design 4.6). `field`
    /// is the element whose value counts; else the focused element's.
    pub fn fingerprint(&mut self, w: Win, field: Option<&Element>) -> Fingerprint {
        let fg = focus::foreground();
        let mut fp = Fingerprint {
            window: fg.0 as u64,
            title: hash_str(&focus::title(fg)),
            ..Default::default()
        };
        let keep = std::mem::take(&mut self.store);
        if let Ok(roots) = self.read(w) {
            let mut h = Fnv::new();
            fn walk(n: &RawNode, h: &mut Fnv) {
                h.write_i32(n.role);
                h.write(n.name.as_bytes());
                h.write(n.value.as_deref().unwrap_or("").as_bytes());
                for v in [n.rect.x, n.rect.y, n.rect.w, n.rect.h] {
                    h.write_i32(v);
                }
                h.write_i32(n.enabled as i32);
                for c in &n.children {
                    walk(c, h);
                }
            }
            for r in &roots {
                walk(r, &mut h);
            }
            fp.tree = h.finish();
        }
        self.store = keep;
        // SAFETY: reads on the focused element; failures leave fields empty.
        unsafe {
            if let Ok(f) = self.uia.GetFocusedElement() {
                let name = f.CurrentName().map(|s| s.to_string()).unwrap_or_default();
                let role_id = f.CurrentControlType().map(|c| c.0).unwrap_or(0);
                fp.focus = hash_str(&format!("{role_id}:{name}"));
                if field.is_none() && !f.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(true) {
                    fp.focus_value = Self::value_of(&f).map(|v| hash_str(&v));
                }
            }
        }
        if let Some(e) = field {
            fp.focus_value = self.value(e).map(|v| hash_str(&v));
        }
        fp
    }
}

/// A thing of an app as it is right now.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub role: i32,
    pub name: String,
    pub cell: bool,
    /// Physical pixels.
    pub rect: Rect,
    pub value: Option<String>,
    pub selected: Option<bool>,
    /// A switch or a check box is on.
    pub on: Option<bool>,
    /// A menu or a list is open.
    pub open: Option<bool>,
    pub focused: bool,
}

impl Reading {
    /// In the user's words: `ô "B2" đang được chọn, có chữ "100"`.
    pub fn text(&self) -> String {
        let mut is = Vec::new();
        if self.selected == Some(true) {
            is.push("đang được chọn".to_string());
        } else if self.focused {
            is.push("đang có con trỏ".to_string());
        }
        if let Some(on) = self.on {
            is.push(if on { "đang bật" } else { "đang tắt" }.to_string());
        }
        if let Some(open) = self.open {
            is.push(if open { "đang mở ra" } else { "đang đóng" }.to_string());
        }
        if let Some(v) = &self.value
            && (self.cell || matches!(self.role, role::EDIT | role::COMBO_BOX | role::SPINNER))
        {
            is.push(if v.trim().is_empty() {
                "đang trống".to_string()
            } else {
                format!("có chữ \"{}\"", v.chars().take(80).collect::<String>())
            });
        }
        let name: String = self.name.chars().take(60).collect();
        format!("{} \"{name}\" {}", aim::sort_name(self.role), is.join(", "))
            .trim()
            .to_string()
    }

    /// The states a press can change, to see that it did.
    pub fn state(&self) -> (Option<bool>, Option<bool>, Option<bool>, bool) {
        (self.selected, self.on, self.open, self.focused)
    }
}

/// A piece of an app's text and where its lines are (physical pixels).
#[derive(Debug, Clone, PartialEq)]
pub struct Passage {
    pub text: String,
    /// One rectangle per line, top to bottom.
    pub lines: Vec<Rect>,
}

/// The rectangles of a text range, as Windows gives them (x, y, w, h).
fn range_rects(r: &IUIAutomationTextRange) -> Vec<Rect> {
    // SAFETY: the array belongs to us once returned; it is read within its
    // bounds and destroyed on every path.
    unsafe {
        let Ok(a) = r.GetBoundingRectangles() else {
            return Vec::new();
        };
        let a: *mut SAFEARRAY = a;
        if a.is_null() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let (Ok(lo), Ok(hi)) = (SafeArrayGetLBound(a, 1), SafeArrayGetUBound(a, 1))
            && hi >= lo
        {
            let mut data = std::ptr::null_mut();
            if SafeArrayAccessData(a, &mut data).is_ok() {
                let v = std::slice::from_raw_parts(data as *const f64, (hi - lo + 1) as usize);
                for c in v.as_chunks::<4>().0 {
                    if c.iter().all(|n| n.is_finite()) {
                        out.push(Rect {
                            x: c[0].round() as i32,
                            y: c[1].round() as i32,
                            w: c[2].round() as i32,
                            h: c[3].round() as i32,
                        });
                    }
                }
                let _ = SafeArrayUnaccessData(a);
            }
        }
        let _ = SafeArrayDestroy(a);
        out
    }
}

fn passage(r: &IUIAutomationTextRange) -> Option<Passage> {
    let lines = aim::merge_lines(&range_rects(r));
    if lines.is_empty() {
        return None;
    }
    // SAFETY: a read on a live range.
    let text = unsafe { r.GetText(400) }.map(|t| t.to_string()).unwrap_or_default();
    Some(Passage {
        text: text.split_whitespace().collect::<Vec<_>>().join(" "),
        lines,
    })
}

/// The first place in `rest` with the text, exactly where it stands.
///
/// Chromium does not count the breaks between blocks, so what its `FindText`
/// answers lies one character too far for every block before the text: rows
/// below it on a long page. So the answer is read back, and when it does not
/// say the words asked for, the right place is looked for in the paragraphs
/// before it (inside one paragraph nothing is miscounted). `Err` with the
/// app's own answer when it is not found by `until`: no place is better than
/// a wrong one.
fn first_of(
    rest: &IUIAutomationTextRange,
    text: &str,
    until: Instant,
) -> Option<Result<IUIAutomationTextRange, IUIAutomationTextRange>> {
    let words = BSTR::from(text);
    let asked = aim::plain(text);
    // More than asked: a range that runs on must not look right.
    let most = text.encode_utf16().count() as i32 + 8;
    // SAFETY: reads and moves of ranges of a live document.
    unsafe {
        let says = |r: &IUIAutomationTextRange| r.GetText(most).is_ok_and(|t| aim::plain(&t.to_string()) == asked);
        // The last place in `within`, from the paragraph of `from` upwards.
        let back = |from: &IUIAutomationTextRange, within: &IUIAutomationTextRange| {
            let p = from.Clone().ok()?;
            p.ExpandToEnclosingUnit(TextUnit_Paragraph).ok()?;
            while Instant::now() < until {
                let q = p.Clone().ok()?;
                let past = q
                    .CompareEndpoints(TextPatternRangeEndpoint_End, within, TextPatternRangeEndpoint_End)
                    .ok()?;
                if past > 0 {
                    // Moves the start along when it lies past that end too.
                    q.MoveEndpointByRange(TextPatternRangeEndpoint_End, within, TextPatternRangeEndpoint_End)
                        .ok()?;
                }
                if let Ok(r) = q.FindText(&words, true, true)
                    && says(&r)
                {
                    return Some(r);
                }
                if p.Move(TextUnit_Paragraph, -1).ok()? == 0 {
                    return None;
                }
            }
            None
        };
        let found = rest.FindText(&words, false, true).ok()?;
        if says(&found) {
            return Some(Ok(found));
        }
        let Some(mut at) = back(&found, rest) else {
            return Some(Err(found));
        };
        // Stepping back can meet a later copy of the words first: then the
        // part before it still holds another.
        loop {
            let Ok(before) = rest.Clone() else {
                return Some(Err(found));
            };
            if before
                .MoveEndpointByRange(TextPatternRangeEndpoint_End, &at, TextPatternRangeEndpoint_Start)
                .is_err()
            {
                return Some(Err(found));
            }
            let Ok(sooner) = before.FindText(&words, false, true) else {
                return Some(Ok(at));
            };
            match if says(&sooner) {
                Some(sooner)
            } else {
                back(&sooner, &before)
            } {
                Some(r) => at = r,
                None => return Some(Err(found)),
            }
        }
    }
}

/// Which text the elements of the last read hold.
impl Uia {
    /// The text documents of the last [`Uia::read`] (web pages, editors),
    /// never a password field.
    fn documents(&self, roots: &[RawNode]) -> Vec<IUIAutomationTextPattern> {
        let mut at = Vec::new();
        let mut stack: Vec<&RawNode> = roots.iter().rev().collect();
        while let Some(n) = stack.pop() {
            if n.password {
                continue;
            }
            if !n.offscreen && n.rect.w > 0 && matches!(n.role, role::DOCUMENT | role::EDIT) {
                at.push(n.handle);
            }
            stack.extend(n.children.iter().rev());
        }
        at.into_iter()
            .take(24)
            .filter_map(|h| {
                // SAFETY: a pattern query on a live element.
                unsafe {
                    self.store
                        .get(h)?
                        .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                        .ok()
                }
            })
            .collect()
    }

    /// Where `text` is written in the window last read, only what shows on
    /// screen. `whole`: the full line(s) it stands on; `para`: its paragraph.
    pub fn find_text(&self, roots: &[RawNode], text: &str, whole: bool, para: bool) -> Vec<Passage> {
        const MOST: usize = 12;
        let until = Instant::now() + Duration::from_millis(500);
        let mut out: Vec<Passage> = Vec::new();
        for d in self.documents(roots) {
            // SAFETY: text ranges of a live document; every failure ends
            // this document's search.
            unsafe {
                let Ok(rest) = d.DocumentRange() else { continue };
                for _ in 0..MOST {
                    let Some(got) = first_of(&rest, text, until) else {
                        break;
                    };
                    let (Ok(hit) | Err(hit)) = &got;
                    if let Some(r) = got.as_ref().ok().and_then(|r| r.Clone().ok()) {
                        if para {
                            let _ = r.ExpandToEnclosingUnit(TextUnit_Paragraph);
                        } else if whole && passage(&r).is_some_and(|p| p.lines.len() == 1) {
                            let _ = r.ExpandToEnclosingUnit(TextUnit_Line);
                        }
                        if let Some(p) = passage(&r)
                            && !out.iter().any(|o| o.lines == p.lines)
                        {
                            out.push(p);
                        }
                    }
                    if rest
                        .MoveEndpointByRange(TextPatternRangeEndpoint_Start, hit, TextPatternRangeEndpoint_End)
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        out
    }

    /// The lines of text inside a rough box (from the picture): exact ends
    /// and heights. Empty when the app has no readable text there.
    pub fn lines_in(&self, roots: &[RawNode], b: Rect) -> Vec<Passage> {
        let docs = self.documents(roots);
        let mut out: Vec<Passage> = Vec::new();
        // Down the middle of the box, close enough not to skip a line.
        let step = (b.h / 10).clamp(5, 24);
        let mut y = b.y + (step / 2).min(b.h / 2);
        while y < b.bottom() && out.len() < 40 {
            for d in &docs {
                // A short last line is met only near where lines start.
                let start = out.iter().map(|p| p.lines[0].x + 4).min().unwrap_or(b.x + 6);
                for x in [b.x + b.w / 4, b.x + b.w / 2, start.max(b.x + 2), b.x + b.w / 10] {
                    // SAFETY: a point query on a live document.
                    let got = unsafe {
                        d.RangeFromPoint(POINT { x, y }).and_then(|r| {
                            r.ExpandToEnclosingUnit(TextUnit_Line)?;
                            Ok(r)
                        })
                    };
                    let Some(p) = got.ok().and_then(|r| passage(&r)) else {
                        continue;
                    };
                    // RangeFromPoint gives the nearest text: only lines
                    // whose middle is in the box count.
                    let l = p.lines[0];
                    let mid = l.y + l.h / 2;
                    let across = l.x < b.right() && l.right() > b.x;
                    if p.text.is_empty() || !across || mid < b.y || mid >= b.bottom() {
                        continue;
                    }
                    if !out.iter().any(|o| o.lines == p.lines) {
                        out.push(p);
                    }
                    // Beside a short line the nearest text is another line:
                    // then the next point is tried too.
                    if y >= l.y && y < l.bottom() {
                        break;
                    }
                }
            }
            y += step;
        }
        out.sort_by_key(|p| p.lines[0].y);
        out
    }
}

struct Popups {
    owner: Win,
    pid: u32,
    found: Vec<Win>,
}

unsafe extern "system" fn each_popup(h: HWND, data: LPARAM) -> BOOL {
    // SAFETY: data is the Popups passed by `popups_of`.
    let s = unsafe { &mut *(data.0 as *mut Popups) };
    let w = Win::from(h);
    // SAFETY: plain reads.
    let visible = unsafe { IsWindowVisible(h) }.as_bool();
    if visible && w != s.owner && focus::pid_of(w) == s.pid {
        // SAFETY: plain read.
        let owner = unsafe { GetWindow(h, GW_OWNER) }.map(Win::from).unwrap_or(Win(0));
        if owner == s.owner || class_of(w) == "#32768" {
            s.found.push(w);
        }
    }
    BOOL(1)
}

/// Visible popup menus and owned windows of the app that owns `w`, top first.
fn popups_of(w: Win) -> Vec<Win> {
    let mut s = Popups {
        owner: w,
        pid: focus::pid_of(w),
        found: Vec::new(),
    };
    // SAFETY: the callback only writes into `s`.
    unsafe {
        let _ = EnumWindows(Some(each_popup), LPARAM(&mut s as *mut _ as isize));
    }
    s.found
}
