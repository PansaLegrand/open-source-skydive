//! Developer-only, read-only AX inventory. Never returns an operation handle,
//! application data, labels, filenames, field contents or document identity.
use super::*;
mod transition;
use std::{
    path::Path,
    time::{Duration, Instant},
};
pub use transition::{document_transition, SurfaceChange};
pub(crate) use transition::{fill_text, text_editor};

#[derive(Default, Debug, PartialEq, Eq)]
pub struct DocumentReadiness {
    pub windows: usize,
    pub menus: usize,
    pub enabled_command_n: usize,
    pub sheets: usize,
    pub tab_groups: usize,
    pub writable_text_areas: usize,
    pub limited: bool,
}

fn command_n(key: Option<&str>, modifiers: Option<i64>, enabled: Option<bool>) -> bool {
    key.is_some_and(|key| key.eq_ignore_ascii_case("n"))
        && modifiers == Some(0)
        && enabled == Some(true)
}

const CHANGED: &str = "The selected application lost focus. No results retained.";
const MISSING: &str = "Could not inspect this application’s accessibility structure.";

fn owner(node: &CfOwned, pid: i32) -> bool {
    let mut actual = 0;
    // SAFETY: type-check the retained AX reference before asking for its owner.
    prepare_ax(node.as_ptr())
        && unsafe {
            AXUIElementGetPid(node.as_ptr(), &raw mut actual) == AX_ERROR_SUCCESS && actual == pid
        }
}

/// Count only structural features in the named foreground process. The result
/// is diagnostic even when all counts are available. A shortcut alone cannot
/// identify New Document or distinguish Blank from another template.
pub fn document_readiness(bundle: &Path) -> Result<DocumentReadiness, &'static str> {
    // SAFETY: a nonprompting check. This diagnostic never requests a new grant.
    if unsafe { AXIsProcessTrusted() } == 0 {
        return Err("Accessibility unavailable. No access was requested.");
    }
    let pid = crate::frontmost_bundle_pid(bundle).ok_or(CHANGED)?;
    let expected = i32::try_from(pid).map_err(|_| MISSING)?;
    // SAFETY: Create returns an owned application object for a running process.
    let app =
        unsafe { CfOwned::from_create(AXUIElementCreateApplication(expected)) }.ok_or(MISSING)?;
    if !owner(&app, expected) {
        return Err(MISSING);
    }
    let mut todo = actions::children(&app, "AXWindows", 32).ok_or(MISSING)?;
    let mut report = DocumentReadiness {
        windows: todo.len(),
        ..Default::default()
    };
    // SAFETY: ax_attr returns a retained reference. Each node is checked below.
    if let Some(bar) = unsafe { ax_attr(app.as_ptr(), "AXMenuBar") } {
        todo.push(bar);
    } else {
        report.limited = true;
    }
    const CAP: usize = 512;
    let start = Instant::now();
    let mut visited: usize = 0;
    while let Some(node) = todo.pop() {
        if visited >= CAP || start.elapsed() >= Duration::from_secs(2) {
            report.limited = true;
            break;
        }
        if visited.is_multiple_of(16) && crate::frontmost_bundle_pid(bundle) != Some(pid) {
            return Err(CHANGED);
        }
        visited += 1;
        if !owner(&node, expected) {
            report.limited = true;
            continue;
        }
        let raw = node.as_ptr();
        // SAFETY: the owned node outlives the copied attributes. No titles,
        // selected text, AXValue, URLs or shortcut strings are retained.
        let role = unsafe { ax_string(raw, "AXRole") };
        match role.as_deref() {
            Some("AXMenu") => report.menus += 1,
            Some("AXMenuItem") => unsafe {
                let key = ax_string(raw, "AXMenuItemCmdChar");
                if command_n(
                    key.as_deref(),
                    ax_attr(raw, "AXMenuItemCmdModifiers").and_then(|v| cf_to_i64(v.as_ptr())),
                    ax_attr(raw, "AXEnabled").and_then(|v| cf_to_bool(v.as_ptr())),
                ) {
                    report.enabled_command_n += 1;
                }
                // Only inspect top-level menu items. Nested submenus can
                // contain recent files and never establish the New operation.
                continue;
            },
            Some("AXSheet") => report.sheets += 1,
            Some("AXTabGroup") => report.tab_groups += 1,
            Some("AXTextArea") => {
                report.writable_text_areas +=
                    usize::from(actions::writable(&node, "AXValue").is_ok());
                continue;
            }
            Some(
                "AXWindow" | "AXMenuBar" | "AXMenuBarItem" | "AXGroup" | "AXSplitGroup"
                | "AXScrollArea",
            ) => {}
            None => {
                report.limited = true;
                continue;
            }
            _ => continue,
        }
        if let Some(children) = actions::children(&node, "AXChildren", 128) {
            if todo.len() + children.len() > CAP {
                report.limited = true;
                break;
            }
            todo.extend(children);
        } else {
            report.limited = true;
        }
    }
    if crate::frontmost_bundle_pid(bundle) != Some(pid) {
        return Err(CHANGED);
    }
    Ok(report)
}

