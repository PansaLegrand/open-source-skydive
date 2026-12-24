//! Focused, single-window AX attribute operations. No mouse or keyboard synthesis.
//! Only the local host may provide a permit. No OS write is retried.
use super::*;
use crate::{SemanticAction, SemanticOp};
use skydive_controller::ActionPermit;
use std::time::{Duration, Instant};

mod buffer;
mod controls;
mod finder;
mod fixture;
mod keyboard;
mod pointer;
mod resize;
mod scroll;

// Re-export observations only. All semantic writes go through
// execute_semantic, which owns the permit and takeover check.
pub(crate) use buffer::{read_buffer, verify_pages_body};
pub(crate) use controls::{
    control_target, focus_field, press_element, review_control, visible_controls,
};
pub(crate) use finder::{review_choices, review_rows, row_target, tracked_row, visible_rows};
pub(crate) use keyboard::{press_key, type_text};
pub(crate) use scroll::read_scroll;

type Result<T> = std::result::Result<T, &'static str>;
const CHANGED: &str = "Window changed or is no longer focused. Check the selected target.";
const BLOCKED: &str = "This AX attribute is read-only or unavailable.";
const STOPPED: &str = "Cancelled before dispatch.";

unsafe extern "C" {
    pub(super) fn skydive_list_owner(pid: i32) -> i32;
    fn skydive_discrete_age() -> f64;
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
    fn CFEqual(a: *const c_void, b: *const c_void) -> u8;
    fn AXValueCreate(typ: u32, value: *const c_void) -> *const c_void;
    fn AXUIElementIsAttributeSettable(el: *const c_void, attr: *const c_void, ok: *mut u8) -> i32;
    fn AXUIElementSetAttributeValue(
        el: *const c_void,
        attr: *const c_void,
        value: *const c_void,
    ) -> i32;
    fn AXUIElementCopyActionNames(el: *const c_void, names: *mut *const c_void) -> i32;
}

// Combined-session state deliberately over-counts unrecognized synthetic events.
// Do not read key codes, coordinates, characters or clipboard contents.
pub(crate) fn pointer_activation() -> bool {
    unsafe {
        let age =
            |kind| CGEventSourceSecondsSinceLastEventType(CG_EVENT_SOURCE_COMBINED_SESSION, kind);
        age(1).min(age(2)) < age(10)
    }
}
pub(crate) fn activation_age_ms() -> Option<u64> {
    if !event_access() {
        return None;
    }
    // Mouse-down, mouse-up and key-down timestamps, including trackpad
    // taps and keyboard shortcuts. No key code or character collection.
    [1u32, 2, 10]
        .into_iter()
        .filter_map(|kind| {
            let age = unsafe {
                CGEventSourceSecondsSinceLastEventType(CG_EVENT_SOURCE_COMBINED_SESSION, kind)
            };
            (age.is_finite() && age >= 0.).then_some((age * 1000.) as u64)
        })
        .min()
}
pub(crate) fn physical_input_age_ms() -> Option<u64> {
    if !event_access() {
        return None;
    }
    // Query discrete physical hardware HID events (`skydive_discrete_age`:
    // real keystrokes, modifier presses, clicks, drags, scrolls, tablet)
    // rather than `u32::MAX` (`kCGAnyInputEventType`), which falsely resets on
    // WindowServer focus handoffs and 1px resting-finger trackpad micro-drift.
    // Active pointer-travel takeover (> 18pt) is checked via `Gesture` during
    // dispatch.
    let age = unsafe { skydive_discrete_age() };
    if !age.is_finite() || age < 0.0 {
        return None;
    }
    Some((age * 1000.0) as u64)
}

fn same_view(expected: &WindowInfo, observed: &WindowInfo) -> bool {
    let title_ok = expected.same_title(observed)
        || (!observed.title.trim().is_empty() && !crate::privacy::sensitive(&observed.title));
    observed.id == expected.id
        && observed.pid == expected.pid
        && title_ok
        && observed.app_name == expected.app_name
        && observed.bounds == expected.bounds
}

fn check_scope(expected: &WindowInfo, focus: bool) -> Result<CfOwned> {
    let window = list_windows(std::process::id())
        .into_iter()
        .find_map(|mut w| {
            if w.id == expected.id && w.pid == expected.pid {
                fill_missing_title(&mut w);
            }
            (same_view(expected, &w) && (!focus || w.is_focused)).then_some(w)
        })
        .ok_or(CHANGED)?;
    let root = ax_root(&window).ok_or(CHANGED)?;
    let subrole = unsafe { ax_string(root.as_ptr(), "AXSubrole") };
    if !matches!(
        subrole.as_deref(),
        Some("AXStandardWindow" | "AXDialog" | "AXSystemDialog" | "AXFloatingWindow")
    ) {
        return Err(CHANGED);
    }
    Ok(root)
}

