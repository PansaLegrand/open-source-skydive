//! Preparation and validation helpers for bounded window operations.
use super::*;

#[cfg(test)]
pub(super) fn resolve_control(
    expected_kind: ControlKind,
    query: &str,
    w: &WindowInfo,
    controls: &[(UiElement, i64)],
) -> Answer<(UiElement, i64)> {
    resolve_control_target(expected_kind, query, w, controls, true)
}

pub(super) fn resolve_control_target(
    expected_kind: ControlKind,
    query: &str,
    w: &WindowInfo,
    controls: &[(UiElement, i64)],
    require_focus: bool,
) -> Answer<(UiElement, i64)> {
    if require_focus && !w.is_focused {
        return Err(CHANGED);
    }
    if query.trim().is_empty() || query.chars().any(char::is_control) {
        return Err(NO_MATCH);
    }
    let mut hits = controls.iter().filter(|(el, _)| {
        control_kind(&el.role) == Some(expected_kind)
            && native::has_binary_control_shape(el)
            && el.id == query
            && el.bounds.intersects(w.bounds)
    });
    let first = hits.next().ok_or(CONTROL_MISSING)?;
    if hits.next().is_some() {
        return Err(CONTROL_AMBIGUOUS);
    }
    if first.0.label.len() > 192
        || first.0.label.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err(CHANGED);
    }
    Ok(first.clone())
}

pub(in crate::session) fn resize_target(
    w: &WindowInfo,
    intent: &WindowTool,
    undo: Option<&Inverse>,
) -> Answer<u32> {
    let width = w.bounds.width;
    if !width.is_finite() || width.fract() != 0.0 || !(320.0..=4096.0).contains(&width) {
        return Err("Unsupported window dimensions.");
    }
    let new = match intent {
        WindowTool::Wider { app: None } => width as u32 + 80,
        WindowTool::Narrower { app: None } => width as u32 - 80,
        WindowTool::Undo | WindowTool::UndoResize => {
            let Some(Inverse::Resize { before, width }) = undo else {
                return Err("No verified resize to undo for this window.");
            };
            if !same_target(w, before)
                || w.bounds
                    != (Rect {
                        width: f64::from(*width),
                        ..before.bounds
                    })
            {
                return Err("The window changed after the resize. Undo refused.");
            }
            before.bounds.width as u32
        }
        _ => return Err(NO_MATCH),
    };
    if !(320..=4096).contains(&new) {
        return Err("That width is outside the permitted range.");
    }
    Ok(new)
}

pub(super) fn prepare_resize(
    w: &WindowInfo,
    intent: &WindowTool,
    undo: Option<&Inverse>,
    undo_after: &mut Option<Inverse>,
) -> Answer<(SemanticOp, Rect, String)> {
    let width = resize_target(w, intent, undo)?;
    if matches!(
        intent,
        WindowTool::Wider { app: None } | WindowTool::Narrower { app: None }
    ) {
        *undo_after = Some(Inverse::Resize {
            before: w.clone(),
            width,
        });
    }
    let bounds = Rect {
        x: w.bounds.x + w.bounds.width - 30.,
        y: w.bounds.y + w.bounds.height / 2. - 24.,
        width: 24.,
        height: 48.,
    };
    Ok((
        SemanticOp::Resize { width },
        bounds,
        format!(
            "{} → {width} {}",
            w.bounds.width,
            if cfg!(target_os = "windows") {
                "px"
            } else {
                "pt"
            }
        ),
    ))
}

pub(super) fn prepare_row(
    w: &WindowInfo,
    previous: Option<&Reference>,
    element_id: &str,
    rows: &[(String, Rect)],
    lookup: impl FnOnce(&WindowInfo, &str) -> Answer<(Rect, u64)>,
) -> Answer<(SemanticOp, Rect, String)> {
    let proof = previous.ok_or(reference::EXPIRED)?;
    let (name, bounds) = proof.resolve(element_id, w, rows, Instant::now())?;
    let (latest, binding) = lookup(w, &name)?;
    if latest != bounds || !proof.matches_item(binding, Instant::now()) {
        return Err(CHANGED);
    }
    Ok((
        SemanticOp::SelectRow {
            name: name.clone(),
            bounds,
            binding,
        },
        bounds,
        name,
    ))
}

pub(super) fn scroll_preview(scroll: native::Scroll) -> (SemanticOp, Rect, String) {
    let direction = if scroll.down { "down" } else { "up" };
    let bounds = scroll.element.bounds;
    (
        SemanticOp::Scroll(scroll),
        bounds,
        format!("Scroll {direction} by up to 10%"),
    )
}

pub(super) fn check_platform(
    caps: &native::CapabilityReport,
    typed: Option<&WindowTool>,
) -> Answer<()> {
    match caps.platform {
        "macos" if !caps.accessibility || !caps.global_stop => {
            Err("Check Accessibility and global Stop access before acting.")
        }
        "macos" => Ok(()),
        "windows" if !caps.global_stop => {
            Err("Return to an accessible desktop with global Stop available.")
        }
        "windows"
            if matches!(
                typed,
                Some(
                    WindowTool::Wider { app: None }
                        | WindowTool::Narrower { app: None }
                        | WindowTool::Undo
                        | WindowTool::UndoResize
                )
            ) =>
        {
            Ok(())
        }
        "windows"
            if caps.accessibility
                && matches!(
                    typed,
                    Some(
                        WindowTool::Press { .. }
                            | WindowTool::FocusField { .. }
                            | WindowTool::PressKey { .. }
                            | WindowTool::TypeText { .. }
                            | WindowTool::ClickPoint { .. }
                            | WindowTool::RightClickPoint { .. }
                            | WindowTool::DragPoint { .. }
                            | WindowTool::SelectRow { .. }
                            | WindowTool::EditText { .. }
                            | WindowTool::SelectTab { .. }
                            | WindowTool::ScrollUp { .. }
                            | WindowTool::ScrollDown { .. }
                            | WindowTool::Batch { .. }
                    )
                ) =>
        {
            Ok(())
        }
        "windows" => Err("Use a verified file row, tab, editable field or resize on Windows."),
        _ => Err("Local Assist is unavailable on this platform."),
    }
}
