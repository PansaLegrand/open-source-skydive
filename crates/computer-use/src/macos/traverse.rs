//! macOS AXUIElement traversal, lazy enhanced-UI activation for Chromium/Electron
//! processes, accessible-name fallback for web links/buttons, and local AXURL reads.
use super::{
    actions, ax_attr, ax_attr_result, ax_bounds, ax_string, cf_str, cf_to_string, element_enabled,
    element_id, is_interactive_role, prepare_ax, CFArrayGetCount, CFArrayGetTypeID,
    CFArrayGetValueAtIndex, CFGetTypeID, CFHash, CfOwned, UiElement, WindowInfo, AX_ERROR_SUCCESS,
};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::time::{Duration, Instant};

const AX_ERROR_ATTRIBUTE_UNSUPPORTED: i32 = -25205;
const AX_ERROR_NO_VALUE: i32 = -25212;

extern "C" {
    static kCFBooleanTrue: *const c_void;
    fn CFURLGetTypeID() -> usize;
    fn CFURLGetString(url: *const c_void) -> *const c_void;
    fn AXUIElementPerformAction(element: *const c_void, action: *const c_void) -> i32;
    fn AXUIElementSetAttributeValue(
        el: *const c_void,
        attr: *const c_void,
        value: *const c_void,
    ) -> i32;
    fn AXUIElementCopyElementAtPosition(
        application: *const c_void,
        x: f32,
        y: f32,
        element: *mut *const c_void,
    ) -> i32;
    fn skydive_activate_pid(pid: i32);
}

fn detect_layer(node: &CfOwned, role: &str) -> Option<&'static str> {
    match role {
        "AXMenu" => Some("menu"),
        "AXPopover" => Some("popover"),
        "AXSheet" => Some("sheet"),
        "AXDialog" => Some("dialog"),
        _ => {
            let sub = unsafe { ax_string(node.as_ptr(), "AXSubrole") };
            matches!(
                sub.as_deref(),
                Some(
                    "AXDialog"
                        | "AXSystemDialog"
                        | "AXApplicationDialog"
                        | "AXApplicationAlertDialog"
                )
            )
            .then_some("dialog")
        }
    }
}

fn is_dialog_layer(layer: Option<&'static str>, role: &str, node: &CfOwned) -> bool {
    matches!(layer, Some("sheet" | "dialog"))
        || matches!(role, "AXSheet" | "AXDialog")
        || matches!(
            unsafe { ax_string(node.as_ptr(), "AXSubrole") }.as_deref(),
            Some(
                "AXDialog" | "AXSystemDialog" | "AXApplicationDialog" | "AXApplicationAlertDialog"
            )
        )
}

/// Bounded walk (`<= 48` nodes) of a dialog/sheet's title and `AXStaticText`
/// content (skipping secure fields) so buttons like `"OK"` inside destructive
/// or payment modals inherit consequential risk.
pub(crate) fn collect_dialog_text(dialog: &CfOwned) -> String {
    let mut parts = Vec::new();
    if let Some(title) = unsafe {
        ax_string(dialog.as_ptr(), "AXTitle")
            .or_else(|| ax_string(dialog.as_ptr(), "AXDescription"))
    } {
        let t = title.trim();
        if !t.is_empty() {
            parts.push(t.to_owned());
        }
    }
    if let Some(start) = unsafe { CfOwned::from_retain(dialog.as_ptr()) } {
        let mut stack = vec![(start, 0usize)];
        let mut seen = 0usize;
        while let Some((cur, depth)) = stack.pop() {
            if seen >= 48 || parts.iter().map(String::len).sum::<usize>() >= 240 {
                break;
            }
            seen += 1;
            if depth > 0 {
                if !prepare_ax(cur.as_ptr()) {
                    continue;
                }
                let role = unsafe { ax_string(cur.as_ptr(), "AXRole") }.unwrap_or_default();
                if role == "AXSecureTextField"
                    || unsafe { ax_string(cur.as_ptr(), "AXSubrole") }.as_deref()
                        == Some("AXSecureTextField")
                {
                    continue;
                }
                if role == "AXStaticText" {
                    if let Some(v) = unsafe {
                        ax_string(cur.as_ptr(), "AXValue")
                            .or_else(|| ax_string(cur.as_ptr(), "AXTitle"))
                    } {
                        let clean = v.split_whitespace().collect::<Vec<_>>().join(" ");
                        if !clean.is_empty() && !parts.contains(&clean) {
                            parts.push(clean);
                        }
                    }
                }
            }
            if depth >= 6 {
                continue;
            }
            let Ok(children) = (unsafe { ax_attr_result(cur.as_ptr(), "AXChildren") }) else {
                continue;
            };
            if unsafe { CFGetTypeID(children.as_ptr()) != CFArrayGetTypeID() } {
                continue;
            }
            let count = unsafe { CFArrayGetCount(children.as_ptr()) }.min(16);
            for i in (0..count).rev() {
                let ptr = unsafe { CFArrayGetValueAtIndex(children.as_ptr(), i) };
                if let Some(child) = unsafe { CfOwned::from_retain(ptr) } {
                    stack.push((child, depth + 1));
                }
            }
        }
    }
    parts.join(" ").chars().take(240).collect()
}

