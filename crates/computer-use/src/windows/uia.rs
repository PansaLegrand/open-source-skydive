//! Read-only, selected-HWND UIA discovery. Only the worker owns COM objects.
//! The caller has a hard deadline even when a provider ignores COM timeouts.
//! Windowless web-document (`UIA_Document`) and browser-omnibox editable fields
//! are projected via `crate::uia_web` without ever reading `ValuePattern` or
//! exposing raw `HWND`-backed Win32 `EDIT` buffers.
mod actions;
#[cfg(test)]
use actions::should_veto_hit;
pub(in crate::windows) use actions::{
    focus_element, hit_test_veto, is_password_focused, press, scroll, select, with_client,
};
pub(crate) use actions::{read_scroll, tabs};

use crate::{
    uia_web::{evaluate_web_field, WebFieldInput, WebFieldOutcome, WebFieldRole},
    Rect, UiElement, WindowInfo,
};
use ::windows::{
    core::BSTR,
    Win32::{
        Foundation::HWND,
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        UI::{
            Accessibility::{
                CUIAutomation8, IUIAutomation2, IUIAutomationElement,
                IUIAutomationSelectionItemPattern, IUIAutomationValuePattern, TreeScope_Element,
                UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId,
                UIA_CheckBoxControlTypeId, UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId,
                UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_GroupControlTypeId,
                UIA_HyperlinkControlTypeId, UIA_IsEnabledPropertyId, UIA_IsOffscreenPropertyId,
                UIA_IsPasswordPropertyId, UIA_MenuBarControlTypeId, UIA_MenuControlTypeId,
                UIA_MenuItemControlTypeId, UIA_NativeWindowHandlePropertyId, UIA_PaneControlTypeId,
                UIA_ProcessIdPropertyId, UIA_RadioButtonControlTypeId, UIA_ScrollBarControlTypeId,
                UIA_SelectionItemPatternId, UIA_SplitButtonControlTypeId, UIA_TabControlTypeId,
                UIA_TabItemControlTypeId, UIA_TextControlTypeId, UIA_ToolBarControlTypeId,
                UIA_ValuePatternId, UIA_CONTROLTYPE_ID,
            },
            WindowsAndMessaging::{GetAncestor, GA_ROOT},
        },
    },
};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, SyncSender},
        OnceLock,
    },
    time::{Duration, Instant},
};

pub(super) const DEADLINE: Duration = Duration::from_millis(500);
const MAX_NODES: usize = 512;
const MAX_DEPTH: usize = 14;
const MAX_CONTROLS: usize = 128;

struct Job {
    excerpt: bool,
    window: WindowInfo,
    expires: Instant,
    reply: SyncSender<Option<Vec<UiElement>>>,
}

static READY: AtomicBool = AtomicBool::new(false);

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        READY.store(false, Ordering::Release);
        // SAFETY: created only on successful CoInitializeEx. All interfaces
        // are dropped on this MTA thread before its apartment guard.
        unsafe { CoUninitialize() }
    }
}

fn worker() -> Option<&'static SyncSender<Job>> {
    static WORKER: OnceLock<Option<SyncSender<Job>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            // One worker and one waiting request. A hung provider cannot cause
            // a new thread per request, and timed-out jobs never get replayed.
            let (tx, rx) = sync_channel::<Job>(1);
            std::thread::Builder::new()
                .name("skydive-uia".into())
                .spawn(move || {
                    let Some(_pixels) = super::resize::PhysicalPixels::enter() else {
                        return;
                    };
                    // SAFETY: fresh thread with no windows, no UI marshalling.
                    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
                        return;
                    }
                    let _apartment = Apartment;
                    let Some(client) = client() else { return };
                    READY.store(true, Ordering::Release);
                    while let Ok(job) = rx.recv() {
                        if Instant::now() < job.expires {
                            let result =
                                inspect(&client, &job.window, job.expires, None, job.excerpt, None);
                            let _ = job.reply.try_send(result);
                        }
                    }
                })
                .ok()?;
            Some(tx)
        })
        .as_ref()
}

pub(super) fn client() -> Option<IUIAutomation2> {
    // SAFETY: the standard system UIA client is MTA-local and never shared.
    unsafe {
        let client: IUIAutomation2 =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        client.SetConnectionTimeout(150).ok()?;
        client.SetTransactionTimeout(150).ok()?;
        Some(client)
    }
}

