//! Read-only walkthrough scope. A same-process sibling is never sufficient.
//! Each OS must re-prove ownership on both sides of the accessibility scan.
use crate::{Desktop, DisplaySurface, Scope, WindowInfo, WindowObservation};

pub(crate) const LOST: &str = "The selected window or its owned surface changed.";
pub fn root(expected: &WindowInfo) -> Result<WindowInfo, &'static str> {
    let current = Desktop.resolve_window(Scope::from(expected))?;
    if current.app_name != expected.app_name || current.title != expected.title {
        return Err(LOST);
    }
    Ok(current)
}
pub fn snapshot(
    expected: &WindowInfo,
    revision: u64,
) -> Result<Option<WindowObservation>, &'static str> {
    let anchor = root(expected)?;
    #[cfg(target_os = "macos")]
    let surface = crate::macos::guide_surface(&anchor, revision)?;
    #[cfg(windows)]
    let surface = crate::windows::guide_surface(&anchor, revision)?;
    #[cfg(not(any(target_os = "macos", windows)))]
    let surface: Option<WindowObservation> = None;
    let Some(view) = surface else { return Ok(None) };
    if view.window.pid != anchor.pid
        || !view.window.is_focused
        || !view.window.bounds.is_valid()
        || !view.semantic_available
        || root(expected)?.bounds != anchor.bounds
    {
        return Err(LOST);
    }
    view.check_disclosure()?;
    Ok(Some(view))
}
pub fn activation_age_ms() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::actions::activation_age_ms()
    }
    #[cfg(not(target_os = "macos"))]
    {
        crate::physical_input_age_ms()
    }
}
pub fn pointer_activation() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::macos::actions::pointer_activation()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}