#[derive(Clone, Default)]
struct WalkContext {
    in_web: bool,
    layer: Option<&'static str>,
    dialog_risk: bool,
    ancestor_name: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) struct WalkBudget {
    pub max_depth: usize,
    pub max_nodes: usize,
    pub max_elements: usize,
    pub max_children: isize,
    pub limit: Duration,
    pub prioritize_web: bool,
}

impl WalkBudget {
    pub const STRICT: Self = Self {
        max_depth: 12,
        max_nodes: 240,
        max_elements: 60,
        max_children: 48,
        limit: Duration::from_millis(400),
        prioritize_web: false,
    };

    pub const RICH: Self = Self {
        max_depth: 36,
        max_nodes: 4000,
        max_elements: 260,
        max_children: 160,
        limit: Duration::from_millis(1400),
        prioritize_web: true,
    };
}

/// Ensure `AXManualAccessibility` and `AXEnhancedUserInterface` are active on
/// `app` so Chromium, Electron and WebView processes expose their live DOM
/// (`AXWebArea`) accessibility tree even across newly opened tabs or idle resets.
/// Returns `true` when accessibility was freshly activated on this call.
pub(super) fn ensure_enhanced_ui(app: *const c_void, _pid: u32) -> bool {
    let already_manual = unsafe {
        ax_attr(app, "AXManualAccessibility").and_then(|v| super::cf_to_bool(v.as_ptr()))
    } == Some(true);
    let already_enhanced = unsafe {
        ax_attr(app, "AXEnhancedUserInterface").and_then(|v| super::cf_to_bool(v.as_ptr()))
    } == Some(true);
    if !already_manual {
        if let Some(attr) = cf_str("AXManualAccessibility") {
            unsafe {
                let _ = AXUIElementSetAttributeValue(app, attr.as_ptr(), kCFBooleanTrue);
            }
        }
    }
    if !already_enhanced {
        if let Some(attr) = cf_str("AXEnhancedUserInterface") {
            // SAFETY: `app` is a validated AXUIElement; `kCFBooleanTrue` is a static CFBoolean.
            unsafe {
                let _ = AXUIElementSetAttributeValue(app, attr.as_ptr(), kCFBooleanTrue);
            }
        }
    }
    !(already_manual || already_enhanced)
}

/// Request frontmost activation for a specific child process PID via AppKit
/// (`NSRunningApplication.activate` with `yieldActivation` on macOS 14+) plus
/// Accessibility (`AXFrontmost` and `AXRaise`) so Chrome/target windows gain
/// real keyboard focus reliably under macOS Cooperative Window Activation.
pub(crate) fn focus_pid(pid: u32) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    let Ok(raw_pid) = i32::try_from(pid) else {
        return;
    };
    unsafe {
        skydive_activate_pid(raw_pid);
    }
    let Some(app) = (unsafe { CfOwned::from_create(super::AXUIElementCreateApplication(raw_pid)) })
    else {
        return;
    };
    let _ = unsafe { super::AXUIElementSetMessagingTimeout(app.as_ptr(), 0.25) };
    if let Some(attr) = cf_str("AXFrontmost") {
        unsafe {
            let _ = AXUIElementSetAttributeValue(app.as_ptr(), attr.as_ptr(), kCFBooleanTrue);
        }
    }
    if let Some(win) = unsafe { ax_attr(app.as_ptr(), "AXFocusedWindow") } {
        if let Some(raise) = cf_str("AXRaise") {
            unsafe {
                let _ = AXUIElementPerformAction(win.as_ptr(), raise.as_ptr());
            }
        }
    }
}

