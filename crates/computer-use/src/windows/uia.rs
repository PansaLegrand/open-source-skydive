//! Read-only, selected-HWND discovery. Only the worker owns COM objects.
//! The caller has a hard deadline even when a provider ignores COM timeouts.
use crate::{Rect, UiElement, WindowInfo};
use ::windows::Win32::{
    Foundation::{HWND, POINT},
    System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    },
    UI::{
        Accessibility::{
            CUIAutomation8, IUIAutomation2, IUIAutomationElement, IUIAutomationInvokePattern,
            IUIAutomationSelectionItemPattern, TreeScope_Element, UIA_BoundingRectanglePropertyId,
            UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId, UIA_ControlTypePropertyId,
            UIA_DocumentControlTypeId, UIA_GroupControlTypeId, UIA_HyperlinkControlTypeId,
            UIA_InvokePatternId, UIA_IsEnabledPropertyId, UIA_IsOffscreenPropertyId,
            UIA_IsPasswordPropertyId, UIA_MenuBarControlTypeId, UIA_MenuControlTypeId,
            UIA_MenuItemControlTypeId, UIA_NativeWindowHandlePropertyId, UIA_PaneControlTypeId,
            UIA_ProcessIdPropertyId, UIA_RadioButtonControlTypeId, UIA_SelectionItemPatternId,
            UIA_SplitButtonControlTypeId, UIA_TabControlTypeId, UIA_TabItemControlTypeId,
            UIA_ToolBarControlTypeId, UIA_CONTROLTYPE_ID,
        },
        WindowsAndMessaging::{GetAncestor, GA_ROOT},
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

const DEADLINE: Duration = Duration::from_millis(500);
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

fn client() -> Option<IUIAutomation2> {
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

pub(super) fn current(window: &WindowInfo, hwnd: HWND) -> bool {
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
        ::windows::Win32::UI::Accessibility::UIA_ScrollBarControlTypeId => {
            Kind::Control("ScrollBar")
        }
        UIA_ButtonControlTypeId => Kind::Control("Button"),
        UIA_HyperlinkControlTypeId => Kind::Control("Hyperlink"),
        UIA_SplitButtonControlTypeId => Kind::Control("SplitButton"),
        UIA_CheckBoxControlTypeId => Kind::Control("CheckBox"),
        UIA_RadioButtonControlTypeId => Kind::Control("RadioButton"),
        UIA_MenuItemControlTypeId => Kind::Control("MenuItem"),
        UIA_TabItemControlTypeId => Kind::Control("TabItem"),
        // No edit, combo, text, data, custom or unknown subtree.
        _ => return None,
    })
}

