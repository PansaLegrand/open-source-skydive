//! Read-only, selected-HWND discovery. Only the worker owns COM objects.
//! The caller has a hard deadline even when a provider ignores COM timeouts.
use crate::{Rect, UiElement, WindowInfo};
use ::windows::Win32::{
    Foundation::HWND,
    System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    },
    UI::{
        Accessibility::{
            CUIAutomation8, IUIAutomation2, IUIAutomationElement, TreeScope_Element,
            UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId,
            UIA_ControlTypePropertyId, UIA_GroupControlTypeId, UIA_IsEnabledPropertyId,
            UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_MenuBarControlTypeId,
            UIA_MenuControlTypeId, UIA_MenuItemControlTypeId, UIA_NativeWindowHandlePropertyId,
            UIA_PaneControlTypeId, UIA_ProcessIdPropertyId, UIA_RadioButtonControlTypeId,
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
const MAX_NODES: usize = 160;
const MAX_DEPTH: usize = 8;
const MAX_CONTROLS: usize = 48;

struct Job {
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
                    // SAFETY: fresh thread with no windows, no UI marshalling.
                    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
                        return;
                    }
                    let _apartment = Apartment;
                    let Some(client) = client() else { return };
                    READY.store(true, Ordering::Release);
                    while let Ok(job) = rx.recv() {
                        if Instant::now() < job.expires {
                            let result = inspect(&client, &job.window, job.expires);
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

pub(crate) fn query_elements(window: &WindowInfo) -> (Vec<UiElement>, bool) {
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

fn current(window: &WindowInfo, hwnd: HWND) -> bool {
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
        | UIA_GroupControlTypeId
        | UIA_MenuBarControlTypeId
        | UIA_MenuControlTypeId
        | UIA_ToolBarControlTypeId
        | UIA_TabControlTypeId => Kind::Branch,
        UIA_ButtonControlTypeId => Kind::Control("Button"),
        UIA_SplitButtonControlTypeId => Kind::Control("SplitButton"),
        UIA_CheckBoxControlTypeId => Kind::Control("CheckBox"),
        UIA_RadioButtonControlTypeId => Kind::Control("RadioButton"),
        UIA_MenuItemControlTypeId => Kind::Control("MenuItem"),
        UIA_TabItemControlTypeId => Kind::Control("TabItem"),
        // No edit, combo, text, document, data, custom or unknown subtree.
        _ => return None,
    })
}

fn inside(frame: Rect, rect: Rect) -> bool {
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
        let kind = classify(
            ty,
            node.CachedIsPassword().ok()?.as_bool(),
            node.CachedIsOffscreen().ok()?.as_bool(),
        )?;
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
        if (handle.is_invalid() && native.is_empty())
            || native.len() > 256
            || Instant::now() >= expires
        {
            return None;
        }
        let name = node.CurrentName().ok()?;
        if name.is_empty() || name.len() > 96 {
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
        let mut queue = VecDeque::from([(root.clone(), 0_u64, 0_usize)]);
        let mut visited = 0;
        'tree: while let Some((parent, parent_path, depth)) = queue.pop_front() {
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
                match visit(&child, window, path, expires) {
                    Some(Visit::Descend) if depth + 1 < MAX_DEPTH => {
                        queue.push_back((child.clone(), path, depth + 1));
                    }
                    Some(Visit::Emit(item)) => items.push(item),
                    _ => {}
                }
                index += 1;
                visited += 1;
                if visited >= MAX_NODES || items.len() >= MAX_CONTROLS {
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
        Some(items)
    }
}

#[cfg(test)]
mod tests;