/// Extract the first visible static text label inside a link/button container
/// when the element itself has no `AXTitle` or `AXDescription` (common in web DOMs).
fn descendant_label(node: &CfOwned) -> Option<String> {
    let mut stack = vec![(unsafe { CfOwned::from_retain(node.as_ptr()) }?, 0usize)];
    let mut visited = 0usize;
    while let Some((cur, depth)) = stack.pop() {
        if visited >= 16 {
            break;
        }
        visited += 1;
        if depth > 0 {
            if !prepare_ax(cur.as_ptr()) {
                continue;
            }
            let role = unsafe { ax_string(cur.as_ptr(), "AXRole") }.unwrap_or_default();
            if matches!(
                role.as_str(),
                "AXSecureTextField" | "AXTextField" | "AXTextArea" | "AXWebArea"
            ) {
                continue;
            }
            if matches!(role.as_str(), "AXStaticText" | "AXHeading") {
                if let Some(text) = unsafe {
                    ax_string(cur.as_ptr(), "AXValue")
                        .or_else(|| ax_string(cur.as_ptr(), "AXTitle"))
                        .or_else(|| ax_string(cur.as_ptr(), "AXDescription"))
                } {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.chars().take(120).collect());
                    }
                }
            }
        }
        if depth >= 3 {
            continue;
        }
        let Ok(children) = (unsafe { ax_attr_result(cur.as_ptr(), "AXChildren") }) else {
            continue;
        };
        if unsafe { CFGetTypeID(children.as_ptr()) != CFArrayGetTypeID() } {
            continue;
        }
        let count = unsafe { CFArrayGetCount(children.as_ptr()) }.min(12);
        for i in (0..count).rev() {
            let ptr = unsafe { CFArrayGetValueAtIndex(children.as_ptr(), i) };
            if let Some(child) = unsafe { CfOwned::from_retain(ptr) } {
                stack.push((child, depth + 1));
            }
        }
    }
    None
}

fn should_prioritize(node: &CfOwned, role: &str, inside_web: bool) -> bool {
    if detect_layer(node, role).is_some() {
        return true;
    }
    if !inside_web {
        return matches!(
            role,
            "AXToolbar" | "AXWebArea" | "AXDocument" | "AXScrollArea" | "AXSplitGroup"
        );
    }
    // Prioritize form inputs and top search/banner landmarks so pages with
    // hundreds of main-feed links (like YouTube or e-commerce grids) never
    // exhaust `max_elements` before visiting the header search bar, while
    // letting main content walk in natural top-to-bottom BFS order.
    if matches!(
        role,
        "AXSearchField" | "AXTextField" | "AXComboBox" | "AXTextArea"
    ) {
        return true;
    }
    if role == "AXGroup" {
        return matches!(
            unsafe { ax_string(node.as_ptr(), "AXSubrole") }.as_deref(),
            Some("AXLandmarkSearch" | "AXLandmarkBanner")
        );
    }
    false
}

fn should_skip_for_web(node: &CfOwned, role: &str, inside_web: bool) -> bool {
    if !inside_web {
        return role == "AXMenuBar";
    }
    role == "AXGroup"
        && matches!(
            unsafe { ax_string(node.as_ptr(), "AXSubrole") }.as_deref(),
            Some("AXLandmarkContentInfo")
        )
}

pub(super) struct WalkReport {
    pub complete: bool,
    pub web_elements: usize,
}