pub(super) fn inside(frame: Rect, rect: Rect) -> bool {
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

enum Visit {
    Descend,
    Emit(UiElement),
}

fn visit(
    node: &IUIAutomationElement,
    window: &WindowInfo,
    path: u64,
    expires: Instant,
    read_text: bool,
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
        let kind = if read_text
            && !password
            && !hidden
            && ty == ::windows::Win32::UI::Accessibility::UIA_TextControlTypeId
        {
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
        if (role != "Text" && handle.is_invalid() && native.is_empty())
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

fn inspect(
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
                match visit(&child, window, path, expires, excerpt && document) {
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
                            bar.found = Some((item.clone(), child.clone(), path));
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

struct Tab {
    item: UiElement,
    path: u64,
    selected: bool,
    node: IUIAutomationElement,
    pattern: IUIAutomationSelectionItemPattern,
}

const LOST: &str = "The selected native tab is no longer available.";

// The synchronous Assist worker owns the COM objects until readback.
// Never put a mutation in the observation worker's job queue.
pub(super) fn with_client<T>(
    f: impl FnOnce(&IUIAutomation2) -> Result<T, &'static str>,
) -> Result<T, &'static str> {
    let _pixels = super::resize::PhysicalPixels::enter().ok_or(LOST)?;
    struct Local;
    impl Drop for Local {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|_| LOST)?;
    }
    let _local = Local;
    f(&client().ok_or(LOST)?)
}

fn scan(client: &IUIAutomation2, w: &WindowInfo, focused: bool) -> Result<Vec<Tab>, &'static str> {
    if w.pid == 0 || w.pid == std::process::id() || w.id == 0 || w.id > u32::MAX as u64 {
        return Err(LOST);
    }
    let mut tabs = vec![];
    inspect(
        client,
        w,
        Instant::now() + DEADLINE,
        Some(&mut tabs),
        false,
        None,
    )
    .ok_or(LOST)?;
    if focused && unsafe { super::GetForegroundWindow() } as u32 as u64 != w.id {
        return Err(LOST);
    }
    Ok(tabs)
}

pub(crate) fn tabs(w: &WindowInfo, focused: bool) -> Result<Vec<(UiElement, i64)>, &'static str> {
    with_client(|client| {
        Ok(scan(client, w, focused)?
            .into_iter()
            .map(|t| (t.item, i64::from(t.selected)))
            .collect())
    })
}

pub(super) fn select(
    w: &WindowInfo,
    op: &crate::SemanticOp,
    current_turn: impl Fn() -> bool,
) -> Result<Option<u64>, &'static str> {
    let crate::SemanticOp::InvokeElement {
        element_id,
        role,
        label,
        bounds,
        before_state: 0,
    } = op
    else {
        return Err(LOST);
    };
    let start = Instant::now();
    let valid = || {
        current_turn()
            && super::physical_input_age_ms()
                .is_some_and(|age| u128::from(age) > start.elapsed().as_millis())
    };
    with_client(|client| {
        let before = scan(client, w, true)?
            .into_iter()
            .find(|t| {
                t.item.id == *element_id
                    && t.item.role == *role
                    && t.item.label == *label
                    && t.item.bounds == *bounds
                    && !t.selected
            })
            .ok_or(LOST)?;
        let deadline = start + DEADLINE;
        let Some(Visit::Emit(check)) = visit(&before.node, w, before.path, deadline, false) else {
            return Err(LOST);
        };
        // SAFETY: the original HWND, node and selection pattern are local to this MTA.
        unsafe {
            let hwnd = HWND(w.id as u32 as i32 as isize as *mut _);
            if check != before.item
                || !before.node.CurrentIsEnabled().map_err(|_| LOST)?.as_bool()
                || before
                    .pattern
                    .CurrentIsSelected()
                    .map_err(|_| LOST)?
                    .as_bool()
                || !current(w, hwnd)
                || super::GetForegroundWindow() != hwnd.0 as isize
                || Instant::now() >= deadline
                || !valid()
            {
                return Err(LOST);
            }
            let _ = before.pattern.Select();
            let after = scan(client, w, true)
                .ok()
                .and_then(|list| list.into_iter().find(|t| t.item == before.item));
            Ok(after
                .filter(|t| {
                    t.selected
                        && valid()
                        && client
                            .CompareElements(&before.node, &t.node)
                            .is_ok_and(|v| v.as_bool())
                })
                .map(|_| 1))
        }
    })
}

use ::windows::Win32::UI::Accessibility::{
    IUIAutomationRangeValuePattern, OrientationType_Vertical, UIA_RangeValuePatternId,
};
struct Target {
    id: String,
    found: Option<(UiElement, IUIAutomationElement, u64)>,
}
fn bar(
    client: &IUIAutomation2,
    w: &WindowInfo,
    id: &str,
    down: bool,
) -> Option<(
    crate::Scroll,
    IUIAutomationElement,
    IUIAutomationRangeValuePattern,
)> {
    if w.pid == 0 || w.pid == std::process::id() || w.id == 0 || w.id > u32::MAX as u64 {
        return None;
    }
    let mut bar = Target {
        id: id.to_owned(),
        found: None,
    };
    let deadline = Instant::now() + DEADLINE;
    inspect(client, w, deadline, None, false, Some(&mut bar))?;
    let (element, node, path) = bar.found?;
    if element.role != "ScrollBar" {
        return None;
    }
    unsafe {
        let pattern: IUIAutomationRangeValuePattern =
            node.GetCurrentPatternAs(UIA_RangeValuePatternId).ok()?;
        let before = pattern.CurrentValue().ok()?;
        let min = pattern.CurrentMinimum().ok()?;
        let max = pattern.CurrentMaximum().ok()?;
        if pattern.CurrentIsReadOnly().ok()?.as_bool()
            || node.CurrentOrientation().ok()? != OrientationType_Vertical
            || !node.CurrentIsEnabled().ok()?.as_bool()
            || !matches!(visit(&node,w,path,deadline,false)?,Visit::Emit(item) if item==element)
            || !current(w, HWND(w.id as u32 as i32 as isize as *mut _))
            || super::GetForegroundWindow() as u32 as u64 != w.id
            || Instant::now() >= deadline
        {
            return None;
        }
        Some((
            crate::Scroll {
                element,
                down,
                before,
                min,
                max,
            },
            node,
            pattern,
        ))
    }
}

