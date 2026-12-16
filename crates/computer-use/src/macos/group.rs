//! AX proof for a focused child surface. A different document in the same
//! process is outside the grant, even if its title matches the selected one.
use super::*;
use crate::{group::LOST, WindowObservation};
use actions::{children, same_node};
fn attr(node: &CfOwned, key: &str) -> Option<CfOwned> {
    let item = unsafe { ax_attr(node.as_ptr(), key) }?;
    prepare_ax(item.as_ptr()).then_some(item)
}
fn string(node: &CfOwned, key: &str) -> Option<String> {
    unsafe { ax_string(node.as_ptr(), key) }
}
fn contains(parent: &CfOwned, child: &CfOwned) -> bool {
    children(parent, "AXSheets", 16).is_some_and(|items| items.iter().any(|v| same_node(v, child)))
}
fn owned(child: &CfOwned, root: &CfOwned, pid: u32) -> bool {
    let mut ancestor = unsafe { CfOwned::from_retain(child.as_ptr()) };
    for _ in 0..16 {
        let Some(item) = ancestor else { break };
        let mut id = 0;
        if unsafe { AXUIElementGetPid(item.as_ptr(), &raw mut id) } != 0 || id as u32 != pid {
            return false;
        }
        if same_node(&item, root) || contains(root, &item) {
            return true;
        }
        if string(&item, "AXRole").as_deref() == Some("AXApplication") {
            break;
        }
        ancestor = attr(&item, "AXParent");
    }
    false
}

fn surface(owner: &WindowInfo) -> Result<Option<(WindowInfo, CfOwned)>, &'static str> {
    let root = ax_root(owner).ok_or(LOST)?;
    let app = unsafe { CfOwned::from_create(AXUIElementCreateApplication(owner.pid as i32)) }
        .ok_or(LOST)?;
    if !prepare_ax(app.as_ptr()) {
        return Err(LOST);
    }
    if unsafe { ax_attr(app.as_ptr(), "AXFrontmost").and_then(|v| cf_to_bool(v.as_ptr())) }
        != Some(true)
    {
        return Ok(None);
    }
    let focus = attr(&app, "AXFocusedWindow").ok_or(LOST)?;
    let main = same_node(&focus, &root);
    if !main && !owned(&focus, &root, owner.pid) {
        return Err(LOST);
    }
    let mut target = focus;
    if main {
        if let Some(sheets) = children(&root, "AXSheets", 8) {
            if sheets.len() > 1 {
                return Err(LOST);
            }
            if let Some(sheet) = sheets.into_iter().next() {
                target = sheet;
            }
        }
        // Only the currently active application menu. Never enumerate a
        // closed menu or expose unrelated items such as Open Recent.
        if let Some(bar) = attr(&app, "AXMenuBar") {
            let mut menus=children(&bar,"AXChildren",64).unwrap_or_default().into_iter()
                .filter(|item|unsafe{ax_attr(item.as_ptr(),"AXSelected").and_then(|v|cf_to_bool(v.as_ptr()))}==Some(true))
                .flat_map(|item|children(&item,"AXChildren",8).unwrap_or_default())
                .filter(|menu|string(menu,"AXRole").as_deref()==Some("AXMenu") && unsafe{ax_bounds(menu.as_ptr())}.is_some_and(|r|r.is_valid()));
            if let Some(menu) = menus.next() {
                if menus.next().is_some() || !same_node(&target, &root) {
                    return Err(LOST);
                }
                target = menu;
            }
        }
    }
    if let Some(mut item) = attr(&app, "AXFocusedUIElement") {
        for _ in 0..12 {
            if same_node(&item, &root) {
                break;
            }
            if matches!(
                string(&item, "AXRole").as_deref(),
                Some("AXMenu" | "AXPopover" | "AXSheet")
            ) && owned(&item, &root, owner.pid)
            {
                target = item;
                break;
            }
            let Some(parent) = attr(&item, "AXParent") else {
                break;
            };
            item = parent;
        }
    }
    let mut pid = 0;
    if unsafe { AXUIElementGetPid(target.as_ptr(), &raw mut pid) } != 0 || pid as u32 != owner.pid {
        return Err(LOST);
    }
    let mut window = owner.clone();
    window.is_focused = true;
    if !same_node(&target, &root) {
        let role = string(&target, "AXRole").ok_or(LOST)?;
        if !matches!(
            role.as_str(),
            "AXMenu" | "AXPopover" | "AXSheet" | "AXDialog" | "AXWindow"
        ) {
            return Err(LOST);
        }
        let bounds = unsafe { ax_bounds(target.as_ptr()) }
            .filter(Rect::is_valid)
            .ok_or(LOST)?;
        let mut matching = list_windows(std::process::id())
            .into_iter()
            .filter(|w| w.pid == owner.pid && w.id != owner.id && matches_scope(w, bounds, ""));
        if let Some(actual) = matching.next() {
            if matching.next().is_some() {
                return Err(LOST);
            }
            window.id = actual.id;
        }
        window.bounds = bounds;
        window.title = string(&target, "AXTitle").unwrap_or(role);
    }
    Ok(Some((window, target)))
}

pub(crate) fn guide_surface(
    owner: &WindowInfo,
    revision: u64,
) -> Result<Option<WindowObservation>, &'static str> {
    let Some((window, node)) = surface(owner)? else {
        return Ok(None);
    };
    let start = unsafe { CfOwned::from_retain(node.as_ptr()) }.ok_or(LOST)?;
    let mut elements = vec![];
    walk_elements(&window, start, |_, e| elements.push(e));
    let (after, again) = surface(owner)?.ok_or(LOST)?;
    if !same_node(&node, &again) || window != after {
        return Err(LOST);
    }
    Ok(Some(WindowObservation {
        window,
        elements,
        revision,
        captured_at_ms: crate::now_ms(),
        cursor: None,
        semantic_available: true,
    }))
}