pub(super) fn available() -> bool {
    worker().is_some() && READY.load(Ordering::Acquire)
}

pub(crate) fn observation(window: &WindowInfo) -> (Vec<UiElement>, bool) {
    query(window, false)
}
pub(crate) fn query_elements(window: &WindowInfo) -> (Vec<UiElement>, bool) {
    let (mut elements, available) = observation(window);
    elements.retain(|e| e.role != "ProtectedSurface");
    (elements, available)
}
pub(crate) fn document_text(window: &WindowInfo) -> Option<Vec<String>> {
    let (elements, available) = query(window, true);
    available.then(|| {
        elements
            .into_iter()
            .filter(|e| e.role == "Text")
            .map(|e| e.label)
            .collect()
    })
}
fn query(window: &WindowInfo, excerpt: bool) -> (Vec<UiElement>, bool) {
    if window.pid == std::process::id()
        || window.pid == 0
        || window.id == 0
        || window.id > u64::from(u32::MAX)
        || !window.bounds.is_valid()
    {
        return (Vec::new(), false);
    }
    let expires = Instant::now() + DEADLINE;
    let result = worker().and_then(|tx| {
        let (reply, rx) = sync_channel(1);
        tx.try_send(Job {
            excerpt,
            window: window.clone(),
            expires,
            reply,
        })
        .ok()?;
        rx.recv_timeout(expires.saturating_duration_since(Instant::now()))
            .ok()
            .flatten()
    });
    match result {
        Some(items) if Instant::now() < expires => (items, true),
        _ => (Vec::new(), false),
    }
}

fn id(handle: HWND) -> u64 {
    u64::from(handle.0 as u32)
}

fn matches_window(expected: &WindowInfo, current: &WindowInfo) -> bool {
    expected.pid == current.pid
        && expected.id == current.id
        && expected.title == current.title
        && expected.app_name == current.app_name
        && expected.bounds == current.bounds
}

pub(in crate::windows) fn current(window: &WindowInfo, hwnd: HWND) -> bool {
    if window.title == "Active popup menu" && super::group::current_menu(window) {
        return true;
    }
    // Reuse enumeration's PID, visibility, cloaking, frame and title checks
    // for exactly this HWND. Never walk from the UIA desktop root.
    let mut state = super::EnumState {
        self_pid: std::process::id(),
        foreground: 0,
        windows: Vec::new(),
    };
    // SAFETY: synchronous invocation with a live, exclusively owned state.
    unsafe {
        if id(GetAncestor(hwnd, GA_ROOT)) != window.id {
            return false;
        }
        super::enum_cb(hwnd.0 as isize, (&raw mut state) as isize);
    }
    state
        .windows
        .first()
        .is_some_and(|w| matches_window(window, w))
}