pub(crate) fn read_scroll(
    w: &WindowInfo,
    id: &str,
    down: bool,
) -> Result<crate::Scroll, &'static str> {
    with_client(|client| {
        let (op, _, _) = bar(client, w, id, down).ok_or(LOST)?;
        op.next().ok_or(crate::scroll::CHANGED)?;
        Ok(op)
    })
}

pub(super) fn scroll(
    w: &WindowInfo,
    op: &crate::Scroll,
    active: impl Fn() -> bool,
) -> Result<Option<u64>, &'static str> {
    let start = Instant::now();
    let valid = || {
        active()
            && super::physical_input_age_ms()
                .is_some_and(|age| u128::from(age) > start.elapsed().as_millis())
    };
    with_client(|client| {
        let (fresh, node, pattern) =
            bar(client, w, &op.element.id, op.down).ok_or(crate::scroll::CHANGED)?;
        let next = op.next().ok_or(crate::scroll::CHANGED)?;
        // SAFETY: the pattern belongs to a scoped native scroll bar on this MTA.
        unsafe {
            if &fresh != op
                || pattern.CurrentValue().ok() != Some(op.before)
                || super::GetForegroundWindow() as u32 as u64 != w.id
                || !valid()
            {
                return Err(crate::scroll::CHANGED);
            }
            let _ = pattern.SetValue(next);
            Ok(bar(client, w, &op.element.id, op.down)
                .filter(|(_, after, _)| {
                    client
                        .CompareElements(&node, after)
                        .is_ok_and(|v| v.as_bool())
                        && valid()
                })
                .and_then(|(after, _, _)| op.verified(&after)))
        }
    })
}