pub(super) fn walk_with_budget(
    window: &WindowInfo,
    root: CfOwned,
    budget: WalkBudget,
    mut visit: impl FnMut(&CfOwned, UiElement),
) -> WalkReport {
    let started = Instant::now();
    let mut complete = true;
    let mut web_elements = 0usize;
    let mut emitted = 0usize;
    let mut visited = 0usize;
    let mut queue = VecDeque::new();
    queue.push_back((root, String::from("0"), 0usize, WalkContext::default()));

    while let Some((node, path, depth, ctx)) = queue.pop_front() {
        if visited >= budget.max_nodes
            || emitted >= budget.max_elements
            || started.elapsed() >= budget.limit
        {
            return WalkReport {
                complete: false,
                web_elements,
            };
        }
        visited += 1;
        if !prepare_ax(node.as_ptr()) {
            complete = false;
            continue;
        }
        let role = unsafe { ax_string(node.as_ptr(), "AXRole") }.unwrap_or_default();
        if role.is_empty() {
            complete = false;
        }
        let own_layer = if depth > 0 {
            detect_layer(&node, &role)
        } else {
            None
        };
        let active_layer = own_layer.or(ctx.layer);
        let dialog_risk = ctx.dialog_risk
            || (depth > 0
                && is_dialog_layer(own_layer, &role, &node)
                && crate::semantic::dialog_text_is_consequential(&collect_dialog_text(&node)));
        let inside_web = ctx.in_web || role == "AXWebArea";
        let next_ancestor = if matches!(role.as_str(), "AXWindow" | "AXWebArea" | "AXScrollArea") {
            ctx.ancestor_name.clone()
        } else {
            unsafe {
                ax_string(node.as_ptr(), "AXTitle")
                    .or_else(|| ax_string(node.as_ptr(), "AXDescription"))
            }
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.is_empty() && s.chars().count() <= 64)
            .or_else(|| ctx.ancestor_name.clone())
        };
        if role == "AXSecureTextField"
            || (role == "AXTextField"
                && unsafe { ax_string(node.as_ptr(), "AXSubrole") }.as_deref()
                    == Some("AXSecureTextField"))
        {
            visit(&node, crate::privacy::marker(window));
            continue;
        }
        if is_interactive_role(&role)
            || (role == "AXRow"
                && matches!(
                    unsafe { actions::skydive_list_owner(window.pid as i32) },
                    1 | 2
                ))
        {
            if let Some(bounds) = unsafe { ax_bounds(node.as_ptr()) } {
                let sizable =
                    !budget.prioritize_web || (bounds.width >= 4.0 && bounds.height >= 4.0);
                if sizable && (active_layer.is_some() || bounds.intersects(window.bounds)) {
                    let title = unsafe { ax_string(node.as_ptr(), "AXTitle") };
                    if crate::control_kind(&role).is_some()
                        && title.as_ref().is_none_or(|s| s.chars().count() > 120)
                    {
                        complete = false;
                    }
                    let identifier = unsafe {
                        ax_string(node.as_ptr(), "AXIdentifier")
                            .or_else(|| ax_string(node.as_ptr(), "AXDOMIdentifier"))
                    };
                    let is_field = matches!(
                        role.as_str(),
                        "AXSearchField" | "AXTextField" | "AXComboBox" | "AXTextArea"
                    );
                    let mut label = unsafe {
                        title
                            .or_else(|| ax_string(node.as_ptr(), "AXDescription"))
                            .or_else(|| ax_string(node.as_ptr(), "AXPlaceholderValue"))
                            .or_else(|| {
                                (budget.prioritize_web
                                    && matches!(
                                        role.as_str(),
                                        "AXLink"
                                            | "AXButton"
                                            | "AXMenuItem"
                                            | "AXMenuBarItem"
                                            | "AXTab"
                                            | "AXTabButton"
                                            | "AXToolbarButton"
                                    ))
                                .then(|| descendant_label(&node))
                                .flatten()
                            })
                            .or_else(|| ax_string(node.as_ptr(), "AXHelp"))
                            .or_else(|| {
                                is_field
                                    .then(|| identifier.clone())
                                    .flatten()
                                    .filter(|id| !id.trim().is_empty())
                            })
                            .or_else(|| {
                                (budget.prioritize_web && !is_field)
                                    .then(|| ctx.ancestor_name.clone())
                                    .flatten()
                            })
                            .or_else(|| ax_string(node.as_ptr(), "AXRoleDescription"))
                    }
                    .unwrap_or_else(|| role.trim_start_matches("AX").to_owned());
                    label = label.split_whitespace().collect::<Vec<_>>().join(" ");
                    let skip_empty_link = budget.prioritize_web
                        && role == "AXLink"
                        && (label.is_empty() || label.eq_ignore_ascii_case("link"));
                    if !skip_empty_link {
                        let native = unsafe { CFHash(node.as_ptr()) };
                        let base_id =
                            element_id(window, &path, &role, &label, identifier.as_deref(), native);
                        let id = if let (Some(layer), Some(hex)) = (
                            active_layer.filter(|_| budget.prioritize_web),
                            base_id.strip_prefix("ax:"),
                        ) {
                            format!("ax:{layer}_{hex}")
                        } else {
                            base_id
                        };
                        let blocked_by_dialog = dialog_risk
                            && matches!(
                                role.as_str(),
                                "AXButton" | "AXMenuItem" | "AXToolbarButton" | "AXLink"
                            )
                            && !crate::semantic::backs_out_label(&label);
                        let enabled = !blocked_by_dialog && element_enabled(&node, &role);
                        let value = if budget.prioritize_web
                            && matches!(
                                role.as_str(),
                                "AXTextField"
                                    | "AXSearchField"
                                    | "AXComboBox"
                                    | "AXPopUpButton"
                                    | "AXSlider"
                            )
                            && !crate::privacy::sensitive(&label)
                        {
                            unsafe { ax_string(node.as_ptr(), "AXValue") }
                                .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
                                .filter(|v| !v.is_empty() && !crate::privacy::sensitive(v))
                                .map(|v| v.chars().take(120).collect())
                        } else {
                            None
                        };
                        emitted += 1;
                        if inside_web {
                            web_elements += 1;
                        }
                        visit(
                            &node,
                            UiElement {
                                id,
                                role: role.clone(),
                                label: label.chars().take(120).collect(),
                                value,
                                bounds,
                                enabled,
                            },
                        );
                    }
                }
            } else if crate::control_kind(&role).is_some() {
                complete = false;
            }
        }

        // Skip recursing into leaf web links/text in rich web walks so anchors
        // with nested static text don't burn node budget redundantly; keep native
        // AXButton recursion active because SwiftUI/AppKit attaches AXPopover
        // children directly under the anchor AXButton.
        if budget.prioritize_web && inside_web && matches!(role.as_str(), "AXLink" | "AXStaticText")
        {
            continue;
        }

        let children = match unsafe { ax_attr_result(node.as_ptr(), "AXChildren") } {
            Ok(children) => children,
            Err(AX_ERROR_ATTRIBUTE_UNSUPPORTED | AX_ERROR_NO_VALUE) => continue,
            Err(_) => {
                complete = false;
                continue;
            }
        };
        if unsafe { CFGetTypeID(children.as_ptr()) != CFArrayGetTypeID() } {
            complete = false;
            continue;
        }
        let child_count = unsafe { CFArrayGetCount(children.as_ptr()) };
        if depth >= budget.max_depth {
            complete &= child_count == 0;
            continue;
        }
        complete &= (0..=budget.max_children).contains(&child_count);
        let limit = child_count.min(budget.max_children);
        for c in 0..limit {
            if visited + queue.len() >= budget.max_nodes {
                complete = false;
                break;
            }
            let child = unsafe { CFArrayGetValueAtIndex(children.as_ptr(), c) };
            let Some(owned) = (unsafe { CfOwned::from_retain(child) }) else {
                complete = false;
                continue;
            };
            let next_path = format!("{path}.{c}");
            let child_ctx = WalkContext {
                in_web: inside_web,
                layer: active_layer,
                dialog_risk,
                ancestor_name: next_ancestor.clone(),
            };
            if budget.prioritize_web {
                let child_role = unsafe { ax_string(owned.as_ptr(), "AXRole") }.unwrap_or_default();
                if should_skip_for_web(&owned, &child_role, inside_web) {
                    continue;
                }
                if should_prioritize(&owned, &child_role, inside_web) {
                    queue.push_front((owned, next_path, depth + 1, child_ctx));
                    continue;
                }
            } else if detect_layer(
                &owned,
                &unsafe { ax_string(owned.as_ptr(), "AXRole") }.unwrap_or_default(),
            )
            .is_some()
            {
                queue.push_front((owned, next_path, depth + 1, child_ctx));
                continue;
            }
            queue.push_back((owned, next_path, depth + 1, child_ctx));
        }
    }
    WalkReport {
        complete: complete && started.elapsed() < budget.limit,
        web_elements,
    }
}