#[derive(Debug, PartialEq)]
enum Kind {
    Branch,
    Control(&'static str),
}

// These identifiers use the original Windows SDK spelling.
#[allow(non_upper_case_globals)]
fn classify(ty: UIA_CONTROLTYPE_ID, password: bool, offscreen: bool) -> Option<Kind> {
    if password || offscreen {
        return None;
    }
    Some(match ty {
        UIA_PaneControlTypeId
        | UIA_DocumentControlTypeId
        | UIA_GroupControlTypeId
        | UIA_MenuBarControlTypeId
        | UIA_MenuControlTypeId
        | UIA_ToolBarControlTypeId
        | UIA_TabControlTypeId => Kind::Branch,
        UIA_ScrollBarControlTypeId => Kind::Control("ScrollBar"),
        UIA_ButtonControlTypeId => Kind::Control("Button"),
        UIA_HyperlinkControlTypeId => Kind::Control("Hyperlink"),
        UIA_SplitButtonControlTypeId => Kind::Control("SplitButton"),
        UIA_CheckBoxControlTypeId => Kind::Control("CheckBox"),
        UIA_RadioButtonControlTypeId => Kind::Control("RadioButton"),
        UIA_MenuItemControlTypeId => Kind::Control("MenuItem"),
        UIA_TabItemControlTypeId => Kind::Control("TabItem"),
        // Non-web Edit/ComboBox, text, data, custom or unknown subtrees remain excluded here.
        _ => return None,
    })
}

#[allow(non_upper_case_globals)]
fn web_field_role(ty: UIA_CONTROLTYPE_ID) -> Option<WebFieldRole> {
    match ty {
        UIA_EditControlTypeId => Some(WebFieldRole::Edit),
        UIA_ComboBoxControlTypeId => Some(WebFieldRole::ComboBox),
        _ => None,
    }
}

pub(in crate::windows) fn inside(frame: Rect, rect: Rect) -> bool {
    rect.is_valid()
        && rect.x >= frame.x
        && rect.y >= frame.y
        && rect.x + rect.width <= frame.x + frame.width
        && rect.y + rect.height <= frame.y + frame.height
}

fn fingerprint(data: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    data.hash(&mut h);
    h.finish()
}

fn bounded_bstr(raw: Option<BSTR>, max_units: usize) -> Option<String> {
    let Some(bstr) = raw else {
        return Some(String::new());
    };
    if bstr.len() > max_units {
        return None;
    }
    String::from_utf16(&bstr).ok()
}

pub(super) enum Visit {
    Descend,
    Emit(UiElement),
}

pub(super) fn visit(
    node: &IUIAutomationElement,
    window: &WindowInfo,
    path: u64,
    expires: Instant,
    read_text: bool,
    in_document: bool,
) -> Option<Visit> {
    // SAFETY: cached properties belong to this one element. The name and
    // automation identifier are queried only after the allowlist and scope.
    unsafe {
        if node.CachedProcessId().ok()? as u32 != window.pid {
            return None;
        }
        let handle = node.CachedNativeWindowHandle().ok()?;
        if !handle.is_invalid() && id(GetAncestor(handle, GA_ROOT)) != window.id {
            return None;
        }
        let ty = node.CachedControlType().ok()?;
        let password = node.CachedIsPassword().ok()?.as_bool();
        let hidden = node.CachedIsOffscreen().ok()?.as_bool();
        if password && !hidden {
            return Some(Visit::Emit(crate::privacy::marker(window)));
        }

        // Windowless web-document and browser-omnibox editable fields: never
        // inspect HWND-backed Win32 EDIT/COMBOBOX nodes or read ValuePattern::CurrentValue.
        if let Some(field_role) = web_field_role(ty).filter(|_| !hidden && handle.is_invalid()) {
            let rect = node.CachedBoundingRectangle().ok()?;
            let bounds = Rect {
                x: f64::from(rect.left),
                y: f64::from(rect.top),
                width: f64::from(rect.right) - f64::from(rect.left),
                height: f64::from(rect.bottom) - f64::from(rect.top),
            };
            if !inside(window.bounds, bounds)
                || Instant::now() >= expires
                || node.CurrentControlType().ok()? != ty
                || !node.CurrentNativeWindowHandle().ok()?.is_invalid()
                || node.CurrentIsOffscreen().ok()?.as_bool()
                || node.CurrentProcessId().ok()? as u32 != window.pid
            {
                return None;
            }
            let live_password = node.CurrentIsPassword().ok()?.as_bool();
            let enabled =
                node.CachedIsEnabled().ok()?.as_bool() && node.CurrentIsEnabled().ok()?.as_bool();
            let focusable = node
                .CurrentIsKeyboardFocusable()
                .ok()
                .is_some_and(|b| b.as_bool());
            let read_only = node
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok()
                .and_then(|v| v.CurrentIsReadOnly().ok())
                .is_some_and(|b| b.as_bool());
            let native_bstr = node.CurrentAutomationId().ok()?;
            if native_bstr.len() > 256 || Instant::now() >= expires {
                return None;
            }
            let automation_id = String::from_utf16(&native_bstr).ok()?;
            let class_name = bounded_bstr(node.CurrentClassName().ok(), 128)?;
            let aria_role = bounded_bstr(node.CurrentAriaRole().ok(), 64)?;
            let aria_properties = bounded_bstr(node.CurrentAriaProperties().ok(), 512)?;
            let name = bounded_bstr(node.CurrentName().ok(), 256).unwrap_or_default();
            let help_text = bounded_bstr(node.CurrentHelpText().ok(), 256).unwrap_or_default();

            return match evaluate_web_field(&WebFieldInput {
                role: field_role,
                in_document,
                has_native_hwnd: false,
                is_password: live_password,
                is_offscreen: false,
                is_enabled: enabled,
                is_keyboard_focusable: focusable,
                is_read_only: read_only,
                class_name: &class_name,
                aria_role: &aria_role,
                aria_properties: &aria_properties,
                name: &name,
                help_text: &help_text,
                automation_id: &automation_id,
            }) {
                WebFieldOutcome::Protected => Some(Visit::Emit(crate::privacy::marker(window))),
                WebFieldOutcome::Skip => None,
                WebFieldOutcome::Emit { role, label } => {
                    let hash = fingerprint((
                        window.pid,
                        window.id,
                        path,
                        role,
                        &label,
                        0_u64,
                        &native_bstr[..],
                    ));
                    Some(Visit::Emit(UiElement {
                        id: format!("uia:{hash:016x}"),
                        role: role.to_owned(),
                        label,
                        bounds,
                        enabled: true,
                        value: None,
                    }))
                }
            };
        }

        let kind = if read_text && !password && !hidden && ty == UIA_TextControlTypeId {
            Kind::Control("Text")
        } else {
            classify(ty, password, hidden)?
        };
        let Kind::Control(role) = kind else {
            return Some(Visit::Descend);
        };
        let rect = node.CachedBoundingRectangle().ok()?;
        let bounds = Rect {
            x: f64::from(rect.left),
            y: f64::from(rect.top),
            width: f64::from(rect.right) - f64::from(rect.left),
            height: f64::from(rect.bottom) - f64::from(rect.top),
        };
        if !inside(window.bounds, bounds)
            || Instant::now() >= expires
            || node.CurrentControlType().ok()? != ty
            || id(node.CurrentNativeWindowHandle().ok()?) != id(handle)
            || node.CurrentIsOffscreen().ok()?.as_bool()
            || node.CurrentIsPassword().ok()?.as_bool()
            || node.CurrentProcessId().ok()? as u32 != window.pid
        {
            return None;
        }
        let native = node.CurrentAutomationId().ok()?;
        let windowless_web_node = in_document && handle.is_invalid();
        if (role != "Text" && !windowless_web_node && handle.is_invalid() && native.is_empty())
            || native.len() > 256
            || Instant::now() >= expires
        {
            return None;
        }
        let name = node.CurrentName().ok()?;
        if name.is_empty() || name.len() > if role == "Text" { 1200 } else { 96 } {
            return None;
        }
        let label = String::from_utf16(&name).ok()?;
        if label.trim().is_empty() || label.chars().any(char::is_control) {
            return None;
        }
        // A moving target retains its id. Changing scope, ancestry, label,
        // control identity or order retires the old mark.
        let hash = fingerprint((
            window.pid,
            window.id,
            path,
            role,
            &label,
            id(handle),
            &native[..],
        ));
        Some(Visit::Emit(UiElement {
            id: format!("uia:{hash:016x}"),
            role: role.to_owned(),
            label,
            bounds,
            enabled: node.CachedIsEnabled().ok()?.as_bool(),
            value: None,
        }))
    }
}

pub(super) struct Tab {
    pub(super) item: UiElement,
    pub(super) path: u64,
    pub(super) selected: bool,
    pub(super) node: IUIAutomationElement,
    pub(super) pattern: IUIAutomationSelectionItemPattern,
}

pub(super) struct Target {
    pub(super) id: String,
    pub(super) found: Option<(UiElement, IUIAutomationElement, u64, bool)>,
}

pub(super) fn inspect(
    client: &IUIAutomation2,
    window: &WindowInfo,
    expires: Instant,
    mut tabs: Option<&mut Vec<Tab>>,
    excerpt: bool,
    mut bar: Option<&mut Target>,
) -> Option<Vec<UiElement>> {
    let hwnd = HWND(window.id as u32 as i32 as isize as *mut _);
    if !current(window, hwnd) {
        return None;
    }
    // SAFETY: every UIA object below stays inside this worker's apartment.
    unsafe {
        let root = client.ElementFromHandle(hwnd).ok()?;
        if root.CurrentProcessId().ok()? as u32 != window.pid
            || id(root.CurrentNativeWindowHandle().ok()?) != window.id
            || root.CurrentIsPassword().ok()?.as_bool()
        {
            return None;
        }
        let walker = client.RawViewWalker().ok()?;
        let cache = client.CreateCacheRequest().ok()?;
        cache.SetTreeScope(TreeScope_Element).ok()?;
        cache.SetTreeFilter(&client.RawViewCondition().ok()?).ok()?;
        // Do not request names, text, values or patterns for arbitrary nodes.
        for property in [
            UIA_ControlTypePropertyId,
            UIA_ProcessIdPropertyId,
            UIA_NativeWindowHandlePropertyId,
            UIA_IsOffscreenPropertyId,
            UIA_IsPasswordPropertyId,
            UIA_IsEnabledPropertyId,
            UIA_BoundingRectanglePropertyId,
        ] {
            cache.AddProperty(property).ok()?;
        }
        let mut items = Vec::new();
        let mut queue = VecDeque::from([(root.clone(), 0_u64, 0_usize, false)]);
        let mut visited = 0;
        'tree: while let Some((parent, parent_path, depth, document)) = queue.pop_front() {
            if Instant::now() >= expires {
                return None;
            }
            let mut next = walker.GetFirstChildElementBuildCache(&parent, &cache).ok();
            let mut index = 0usize;
            while let Some(child) = next {
                if Instant::now() >= expires {
                    return None;
                }
                let path = fingerprint((parent_path, index));
                match visit(&child, window, path, expires, excerpt && document, document) {
                    Some(Visit::Descend) if depth + 1 < MAX_DEPTH => {
                        queue.push_back((
                            child.clone(),
                            path,
                            depth + 1,
                            document
                                || child.CachedControlType().ok()? == UIA_DocumentControlTypeId,
                        ));
                    }
                    Some(Visit::Emit(item)) => {
                        if let Some(bar) = bar.as_deref_mut().filter(|bar| bar.id == item.id) {
                            if bar.found.is_some() {
                                return None;
                            }
                            bar.found = Some((item.clone(), child.clone(), path, document));
                        }
                        if let Some(list) = tabs.as_deref_mut() {
                            if item.role == "TabItem" {
                                if list.iter().any(|t| {
                                    t.item.id == item.id
                                        || t.item.label.eq_ignore_ascii_case(&item.label)
                                }) {
                                    return None;
                                }
                                if item.enabled
                                    && crate::semantic::eligible_binary_control(
                                        &item.role,
                                        &item.label,
                                    )
                                {
                                    let pattern: IUIAutomationSelectionItemPattern = child
                                        .GetCurrentPatternAs(UIA_SelectionItemPatternId)
                                        .ok()?;
                                    let group = pattern.CurrentSelectionContainer().ok()?;
                                    if group.CurrentControlType().ok()? != UIA_TabControlTypeId
                                        || group.CurrentProcessId().ok()? as u32 != window.pid
                                        || !client.CompareElements(&parent, &group).ok()?.as_bool()
                                    {
                                        return None;
                                    }
                                    list.push(Tab {
                                        item: item.clone(),
                                        selected: pattern.CurrentIsSelected().ok()?.as_bool(),
                                        node: child.clone(),
                                        pattern,
                                        path,
                                    });
                                }
                            }
                        }
                        items.push(item);
                    }
                    _ => {}
                }
                index += 1;
                visited += 1;
                if visited >= MAX_NODES || items.len() >= MAX_CONTROLS {
                    if tabs.is_some() || bar.is_some() {
                        return None;
                    }
                    break 'tree;
                }
                if Instant::now() >= expires {
                    return None;
                }
                next = walker.GetNextSiblingElementBuildCache(&child, &cache).ok();
            }
        }
        if Instant::now() >= expires {
            return None;
        }
        let fresh = client.ElementFromHandle(hwnd).ok()?;
        if !client.CompareElements(&root, &fresh).ok()?.as_bool()
            || !current(window, hwnd)
            || Instant::now() >= expires
        {
            return None;
        }
        // Ordinary list items remain private. Explorer rows are projected only
        // after the selected shell view and on-disk identities agree.
        if !excerpt && tabs.is_none() && bar.is_none() && super::explorer::eligible(window) {
            if let Some(rows) = super::explorer::elements(client, window, expires) {
                if items.len() + rows.len() <= MAX_CONTROLS {
                    items.extend(rows);
                }
            }
        }
        Some(items)
    }
}

#[cfg(test)]
mod tests;
