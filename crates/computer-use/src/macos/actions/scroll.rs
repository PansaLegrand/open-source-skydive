//! One bounded step on a unique vertical scrollbar.
use super::*;

fn bar(window: &WindowInfo, id: &str, down: bool) -> Result<(crate::Scroll, CfOwned)> {
    let root = check_scope(window, window.is_focused)?;
    let mut hits = Vec::new();
    let start = unsafe { CfOwned::from_retain(root.as_ptr()) }.ok_or(CHANGED)?;
    walk_rich_elements(window, start, |node, el| {
        if el.id == id && el.role == "AXScrollBar" {
            if let Some(node) = unsafe { CfOwned::from_retain(node.as_ptr()) } {
                hits.push((el, node));
            }
        }
    });
    if hits.len() != 1 {
        return Err(CHANGED);
    }
    let (element, node) = hits.pop().ok_or(CHANGED)?;
    if !inside(window.bounds, element.bounds)
        || !identity(&node, window.pid)
        || text(&node, "AXOrientation").as_deref() != Some("AXVerticalOrientation")
        || !unsafe { ax_attr(node.as_ptr(), "AXWindow") }.is_none_or(|w| same_node(&root, &w))
        || !same_node(&root, &check_scope(window, window.is_focused)?)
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

pub(super) fn step(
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
    let mut after_win = crate::find_window(window.id)
        .filter(|w| !window.is_focused || w.is_focused)
        .ok_or(CHANGED)?;
    fill_missing_title(&mut after_win);
    if bar_value(&node) != Some(op.before) || !same_view(window, &after_win) {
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