pub(super) fn press(
    w: &WindowInfo,
    item: &UiElement,
    active: impl Fn() -> bool,
) -> Result<Option<u64>, &'static str> {
    use ::windows::Win32::UI::Accessibility::{
        ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded,
        IUIAutomationExpandCollapsePattern, UIA_ExpandCollapsePatternId,
    };
    let _ = super::priority_sample();
    let start = Instant::now();
    let valid = || {
        active()
            && super::physical_input_age_ms()
                .is_some_and(|age| u128::from(age) > start.elapsed().as_millis())
    };
    if !crate::press::eligible(item) {
        return Err(LOST);
    }
    with_client(|client| {
        let locate = || {
            let mut target = Target {
                id: item.id.clone(),
                found: None,
            };
            let deadline = Instant::now() + DEADLINE;
            let items = inspect(client, w, deadline, None, false, Some(&mut target))?;
            if item.role != "Hyperlink" {
                let overlapping_same_label = items
                    .iter()
                    .filter(|e| {
                        e.label.trim().eq_ignore_ascii_case(item.label.trim())
                            && e.bounds.intersects(item.bounds)
                    })
                    .count();
                if overlapping_same_label != 1 {
                    return None;
                }
            }
            let (actual, node, path) = target.found?;
            if actual != *item {
                return None;
            }
            unsafe {
                if !node.CurrentIsEnabled().ok()?.as_bool()
                    || !matches!(visit(&node, w, path, deadline, false)?, Visit::Emit(el) if el == actual)
                    || super::GetForegroundWindow() as u32 as u64 != w.id
                {
                    return None;
                }
                let expansion = node
                    .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                        UIA_ExpandCollapsePatternId,
                    )
                    .ok()
                    .and_then(|p| p.CurrentExpandCollapseState().ok());
                Some((actual, node, expansion))
            }
        };
        let (actual, before, expansion) = locate().ok_or(LOST)?;
        if let Some(state) = expansion {
            if state != ExpandCollapseState_Collapsed {
                return Err(LOST);
            }
            return unsafe {
                let pattern: IUIAutomationExpandCollapsePattern = before
                    .GetCurrentPatternAs(UIA_ExpandCollapsePatternId)
                    .map_err(|_| LOST)?;
                if pattern.CurrentExpandCollapseState().ok() != Some(ExpandCollapseState_Collapsed)
                    || !current(w, HWND(w.id as u32 as i32 as isize as *mut _))
                    || super::GetForegroundWindow() as u32 as u64 != w.id
                    || !valid()
                {
                    return Err(LOST);
                }
                let _ = pattern.Expand();
                Ok(locate()
                    .filter(|(_, node, status)| {
                        *status == Some(ExpandCollapseState_Expanded)
                            && valid()
                            && client
                                .CompareElements(&before, node)
                                .is_ok_and(|x| x.as_bool())
                    })
                    .map(|_| 1))
            };
        }

        // General Button / Hyperlink / MenuItem / SplitButton activation via
        // InvokePattern (with verified center-click fallback for web nodes that
        // omit InvokePattern) and multi-signal post-press OS state readback.
        unsafe {
            let hwnd = HWND(w.id as u32 as i32 as isize as *mut _);
            if !current(w, hwnd) || super::GetForegroundWindow() != hwnd.0 as isize || !valid() {
                return Err(LOST);
            }
            let before_windows = super::list_windows(std::process::id())
                .into_iter()
                .filter(|win| win.pid == w.pid)
                .count();
            let before_focus = client.GetFocusedElement().ok();
            let before_name = before.CurrentName().ok();
            let before_rect = before.CurrentBoundingRectangle().ok();

            if let Ok(pattern) =
                before.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            {
                if pattern.Invoke().is_err() {
                    return Ok(None);
                }
            } else if matches!(
                actual.role.as_str(),
                "Hyperlink" | "Button" | "MenuItem" | "SplitButton"
            ) {
                super::input::click_center(w, actual.bounds, &valid)?;
            } else {
                return Err(LOST);
            }

            let deadline = Instant::now() + Duration::from_millis(5000);
            while Instant::now() < deadline {
                if !valid() {
                    return Ok(None);
                }
                if super::group::current_menu(w) {
                    return Ok(Some(1));
                }
                if before.CurrentName().ok() != before_name
                    || before.CurrentBoundingRectangle().ok() != before_rect
                    || !before.CurrentIsOffscreen().is_ok_and(|b| !b.as_bool())
                    || !before.CurrentIsEnabled().is_ok_and(|b| b.as_bool())
                {
                    return Ok(Some(1));
                }
                let focus_changed = match (&before_focus, client.GetFocusedElement().ok()) {
                    (Some(prev), Some(cur)) => !client
                        .CompareElements(prev, &cur)
                        .is_ok_and(|v| v.as_bool()),
                    (None, Some(_)) | (Some(_), None) => true,
                    (None, None) => false,
                };
                if focus_changed {
                    return Ok(Some(1));
                }
                let now_windows = super::list_windows(std::process::id());
                if now_windows.iter().filter(|win| win.pid == w.pid).count() != before_windows {
                    return Ok(Some(1));
                }
                match now_windows
                    .iter()
                    .find(|win| win.id == w.id && win.pid == w.pid)
                {
                    Some(fresh_win)
                        if !fresh_win.title.is_empty() && fresh_win.title != w.title =>
                    {
                        return Ok(Some(1));
                    }
                    None => return Ok(Some(1)),
                    _ => {}
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Ok(None)
        }
    })
}

