//! Permit-checked macOS pointer dispatch: routes to `kCGSessionEventTap` when
//! the verified target window is focused, or directly to `CGEventPostToPid`
//! with target window routing fields (`91`/`92`) in non-intrusive Background Mode.
use super::*;
use crate::input::{PointClick, PointDrag, RightClick};

const CG_EVENT_SOURCE_PRIVATE: i32 = -1;
const CG_SESSION_EVENT_TAP: u32 = 1;
const CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
const CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
const CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
const CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
const CG_EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;
const CG_MOUSE_BUTTON_LEFT: u32 = 0;
const CG_MOUSE_BUTTON_RIGHT: u32 = 1;
const CG_MOUSE_EVENT_CLICK_STATE: u32 = 1;
const CG_MOUSE_EVENT_WINDOW_UNDER_POINTER: u32 = 91;
const CG_MOUSE_EVENT_WINDOW_UNDER_POINTER_CAN_HANDLE: u32 = 92;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct CgPoint {
    pub(super) x: f64,
    pub(super) y: f64,
}

unsafe extern "C" {
    fn CGEventSourceCreate(state_id: i32) -> *const c_void;
    fn CGEventCreateMouseEvent(
        source: *const c_void,
        mouse_type: u32,
        mouse_cursor_position: CgPoint,
        mouse_button: u32,
    ) -> *const c_void;
    fn CGEventSetIntegerValueField(event: *const c_void, field: u32, value: i64);
    fn CGEventPost(tap: u32, event: *const c_void);
    fn CGEventPostToPid(pid: i32, event: *const c_void);
    fn AXUIElementCopyElementAtPosition(
        application: *const c_void,
        x: f32,
        y: f32,
        element: *mut *const c_void,
    ) -> i32;
}

fn post_mouse_event(w: &WindowInfo, event: &CfOwned, pt: CgPoint) {
    if w.is_focused {
        crate::macos::record_agent_cursor(pt.x, pt.y);
        unsafe { CGEventPost(CG_SESSION_EVENT_TAP, event.as_ptr()) };
    } else {
        if let Ok(wid) = i64::try_from(w.id) {
            if wid > 0 {
                unsafe {
                    CGEventSetIntegerValueField(
                        event.as_ptr(),
                        CG_MOUSE_EVENT_WINDOW_UNDER_POINTER,
                        wid,
                    );
                    CGEventSetIntegerValueField(
                        event.as_ptr(),
                        CG_MOUSE_EVENT_WINDOW_UNDER_POINTER_CAN_HANDLE,
                        wid,
                    );
                }
            }
        }
        unsafe { CGEventPostToPid(w.pid as i32, event.as_ptr()) };
    }
}

fn is_blocked_point_target(pid: u32, pt: CgPoint) -> bool {
    let Some(app) = (unsafe { CfOwned::from_create(AXUIElementCreateApplication(pid as i32)) })
    else {
        return false;
    };
    let mut raw: *const c_void = std::ptr::null();
    let status = unsafe {
        AXUIElementCopyElementAtPosition(app.as_ptr(), pt.x as f32, pt.y as f32, &raw mut raw)
    };
    if status != AX_ERROR_SUCCESS {
        return false;
    }
    let Some(hit) = (unsafe { CfOwned::from_create(raw) }) else {
        return false;
    };
    if matches!(
        unsafe { ax_string(hit.as_ptr(), "AXRole") }.as_deref(),
        Some("AXSecureTextField")
    ) || matches!(
        unsafe { ax_string(hit.as_ptr(), "AXSubrole") }.as_deref(),
        Some("AXSecureTextField")
    ) {
        return true;
    }
    for attr in ["AXTitle", "AXDescription"] {
        if let Some(label) = unsafe { ax_string(hit.as_ptr(), attr) } {
            if !label.trim().is_empty()
                && (crate::privacy::sensitive(&label)
                    || !crate::semantic::safe_control_label(&label))
            {
                return true;
            }
        }
    }
    false
}