/// Read the active `AXWebArea`'s `AXURL` locally for independent navigation readback.
/// Never serialized to the model or renderer.
pub(super) fn active_web_url(root: &CfOwned) -> Option<String> {
    let started = Instant::now();
    let mut queue = VecDeque::new();
    queue.push_back((unsafe { CfOwned::from_retain(root.as_ptr()) }?, 0usize));
    let mut nodes = 0usize;
    while let Some((node, depth)) = queue.pop_front() {
        if nodes >= 1200 || depth > 28 || started.elapsed() > Duration::from_millis(220) {
            break;
        }
        nodes += 1;
        if !prepare_ax(node.as_ptr()) {
            continue;
        }
        let role = unsafe { ax_string(node.as_ptr(), "AXRole") }.unwrap_or_default();
        if role == "AXWebArea" {
            let val = unsafe { ax_attr(node.as_ptr(), "AXURL") }?;
            let ty = unsafe { CFGetTypeID(val.as_ptr()) };
            if ty == unsafe { CFURLGetTypeID() } {
                let s = unsafe { CFURLGetString(val.as_ptr()) };
                return unsafe { cf_to_string(s) };
            }
            return unsafe { cf_to_string(val.as_ptr()) };
        }
        if matches!(
            role.as_str(),
            "AXToolbar"
                | "AXTabGroup"
                | "AXMenuBar"
                | "AXTextField"
                | "AXButton"
                | "AXStaticText"
                | "AXLink"
        ) {
            continue;
        }
        let Ok(children) = (unsafe { ax_attr_result(node.as_ptr(), "AXChildren") }) else {
            continue;
        };
        if unsafe { CFGetTypeID(children.as_ptr()) != CFArrayGetTypeID() } {
            continue;
        }
        let count = unsafe { CFArrayGetCount(children.as_ptr()) }.min(64);
        for i in 0..count {
            let ptr = unsafe { CFArrayGetValueAtIndex(children.as_ptr(), i) };
            if let Some(child) = unsafe { CfOwned::from_retain(ptr) } {
                let child_role = unsafe { ax_string(child.as_ptr(), "AXRole") }.unwrap_or_default();
                if matches!(
                    child_role.as_str(),
                    "AXWebArea" | "AXScrollArea" | "AXSplitGroup"
                ) {
                    queue.push_front((child, depth + 1));
                } else {
                    queue.push_back((child, depth + 1));
                }
            }
        }
    }
    None
}