// A cold macOS document app can present an NSOpenPanel before it has
// a document. Never inspect its browser, filenames, path or selection.
fn startup_button(pid: u32, pages: bool) -> Option<(u64, CfOwned)> {
    let bundle = Path::new(if pages {
        "/Applications/Pages.app"
    } else {
        TEXT_EDIT
    });
    if crate::frontmost_bundle_pid(bundle) != Some(pid) {
        return None;
    }
    let app = unsafe { CfOwned::from_create(AXUIElementCreateApplication(pid as i32)) }?;
    if !owner(&app, pid as i32) {
        return None;
    }
    let panel = unsafe { ax_attr(app.as_ptr(), "AXFocusedWindow") }?;
    if !owner(&panel, pid as i32)
        || unsafe { ax_string(panel.as_ptr(), "AXIdentifier") }.as_deref() != Some("open-panel")
        || unsafe { ax_string(panel.as_ptr(), "AXRole") }.as_deref() != Some("AXWindow")
    {
        return None;
    }
    let windows = actions::children(&app, "AXWindows", 8)?;
    if !windows.iter().any(|w| actions::same_node(w, &panel))
        || windows.iter().any(|w| {
            !actions::same_node(w, &panel)
                && (!pages
                    || unsafe { ax_string(w.as_ptr(), "AXSubrole") }.as_deref()
                        != Some("AXFloatingWindow"))
        })
    {
        return None;
    }
    let roots = actions::children(&panel, "AXChildren", 64)?;
    // AppKit hosts the panel controls beside the file browser in a split
    // group. Traverse only this wrapper. Never descend into the file list.
    let children = match roots.as_slice() {
        [group]
            if owner(group, pid as i32)
                && unsafe { ax_string(group.as_ptr(), "AXRole") }.as_deref()
                    == Some("AXSplitGroup") =>
        {
            actions::children(group, "AXChildren", 64)?
        }
        _ => roots,
    };
    let button = |id: &str| {
        let mut hits = children.iter().filter(|v| {
            owner(v, pid as i32)
                && unsafe { ax_string(v.as_ptr(), "AXRole") }.as_deref() == Some("AXButton")
                && unsafe { ax_string(v.as_ptr(), "AXIdentifier") }.as_deref() == Some(id)
        });
        let node = hits.next()?;
        hits.next().is_none().then_some(node)
    };
    let create = button("NewDocumentButton")?;
    let cancel = button("CancelButton")?;
    let open = button("OKButton")?;
    let enabled = |node: &CfOwned| unsafe {
        ax_attr(node.as_ptr(), "AXEnabled").and_then(|v| cf_to_bool(v.as_ptr()))
    };
    if enabled(open) != Some(false)
        || enabled(create) != Some(true)
        || enabled(cancel) != Some(true)
    {
        return None;
    }
    // Pages creation goes through its typed template API. Only dismiss the
    // proven empty startup picker. TextEdit has no template step.
    let target = if pages { cancel } else { create };
    if !actions::supports_action(target, "AXPress") {
        return None;
    }
    let mut hash = std::hash::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    unsafe {
        (pid, pages, CFHash(panel.as_ptr()), CFHash(target.as_ptr())).hash(&mut hash);
        Some((hash.finish(), CfOwned::from_retain(target.as_ptr())?))
    }
}
pub(crate) fn startup_id(pid: u32, pages: bool) -> Option<u64> {
    startup_button(pid, pages).map(|v| v.0)
}
pub(crate) fn handle_startup(
    pid: u32,
    pages: bool,
    key: u64,
    current: &dyn Fn() -> bool,
) -> Result<(), &'static str> {
    unsafe extern "C" {
        fn AXUIElementPerformAction(el: *const c_void, name: *const c_void) -> i32;
    }
    let press = cf_str("AXPress").ok_or(MISSING)?;
    let (actual, node) = startup_button(pid, pages).ok_or(CHANGED)?;
    let bundle = Path::new(if pages {
        "/Applications/Pages.app"
    } else {
        TEXT_EDIT
    });
    if actual != key || crate::frontmost_bundle_pid(bundle) != Some(pid) || !current() {
        return Err(CHANGED);
    }
    // After this single attempt only a new observation can settle the permit.
    unsafe {
        AXUIElementPerformAction(node.as_ptr(), press.as_ptr());
    }
    Ok(())
}