fn post_click(w: &WindowInfo, source: &CfOwned, pt: CgPoint, click_state: i64) -> Result<()> {
    let down = unsafe {
        CfOwned::from_create(CGEventCreateMouseEvent(
            source.as_ptr(),
            CG_EVENT_LEFT_MOUSE_DOWN,
            pt,
            CG_MOUSE_BUTTON_LEFT,
        ))
    }
    .ok_or(BLOCKED)?;
    let up = unsafe {
        CfOwned::from_create(CGEventCreateMouseEvent(
            source.as_ptr(),
            CG_EVENT_LEFT_MOUSE_UP,
            pt,
            CG_MOUSE_BUTTON_LEFT,
        ))
    }
    .ok_or(BLOCKED)?;
    if click_state > 1 {
        unsafe {
            CGEventSetIntegerValueField(down.as_ptr(), CG_MOUSE_EVENT_CLICK_STATE, click_state);
            CGEventSetIntegerValueField(up.as_ptr(), CG_MOUSE_EVENT_CLICK_STATE, click_state);
        }
    }
    post_mouse_event(w, &down, pt);
    std::thread::sleep(Duration::from_millis(24));
    post_mouse_event(w, &up, pt);
    Ok(())
}

/// Permit-checked coordinate click strictly inside the verified window bounds
/// (normalized 1..=999), with AX hit-test veto against secure fields and
/// consequential controls.
pub(super) fn click_point(
    w: &WindowInfo,
    click: &PointClick,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = PointClick::parse(click.x, click.y, click.double_click)?;
    let target = validated.screen_point(w.bounds).ok_or(CHANGED)?;
    let _root = check_scope(w, w.is_focused)?;
    let pt = CgPoint {
        x: target.x,
        y: target.y,
    };
    if is_blocked_point_target(w.pid, pt) {
        return Err(BLOCKED);
    }
    guard(active)?;
    let source = unsafe { CfOwned::from_create(CGEventSourceCreate(CG_EVENT_SOURCE_PRIVATE)) }
        .ok_or(BLOCKED)?;
    post_click(w, &source, pt, 1)?;
    if validated.double_click {
        std::thread::sleep(Duration::from_millis(40));
        guard(active)?;
        post_click(w, &source, pt, 2)?;
    }
    std::thread::sleep(Duration::from_millis(80));
    if !active() {
        return Ok(None);
    }
    let still_present = list_windows(std::process::id())
        .into_iter()
        .any(|win| win.pid == w.pid);
    Ok(still_present.then_some(1))
}

/// Permit-checked secondary (context-menu) click strictly inside the verified
/// window bounds (normalized 1..=999), with AX hit-test veto against secure
/// fields and consequential controls.
pub(super) fn right_click_point(
    w: &WindowInfo,
    click: &RightClick,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = RightClick::parse(click.x, click.y)?;
    let target = validated.screen_point(w.bounds).ok_or(CHANGED)?;
    let _root = check_scope(w, w.is_focused)?;
    let pt = CgPoint {
        x: target.x,
        y: target.y,
    };
    if is_blocked_point_target(w.pid, pt) {
        return Err(BLOCKED);
    }
    guard(active)?;
    let source = unsafe { CfOwned::from_create(CGEventSourceCreate(CG_EVENT_SOURCE_PRIVATE)) }
        .ok_or(BLOCKED)?;
    let down = unsafe {
        CfOwned::from_create(CGEventCreateMouseEvent(
            source.as_ptr(),
            CG_EVENT_RIGHT_MOUSE_DOWN,
            pt,
            CG_MOUSE_BUTTON_RIGHT,
        ))
    }
    .ok_or(BLOCKED)?;
    let up = unsafe {
        CfOwned::from_create(CGEventCreateMouseEvent(
            source.as_ptr(),
            CG_EVENT_RIGHT_MOUSE_UP,
            pt,
            CG_MOUSE_BUTTON_RIGHT,
        ))
    }
    .ok_or(BLOCKED)?;
    guard(active)?;
    post_mouse_event(w, &down, pt);
    std::thread::sleep(Duration::from_millis(24));
    post_mouse_event(w, &up, pt);
    std::thread::sleep(Duration::from_millis(80));
    if !active() {
        return Ok(None);
    }
    let still_present = list_windows(std::process::id())
        .into_iter()
        .any(|win| win.pid == w.pid);
    Ok(still_present.then_some(1))
}

