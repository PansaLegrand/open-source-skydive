//! Discovery and readback for semantic navigation and menu expansion.
use super::*;
use crate::{control_kind, has_binary_control_shape, ControlKind};

const CONTROL_MISSING: &str = "Control changed, ambiguous or unavailable. Refresh and try again.";
const CONTROL_UNSUPPORTED: &str =
    "Only native tabs, disclosure triangles and verified sample display controls are supported.";

unsafe extern "C" {
    fn AXUIElementPerformAction(el: *const c_void, action: *const c_void) -> i32;
}

fn binary_state(node: &CfOwned, kind: ControlKind) -> Option<i64> {
    // Only read numeric/boolean toggle or selection flags; never read string values.
    let from_value = unsafe { ax_attr(node.as_ptr(), "AXValue") }.and_then(|v| {
        unsafe { cf_to_i64(v.as_ptr()) }
            .or_else(|| unsafe { cf_to_bool(v.as_ptr()) }.map(i64::from))
    });
    let raw = match (kind, from_value) {
        (_, Some(v)) => Some(v),
        (ControlKind::Select, None) => unsafe { ax_attr(node.as_ptr(), "AXSelected") }
            .and_then(|v| unsafe { cf_to_bool(v.as_ptr()) })
            .map(i64::from),
        _ => None,
    }?;
    matches!(raw, 0 | 1).then_some(raw)
}

fn expected_after_state(kind: ControlKind, before: i64) -> Result<i64> {
    match (kind, before) {
        (ControlKind::Toggle, 0) => Ok(1),
        (ControlKind::Toggle, 1) => Ok(0),
        (ControlKind::Select, 0) => Ok(1),
        (ControlKind::Select, 1) => Err("That control is already selected. No action sent."),
        _ => Err("This control does not expose a verifiable binary state."),
    }
}

fn control_root(window: &WindowInfo, focus: bool) -> Result<CfOwned> {
    if window.pid == 0 || window.pid > i32::MAX as u32 || window.pid == std::process::id() {
        return Err(CONTROL_UNSUPPORTED);
    }
    let root = check_scope(window, focus)?;
    if !identity(&root, window.pid) || text(&root, "AXTitle").as_deref() != Some(&window.title) {
        return Err(CONTROL_MISSING);
    }
    Ok(root)
}

// Read directly from the node at the point of use. Only AXTitle is a
// command label, even when Guide used a fallback description for a mark.
fn navigation_node(node: &CfOwned, el: &UiElement) -> bool {
    if !crate::semantic::navigation(&el.role, &el.label)
        || text(node, "AXTitle").as_deref() != Some(&el.label)
    {
        return false;
    }
    if el.role == "AXDisclosureTriangle" {
        return true;
    }
    // AppKit tabs frequently present as radio buttons. Require actual
    // membership in the parent's AXTabs array, never a stand-alone radio.
    let Some(group) = (unsafe { ax_attr(node.as_ptr(), "AXParent") }) else {
        return false;
    };
    prepare_ax(group.as_ptr())
        && text(&group, "AXRole").as_deref() == Some("AXTabGroup")
        && children(&group, "AXTabs", 64)
            .is_some_and(|tabs| tabs.iter().filter(|t| same_node(t, node)).count() == 1)
}

fn control_state(
    window: &WindowInfo,
    root: &CfOwned,
    node: &CfOwned,
    el: &UiElement,
) -> Result<i64> {
    let kind = control_kind(&el.role).ok_or(CONTROL_UNSUPPORTED)?;
    if !has_binary_control_shape(el)
        || !inside(window.bounds, el.bounds)
        || !identity(node, window.pid)
        || !(navigation_node(node, el) || fixture::display_control(window, node, el))
        || !supports_action(node, "AXPress")
        || !unsafe { ax_attr(node.as_ptr(), "AXWindow") }
            .is_some_and(|parent| same_node(root, &parent))
        || text(node, "AXRole").as_deref() != Some(el.role.as_str())
        || unsafe { ax_bounds(node.as_ptr()) } != Some(el.bounds)
        || unsafe { ax_attr(node.as_ptr(), "AXEnabled").and_then(|v| cf_to_bool(v.as_ptr())) }
            != Some(true)
    {
        return Err(CONTROL_MISSING);
    }
    binary_state(node, kind).ok_or(CONTROL_MISSING)
}

