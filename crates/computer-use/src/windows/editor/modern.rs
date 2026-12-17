//! Packaged Notepad. Prove the package, foreground tab and document
//! independently of the application title. COM objects stay on this thread.
use super::{class, send, CHANGED};
use crate::windows::{
    uia::with_client, CloseHandle, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use crate::{
    buffer::{Edit, Snapshot},
    editor::Result,
    WindowInfo,
};
use ::windows::{
    core::BSTR,
    Win32::{
        Foundation::HWND,
        System::{
            Ole::{
                SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetElemsize,
                SafeArrayGetLBound, SafeArrayGetUBound,
            },
            Variant::VARIANT,
        },
        UI::{
            Accessibility::*,
            WindowsAndMessaging::{
                GetAncestor, GetForegroundWindow, GetWindowThreadProcessId, GA_ROOT,
            },
        },
    },
};
use std::hash::{DefaultHasher, Hash, Hasher};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemTimeAsFileTime(time: *mut u64);
    fn GetProcessTimes(
        process: *mut std::ffi::c_void,
        created: *mut u64,
        exit: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
    fn GetPackageFamilyName(process: *mut std::ffi::c_void, size: *mut u32, name: *mut u16) -> i32;
}
// A hidden or restored pre-existing process cannot satisfy a cold launch.
pub(super) fn timestamp() -> u64 {
    let mut now = 0;
    unsafe {
        GetSystemTimeAsFileTime(&raw mut now);
    }
    now
}
pub(super) fn started_since(pid: u32, since: u64) -> bool {
    let (mut created, mut exit, mut kernel, mut user) = (0, 0, 0, 0);
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let ok = GetProcessTimes(
            process,
            &raw mut created,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        );
        CloseHandle(process);
        ok != 0 && created >= since && since > 0
    }
}
pub(super) fn packaged(pid: u32) -> bool {
    let mut buf = [0u16; 128];
    let mut len = 128;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let status = GetPackageFamilyName(handle, &raw mut len, buf.as_mut_ptr());
        CloseHandle(handle);
        status == 0
            && (2..=128).contains(&len)
            && buf[..len as usize - 1]
                .iter()
                .copied()
                .eq("Microsoft.WindowsNotepad_8wekyb3d8bbwe".encode_utf16())
    }
}

fn runtime(node: &IUIAutomationElement) -> Option<Vec<i32>> {
    unsafe {
        let a = node.GetRuntimeId().ok()?;
        if a.is_null() {
            return None;
        }
        let result = (|| {
            if SafeArrayGetDim(a) != 1
                || SafeArrayGetElemsize(a) != 4
                || SafeArrayGetLBound(a, 1).ok()? != 0
            {
                return None;
            }
            let end = SafeArrayGetUBound(a, 1).ok()?;
            if !(0..64).contains(&end) {
                return None;
            }
            (0..=end)
                .map(|i| {
                    let mut element = 0i32;
                    SafeArrayGetElement(a, &raw const i, (&raw mut element).cast()).ok()?;
                    Some(element)
                })
                .collect()
        })();
        let _ = SafeArrayDestroy(a);
        result
    }
}

struct Target {
    state: Snapshot,
    value: Option<IUIAutomationValuePattern>,
    hwnd: HWND,
    tabs: i32,
}

