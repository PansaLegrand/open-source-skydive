//! AX proves there is exactly one standard window, including windows that
//! the on-screen CoreGraphics inventory omits (minimized or on other spaces).
use super::*;

pub(crate) fn single_window(w: &WindowInfo) -> Option<()> {
    // SAFETY: the process is bound by the caller. All copied AX objects are
    // retained and checked before reading their structural attributes.
    unsafe {
        if AXIsProcessTrusted() == 0 {
            return None;
        }
        let app = CfOwned::from_create(AXUIElementCreateApplication(w.pid as i32))?;
        if !prepare_ax(app.as_ptr()) {
            return None;
        }
        let mut windows = actions::children(&app, "AXWindows", 1)?;
        let node = windows.pop()?;
        let p = node.as_ptr();
        let mut owner = 0;
        if AXUIElementGetPid(p, &raw mut owner) != AX_ERROR_SUCCESS
            || owner != w.pid as i32
            || ax_string(p, "AXSubrole")? != "AXStandardWindow"
            || ax_string(p, "AXTitle")? != w.title
            || ax_bounds(p)? != w.bounds
            || cf_to_bool(ax_attr(p, "AXMinimized")?.as_ptr())?
            || cf_to_bool(ax_attr(p, "AXModal")?.as_ptr())?
            || actions::writable(&node, "AXSize").is_err()
        {
            return None;
        }
        match ax_attr_result(p, "AXSheets") {
            Ok(a)
                if CFGetTypeID(a.as_ptr()) == CFArrayGetTypeID()
                    && CFArrayGetCount(a.as_ptr()) == 0 => {}
            Err(AX_ERROR_ATTRIBUTE_UNSUPPORTED | -25212) => {}
            _ => return None,
        }
        Some(())
    }
}