pub(super) fn writable(el: &CfOwned, key: &str) -> Result<CfOwned> {
    let key = cf_str(key).ok_or(BLOCKED)?;
    let mut settable = 0;
    let status =
        unsafe { AXUIElementIsAttributeSettable(el.as_ptr(), key.as_ptr(), &raw mut settable) };
    if status == AX_ERROR_SUCCESS && settable != 0 {
        Ok(key)
    } else {
        Err(BLOCKED)
    }
}

pub(super) fn children(el: &CfOwned, attr: &str, max: usize) -> Option<Vec<CfOwned>> {
    // SAFETY: the copied array outlives iteration and each returned object is retained.
    unsafe {
        let a = ax_attr(el.as_ptr(), attr)?;
        if CFGetTypeID(a.as_ptr()) != CFArrayGetTypeID() {
            return None;
        }
        let n = usize::try_from(CFArrayGetCount(a.as_ptr())).ok()?;
        if n > max {
            return None;
        }
        (0..n)
            .map(|i| {
                let p = CFArrayGetValueAtIndex(a.as_ptr(), i as isize);
                if !prepare_ax(p) {
                    return None;
                }
                CfOwned::from_retain(p)
            })
            .collect()
    }
}

fn text(el: &CfOwned, key: &str) -> Option<String> {
    unsafe { ax_string(el.as_ptr(), key) }
}

pub(super) fn same_node(a: &CfOwned, b: &CfOwned) -> bool {
    unsafe { CFEqual(a.as_ptr(), b.as_ptr()) != 0 }
}

pub(super) fn supports_action(node: &CfOwned, expected: &str) -> bool {
    let mut raw: *const c_void = std::ptr::null();
    // SAFETY: node is a validated AXUIElement; the returned array is owned and released.
    if unsafe { AXUIElementCopyActionNames(node.as_ptr(), &raw mut raw) } != AX_ERROR_SUCCESS {
        return false;
    }
    let Some(array) = (unsafe { CfOwned::from_create(raw) }) else {
        return false;
    };
    if unsafe { CFGetTypeID(array.as_ptr()) != CFArrayGetTypeID() } {
        return false;
    }
    let count = unsafe { CFArrayGetCount(array.as_ptr()) }.min(64);
    for i in 0..count {
        let item = unsafe { CFArrayGetValueAtIndex(array.as_ptr(), i) };
        if unsafe { cf_to_string(item) }.as_deref() == Some(expected) {
            return true;
        }
    }
    false
}

