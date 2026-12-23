//! Scoped Windows UIA mutations, tab/scroll queries, focus verification, and
//! physical-coordinate hit-test vetoes. All COM objects stay apartment-local.
use super::{client, current, inspect, visit, Tab, Target, Visit, DEADLINE};
use crate::{Rect, UiElement, WindowInfo};
use ::windows::Win32::{
    Foundation::{HWND, POINT},
    System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
    UI::Accessibility::{
        ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded, IUIAutomation2,
        IUIAutomationElement, IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
        IUIAutomationRangeValuePattern, OrientationType_Vertical, UIA_ComboBoxControlTypeId,
        UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_ExpandCollapsePatternId,
        UIA_GroupControlTypeId, UIA_ImageControlTypeId, UIA_InvokePatternId, UIA_PaneControlTypeId,
        UIA_RangeValuePatternId, UIA_TextControlTypeId, UIA_WindowControlTypeId,
        UIA_CONTROLTYPE_ID,
    },
};
use std::time::{Duration, Instant};

const LOST: &str = "The selected native tab is no longer available.";

// The synchronous Assist worker owns the COM objects until readback.
// Never put a mutation in the observation worker's job queue.
pub(in crate::windows) fn with_client<T>(
    f: impl FnOnce(&IUIAutomation2) -> Result<T, &'static str>,
) -> Result<T, &'static str> {
    let _pixels = super::super::resize::PhysicalPixels::enter().ok_or(LOST)?;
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
    if focused && unsafe { super::super::GetForegroundWindow() } as u32 as u64 != w.id {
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

pub(in crate::windows) fn select(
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
            && super::super::physical_input_age_ms()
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
        let Some(Visit::Emit(check)) = visit(&before.node, w, before.path, deadline, false, false)
        else {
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
                || super::super::GetForegroundWindow() != hwnd.0 as isize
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
    let (element, node, path, in_doc) = bar.found?;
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
            || !matches!(
                visit(&node, w, path, deadline, false, in_doc)?,
                Visit::Emit(item) if item == element
            )
            || !current(w, HWND(w.id as u32 as i32 as isize as *mut _))
            || super::super::GetForegroundWindow() as u32 as u64 != w.id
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

pub(in crate::windows) fn scroll(
    w: &WindowInfo,
    op: &crate::Scroll,
    active: impl Fn() -> bool,
) -> Result<Option<u64>, &'static str> {
    let start = Instant::now();
    let valid = || {
        active()
            && super::super::physical_input_age_ms()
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
                || super::super::GetForegroundWindow() as u32 as u64 != w.id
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

pub(in crate::windows) fn press(
    w: &WindowInfo,
    item: &UiElement,
    active: impl Fn() -> bool,
) -> Result<Option<u64>, &'static str> {
    let _ = super::super::priority_sample();
    let start = Instant::now();
    let valid = || {
        active()
            && super::super::physical_input_age_ms()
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
            let (actual, node, path, in_doc) = target.found?;
            if actual != *item {
                return None;
            }
            unsafe {
                if !node.CurrentIsEnabled().ok()?.as_bool()
                    || !matches!(
                        visit(&node, w, path, deadline, false, in_doc)?,
                        Visit::Emit(el) if el == actual
                    )
                    || super::super::GetForegroundWindow() as u32 as u64 != w.id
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
                    || super::super::GetForegroundWindow() as u32 as u64 != w.id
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
            if !current(w, hwnd)
                || super::super::GetForegroundWindow() != hwnd.0 as isize
                || !valid()
            {
                return Err(LOST);
            }
            let before_windows = super::super::list_windows(std::process::id())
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
                super::super::input::click_center(w, actual.bounds, &valid)?;
            } else {
                return Err(LOST);
            }

            let deadline = Instant::now() + Duration::from_millis(5000);
            while Instant::now() < deadline {
                if !valid() {
                    return Ok(None);
                }
                if super::super::group::current_menu(w) {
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
                let now_windows = super::super::list_windows(std::process::id());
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
pub(in crate::windows) fn is_password_focused() -> bool {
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
pub(super) fn should_veto_hit(
    ty: Option<UIA_CONTROLTYPE_ID>,
    password: bool,
    label: Option<&str>,
) -> bool {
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
        Some(UIA_EditControlTypeId | UIA_ComboBoxControlTypeId) => {
            crate::privacy::sensitive_field(trimmed)
        }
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
pub(in crate::windows) fn hit_test_veto(x: i32, y: i32) -> bool {
    let _ = Rect::is_valid;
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
pub(in crate::windows) fn focus_element(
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
        let (actual, node, _, _) = target.found.ok_or(LOST)?;
        if actual != *expected {
            return Err(LOST);
        }
        unsafe {
            if !node.CurrentIsPassword().is_ok_and(|b| !b.as_bool())
                || !node.CurrentIsEnabled().is_ok_and(|b| b.as_bool())
                || super::super::GetForegroundWindow() as u32 as u64 != w.id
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