struct Control {
    node: CfOwned,
    element: UiElement,
    state: i64,
}

fn complete_unique_scan(complete: bool, labels: &[String]) -> bool {
    let mut seen = std::collections::HashSet::new();
    complete
        && labels
            .iter()
            .all(|label| seen.insert(label.to_ascii_lowercase()))
}

fn scan_controls(window: &WindowInfo, focus: bool) -> Result<Vec<Control>> {
    let root = control_root(window, focus)?;
    let start = unsafe { CfOwned::from_retain(root.as_ptr()) }.ok_or(CONTROL_MISSING)?;
    let mut controls = Vec::new();
    let mut labels = Vec::new();
    let complete = walk_elements(window, start, |node, el| {
        if control_kind(&el.role).is_none() {
            return;
        }
        // Check uniqueness before discarding unsupported or disabled neighbors.
        labels.push(el.label.clone());
        let Ok(state) = control_state(window, &root, node, &el) else {
            return;
        };
        if let Some(node) = unsafe { CfOwned::from_retain(node.as_ptr()) } {
            controls.push(Control {
                node,
                element: el,
                state,
            });
        }
    });
    if !complete_unique_scan(complete, &labels) || !same_node(&root, &check_scope(window, focus)?) {
        return Err(CONTROL_MISSING);
    }
    Ok(controls)
}

pub(crate) fn visible_controls(window: &WindowInfo) -> Result<Vec<(UiElement, i64)>> {
    Ok(scan_controls(window, true)?
        .into_iter()
        .map(|c| (c.element, c.state))
        .collect())
}

fn find_control(window: &WindowInfo, expected_id: &str, focus: bool) -> Result<Control> {
    let mut candidates = scan_controls(window, focus)?
        .into_iter()
        .filter(|c| c.element.id == expected_id);
    let first = candidates.next().ok_or(CONTROL_MISSING)?;
    if candidates.next().is_some() {
        return Err(CONTROL_MISSING);
    }
    Ok(first)
}

pub(crate) fn review_control(window: &WindowInfo, expected_id: &str) -> Result<(UiElement, i64)> {
    let c = find_control(window, expected_id, false)?;
    Ok((c.element, c.state))
}

pub(crate) fn control_target(window: &WindowInfo, expected_id: &str) -> Result<(UiElement, i64)> {
    let c = find_control(window, expected_id, true)?;
    Ok((c.element, c.state))
}