const TEXT_EDIT: &str = "/System/Applications/TextEdit.app";
pub(crate) fn empty_app(pid: u32) -> bool {
    if crate::frontmost_bundle_pid(Path::new(TEXT_EDIT)) != Some(pid) {
        return false;
    }
    let Some(app) = (unsafe { CfOwned::from_create(AXUIElementCreateApplication(pid as i32)) })
    else {
        return false;
    };
    owner(&app, pid as i32) && actions::children(&app, "AXWindows", 1).is_some_and(|v| v.is_empty())
}

// Only Command-N on a newly launched, empty TextEdit. Resolve its semantic
// menu item. Never post a key combination to whichever window happens to win.
pub(crate) fn new_text_window(pid: u32, active: &dyn Fn() -> bool) -> Result<(), &'static str> {
    if !empty_app(pid) {
        return Err(CHANGED);
    }
    unsafe extern "C" {
        fn AXUIElementPerformAction(el: *const c_void, name: *const c_void) -> i32;
    }
    let app =
        unsafe { CfOwned::from_create(AXUIElementCreateApplication(pid as i32)) }.ok_or(CHANGED)?;
    let bar = unsafe { ax_attr(app.as_ptr(), "AXMenuBar") }.ok_or(MISSING)?;
    if !owner(&bar, pid as i32) {
        return Err(CHANGED);
    }
    let mut found = vec![];
    for entry in actions::children(&bar, "AXChildren", 24).ok_or(MISSING)? {
        for menu in actions::children(&entry, "AXChildren", 2).unwrap_or_default() {
            for item in actions::children(&menu, "AXChildren", 128).unwrap_or_default() {
                let raw = item.as_ptr();
                unsafe {
                    if owner(&item, pid as i32)
                        && ax_string(raw, "AXRole").as_deref() == Some("AXMenuItem")
                        && command_n(
                            ax_string(raw, "AXMenuItemCmdChar").as_deref(),
                            ax_attr(raw, "AXMenuItemCmdModifiers")
                                .and_then(|v| cf_to_i64(v.as_ptr())),
                            ax_attr(raw, "AXEnabled").and_then(|v| cf_to_bool(v.as_ptr())),
                        )
                    {
                        found.push(item);
                    }
                }
            }
        }
    }
    let [item] = found.as_slice() else {
        return Err(MISSING);
    };
    let press = cf_str("AXPress").ok_or(MISSING)?;
    if !actions::supports_action(item, "AXPress") || !empty_app(pid) || !active() {
        return Err(CHANGED);
    }
    unsafe {
        AXUIElementPerformAction(item.as_ptr(), press.as_ptr());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires a fresh frontmost TextEdit or Pages open panel. No input posted."]
    fn startup_panel_proof() {
        unsafe extern "C" {
            fn skydive_editor_pid(pages: bool) -> i32;
        }
        let (pid, pages) = [false, true]
            .into_iter()
            .find_map(|pages| {
                let pid = unsafe { skydive_editor_pid(pages) };
                (pid > 0).then_some((pid as u32, pages))
            })
            .unwrap();
        let id = startup_id(pid, pages).expect("No eligible startup panel");
        assert_eq!(startup_id(pid, pages), Some(id));
        assert!(handle_startup(pid, pages, id, &|| false).is_err());
        assert!(handle_startup(pid, pages, id.wrapping_add(1), &|| true).is_err());
        assert_eq!(startup_id(pid, pages), Some(id));
    }

    #[test]
    fn command_n_is_only_a_structural_candidate() {
        for key in ["N", "n"] {
            assert!(command_n(Some(key), Some(0), Some(true)));
        }
        for modifiers in [None, Some(1), Some(2), Some(4), Some(8)] {
            assert!(!command_n(Some("n"), modifiers, Some(true)));
        }
        assert!(!command_n(Some("New"), Some(0), Some(true)));
        assert!(!command_n(None, Some(0), Some(true)));
        assert!(!command_n(Some("N"), Some(0), None));
        assert!(!command_n(Some("N"), Some(0), Some(false)));
    }
}