/// Permit-checked interpolated pointer drag strictly inside the verified
/// window bounds (normalized 1..=999), with AX hit-test vetoes along the path
/// and guaranteed left-button release on Stop or takeover.
pub(super) fn drag_point(
    w: &WindowInfo,
    drag: &PointDrag,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = PointDrag::parse(drag.from_x, drag.from_y, drag.to_x, drag.to_y)?;
    let (from, to) = validated.screen_points(w.bounds).ok_or(CHANGED)?;
    let _root = check_scope(w, w.is_focused)?;
    for sample_idx in 0..=4 {
        let t = f64::from(sample_idx) / 4.0;
        let sample = CgPoint {
            x: from.x + (to.x - from.x) * t,
            y: from.y + (to.y - from.y) * t,
        };
        if is_blocked_point_target(w.pid, sample) {
            return Err(BLOCKED);
        }
    }
    guard(active)?;
    let source = unsafe { CfOwned::from_create(CGEventSourceCreate(CG_EVENT_SOURCE_PRIVATE)) }
        .ok_or(BLOCKED)?;
    let start_pt = CgPoint {
        x: from.x,
        y: from.y,
    };
    let down = unsafe {
        CfOwned::from_create(CGEventCreateMouseEvent(
            source.as_ptr(),
            CG_EVENT_LEFT_MOUSE_DOWN,
            start_pt,
            CG_MOUSE_BUTTON_LEFT,
        ))
    }
    .ok_or(BLOCKED)?;
    let fallback_up = unsafe {
        CfOwned::from_create(CGEventCreateMouseEvent(
            source.as_ptr(),
            CG_EVENT_LEFT_MOUSE_UP,
            start_pt,
            CG_MOUSE_BUTTON_LEFT,
        ))
    }
    .ok_or(BLOCKED)?;
    guard(active)?;
    let mut last_pt = start_pt;
    post_mouse_event(w, &down, last_pt);
    std::thread::sleep(Duration::from_millis(16));
    let mut completed = true;
    for step in 1..=6 {
        if !active() {
            completed = false;
            break;
        }
        let t = f64::from(step) / 6.0;
        let pt = CgPoint {
            x: from.x + (to.x - from.x) * t,
            y: from.y + (to.y - from.y) * t,
        };
        let Some(drag_ev) = (unsafe {
            CfOwned::from_create(CGEventCreateMouseEvent(
                source.as_ptr(),
                CG_EVENT_LEFT_MOUSE_DRAGGED,
                pt,
                CG_MOUSE_BUTTON_LEFT,
            ))
        }) else {
            completed = false;
            break;
        };
        last_pt = pt;
        post_mouse_event(w, &drag_ev, last_pt);
        std::thread::sleep(Duration::from_millis(16));
    }
    if let Some(up) = unsafe {
        CfOwned::from_create(CGEventCreateMouseEvent(
            source.as_ptr(),
            CG_EVENT_LEFT_MOUSE_UP,
            last_pt,
            CG_MOUSE_BUTTON_LEFT,
        ))
    } {
        post_mouse_event(w, &up, last_pt);
    } else {
        post_mouse_event(w, &fallback_up, last_pt);
    }
    if !completed {
        return Ok(None);
    }
    std::thread::sleep(Duration::from_millis(80));
    if !active() {
        return Ok(None);
    }
    let still_present = list_windows(std::process::id())
        .into_iter()
        .any(|win| win.pid == w.pid);
    Ok(still_present.then_some(1))
}

/// Permit-checked fallback click at the center of a verified on-screen element
/// inside the target window bounds, used only when semantic `AXPress` /
/// `AXFocused` is unsupported by a web/Electron control.
pub(super) fn click_center(w: &WindowInfo, bounds: Rect, active: &impl Fn() -> bool) -> Result<()> {
    if !bounds.is_valid()
        || bounds.x < w.bounds.x
        || bounds.y < w.bounds.y
        || bounds.x + bounds.width > w.bounds.x + w.bounds.width
        || bounds.y + bounds.height > w.bounds.y + w.bounds.height
    {
        return Err(CHANGED);
    }
    let _root = check_scope(w, w.is_focused)?;
    guard(active)?;
    let pt = CgPoint {
        x: bounds.x + bounds.width / 2.0,
        y: bounds.y + bounds.height / 2.0,
    };
    let source = unsafe { CfOwned::from_create(CGEventSourceCreate(CG_EVENT_SOURCE_PRIVATE)) }
        .ok_or(BLOCKED)?;
    let down = unsafe {
        CfOwned::from_create(CGEventCreateMouseEvent(
            source.as_ptr(),
            CG_EVENT_LEFT_MOUSE_DOWN,
            pt,
            CG_MOUSE_BUTTON_LEFT,
        ))
    }
    .ok_or(BLOCKED)?;
    let up = unsafe {
        CfOwned::from_create(CGEventCreateMouseEvent(
            source.as_ptr(),
            CG_EVENT_LEFT_MOUSE_UP,
            pt,
            CG_MOUSE_BUTTON_LEFT,
        ))
    }
    .ok_or(BLOCKED)?;
    guard(active)?;
    post_mouse_event(w, &down, pt);
    std::thread::sleep(Duration::from_millis(24));
    post_mouse_event(w, &up, pt);
    Ok(())
}