fn inside(outer: Rect, inner: Rect) -> bool {
    inner.is_valid()
        && inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

fn identity(element: &CfOwned, expected: u32) -> bool {
    let mut id = 0;
    // SAFETY: all callers supply a validated UI element.
    unsafe {
        AXUIElementGetPid(element.as_ptr(), &raw mut id) == AX_ERROR_SUCCESS
            && id > 0
            && id as u32 == expected
    }
}

fn guard(current: &impl Fn() -> bool) -> Result<()> {
    if !current() || !event_access() {
        return Err(STOPPED);
    }
    Ok(())
}

enum Attribute {
    Pending,
    Applied,
    Mismatch,
}

fn post(
    el: &CfOwned,
    key: &CfOwned,
    value: &CfOwned,
    current: &impl Fn() -> bool,
    read: impl FnMut() -> Option<Attribute>,
) -> Result<Option<u64>> {
    guard(current)?;
    // SAFETY: referenced values and attribute keys are owned for this entire,
    // synchronous AX call. Any subsequent error is an uncertain outcome.
    if unsafe { AXUIElementSetAttributeValue(el.as_ptr(), key.as_ptr(), value.as_ptr()) }
        != AX_ERROR_SUCCESS
    {
        return Ok(None);
    }
    Ok(attribute_readback(
        Instant::now() + Duration::from_millis(250),
        current,
        read,
    ))
}

fn live_before(deadline: Instant, current: &impl Fn() -> bool) -> bool {
    current() && Instant::now() < deadline
}

// An acknowledged setter can complete asynchronously. A timeout or a
// sample collected across takeover proves neither success nor mismatch.
fn attribute_readback(
    deadline: Instant,
    current: &impl Fn() -> bool,
    mut read: impl FnMut() -> Option<Attribute>,
) -> Option<u64> {
    while live_before(deadline, current) {
        let observed = read()?;
        if !live_before(deadline, current) {
            return None;
        }
        match observed {
            Attribute::Applied => return Some(1),
            Attribute::Mismatch => return Some(0),
            Attribute::Pending => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    None
}

// Both values have millisecond precision. Equal timestamps are ambiguous.
fn no_takeover(input_age_ms: Option<u64>, elapsed: Duration) -> bool {
    input_age_ms.is_some_and(|age| u128::from(age) > elapsed.as_millis())
}

/// Err = rejected before the AX write. Ok(None) = may have been sent and
/// must be reconciled. Ok(Some(0/1)) = independent mismatch/success.
pub(crate) fn execute_semantic(
    permit: ActionPermit<SemanticAction>,
    current: impl Fn() -> bool,
) -> Result<Option<u64>> {
    // Include time in the first permission check and any slow AX lookups.
    let started = Instant::now();
    guard(&current)?;
    if permit.view().window != permit.operation().window.id {
        return Err(CHANGED);
    }
    let action = permit.into_operation();
    let gesture = crate::focus::Gesture::capture();
    let still_current = || {
        current()
            && no_takeover(physical_input_age_ms(), started.elapsed())
            && gesture
                .as_ref()
                .is_none_or(|g| g.check_active_takeover() == Some(true))
    };
    match action.op {
        SemanticOp::Edit(op) => buffer::edit(&action.window, &op, &still_current),
        SemanticOp::Press(el) => controls::press_element(&action.window, &el, &still_current),
        SemanticOp::FocusField(el) => controls::focus_field(&action.window, &el, &still_current),
        SemanticOp::PressKey(chord) => keyboard::press_key(&action.window, &chord, &still_current),
        SemanticOp::TypeText(input) => keyboard::type_text(&action.window, &input, &still_current),
        SemanticOp::ClickPoint(click) => {
            pointer::click_point(&action.window, &click, &still_current)
        }
        SemanticOp::RightClickPoint(click) => {
            pointer::right_click_point(&action.window, &click, &still_current)
        }
        SemanticOp::DragPoint(drag) => pointer::drag_point(&action.window, &drag, &still_current),
        SemanticOp::Scroll(op) => scroll::step(&action.window, &op, &still_current),
        SemanticOp::SelectRow {
            name,
            bounds,
            binding,
        } => finder::select(&action.window, &name, bounds, binding, &still_current),
        SemanticOp::Resize { width } => resize::set_width(&action.window, width, &still_current),
        SemanticOp::InvokeElement {
            element_id,
            role,
            label,
            bounds,
            before_state,
        } => controls::invoke_element(
            &action.window,
            &element_id,
            &role,
            &label,
            bounds,
            before_state,
            &still_current,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_prevents_any_accessibility_query() {
        assert_eq!(guard(&|| false), Err(STOPPED));
    }

    #[test]
    fn stale_or_missing_takeover_evidence_blocks_the_last_gate() {
        let elapsed = Duration::from_millis(320);
        assert!(no_takeover(Some(321), elapsed));
        for age in [None, Some(0), Some(104), Some(320)] {
            assert_eq!(guard(&|| no_takeover(age, elapsed)), Err(STOPPED));
        }
    }
}

#[cfg(test)]
mod receipt_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_timed_out_setter_cannot_claim_success_or_a_definitive_mismatch() {
        assert_eq!(
            attribute_readback(Instant::now(), &|| true, || Some(Attribute::Applied)),
            None
        );
        assert_eq!(
            attribute_readback(Instant::now(), &|| true, || Some(Attribute::Mismatch)),
            None
        );
    }

    #[test]
    fn only_fresh_definitive_evidence_settles_an_attribute_write() {
        let deadline = Instant::now() + Duration::from_secs(5);
        assert_eq!(
            attribute_readback(deadline, &|| true, || Some(Attribute::Applied)),
            Some(1)
        );
        assert_eq!(
            attribute_readback(deadline, &|| true, || Some(Attribute::Mismatch)),
            Some(0)
        );
        assert_eq!(attribute_readback(deadline, &|| true, || None), None);
    }

    #[test]
    fn takeover_during_an_attribute_query_leaves_the_effect_unresolved() {
        let active = Cell::new(true);
        let result = attribute_readback(
            Instant::now() + Duration::from_secs(5),
            &|| active.get(),
            || {
                active.set(false);
                Some(Attribute::Applied)
            },
        );
        assert_eq!(result, None);
    }
}
