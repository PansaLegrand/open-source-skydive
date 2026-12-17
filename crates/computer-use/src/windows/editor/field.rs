//! Standard UIA Edit and Document controls, including browser-hosted fields.
//! Neither control values nor selection ranges enter the planner snapshot.
use crate::{
    buffer::{Edit, Snapshot, STALE},
    editor::Result,
    windows::uia::{current, inside, with_client},
    Rect, WindowInfo,
};
use ::windows::{
    core::BSTR,
    Win32::{
        Foundation::HWND,
        System::Ole::{
            SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetElemsize,
            SafeArrayGetLBound, SafeArrayGetUBound,
        },
        UI::{
            Accessibility::*,
            WindowsAndMessaging::{
                GetAncestor, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
                GA_ROOT, GUITHREADINFO,
            },
        },
    },
};
use std::hash::{DefaultHasher, Hash, Hasher};
pub(super) fn runtime(node: &IUIAutomationElement) -> Option<Vec<i32>> {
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

pub(super) fn text_and_selection(node: &IUIAutomationElement) -> Option<(BSTR, (usize, usize))> {
    unsafe {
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
        Some((full, selection))
    }
}
struct Field {
    node: IUIAutomationElement,
    value: IUIAutomationValuePattern,
    state: Snapshot,
}

fn inspect(client: &IUIAutomation2, w: &WindowInfo, focus: bool) -> Option<Field> {
    let hwnd = HWND(w.id as u32 as i32 as isize as *mut _);
    if !current(w, hwnd) || !crate::privacy::editable_context(w, &[]) {
        return None;
    }
    unsafe {
        let front = GetForegroundWindow() == hwnd;
        if focus && (!front || !w.is_focused) {
            return None;
        }
        let root = client.ElementFromHandle(hwnd).ok()?;
        let node = if front {
            client.GetFocusedElement().ok()?
        } else {
            // During review the native composer can own global focus. Only
            // use the selected thread's retained focus HWND, never a search
            // for a likely textbox or the first editable node in a document.
            let mut pid = 0;
            let thread = GetWindowThreadProcessId(hwnd, Some(&raw mut pid));
            if thread == 0 || pid != w.pid {
                return None;
            }
            let mut gui = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            GetGUIThreadInfo(thread, &raw mut gui).ok()?;
            if gui.hwndFocus.is_invalid() || GetAncestor(gui.hwndFocus, GA_ROOT) != hwnd {
                return None;
            }
            client.ElementFromHandle(gui.hwndFocus).ok()?
        };
        let role = node.CurrentControlType().ok()?;
        if (role != UIA_EditControlTypeId && role != UIA_DocumentControlTypeId)
            || node.CurrentIsPassword().ok()?.as_bool()
            || !node.CurrentIsEnabled().ok()?.as_bool()
            || node.CurrentIsOffscreen().ok()?.as_bool()
            || !node.CurrentIsKeyboardFocusable().ok()?.as_bool()
            || (front && !node.CurrentHasKeyboardFocus().ok()?.as_bool())
        {
            return None;
        }
        // Virtual controls may have no HWND. Prove membership by walking
        // the UIA tree back to the exact selected root before reading bytes.
        let walker = client.RawViewWalker().ok()?;
        let mut item = node.clone();
        let mut anchored = false;
        for _ in 0..32 {
            if client.CompareElements(&item, &root).ok()?.as_bool() {
                anchored = true;
                break;
            }
            if item.CurrentIsPassword().ok()?.as_bool() {
                return None;
            }
            let handle = item.CurrentNativeWindowHandle().ok()?;
            if !handle.is_invalid() && GetAncestor(handle, GA_ROOT) != hwnd {
                return None;
            }
            item = walker.GetParentElement(&item).ok()?;
        }
        if !anchored || root.CurrentProcessId().ok()? as u32 != w.pid {
            return None;
        }
        let rect = node.CurrentBoundingRectangle().ok()?;
        let bounds = Rect {
            x: rect.left.into(),
            y: rect.top.into(),
            width: f64::from(rect.right) - f64::from(rect.left),
            height: f64::from(rect.bottom) - f64::from(rect.top),
        };
        if !inside(w.bounds, bounds) {
            return None;
        }
        let meta = [
            node.CurrentName().ok()?,
            node.CurrentAutomationId().ok()?,
            node.CurrentHelpText().ok()?,
            node.CurrentAriaRole().ok()?,
            node.CurrentAriaProperties().ok()?,
            node.CurrentClassName().ok()?,
        ];
        let mut key = DefaultHasher::new();
        (
            w.pid,
            w.id,
            node.CurrentProcessId().ok()?,
            role.0,
            runtime(&node)?,
        )
            .hash(&mut key);
        for value in &meta {
            let s = String::from_utf16(value).ok()?;
            if s.len() > 1024 || !crate::privacy::editable_context(w, &[&s]) {
                return None;
            }
            s.hash(&mut key);
        }
        let value: IUIAutomationValuePattern = node.GetCurrentPatternAs(UIA_ValuePatternId).ok()?;
        if value.CurrentIsReadOnly().ok()?.as_bool() || node.CurrentIsPassword().ok()?.as_bool() {
            return None;
        }
        let (text, selection) = text_and_selection(&node)?;
        if value.CurrentValue().ok()? != text
            || !current(w, hwnd)
            || (focus && GetForegroundWindow() != hwnd)
        {
            return None;
        }
        Some(Field {
            node,
            value,
            state: Snapshot {
                document: key.finish(),
                text: text.to_vec(),
                selection,
                bounds,
            },
        })
    }
}
pub(super) fn read(w: &WindowInfo, focus: bool) -> Option<Snapshot> {
    with_client(|client| {
        inspect(client, w, focus)
            .map(|field| field.state)
            .ok_or(STALE)
    })
    .ok()
}
fn set_caret(target: &Field, expected: &Snapshot, active: &impl Fn() -> bool) -> Option<()> {
    unsafe {
        let text: IUIAutomationTextPattern =
            target.node.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let doc = text.DocumentRange().ok()?;
        let prefix = doc.Clone().ok()?;
        prefix
            .MoveEndpointByRange(
                TextPatternRangeEndpoint_End,
                &doc,
                TextPatternRangeEndpoint_Start,
            )
            .ok()?;
        let before = expected.text.get(..expected.selection.0)?;
        let units = String::from_utf16(before).ok()?.chars().count() as i32;
        prefix
            .MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, units)
            .ok()?;
        // UIA character units may combine CRLF or graphemes. Never guess.
        if &*prefix.GetText(16385).ok()? != before {
            return None;
        }
        let caret = prefix.Clone().ok()?;
        caret
            .MoveEndpointByRange(
                TextPatternRangeEndpoint_Start,
                &prefix,
                TextPatternRangeEndpoint_End,
            )
            .ok()?;
        if !active() || !target.node.CurrentHasKeyboardFocus().ok()?.as_bool() {
            return None;
        }
        caret.Select().ok()
    }
}
pub(super) fn change(
    w: &WindowInfo,
    edit: &Edit,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    with_client(|client| {
        let target = inspect(client, w, true).ok_or(STALE)?;
        if !edit.allowed(w) || target.state != edit.before {
            return Err(STALE);
        }
        let expected = edit.expected();
        let literal = BSTR::from_wide(&expected.text);
        let same = |other: &Field| unsafe {
            client
                .CompareElements(&target.node, &other.node)
                .is_ok_and(|x| x.as_bool())
        };
        let fresh = inspect(client, w, true)
            .filter(|f| same(f) && f.state == edit.before)
            .ok_or(STALE)?;
        if !active() || !edit.allowed(w) {
            return Err(STALE);
        }
        let _ = unsafe { fresh.value.SetValue(&literal) };
        let Some(after) =
            inspect(client, w, true).filter(|f| same(f) && expected.matches(&f.state))
        else {
            return Ok(None);
        };
        if after.state.selection != expected.selection
            && set_caret(&after, &expected, active).is_none()
        {
            return Ok(None);
        }
        Ok(inspect(client, w, true)
            .filter(same)
            .and_then(|f| edit.verified(&f.state)))
    })
}
