//! Visible list rows, opaque file identity and verified single selection.
use super::*;
use std::collections::VecDeque;

const LIST: &str = "Choose a Finder list window or the reports fixture with one visible table.";
const REFRESH: &str = "List changed, ambiguous or unavailable. Select a unique visible row.";
const MAX_ROWS: usize = 80;

unsafe extern "C" {
    fn skydive_finder_identity(raw: *const c_void, output: *mut u64) -> bool;
    fn CFArrayCreate(
        allocator: *const c_void,
        values: *const *const c_void,
        count: isize,
        callbacks: *const c_void,
    ) -> *const c_void;
}

// Only query the first column of a Finder list. Never inspect sibling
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
    fixture::row_name(row).map(Some).ok_or(REFRESH)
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
                    2 => fixture::is_table(&el, &identifier),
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
    let list = rows(window, check_scope(window, window.is_focused)?)?;
    let row = list.resolve(name)?;
    Ok((row.bounds, binding(&row.node, &row.name, list.finder)?))
}

pub(crate) fn visible_rows(window: &WindowInfo) -> Result<Vec<(String, Rect)>> {
    let list = rows(window, check_scope(window, window.is_focused)?)?;
    Ok(list.rows.into_iter().map(|r| (r.name, r.bounds)).collect())
}

pub(super) fn select(
    window: &WindowInfo,
    name: &str,
    expected_bounds: Rect,
    expected_key: u64,
    current: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let root = check_scope(window, window.is_focused)?;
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
    let fresh = rows(window, check_scope(window, window.is_focused)?)?;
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
        .any(|w| (!window.is_focused || w.is_focused) && same_view(window, w))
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
        let after = find_table(window, check_scope(window, window.is_focused).ok()?).ok()?;
        if !same_node(&after, &list.table) {
            return None;
        }
        let selected = children(&after, "AXSelectedRows", MAX_ROWS)?;
        let Some(item) = selected.first() else {
            return Some(Attribute::Pending);
        };
        if selected.len() != 1 {
            return None;
        }
        if previous.first().is_some_and(|old| same_node(old, item)) {
            return Some(Attribute::Pending);
        }
        if !same_node(item, &row.node) {
            return Some(Attribute::Mismatch);
        }
        (row_name(item, list.finder).ok()?? == row.name
            && binding(item, &row.name, list.finder).ok()? == expected_key)
            .then_some(Attribute::Applied)
    })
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
}
