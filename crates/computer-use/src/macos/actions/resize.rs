//! Bounded width changes on a single standard window.
use super::*;
use crate::semantic::allowed_size;

pub(super) fn set_width(
    window: &WindowInfo,
    width: u32,
    current: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    if !allowed_size(window.bounds, width) {
        return Err("Choose a width change of 1–256 points within 320–4096.");
    }
    let root = check_scope(window, window.is_focused)?;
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
    let fresh = check_scope(window, window.is_focused)?;
    if !same_node(&root, &fresh) || unsafe { ax_bounds(fresh.as_ptr()) } != Some(before) {
        return Err(CHANGED);
    }
    post(&root, &key, &value, current, || {
        let w = list_windows(std::process::id()).into_iter().find(|w| {
            (!window.is_focused || w.is_focused)
                && w.id == window.id
                && w.pid == window.pid
                && w.app_name == window.app_name
                && w.title == window.title
        })?;
        let readback = ax_root(&w)?;
        if !same_node(&root, &readback) {
            return None;
        }
        let bounds = unsafe { ax_bounds(readback.as_ptr()) }?;
        let expected = Rect {
            width: size.width,
            ..before
        };
        // CoreGraphics and AX can publish the new geometry in different
        // frames. A clamped or unchanged width remains inconclusive.
        Some(if w.bounds == expected && bounds == expected {
            Attribute::Applied
        } else {
            Attribute::Pending
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