/// Fail-closed UIA check before typing: returns `true` if a password/sensitive
/// element currently owns keyboard focus or if UIA cannot inspect focus.
pub(super) fn is_password_focused() -> bool {
    with_client(|client| unsafe {
        let Ok(focused) = client.GetFocusedElement() else {
            return Ok(false);
        };
        if !focused.CurrentIsPassword().is_ok_and(|b| !b.as_bool()) {
            return Ok(true);
        }
        let sensitive = focused
            .CurrentName()
            .ok()
            .and_then(|name| String::from_utf16(&name).ok())
            .is_some_and(|label| {
                !label.trim().is_empty() && crate::privacy::sensitive_field(&label)
            });
        Ok(sensitive)
    })
    .unwrap_or(true)
}

#[allow(non_upper_case_globals)]
fn should_veto_hit(ty: Option<UIA_CONTROLTYPE_ID>, password: bool, label: Option<&str>) -> bool {
    use ::windows::Win32::UI::Accessibility::{
        UIA_EditControlTypeId, UIA_ImageControlTypeId, UIA_TextControlTypeId,
        UIA_WindowControlTypeId,
    };
    if password {
        return true;
    }
    let Some(trimmed) = label.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    if crate::privacy::sensitive(trimmed) {
        return true;
    }
    match ty {
        Some(UIA_EditControlTypeId) => crate::privacy::sensitive_field(trimmed),
        Some(
            UIA_WindowControlTypeId
            | UIA_PaneControlTypeId
            | UIA_DocumentControlTypeId
            | UIA_GroupControlTypeId
            | UIA_TextControlTypeId
            | UIA_ImageControlTypeId,
        ) => false,
        _ => !crate::semantic::safe_control_label(trimmed),
    }
}

/// Fail-closed UIA hit-test veto at physical virtual-screen pixel `(x, y)`
/// before any coordinate click, right-click, or drag step.
pub(super) fn hit_test_veto(x: i32, y: i32) -> bool {
    with_client(|client| unsafe {
        let Ok(hit) = client.ElementFromPoint(POINT { x, y }) else {
            return Ok(false);
        };
        let password = !hit.CurrentIsPassword().is_ok_and(|b| !b.as_bool());
        let ty = hit.CurrentControlType().ok();
        let label = hit
            .CurrentName()
            .ok()
            .and_then(|name| String::from_utf16(&name).ok());
        Ok(should_veto_hit(ty, password, label.as_deref()))
    })
    .unwrap_or(true)
}

/// Attempt to focus an observed non-sensitive UIA element directly via `SetFocus`.
/// Returns `Ok(true)` when focus landed on the element, or `Ok(false)` when the
/// caller should fall back to a verified center click inside `expected.bounds`.
pub(super) fn focus_element(
    w: &WindowInfo,
    expected: &UiElement,
    active: &impl Fn() -> bool,
) -> Result<bool, &'static str> {
    with_client(|client| {
        let mut target = Target {
            id: expected.id.clone(),
            found: None,
        };
        let deadline = Instant::now() + DEADLINE;
        inspect(client, w, deadline, None, false, Some(&mut target)).ok_or(LOST)?;
        let (actual, node, _) = target.found.ok_or(LOST)?;
        if actual != *expected {
            return Err(LOST);
        }
        unsafe {
            if !node.CurrentIsPassword().is_ok_and(|b| !b.as_bool())
                || !node.CurrentIsEnabled().is_ok_and(|b| b.as_bool())
                || super::GetForegroundWindow() as u32 as u64 != w.id
                || !active()
            {
                return Err(LOST);
            }
            if node.SetFocus().is_err() {
                return Ok(false);
            }
            let focused = client.GetFocusedElement().ok().is_some_and(|cur| {
                client
                    .CompareElements(&node, &cur)
                    .is_ok_and(|v| v.as_bool())
            });
            Ok(focused)
        }
    })
}

#[cfg(test)]
mod tests;