pub(super) fn focused_element_hash(pid: u32) -> Option<usize> {
    let app = unsafe {
        CfOwned::from_create(super::AXUIElementCreateApplication(
            i32::try_from(pid).ok()?,
        ))
    }?;
    if !prepare_ax(app.as_ptr()) {
        return None;
    }
    let focused = unsafe { ax_attr(app.as_ptr(), "AXFocusedUIElement") }?;
    let mut out_pid = 0;
    if unsafe { super::AXUIElementGetPid(focused.as_ptr(), &raw mut out_pid) } != AX_ERROR_SUCCESS
        || out_pid as u32 != pid
    {
        return None;
    }
    Some(unsafe { CFHash(focused.as_ptr()) })
}

/// Fast (`< 2 ms`, bounded 48-node) structural fingerprint of `root` so
/// post-action settle and `press_element` detect React/SPA DOM updates,
/// newly opened sheets/menus, and inline expansions even when `AXTitle` and
/// `AXURL` remain unchanged.
pub(crate) fn quick_tree_fingerprint(root: &CfOwned) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    let Some(start) = (unsafe { CfOwned::from_retain(root.as_ptr()) }) else {
        return 0;
    };
    let started = Instant::now();
    let mut queue = VecDeque::from([(start, 0usize)]);
    let mut visited = 0usize;
    while let Some((node, depth)) = queue.pop_front() {
        if visited >= 48 || started.elapsed() > Duration::from_millis(12) {
            break;
        }
        visited += 1;
        if !prepare_ax(node.as_ptr()) {
            continue;
        }
        let role = unsafe { ax_string(node.as_ptr(), "AXRole") }.unwrap_or_default();
        if role == "AXSecureTextField" {
            continue;
        }
        let title = unsafe { ax_string(node.as_ptr(), "AXTitle") }.unwrap_or_default();
        role.hash(&mut hasher);
        title.hash(&mut hasher);
        if role == "AXStaticText" {
            let val = unsafe { ax_string(node.as_ptr(), "AXValue") }.unwrap_or_default();
            val.hash(&mut hasher);
        }
        if depth >= 6 {
            continue;
        }
        let Ok(children) = (unsafe { ax_attr_result(node.as_ptr(), "AXChildren") }) else {
            continue;
        };
        if unsafe { CFGetTypeID(children.as_ptr()) != CFArrayGetTypeID() } {
            continue;
        }
        let count = unsafe { CFArrayGetCount(children.as_ptr()) };
        count.hash(&mut hasher);
        for i in 0..count.min(12) {
            let ptr = unsafe { CFArrayGetValueAtIndex(children.as_ptr(), i) };
            if let Some(child) = unsafe { CfOwned::from_retain(ptr) } {
                queue.push_back((child, depth + 1));
            }
        }
    }
    hasher.finish()
}