fn press_readback(
    expected: i64,
    deadline: Instant,
    mut observe: impl FnMut() -> Option<i64>,
) -> Option<u64> {
    while Instant::now() < deadline {
        let state = observe()?;
        if state == expected && Instant::now() < deadline {
            return Some(1);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // An AXPress may still complete after this deadline. Do not unlock
    // a new write by returning a definitive mismatch on timeout.
    None
}

pub(super) fn invoke_element(
    window: &WindowInfo,
    expected_id: &str,
    expected_role: &str,
    expected_label: &str,
    expected_bounds: Rect,
    before_state: i64,
    current: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    if !crate::semantic::navigation(expected_role, expected_label)
        && fixture::display_setting(expected_role, expected_label).is_none()
    {
        return Err(CONTROL_UNSUPPORTED);
    }
    let kind = control_kind(expected_role).ok_or(CONTROL_UNSUPPORTED)?;
    let expected_after = expected_after_state(kind, before_state)?;
    let found = find_control(window, expected_id, true)?;
    if found.element.role != expected_role
        || found.element.label != expected_label
        || found.element.bounds != expected_bounds
        || found.state != before_state
    {
        return Err(CONTROL_MISSING);
    }
    let press = cf_str("AXPress").ok_or(BLOCKED)?;
    // Traversal can be slow. Check the running app, window and the exact node
    // again after discovery, including its state just before the last gate.
    let root = control_root(window, true)?;
    if control_state(window, &root, &found.node, &found.element)? != before_state {
        return Err(CONTROL_MISSING);
    }
    // Discovery uses short messaging timeouts. AppKit can take longer to
    // animate a press. The separate stop detector never waits for this call.
    if unsafe { AXUIElementSetMessagingTimeout(found.node.as_ptr(), 0.35) } != AX_ERROR_SUCCESS {
        return Err(BLOCKED);
    }
    guard(current)?;
    // SAFETY: the node and action are retained for the entire AX call.
    let response = unsafe { AXUIElementPerformAction(found.node.as_ptr(), press.as_ptr()) };
    const AX_ERROR_CANNOT_COMPLETE: i32 = -25204;
    let trace = std::env::var_os("SKY_ASSIST_TRACE").is_some();
    if trace {
        eprintln!("display press status {response}");
    }
    // A lost reply is inconclusive. Attempt a fresh read only, never a retry.
    if !matches!(response, AX_ERROR_SUCCESS | AX_ERROR_CANNOT_COMPLETE) {
        return Ok(None);
    }

    // Reacquire membership from the live window. A detached node or an
    // unchanged value after an asynchronous press cannot settle the receipt.
    let deadline = Instant::now() + Duration::from_millis(450);
    Ok(press_readback(expected_after, deadline, || {
        if !current() {
            return None;
        }
        let after = match find_control(window, expected_id, true) {
            Ok(control) => control,
            Err(_) => {
                if trace {
                    eprintln!("display readback unavailable");
                }
                return None;
            }
        };
        if after.element != found.element || !same_node(&after.node, &found.node) {
            if trace {
                eprintln!("display readback changed identity");
            }
            return None;
        }
        current().then_some(after.state)
    }))
}

fn menu_node(w: &WindowInfo, expected: &UiElement) -> Result<(CfOwned, bool)> {
    let root = check_scope(w, true)?;
    let start = unsafe { CfOwned::from_retain(root.as_ptr()) }.ok_or(CHANGED)?;
    let mut found = None;
    let mut hits = 0;
    let complete = walk_elements(w, start, |node, item| {
        if item
            .label
            .trim()
            .eq_ignore_ascii_case(expected.label.trim())
        {
            hits += 1;
        }
        if item == *expected {
            found = unsafe { CfOwned::from_retain(node.as_ptr()) };
        }
    });
    let node = found.ok_or(CHANGED)?;
    if !complete
        || hits != 1
        || !identity(&node, w.pid)
        || !inside(w.bounds, expected.bounds)
        || text(&node, "AXTitle").as_deref() != Some(expected.label.as_str())
        || !unsafe { ax_attr(node.as_ptr(), "AXWindow") }.is_some_and(|p| same_node(&p, &root))
        || !supports_action(&node, "AXPress")
        || !same_node(&root, &check_scope(w, true)?)
    {
        return Err(CHANGED);
    }
    let expanded =
        unsafe { ax_attr(node.as_ptr(), "AXExpanded").and_then(|v| cf_to_bool(v.as_ptr())) }
            .ok_or(BLOCKED)?;
    Ok((node, expanded))
}

pub(super) fn open_menu(
    w: &WindowInfo,
    el: &UiElement,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    if !crate::press::eligible(el) {
        return Err(BLOCKED);
    }
    let (node, expanded) = menu_node(w, el)?;
    if expanded {
        return Err(BLOCKED);
    }
    let press = cf_str("AXPress").ok_or(BLOCKED)?;
    if unsafe { ax_attr(node.as_ptr(), "AXEnabled").and_then(|v| cf_to_bool(v.as_ptr())) }
        != Some(true)
        || unsafe { ax_attr(node.as_ptr(), "AXExpanded").and_then(|v| cf_to_bool(v.as_ptr())) }
            != Some(false)
        || unsafe { ax_bounds(node.as_ptr()) } != Some(el.bounds)
    {
        return Err(CHANGED);
    }
    guard(active)?;
    // Exactly one native press. No coordinate fallback, even on a lost reply.
    unsafe {
        AXUIElementPerformAction(node.as_ptr(), press.as_ptr());
    }
    Ok(press_readback(
        1,
        Instant::now() + Duration::from_millis(450),
        || {
            let (now, open) = menu_node(w, el).ok()?;
            (same_node(&now, &node) && active()).then_some(i64::from(open))
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ambiguous_or_incomplete_control_scans_cannot_dispatch() {
        let labels = [
            "Show details".into(),
            "Compact".into(),
            "SHOW DETAILS".into(),
        ];
        assert!(complete_unique_scan(true, &labels[..2]));
        assert!(!complete_unique_scan(false, &labels[..2]));
        assert!(!complete_unique_scan(true, &labels));
        let w = WindowInfo {
            id: 1,
            pid: std::process::id(),
            title: "Skydive Reports".into(),
            app_name: "Skydive Reports".into(),
            bounds: Rect {
                x: 0.,
                y: 0.,
                width: 500.,
                height: 400.,
            },
            is_focused: true,
        };
        assert_eq!(visible_controls(&w), Err(CONTROL_UNSUPPORTED));
        assert_eq!(review_control(&w, "ax:1"), Err(CONTROL_UNSUPPORTED));
    }

    #[test]
    fn a_late_detached_or_unsettled_control_stays_unknown() {
        let future = Instant::now() + Duration::from_secs(2);
        assert_eq!(press_readback(1, future, || Some(1)), Some(1));
        assert_eq!(press_readback(1, future, || None), None);
        assert_eq!(press_readback(1, Instant::now(), || Some(1)), None);
        let mut states = [Some(0), None].into_iter();
        assert_eq!(press_readback(1, future, || states.next().unwrap()), None);
    }

    #[test]
    fn binary_state_transitions_reject_already_selected_and_mixed_states() {
        assert_eq!(expected_after_state(ControlKind::Toggle, 0), Ok(1));
        assert_eq!(expected_after_state(ControlKind::Toggle, 1), Ok(0));
        assert_eq!(expected_after_state(ControlKind::Select, 0), Ok(1));
        assert!(expected_after_state(ControlKind::Select, 1).is_err());
        for bad in [-1, 2, 99] {
            assert!(expected_after_state(ControlKind::Toggle, bad).is_err());
            assert!(expected_after_state(ControlKind::Select, bad).is_err());
        }
    }
    #[test]
    fn invoke_element_rejects_cancelled_guard_and_disallowed_roles_before_ax() {
        use crate::{InputActuator, SemanticDriver};
        use skydive_controller::{Controller, Mode, View};
        let window = WindowInfo {
            id: 55,
            pid: 99,
            app_name: "TextEdit".into(),
            title: "Draft".into(),
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                width: 640.0,
                height: 480.0,
            },
            is_focused: true,
        };
        let view = View {
            window: 55,
            revision: 1,
            target: 7,
        };
        let mut controller = Controller::default();
        let ticket = controller
            .arm_action(
                1,
                Mode::Act,
                view,
                1,
                SemanticAction {
                    window: window.clone(),
                    op: SemanticOp::InvokeElement {
                        element_id: "ax:deadbeef".into(),
                        role: "AXDisclosureTriangle".into(),
                        label: "Navigation".into(),
                        bounds: window.bounds,
                        before_state: 0,
                    },
                },
            )
            .unwrap();
        let permit = controller.authorize(ticket, view).ok().unwrap();
        assert_eq!(SemanticDriver(|| false).execute(permit), Err(STOPPED));

        // Disallowed role (e.g. arbitrary AXButton) is rejected even before window lookup.
        assert_eq!(
            invoke_element(
                &window,
                "ax:deadbeef",
                "AXButton",
                "Delete",
                window.bounds,
                0,
                &|| true
            ),
            Err(CONTROL_UNSUPPORTED)
        );
    }
}
