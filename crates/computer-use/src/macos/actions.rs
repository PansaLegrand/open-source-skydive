//! Focused, single-window AX attribute operations. No mouse or keyboard synthesis.
//! Only the local host may provide a permit. No OS write is retried.
use super::*;
use crate::{SemanticAction, SemanticOp};
use skydive_controller::ActionPermit;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, &'static str>;
const CHANGED: &str = "Window changed or is no longer focused. Check the selected target.";
const LIST: &str = "Choose a Finder list window or the reports fixture with one visible table.";
const REFRESH: &str = "List changed, ambiguous or unavailable. Select a unique visible row.";
const BLOCKED: &str = "This AX attribute is read-only or unavailable.";
const STOPPED: &str = "Cancelled before dispatch.";
const MAX_ROWS: usize = 80;

unsafe extern "C" {
    pub(super) fn skydive_list_owner(pid: i32) -> i32;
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
    fn CFArrayCreate(
        allocator: *const c_void,
        values: *const *const c_void,
        count: isize,
        callbacks: *const c_void,
    ) -> *const c_void;
}

// Combined-session state deliberately over-counts unrecognized synthetic events.
// Do not read key codes, coordinates, characters or clipboard contents.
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

fn writable(el: &CfOwned, key: &str) -> Result<CfOwned> {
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

fn children(el: &CfOwned, attr: &str, max: usize) -> Option<Vec<CfOwned>> {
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

fn same_node(a: &CfOwned, b: &CfOwned) -> bool {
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
pub(crate) fn row_target(window: &WindowInfo, name: &str) -> Result<(Rect, u64)> {
    let list = rows(window, check_scope(window, true)?)?;
    let row = list.resolve(name)?;
    Ok((row.bounds, binding(&row.node, &row.name, list.finder)?))
}

pub(crate) fn visible_rows(window: &WindowInfo) -> Result<Vec<(String, Rect)>> {
    let list = rows(window, check_scope(window, true)?)?;
    Ok(list.rows.into_iter().map(|r| (r.name, r.bounds)).collect())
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
    if fresh.finder != list.finder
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
        SemanticOp::SelectRow {
            name,
            bounds,
            binding,
        } => select(&action.window, &name, bounds, binding, &still_current),
        SemanticOp::Resize { width } => resize(&action.window, width, &still_current),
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
}