/// Inspect up to 3 Accessibility elements at `(x, y)` (screen coordinates)
/// inside `pid` for read-only region zoom grounding (`button "Apply" < toolbar < group`).
/// Never reads `AXValue` or secure fields.
pub(crate) fn point_ax_chain(pid: u32, x: f64, y: f64) -> Option<String> {
    let raw_pid = i32::try_from(pid).ok()?;
    let app = unsafe { CfOwned::from_create(super::AXUIElementCreateApplication(raw_pid)) }?;
    if !prepare_ax(app.as_ptr()) {
        return None;
    }
    let mut raw: *const c_void = std::ptr::null();
    if unsafe { AXUIElementCopyElementAtPosition(app.as_ptr(), x as f32, y as f32, &raw mut raw) }
        != AX_ERROR_SUCCESS
    {
        return None;
    }
    let mut cur = unsafe { CfOwned::from_create(raw) }?;
    let mut chain = Vec::new();
    for _ in 0..3 {
        if !prepare_ax(cur.as_ptr()) {
            break;
        }
        let role = unsafe { ax_string(cur.as_ptr(), "AXRole") }.unwrap_or_default();
        if role.is_empty() || role == "AXApplication" {
            break;
        }
        if role == "AXSecureTextField"
            || unsafe { ax_string(cur.as_ptr(), "AXSubrole") }.as_deref()
                == Some("AXSecureTextField")
        {
            return None;
        }
        let name = unsafe {
            ax_string(cur.as_ptr(), "AXTitle")
                .or_else(|| ax_string(cur.as_ptr(), "AXDescription"))
                .or_else(|| ax_string(cur.as_ptr(), "AXHelp"))
        }
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty() && !crate::privacy::sensitive(s))
        .map(|s| s.chars().take(48).collect::<String>());
        let clean_role = role.trim_start_matches("AX");
        chain.push(match name {
            Some(n) => format!("{clean_role} {n:?}"),
            None => clean_role.to_owned(),
        });
        let Some(parent) = (unsafe { ax_attr(cur.as_ptr(), "AXParent") }) else {
            break;
        };
        cur = parent;
    }
    (!chain.is_empty()).then(|| chain.join(" < "))
}