fn inspect(client: &IUIAutomation2, w: &WindowInfo, focus: bool) -> Option<Target> {
    let main = HWND(w.id as u32 as i32 as isize as *mut _);
    if !packaged(w.pid)
        || class(main)? != "Notepad"
        || !matches!(
            w.title.as_str(),
            "Untitled - Notepad"
                | "*Untitled - Notepad"
                | "Untitled – Notepad"
                | "*Untitled – Notepad"
        )
    {
        return None;
    }
    unsafe {
        let root = client.ElementFromHandle(main).ok()?;
        if root.CurrentProcessId().ok()? as u32 != w.pid
            || root.CurrentNativeWindowHandle().ok()? != main
        {
            return None;
        }
        let find = |kind: UIA_CONTROLTYPE_ID| {
            let cond = client
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0))
                .ok()?;
            root.FindAll(TreeScope_Descendants, &cond).ok()
        };
        let tabs = find(UIA_TabItemControlTypeId)?;
        let count = tabs.Length().ok()?;
        if !(1..=32).contains(&count) {
            return None;
        }
        let mut selected = None;
        for i in 0..count {
            let tab = tabs.GetElement(i).ok()?;
            if tab.CurrentProcessId().ok()? as u32 != w.pid
                || tab.CurrentIsPassword().ok()?.as_bool()
            {
                return None;
            }
            let item: IUIAutomationSelectionItemPattern =
                tab.GetCurrentPatternAs(UIA_SelectionItemPatternId).ok()?;
            if item.CurrentIsSelected().ok()?.as_bool() {
                let name = tab.CurrentName().ok()?.to_string();
                if selected.is_some()
                    || !matches!(
                        name.as_str(),
                        "Untitled" | "*Untitled" | "Untitled, Unsaved changes"
                    )
                {
                    return None;
                }
                selected = Some(runtime(&tab)?);
            }
        }
        let docs = find(UIA_DocumentControlTypeId)?;
        if docs.Length().ok()? != 1 {
            return None;
        }
        let node = docs.GetElement(0).ok()?;
        let hwnd = node.CurrentNativeWindowHandle().ok()?;
        let mut pid = 0;
        if node.CurrentProcessId().ok()? as u32 != w.pid
            || node.CurrentIsPassword().ok()?.as_bool()
            || !node.CurrentIsEnabled().ok()?.as_bool()
            || node.CurrentIsOffscreen().ok()?.as_bool()
            || (focus && !node.CurrentHasKeyboardFocus().ok()?.as_bool())
            || hwnd.is_invalid()
            || GetAncestor(hwnd, GA_ROOT) != main
            || class(hwnd)? != "RichEditD2DPT"
            || GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) == 0
            || pid != w.pid
        {
            return None;
        }
        let mut key = DefaultHasher::new();
        (w.pid, w.id, selected?, runtime(&node)?).hash(&mut key);
        let text: IUIAutomationTextPattern = node.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let doc = text.DocumentRange().ok()?;
        let full = doc.GetText(16385).ok()?;
        if full.len() > 16384 {
            return None;
        }
        let selections = text.GetSelection().ok()?;
        if selections.Length().ok()? != 1 {
            return None;
        }
        let range = selections.GetElement(0).ok()?;
        let offset = |point| {
            let prefix = doc.Clone().ok()?;
            prefix
                .MoveEndpointByRange(TextPatternRangeEndpoint_End, &range, point)
                .ok()?;
            let bytes = prefix.GetText(16385).ok()?;
            full.starts_with(&bytes).then_some(bytes.len())
        };
        let selection = (
            offset(TextPatternRangeEndpoint_Start)?,
            offset(TextPatternRangeEndpoint_End)?,
        );
        if full.get(selection.0..selection.1)? != &*range.GetText(16385).ok()? {
            return None;
        }
        let value = node
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok();
        if let Some(val) = &value {
            if val.CurrentIsReadOnly().ok()?.as_bool() || val.CurrentValue().ok()? != full {
                return None;
            }
        } else {
            let style = super::GetWindowLongW(hwnd, super::GWL_STYLE) as u32;
            if style & super::ES_MULTILINE as u32 == 0
                || style
                    & (super::ES_READONLY as u32 | super::ES_PASSWORD as u32 | super::WS_DISABLED.0)
                    != 0
            {
                return None;
            }
        }
        if focus && (!w.is_focused || GetForegroundWindow() != main) {
            return None;
        }
        if crate::find_window(w.id).as_ref() != Some(w) {
            return None;
        }
        Some(Target {
            state: Snapshot {
                document: key.finish(),
                text: full.to_vec(),
                selection,
                bounds: w.bounds,
            },
            value,
            hwnd,
            tabs: count,
        })
    }
}
pub(super) fn read(w: &WindowInfo, focus: bool, single: bool) -> Option<Snapshot> {
    with_client(|client| {
        inspect(client, w, focus)
            .filter(|t| !single || t.tabs == 1)
            .map(|t| t.state)
            .ok_or(CHANGED)
    })
    .ok()
}
pub(super) fn change(w: &WindowInfo, op: &Edit, active: &dyn Fn() -> bool) -> Result<Option<u64>> {
    with_client(|client| {
        let Some(target) = inspect(client, w, true) else {
            return Err(CHANGED);
        };
        if target.state != op.before || !op.allowed(w) || !active() {
            return Err(CHANGED);
        }
        let expected = op.expected();
        if let Some(value) = target.value {
            let bytes = BSTR::from_wide(&expected.text);
            if !active() {
                return Err(CHANGED);
            }
            // Any error after dispatch requires readback, never another write.
            let _ = unsafe { value.SetValue(&bytes) };
            let Some(after) = crate::find_window(w.id).filter(|a| a.pid == w.pid && a.is_focused)
            else {
                return Ok(None);
            };
            let Some(fresh) = inspect(client, &after, true) else {
                return Ok(None);
            };
            if !expected.matches(&fresh.state) || !active() {
                return Ok(None);
            }
            if fresh.state.selection != expected.selection {
                let _ = send(
                    fresh.hwnd,
                    0xb1,
                    expected.selection.0,
                    expected.selection.1 as isize,
                );
            }
        } else {
            // Some RichEdit builds expose only TextPattern. Use the same
            // verified native edit primitive as classic Notepad in this case.
            if op.range != op.before.selection {
                let _ = send(target.hwnd, 0xb1, op.range.0, op.range.1 as isize);
            }
            let Some(fresh) = inspect(client, w, true) else {
                return Ok(None);
            };
            if fresh.hwnd != target.hwnd
                || !fresh.state.matches(&op.before)
                || fresh.state.selection != op.range
                || !active()
            {
                return Ok(None);
            }
            let mut data = op.replacement.clone();
            data.push(0);
            let _ = send(fresh.hwnd, 0xc2, 1, data.as_ptr() as isize);
        }
        Ok(crate::find_window(w.id)
            .filter(|a| a.pid == w.pid && a.is_focused)
            .and_then(|a| inspect(client, &a, true))
            .and_then(|t| op.verified(&t.state)))
    })
}
