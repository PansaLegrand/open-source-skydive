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

fn panel(
    owner: &WindowInfo,
    app: &CfOwned,
    focus: &CfOwned,
    grant: Option<&crate::group::Walk>,
) -> Result<u64, &'static str> {
    let grant = grant.ok_or(LOST)?;
    if !attr(focus, "AXParent").is_some_and(|n| same_node(&n, app))
        || string(focus, "AXRole").as_deref() != Some("AXWindow")
        || !["AXDocument", "AXURL"].iter().all(|key| {
            matches!(
                unsafe { ax_attr_result(focus.as_ptr(), key) },
                Err(-25212 | -25205)
            )
        })
    {
        return Err(LOST);
    }
    let title = string(focus, "AXTitle").ok_or(LOST)?;
    let settings = matches!(
        title.as_str(),
        "Settings"
            | "Preferences"
            | "Réglages"
            | "Préférences"
            | "设置"
            | "偏好设置"
            | "設定"
            | "偏好設定"
    );
    // Safari can title its Settings window with the selected pane. Require
    // the preferences toolbar itself in that case, not merely a pane title.
    let toolbar = || {
        let Some(toolbar) = attr(focus, "AXToolbar") else {
            return false;
        };
        if string(&toolbar, "AXRole").as_deref() != Some("AXToolbar") {
            return false;
        }
        let Some(items) = children(&toolbar, "AXChildren", 48) else {
            return false;
        };
        let names = items
            .iter()
            .filter_map(|item| string(item, "AXTitle").or_else(|| string(item, "AXDescription")))
            .collect::<Vec<_>>();
        ["General", "Tabs", "AutoFill", "Privacy"]
            .iter()
            .all(|key| names.iter().any(|s| s == key))
            && names.contains(&title)
    };
    match string(focus, "AXSubrole").as_deref() {
        Some("AXDialog" | "AXSystemDialog") => {}
        Some("AXStandardWindow") if settings || (owner.app_name == "Safari" && toolbar()) => {}
        _ => return Err(LOST),
    }
    let bounds = unsafe { ax_bounds(focus.as_ptr()) }.ok_or(LOST)?;
    let all: Vec<_> = list_windows(std::process::id())
        .into_iter()
        .filter(|w| w.pid == owner.pid)
        .collect();
    let mut matching = all
        .iter()
        .filter(|w| w.is_focused && w.id != owner.id && matches_scope(w, bounds, &title));
    let actual = matching.next().ok_or(LOST)?;
    if matching.next().is_some() || !ax_root(actual).is_some_and(|v| same_node(&v, focus)) {
        return Err(LOST);
    }
    let age = actions::activation_age_ms();
    let pointer = actions::pointer_activation();
    let mut state = grant.panel.lock().map_err(|_| LOST)?;
    let new = all
        .iter()
        .map(|w| w.id)
        .filter(|id| !state.before.contains(id))
        .collect::<Vec<_>>();
    state
        .admit(actual.id, &new, age, pointer)
        .then_some(actual.id)
        .ok_or(LOST)
}
fn surface(
    owner: &WindowInfo,
    grant: Option<&crate::group::Walk>,
) -> Result<Option<(WindowInfo, CfOwned)>, &'static str> {
    let read_at = std::time::Instant::now();
    let root = ax_root(owner).ok_or(LOST)?;
    let app = unsafe { CfOwned::from_create(AXUIElementCreateApplication(owner.pid as i32)) }
        .ok_or(LOST)?;
    if !prepare_ax(app.as_ptr()) {
        return Err(LOST);
    }
    if unsafe { ax_attr(app.as_ptr(), "AXFrontmost").and_then(|v| cf_to_bool(v.as_ptr())) }
        != Some(true)
    {
        if let Some(g) = grant {
            g.panel.lock().map_err(|_| LOST)?.last = None;
        }
        return Ok(None);
    }
    let focus = attr(&app, "AXFocusedWindow").ok_or(LOST)?;
    let main = same_node(&focus, &root);
    let extra = if !main && !owned(&focus, &root, owner.pid) {
        Some(panel(owner, &app, &focus, grant)?)
    } else {
        None
    };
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
    if extra.is_some_and(|id| id != window.id) {
        return Err(LOST);
    }
    if let Some(g) = grant.filter(|_| main) {
        let menu = string(&target, "AXRole").as_deref() == Some("AXMenu");
        let age = actions::activation_age_ms();
        let pointer = actions::pointer_activation();
        g.panel
            .lock()
            .map_err(|_| LOST)?
            .observe_root(read_at, menu, age, pointer);
    }
    Ok(Some((window, target)))
}

pub(crate) fn guide_surface(
    owner: &WindowInfo,
    revision: u64,
    grant: Option<&crate::group::Walk>,
) -> Result<Option<WindowObservation>, &'static str> {
    let Some((window, node)) = surface(owner, grant)? else {
        return Ok(None);
    };
    let start = unsafe { CfOwned::from_retain(node.as_ptr()) }.ok_or(LOST)?;
    let mut elements = vec![];
    walk_elements(&window, start, |_, e| elements.push(e));
    let (after, again) = surface(owner, grant)?.ok_or(LOST)?;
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
