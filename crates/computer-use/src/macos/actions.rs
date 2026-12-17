//! Focused, single-window AX attribute operations. No mouse or keyboard synthesis.
//! Only the local host may provide a permit. No OS write is retried.
use super::*;
use crate::{control_kind, has_binary_control_shape, ControlKind, SemanticAction, SemanticOp};
use skydive_controller::ActionPermit;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, &'static str>;
const CHANGED: &str = "Window changed or is no longer focused. Check the selected target.";
const LIST: &str = "Choose a Finder list window or the reports fixture with one visible table.";
const REFRESH: &str = "List changed, ambiguous or unavailable. Select a unique visible row.";
const BLOCKED: &str = "This AX attribute is read-only or unavailable.";
const CONTROL_MISSING: &str = "Control changed, ambiguous or unavailable. Refresh and try again.";
const CONTROL_UNSUPPORTED: &str =
    "Only native tabs, disclosure triangles and verified sample display controls are supported.";
const STOPPED: &str = "Cancelled before dispatch.";
const MAX_ROWS: usize = 80;

unsafe extern "C" {
    pub(super) fn skydive_list_owner(pid: i32) -> i32;
    fn skydive_display_controls_owner(pid: i32) -> bool;
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
    fn skydive_finder_identity(raw: *const c_void, output: *mut u64) -> bool;
    fn CFEqual(a: *const c_void, b: *const c_void) -> u8;
    fn AXValueCreate(typ: u32, value: *const c_void) -> *const c_void;
    fn AXUIElementIsAttributeSettable(el: *const c_void, attr: *const c_void, ok: *mut u8) -> i32;
    fn AXUIElementSetAttributeValue(
        el: *const c_void,
        attr: *const c_void,
        value: *const c_void,
    ) -> i32;
    fn AXUIElementCopyActionNames(el: *const c_void, names: *mut *const c_void) -> i32;
    fn AXUIElementPerformAction(el: *const c_void, action: *const c_void) -> i32;
    fn CFArrayCreate(
        allocator: *const c_void,
        values: *const *const c_void,
        count: isize,
        callbacks: *const c_void,
    ) -> *const c_void;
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
    if !unsafe { CGPreflightListenEventAccess() } {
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
    if !unsafe { CGPreflightListenEventAccess() } {
        return None;
    }
    // kCGAnyInputEventType includes drags, scrolls and tablet events in
    // addition to keystrokes, button presses and pointer movement.
    let age = unsafe {
        CGEventSourceSecondsSinceLastEventType(CG_EVENT_SOURCE_COMBINED_SESSION, u32::MAX)
    };
    if !age.is_finite() || age < 0.0 {
        return None;
    }
    Some((age * 1000.0) as u64)
}

fn same_view(expected: &WindowInfo, observed: &WindowInfo) -> bool {
    observed.id == expected.id
        && observed.pid == expected.pid
        && observed.title == expected.title
        && observed.app_name == expected.app_name
        && observed.bounds == expected.bounds
}

fn check_scope(expected: &WindowInfo, focus: bool) -> Result<CfOwned> {
    let window = list_windows(std::process::id())
        .into_iter()
        .find(|w| same_view(expected, w) && (!focus || w.is_focused))
        .ok_or(CHANGED)?;
    let root = ax_root(&window).ok_or(CHANGED)?;
    let standard = unsafe { ax_string(root.as_ptr(), "AXSubrole") };
    if standard.as_deref() != Some("AXStandardWindow") {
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

// Only query the first column of a known reports table. Never inspect sibling
// metadata columns, arbitrary editor fields, document contents or secure fields.
fn finder_item(cells: usize, labels: usize, file_field: bool) -> Result<bool> {
    match (cells, labels, file_field) {
        // Finder inserts a single spanning cell for group headings. It has no
        // filename field and must not shift ordinals or become selectable.
        (1, 0, false) => Ok(false),
        (1.., 1, true) => Ok(true),
        _ => Err(REFRESH),
    }
}

fn finder_entry(row: &CfOwned) -> Result<Option<(String, CfOwned)>> {
    if text(row, "AXRole").as_deref() != Some("AXRow") {
        return Err(REFRESH);
    }
    let cells = children(row, "AXChildren", 32).ok_or(REFRESH)?;
    let cell = cells.first().ok_or(REFRESH)?;
    if text(cell, "AXRole").as_deref() != Some("AXCell") {
        return Err(REFRESH);
    }
    let fields = children(cell, "AXChildren", 16).ok_or(REFRESH)?;
    let mut labels = Vec::new();
    for child in &fields {
        if text(child, "AXRole").ok_or(REFRESH)? == "AXTextField" {
            labels.push(child);
        }
    }
    // Check for file identity without reading the path or other columns.
    let file_field = labels.first().is_some_and(|el| {
        text(el, "AXSubrole").as_deref() != Some("AXSecureTextField")
            && unsafe { ax_attr(el.as_ptr(), "AXURL") }.is_some()
    });
    if !finder_item(cells.len(), labels.len(), file_field)? {
        return Ok(None);
    }
    let url = unsafe { ax_attr(labels[0].as_ptr(), "AXURL") }.ok_or(REFRESH)?;
    Ok(Some((text(labels[0], "AXValue").ok_or(REFRESH)?, url)))
}

fn row_name(row: &CfOwned, finder: bool) -> Result<Option<String>> {
    if finder {
        return Ok(finder_entry(row)?.map(|(name, _)| name));
    }
    fixture_name(row).map(Some)
}

fn fixture_name(row: &CfOwned) -> Result<String> {
    if text(row, "AXRole").as_deref() != Some("AXRow") {
        return Err(REFRESH);
    }
    if let Some(name) = text(row, "AXFilename") {
        return Ok(name);
    }
    let mut node = children(row, "AXChildren", 32).and_then(|a| a.into_iter().next());
    for _ in 0..4 {
        let Some(el) = node.take() else { break };
        match text(&el, "AXRole").as_deref() {
            Some("AXCell" | "AXGroup") => {
                node = children(&el, "AXChildren", 16).and_then(|a| {
                    a.into_iter().find(|child| {
                        matches!(
                            text(child, "AXRole").as_deref(),
                            Some("AXStaticText" | "AXTextField" | "AXGroup")
                        )
                    })
                });
            }
            Some("AXStaticText" | "AXTextField") => {
                if text(&el, "AXSubrole").as_deref() == Some("AXSecureTextField") {
                    return Err(REFRESH);
                }
                if let Some(name) = text(&el, "AXValue").or_else(|| text(&el, "AXTitle")) {
                    return Ok(name);
                }
                break;
            }
            _ => break,
        }
    }
    text(row, "AXTitle")
        .or_else(|| text(row, "AXDescription"))
        .ok_or(REFRESH)
}

struct Row {
    node: CfOwned,
    name: String,
    bounds: Rect,
}
struct List {
    finder: bool,
    table: CfOwned,
    rows: Vec<Row>,
}

impl List {
    fn resolve(&self, name: &str) -> Result<&Row> {
        let i = unique(self.rows.iter().map(|r| r.name.as_str()), name)?;
        Ok(&self.rows[i])
    }
}

fn unique<'a>(names: impl Iterator<Item = &'a str>, wanted: &str) -> Result<usize> {
    if wanted.trim().is_empty() || wanted.chars().any(char::is_control) {
        return Err(REFRESH);
    }
    let mut matching = names
        .enumerate()
        .filter(|(_, name)| name.eq_ignore_ascii_case(wanted));
    let i = matching
        .next()
        .ok_or("No visible row with that exact name. Check the extension.")?
        .0;
    if matching.next().is_some() {
        Err(REFRESH)
    } else {
        Ok(i)
    }
}

fn find_table(window: &WindowInfo, root: CfOwned) -> Result<CfOwned> {
    let owner = unsafe { skydive_list_owner(window.pid as i32) };
    if !matches!(owner, 1 | 2) {
        return Err(LIST);
    }
    let mut found = None;
    let mut queue = VecDeque::from([root]);
    let start = Instant::now();
    let mut budget = 160usize;
    while let Some(el) = queue.pop_front() {
        if budget == 0 || start.elapsed() > Duration::from_millis(750) {
            return Err(LIST);
        }
        budget -= 1;
        match text(&el, "AXRole").as_deref() {
            Some("AXTable" | "AXOutline") => {
                let identifier = text(&el, "AXIdentifier").unwrap_or_default().to_lowercase();
                // Do not touch Finder's sidebar, whose rows navigate to other folders.
                let accepted = match owner {
                    1 => identifier == "listview",
                    2 => {
                        identifier == "reports"
                            || text(&el, "AXDescription").as_deref() == Some("Reports")
                    }
                    _ => false,
                };
                if accepted && found.replace(el).is_some() {
                    return Err(LIST);
                }
            }
            Some(
                "AXWindow" | "AXSplitGroup" | "AXGroup" | "AXScrollArea" | "AXLayoutArea"
                | "AXTabGroup",
            ) => {
                let next = children(&el, "AXChildren", 64).ok_or(LIST)?;
                queue.extend(next);
            }
            _ => {}
        }
    }
    found.ok_or(LIST)
}

fn rows(window: &WindowInfo, root: CfOwned) -> Result<List> {
    let table = find_table(window, root)?;
    let finder = match unsafe { skydive_list_owner(window.pid as i32) } {
        1 => true,
        2 => false,
        _ => return Err(LIST),
    };
    let nodes = children(&table, "AXVisibleRows", MAX_ROWS)
        .or_else(|| children(&table, "AXRows", MAX_ROWS))
        .ok_or(REFRESH)?;
    let mut rows = Vec::new();
    let view = unsafe { ax_bounds(table.as_ptr()) }.ok_or(REFRESH)?;
    let started = Instant::now();
    for node in nodes {
        if started.elapsed() > Duration::from_millis(750) {
            return Err(REFRESH);
        }
        let bounds = unsafe { ax_bounds(node.as_ptr()) }
            .ok_or("Could not verify the position of a list row.")?;
        if bounds.intersects(window.bounds) && bounds.intersects(view) {
            let Some(name) =
                row_name(&node, finder).map_err(|_| "A visible row has no readable file name.")?
            else {
                continue;
            };
            rows.push(Row { node, name, bounds });
        }
    }
    rows.sort_by(|a, b| a.bounds.y.total_cmp(&b.bounds.y));
    if rows
        .windows(2)
        .any(|pair| pair[0].bounds.y == pair[1].bounds.y)
    {
        return Err(REFRESH);
    }
    Ok(List {
        finder,
        table,
        rows,
    })
}

fn file_key(url: &CfOwned) -> Result<u64> {
    let mut key = 0;
    // SAFETY: the value is owned until the synchronous return. The bridge
    // validates the type, accepts local file URLs only, and copies out a hash.
    if unsafe { skydive_finder_identity(url.as_ptr(), &raw mut key) } {
        Ok(key)
    } else {
        Err("Cannot verify the selected local Finder item. Choose a local file with accessible metadata.")
    }
}

fn binding(node: &CfOwned, name: &str, finder: bool) -> Result<u64> {
    if !finder {
        return Ok(0);
    } // Separate fixture has unique immutable rows.
    let (actual, url) = finder_entry(node)?.ok_or(REFRESH)?;
    if actual != name {
        return Err(REFRESH);
    }
    file_key(&url)
}
// Preflight while the composer is focused. This grants no write authority.
// File identity stays native. Only visible labels enter the approved observation.
pub(crate) fn review_rows(window: &WindowInfo) -> Result<Vec<(String, Rect)>> {
    Ok(rows(window, check_scope(window, false)?)?
        .rows
        .into_iter()
        .map(|row| (row.name, row.bounds))
        .collect())
}
pub(crate) fn review_choices(window: &WindowInfo, names: &[&str]) -> Result<Vec<(Rect, u64)>> {
    let list = rows(window, check_scope(window, false)?)?;
    names
        .iter()
        .map(|&name| {
            let row = list.resolve(name)?;
            if row.name != name || !element_enabled(&row.node, "AXRow") {
                return Err(REFRESH);
            }
            Ok((row.bounds, binding(&row.node, &row.name, list.finder)?))
        })
        .collect()
}

pub(crate) fn tracked_row(window: &WindowInfo, name: &str) -> Result<crate::TrackedRow> {
    let list = rows(window, check_scope(window, true)?)?;
    let row = list.resolve(name)?;
    if row.name != name || !element_enabled(&row.node, "AXRow") {
        return Err(REFRESH);
    }
    let bounds = row.bounds;
    let binding = binding(&row.node, name, list.finder)?;
    let visible = list.rows.into_iter().map(|r| (r.name, r.bounds)).collect();
    Ok(crate::TrackedRow {
        visible,
        bounds,
        binding,
    })
}

pub(crate) fn row_target(window: &WindowInfo, name: &str) -> Result<(Rect, u64)> {
    let list = rows(window, check_scope(window, true)?)?;
    let row = list.resolve(name)?;
    Ok((row.bounds, binding(&row.node, &row.name, list.finder)?))
}

pub(crate) fn visible_rows(window: &WindowInfo) -> Result<Vec<(String, Rect)>> {
    let list = rows(window, check_scope(window, true)?)?;
    Ok(list.rows.into_iter().map(|r| (r.name, r.bounds)).collect())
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

fn expected_after_state(kind: ControlKind, before: i64) -> Result<i64> {
    match (kind, before) {
        (ControlKind::Toggle, 0) => Ok(1),
        (ControlKind::Toggle, 1) => Ok(0),
        (ControlKind::Select, 0) => Ok(1),
        (ControlKind::Select, 1) => Err("That control is already selected. No action sent."),
        _ => Err("This control does not expose a verifiable binary state."),
    }
}

// Bind a capability to a known display setting. Roles alone only classify
// shape. A checkbox in an unrelated app can publish data or change billing.
fn display_setting(role: &str, title: &str) -> Option<&'static str> {
    match (role, title) {
        ("AXCheckBox", "Show details") => Some("skydive.show-details"),
        ("AXRadioButton", "Compact") => Some("skydive.compact"),
        ("AXRadioButton", "Comfortable") => Some("skydive.comfortable"),
        _ => None,
    }
}

fn approved_identity(el: &UiElement, identifier: Option<&str>, title: Option<&str>) -> bool {
    display_setting(&el.role, &el.label)
        .is_some_and(|expected| identifier == Some(expected) && title == Some(el.label.as_str()))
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

fn inside(outer: Rect, inner: Rect) -> bool {
    inner.is_valid()
        && inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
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
        || !(navigation_node(node, el)
            || (approved_identity(
                el,
                text(node, "AXIdentifier").as_deref(),
                text(node, "AXTitle").as_deref(),
            ) && window.title == "Skydive Reports"
                && unsafe { skydive_display_controls_owner(window.pid as i32) }))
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

fn invoke_element(
    window: &WindowInfo,
    expected_id: &str,
    expected_role: &str,
    expected_label: &str,
    expected_bounds: Rect,
    before_state: i64,
    current: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    if !crate::semantic::navigation(expected_role, expected_label)
        && display_setting(expected_role, expected_label).is_none()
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
        let after = match find_control(window, expected_id, false) {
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
        Some(after.state)
    }))
}

fn allowed_size(before: Rect, width: u32) -> bool {
    before.is_valid()
        && (320..=4096).contains(&width)
        && (1.0..=256.0).contains(&(f64::from(width) - before.width).abs())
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
    if !current() || !unsafe { CGPreflightListenEventAccess() } {
        return Err(STOPPED);
    }
    Ok(())
}

fn post(
    el: &CfOwned,
    key: &CfOwned,
    value: &CfOwned,
    current: &impl Fn() -> bool,
    mut read: impl FnMut() -> Option<bool>,
) -> Result<Option<u64>> {
    guard(current)?;
    // SAFETY: referenced values and attribute keys are owned for this entire,
    // synchronous AX call. Any subsequent error is an uncertain outcome.
    if unsafe { AXUIElementSetAttributeValue(el.as_ptr(), key.as_ptr(), value.as_ptr()) }
        != AX_ERROR_SUCCESS
    {
        return Ok(None);
    }
    let deadline = Instant::now() + Duration::from_millis(250);
    loop {
        let observed = read();
        if observed == Some(true) {
            return Ok(Some(1));
        }
        if Instant::now() >= deadline {
            return Ok(observed.map(u64::from));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn resize(window: &WindowInfo, width: u32, current: &impl Fn() -> bool) -> Result<Option<u64>> {
    if !allowed_size(window.bounds, width) {
        return Err("Choose a width change of 1–256 points within 320–4096.");
    }
    let root = check_scope(window, true)?;
    if !identity(&root, window.pid)
        || unsafe { ax_attr(root.as_ptr(), "AXFullScreen").and_then(|v| cf_to_bool(v.as_ptr())) }
            == Some(true)
    {
        return Err(CHANGED);
    }
    let key = writable(&root, "AXSize")?;
    let before = unsafe { ax_bounds(root.as_ptr()) }.ok_or(CHANGED)?;
    if before != window.bounds {
        return Err(CHANGED);
    }
    let size = CGSize {
        width: f64::from(width),
        height: before.height,
    };
    // SAFETY: AXValueCreate copies a native CGFloat pair on supported macOS targets.
    let value =
        unsafe { CfOwned::from_create(AXValueCreate(AX_VALUE_CGSIZE, (&raw const size).cast())) }
            .ok_or(BLOCKED)?;
    let fresh = check_scope(window, true)?;
    if !same_node(&root, &fresh) || unsafe { ax_bounds(fresh.as_ptr()) } != Some(before) {
        return Err(CHANGED);
    }
    post(&root, &key, &value, current, || {
        let w = list_windows(std::process::id())
            .into_iter()
            .find(|w| w.id == window.id && w.pid == window.pid && w.title == window.title)?;
        let readback = ax_root(&w)?;
        if !same_node(&root, &readback) {
            return None;
        }
        let bounds = unsafe { ax_bounds(readback.as_ptr()) }?;
        if w.bounds != bounds {
            return None;
        }
        Some(
            bounds
                == Rect {
                    width: size.width,
                    ..before
                },
        )
    })
}

fn select(
    window: &WindowInfo,
    name: &str,
    expected_bounds: Rect,
    expected_key: u64,
    current: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let root = check_scope(window, true)?;
    let list = rows(window, root)?;
    let row = list.resolve(name)?;
    if row.bounds != expected_bounds || binding(&row.node, &row.name, list.finder)? != expected_key
    {
        return Err(REFRESH);
    }
    if !identity(&list.table, window.pid) || !identity(&row.node, window.pid) {
        return Err(CHANGED);
    }
    let key = writable(&list.table, "AXSelectedRows")?;
    let previous = children(&list.table, "AXSelectedRows", 1)
        .ok_or("Clear any multi-selection before selecting a report.")?;
    if previous.first().is_some_and(|v| same_node(v, &row.node)) {
        return Err("That row is already selected. No action sent.");
    }
    let ptr = row.node.as_ptr();
    // SAFETY: the array stores a single borrowed AX reference. The original
    // Row owns it through the final readback and outlives 'value'.
    let value = unsafe {
        CfOwned::from_create(CFArrayCreate(
            std::ptr::null(),
            &raw const ptr,
            1,
            std::ptr::null(),
        ))
    }
    .ok_or(BLOCKED)?;
    let fresh = rows(window, check_scope(window, true)?)?;
    let latest = fresh.resolve(name)?;
    let table = &fresh.table;
    if !same_node(table, &list.table)
        || !same_node(&latest.node, &row.node)
        || latest.name != row.name
        || latest.bounds != row.bounds
    {
        return Err(REFRESH);
    }
    let still_selected = children(table, "AXSelectedRows", 1).ok_or(REFRESH)?;
    if previous.len() != still_selected.len()
        || previous
            .iter()
            .zip(&still_selected)
            .any(|(a, b)| !same_node(a, b))
    {
        return Err(REFRESH);
    }
    if !list_windows(std::process::id())
        .iter()
        .any(|w| w.is_focused && same_view(window, w))
    {
        return Err(CHANGED);
    }
    if !element_enabled(&latest.node, "AXRow")
        || fresh.finder != list.finder
        || binding(&latest.node, &latest.name, fresh.finder)? != expected_key
    {
        return Err(REFRESH);
    }
    post(table, &key, &value, current, || {
        let after = find_table(window, check_scope(window, false).ok()?).ok()?;
        if !same_node(&after, &list.table) {
            return None;
        }
        let selected = children(&after, "AXSelectedRows", MAX_ROWS)?;
        if selected.len() != 1 {
            return Some(false);
        }
        Some(
            same_node(&selected[0], &row.node)
                && row_name(&selected[0], list.finder).ok()?? == row.name
                && binding(&selected[0], &row.name, list.finder).ok()? == expected_key,
        )
    })
}

/// Err = rejected before the AX write. Ok(None) = may have been sent and
/// must be reconciled. Ok(Some(0/1)) = independent mismatch/success.
pub(crate) fn execute_semantic(
    permit: ActionPermit<SemanticAction>,
    current: impl Fn() -> bool,
) -> Result<Option<u64>> {
    guard(&current)?;
    if permit.view().window != permit.operation().window.id {
        return Err(CHANGED);
    }
    let action = permit.into_operation();
    // Close the gap between the last periodic host input poll and the
    // actual AX write, including time spent resolving a slow target.
    let started = Instant::now();
    let still_current = || {
        current()
            && physical_input_age_ms()
                .is_some_and(|age| u128::from(age) > started.elapsed().as_millis())
    };
    match action.op {
        SemanticOp::Edit(op) => edit_buffer(&action.window, &op, &still_current),
        SemanticOp::Press(el) => open_menu(&action.window, &el, &still_current),
        SemanticOp::Scroll(op) => scroll(&action.window, &op, &still_current),
        SemanticOp::SelectRow {
            name,
            bounds,
            binding,
        } => select(&action.window, &name, bounds, binding, &still_current),
        SemanticOp::Resize { width } => resize(&action.window, width, &still_current),
        SemanticOp::InvokeElement {
            element_id,
            role,
            label,
            bounds,
            before_state,
        } => invoke_element(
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

fn bar(window: &WindowInfo, id: &str, down: bool) -> Result<(crate::Scroll, CfOwned)> {
    let root = check_scope(window, true)?;
    let mut hits = Vec::new();
    let start = unsafe { CfOwned::from_retain(root.as_ptr()) }.ok_or(CHANGED)?;
    let complete = walk_elements(window, start, |node, el| {
        if el.id == id && el.role == "AXScrollBar" {
            if let Some(node) = unsafe { CfOwned::from_retain(node.as_ptr()) } {
                hits.push((el, node));
            }
        }
    });
    if !complete || hits.len() != 1 {
        return Err(CHANGED);
    }
    let (element, node) = hits.pop().ok_or(CHANGED)?;
    if !inside(window.bounds, element.bounds)
        || !identity(&node, window.pid)
        || text(&node, "AXOrientation").as_deref() != Some("AXVerticalOrientation")
        || !unsafe { ax_attr(node.as_ptr(), "AXWindow") }.is_some_and(|w| same_node(&root, &w))
        || !same_node(&root, &check_scope(window, true)?)
    {
        return Err(CHANGED);
    }
    let before = bar_value(&node).ok_or(CHANGED)?;
    writable(&node, "AXValue")?;
    Ok((
        crate::Scroll {
            element,
            down,
            before,
            min: 0.,
            max: 1.,
        },
        node,
    ))
}

fn bar_value(node: &CfOwned) -> Option<f64> {
    let mut value = 0.;
    unsafe {
        let number = ax_attr(node.as_ptr(), "AXValue")?;
        if CFGetTypeID(number.as_ptr()) != CFNumberGetTypeID()
            || CFNumberGetValue(number.as_ptr(), 6, (&raw mut value).cast()) == 0
        {
            return None;
        }
    }
    Some(value)
}

pub(crate) fn read_scroll(window: &WindowInfo, id: &str, down: bool) -> Result<crate::Scroll> {
    let (op, _) = bar(window, id, down)?;
    op.next().ok_or(crate::scroll::CHANGED)?;
    Ok(op)
}

fn scroll(
    window: &WindowInfo,
    op: &crate::Scroll,
    current: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    unsafe extern "C" {
        fn CFNumberCreate(
            allocator: *const c_void,
            kind: isize,
            value: *const c_void,
        ) -> *const c_void;
    }
    let next = op.next().ok_or(BLOCKED)?;
    let (fresh, node) = bar(window, &op.element.id, op.down)?;
    if &fresh != op {
        return Err(CHANGED);
    }
    let key = writable(&node, "AXValue")?;
    // kCFNumberFloat64Type. Pass one fixed scalar to the verified bar.
    let value = unsafe {
        CfOwned::from_create(CFNumberCreate(
            std::ptr::null(),
            6,
            (&raw const next).cast(),
        ))
    }
    .ok_or(BLOCKED)?;
    if bar_value(&node) != Some(op.before)
        || !same_view(
            window,
            &crate::find_window(window.id)
                .filter(|w| w.is_focused)
                .ok_or(CHANGED)?,
        )
    {
        return Err(CHANGED);
    }
    guard(current)?;
    unsafe {
        AXUIElementSetAttributeValue(node.as_ptr(), key.as_ptr(), value.as_ptr());
    }
    Ok(bar(window, &op.element.id, op.down)
        .ok()
        .filter(|(_, after)| same_node(&node, after) && current())
        .and_then(|(after, _)| op.verified(&after)))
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

fn open_menu(w: &WindowInfo, el: &UiElement, active: &impl Fn() -> bool) -> Result<Option<u64>> {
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

#[repr(C)]
#[derive(Default)]
struct Selection {
    start: isize,
    length: isize,
}
const CF_RANGE: u32 = 4;
// No AXValue reads until the selected control and privacy metadata pass.
fn field_metadata(editor: &CfOwned, w: &WindowInfo) -> Option<Vec<String>> {
    let mut labels = vec![];
    for key in [
        "AXRole",
        "AXSubrole",
        "AXTitle",
        "AXDescription",
        "AXHelp",
        "AXIdentifier",
        "AXDOMIdentifier",
        "AXPlaceholderValue",
    ] {
        match unsafe { ax_attr_result(editor.as_ptr(), key) } {
            Ok(v) => labels.push(unsafe { cf_to_string(v.as_ptr()) }?),
            Err(-25212 | AX_ERROR_ATTRIBUTE_UNSUPPORTED) => {}
            _ => return None,
        }
    }
    if let Some(label) = unsafe { ax_attr(editor.as_ptr(), "AXTitleUIElement") } {
        if !identity(&label, w.pid) {
            return None;
        }
        for key in ["AXTitle", "AXDescription"] {
            if let Some(value) = text(&label, key) {
                labels.push(value);
            }
        }
    }
    if labels.iter().any(|v| {
        v.len() > 512 || v == "AXSecureTextField" || !crate::privacy::editable_context(w, &[v])
    }) {
        return None;
    }
    Some(labels)
}

fn buffer_node(w: &WindowInfo, focus: bool) -> Option<(CfOwned, crate::buffer::Snapshot)> {
    unsafe extern "C" {
        fn skydive_editor_pid(pages: bool) -> i32;
        fn skydive_pages_body(
            pid: i32,
            window: u64,
            focused: bool,
            text: *const u16,
            len: i32,
        ) -> u64;
    }
    let pages = unsafe { skydive_editor_pid(true) } == w.pid as i32;
    let textedit = unsafe { skydive_editor_pid(false) } == w.pid as i32;
    if !crate::privacy::editable_context(w, &[]) {
        return None;
    }
    let root = check_scope(w, focus).ok()?;
    // Require explicit evidence of no represented file. AX timeouts are
    // never an unsaved-state signal.
    let unsaved = match unsafe { ax_attr_result(root.as_ptr(), "AXDocument") } {
        Err(-25212) => true,
        Err(-25205) => pages,
        _ => false,
    };
    if (textedit || pages)
        && (!unsaved
            || !matches!(
                unsafe { ax_attr_result(root.as_ptr(), "AXURL") },
                Err(-25212 | -25205)
            ))
    {
        return None;
    }
    let app = unsafe { CfOwned::from_create(AXUIElementCreateApplication(w.pid as i32)) }?;
    if !prepare_ax(app.as_ptr()) {
        return None;
    }
    let editor = unsafe { ax_attr(app.as_ptr(), "AXFocusedUIElement") }?;
    if !prepare_ax(editor.as_ptr())
        || !identity(&editor, w.pid)
        || !matches!(
            text(&editor, "AXRole").as_deref(),
            Some("AXTextArea" | "AXTextField" | "AXSearchField" | "AXComboBox")
        )
        || text(&editor, "AXSubrole").as_deref() == Some("AXSecureTextField")
        || !unsafe { ax_attr(editor.as_ptr(), "AXWindow") }
            .is_some_and(|parent| same_node(&parent, &root))
        || unsafe { ax_attr(editor.as_ptr(), "AXEnabled").and_then(|v| cf_to_bool(v.as_ptr())) }
            == Some(false)
    {
        return None;
    }
    let metadata = field_metadata(&editor, w)?;
    if !textedit && !pages {
        let enabled = match unsafe { ax_attr_result(editor.as_ptr(), "AXEnabled") } {
            Ok(flag) => (unsafe { cf_to_bool(flag.as_ptr()) }) == Some(true),
            // Native NSTextView can omit AXEnabled. Require the writable
            // selection pattern as well as actual keyboard focus at dispatch.
            Err(AX_ERROR_ATTRIBUTE_UNSUPPORTED) => writable(&editor, "AXSelectedText").is_ok(),
            _ => false,
        };
        if !enabled
            || (focus
                && unsafe {
                    ax_attr(editor.as_ptr(), "AXFocused").and_then(|v| cf_to_bool(v.as_ptr()))
                } != Some(true))
        {
            return None;
        }
    }
    if pages {
        // A blank sidebar or header cannot stand in for the document body.
        let parent = unsafe { ax_attr(editor.as_ptr(), "AXParent") }?;
        if !identity(&parent, w.pid)
            || text(&parent, "AXRole").as_deref() != Some("AXPage")
            || unsafe { ax_attr(editor.as_ptr(), "AXEnabled").and_then(|v| cf_to_bool(v.as_ptr())) }
                != Some(true)
        {
            return None;
        }
    }
    if writable(&editor, "AXSelectedText").is_err()
        && (pages
            || textedit
            || !matches!(
                text(&editor, "AXRole").as_deref(),
                Some("AXTextField" | "AXTextArea" | "AXSearchField")
            )
            || writable(&editor, "AXValue").is_err()
            || writable(&editor, "AXSelectedTextRange").is_err())
    {
        return None;
    }

    let mut range = Selection::default();
    let p = editor.as_ptr();
    let snapshot = unsafe {
        let selected = ax_attr(p, "AXSelectedTextRange")?;
        if CFGetTypeID(selected.as_ptr()) != AXValueGetTypeID()
            || AXValueGetValue(selected.as_ptr(), CF_RANGE, (&raw mut range).cast()) == 0
        {
            return None;
        }
        let start = usize::try_from(range.start).ok()?;
        let end = start.checked_add(usize::try_from(range.length).ok()?)?;
        let value = cf_to_string(ax_attr(p, "AXValue")?.as_ptr())?;
        let bounds = ax_bounds(p)?;
        if !bounds.intersects(w.bounds) {
            return None;
        }
        let mut key = DefaultHasher::new();
        let text: Vec<_> = value.encode_utf16().collect();
        if pages {
            if text.len() > 16384 {
                return None;
            }
            let token =
                skydive_pages_body(w.pid as i32, w.id, focus, text.as_ptr(), text.len() as i32);
            if token == 0 {
                return None;
            }
            token.hash(&mut key);
        }
        if !textedit && !pages {
            metadata.hash(&mut key);
        }
        (w.pid, CFHash(root.as_ptr()), CFHash(p)).hash(&mut key);
        crate::buffer::Snapshot {
            document: key.finish(),
            text,
            selection: (start, end),
            bounds,
        }
    };
    Some((editor, snapshot))
}
// Pages lazily publishes the AXPage subtree. Request the application's
// enhanced accessibility tree only for this existing automation session.
// This is a per-process AX attribute, not an OS permission or a user default.
struct PagesTree {
    app: CfOwned,
    key: CfOwned,
}
impl PagesTree {
    fn set(&self, enabled: bool) {
        unsafe extern "C" {
            static kCFBooleanTrue: *const c_void;
            static kCFBooleanFalse: *const c_void;
        }
        unsafe {
            let value = if enabled {
                kCFBooleanTrue
            } else {
                kCFBooleanFalse
            };
            AXUIElementSetAttributeValue(self.app.as_ptr(), self.key.as_ptr(), value);
        }
    }
}
impl Drop for PagesTree {
    fn drop(&mut self) {
        self.set(false);
    }
}

pub(crate) fn verify_pages_body(w: &WindowInfo, current: &impl Fn() -> bool) -> Option<()> {
    let matches =
        || crate::buffer::read(w, true).is_some_and(|b| b.text.is_empty() && b.selection == (0, 0));
    if matches() {
        return Some(());
    }
    let app = unsafe { CfOwned::from_create(AXUIElementCreateApplication(w.pid as i32)) }?;
    if !prepare_ax(app.as_ptr()) {
        return None;
    }
    let key = "AXEnhancedUserInterface";
    let original = unsafe { ax_attr(app.as_ptr(), key).and_then(|v| cf_to_bool(v.as_ptr())) }?;
    let _tree = if original {
        None
    } else {
        let key = writable(&app, key).ok()?;
        if !current()
            || crate::frontmost_bundle_pid(std::path::Path::new("/Applications/Pages.app"))
                != Some(w.pid)
        {
            return None;
        }
        let tree = PagesTree { key, app };
        tree.set(true);
        Some(tree)
    };
    let start = std::time::Instant::now();
    while current() && start.elapsed() < std::time::Duration::from_secs(2) {
        if matches() {
            return Some(());
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    None
}

pub(crate) fn read_buffer(w: &WindowInfo, focus: bool) -> Option<crate::buffer::Snapshot> {
    buffer_node(w, focus).map(|(_, s)| s)
}
fn edit_buffer(
    w: &WindowInfo,
    op: &crate::buffer::Edit,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let (node, before) = buffer_node(w, true).ok_or(CHANGED)?;
    if op.before != before || !op.allowed(w) {
        return Err(CHANGED);
    }
    // Web text boxes may advertise AXSelectedText but ignore its setter.
    // Choose exactly one write method from the field capabilities up front.
    let scalar = matches!(
        text(&node, "AXRole").as_deref(),
        Some("AXTextField" | "AXSearchField")
    ) || text(&node, "AXDOMIdentifier").is_some()
        || unsafe { ax_attr(node.as_ptr(), "AXDOMClassList") }.is_some();
    let selected = if scalar
        && writable(&node, "AXValue").is_ok()
        && writable(&node, "AXSelectedTextRange").is_ok()
    {
        None
    } else {
        writable(&node, "AXSelectedText").ok()
    };
    let whole = selected.is_none();
    let key = match selected {
        Some(key) => key,
        None => writable(&node, "AXValue")?,
    };
    let expected = op.expected();
    let data = if whole {
        &expected.text
    } else {
        &op.replacement
    };
    let value = cf_str(&String::from_utf16(data).map_err(|_| BLOCKED)?).ok_or(BLOCKED)?;
    if !whole && before.selection != op.range {
        let range = Selection {
            start: op.range.0 as isize,
            length: (op.range.1 - op.range.0) as isize,
        };
        let selected =
            unsafe { CfOwned::from_create(AXValueCreate(CF_RANGE, (&raw const range).cast())) }
                .ok_or(BLOCKED)?;
        let range_key = writable(&node, "AXSelectedTextRange")?;
        guard(active)?;
        unsafe {
            AXUIElementSetAttributeValue(node.as_ptr(), range_key.as_ptr(), selected.as_ptr());
        }
    }
    let Some((fresh, current)) = buffer_node(w, true) else {
        return Ok(None);
    };
    if !same_node(&node, &fresh)
        || !before.matches(&current)
        || current.selection != if whole { before.selection } else { op.range }
        || !active()
    {
        return Ok(None);
    }
    unsafe {
        AXUIElementSetAttributeValue(node.as_ptr(), key.as_ptr(), value.as_ptr());
    }
    let deadline = Instant::now() + Duration::from_millis(700);
    if whole {
        let (next, after) = loop {
            let Some((next, after)) = buffer_node(w, true) else {
                return Ok(None);
            };
            if !same_node(&node, &next) || !active() {
                return Ok(None);
            }
            if expected.matches(&after) {
                break (next, after);
            }
            if !before.matches(&after) || Instant::now() >= deadline {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(35));
        };
        if expected.selection != after.selection {
            let caret = Selection {
                start: expected.selection.0 as isize,
                length: 0,
            };
            let Some(value) = (unsafe {
                CfOwned::from_create(AXValueCreate(CF_RANGE, (&raw const caret).cast()))
            }) else {
                return Ok(None);
            };
            let Ok(range_key) = writable(&next, "AXSelectedTextRange") else {
                return Ok(None);
            };
            if !active() {
                return Ok(None);
            }
            unsafe {
                AXUIElementSetAttributeValue(next.as_ptr(), range_key.as_ptr(), value.as_ptr());
            }
        }
    }
    // Some remote AX providers publish the new value asynchronously.
    // Only re-read. Never issue the replacement a second time.
    loop {
        let Some((again, after)) = buffer_node(w, true) else {
            return Ok(None);
        };
        if !same_node(&node, &again) || !active() {
            return Ok(None);
        }
        if let Some(result) = op.verified(&after) {
            return Ok(Some(result));
        }
        if Instant::now() >= deadline || !expected.matches(&after) && !before.matches(&after) {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(35));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finder_binding_detects_same_names_in_other_folders_and_replacements() {
        use std::fs;
        let tmp = std::env::temp_dir().join(format!(
            "skydive-row-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&tmp).unwrap();
        let a = tmp.join("A/Reports");
        let b = tmp.join("B/Reports");
        for folder in [&a, &b] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("Blue.txt"), b"test").unwrap();
        }
        let key = |folder: &std::path::Path| {
            file_key(&cf_str(&format!("file://{}/Blue.txt", folder.display())).unwrap())
        };
        let original = key(&a).unwrap();
        // Finder can return a native CFURL as well as a string.
        unsafe extern "C" {
            fn CFURLCreateWithString(
                allocator: *const c_void,
                string: *const c_void,
                base: *const c_void,
            ) -> *const c_void;
        }
        let spec = cf_str(&format!("file://{}/Blue.txt", a.display())).unwrap();
        let url = unsafe {
            CfOwned::from_create(CFURLCreateWithString(
                std::ptr::null(),
                spec.as_ptr(),
                std::ptr::null(),
            ))
        }
        .unwrap();
        assert_eq!(file_key(&url), Ok(original));
        let link = a.join("Link.txt");
        std::os::unix::fs::symlink(a.join("Blue.txt"), &link).unwrap();
        assert!(file_key(&cf_str(&format!("file://{}", link.display())).unwrap()).is_err());
        assert_eq!(key(&a), Ok(original));
        assert_ne!(key(&b).unwrap(), original);
        fs::rename(a.join("Blue.txt"), a.join("old.txt")).unwrap();
        assert!(key(&a).is_err());
        fs::write(a.join("Blue.txt"), b"test").unwrap();
        assert_ne!(key(&a).unwrap(), original);
        assert!(file_key(&cf_str("https://example.invalid/synthetic").unwrap()).is_err());
        fs::remove_dir_all(tmp).unwrap();
    }
    #[test]
    fn finder_sections_are_never_file_targets() {
        assert_eq!(finder_item(1, 0, false), Ok(false));
        assert_eq!(finder_item(4, 1, true), Ok(true));
        assert_eq!(finder_item(1, 1, true), Ok(true));
        for (cells, labels, file) in [(0, 0, false), (4, 0, false), (1, 1, false), (4, 2, true)] {
            assert!(finder_item(cells, labels, file).is_err());
        }
    }
    #[test]
    fn cancellation_prevents_any_accessibility_query() {
        assert_eq!(guard(&|| false), Err(STOPPED));
    }
    #[test]
    fn no_fuzzy_row_fallback_or_ambiguous_target() {
        let rows = ["Red Report", "Blue Report", "Blue Reports"];
        assert_eq!(unique(rows.into_iter(), "blue report"), Ok(1));
        assert!(unique(rows.into_iter(), "Blue").is_err());
        assert!(unique(["Blue", "Blue"].into_iter(), "Blue").is_err());
        assert!(unique(["Blue", "blue"].into_iter(), "Blue").is_err());
        assert!(unique(rows.into_iter(), "").is_err());
    }
    #[test]
    fn row_reference_follows_the_name_after_reorder() {
        let name = "Blue Report";
        assert_eq!(unique(["Red Report", name].into_iter(), name), Ok(1));
        assert_eq!(unique([name, "Amber Report"].into_iter(), name), Ok(0));
    }
    #[test]
    fn resize_limits_include_a_very_small_inverse() {
        let before = Rect {
            x: -550.,
            y: 40.,
            width: 580.,
            height: 460.,
        };
        assert!(allowed_size(before, 581));
        assert!(allowed_size(before, 836));
        assert!(allowed_size(
            Rect {
                width: 836.,
                ..before
            },
            580
        ));
        for invalid in [0, 319, 580, 837, u32::MAX] {
            assert!(!allowed_size(before, invalid))
        }
    }
    #[test]
    fn only_exact_control_identifiers_and_real_titles_authorize_discovery() {
        let mut el = UiElement {
            id: "ax:1".into(),
            role: "AXCheckBox".into(),
            label: "Show details".into(),
            bounds: Rect {
                x: 0.,
                y: 0.,
                width: 100.,
                height: 20.,
            },
            enabled: true,
            value: None,
        };
        let id = Some("skydive.show-details");
        assert!(approved_identity(&el, id, Some("Show details")));
        assert!(!approved_identity(&el, None, Some("Show details")));
        assert!(!approved_identity(&el, Some("decoy"), Some("Show details")));
        assert!(!approved_identity(&el, id, None)); // Help or AXRoleDescription alone.
        assert!(!approved_identity(&el, id, Some("Show details and share")));
        el.label = "Share publicly".into();
        assert!(!approved_identity(&el, id, Some("Share publicly")));
        assert_eq!(
            display_setting("AXRadioButton", "Compact"),
            Some("skydive.compact")
        );
        assert_eq!(
            display_setting("AXRadioButton", "Comfortable"),
            Some("skydive.comfortable")
        );
        assert_eq!(display_setting("AXCheckBox", "Compact"), None);
        assert_eq!(display_setting("AXButton", "Show details"), None);
        assert_eq!(display_setting("AXTab", "General"), None);
    }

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
                        role: "AXCheckBox".into(),
                        label: "Show details".into(),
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
