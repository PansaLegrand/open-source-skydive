//! Permit-checked macOS native keyboard chord and verified-center mouse click
//! dispatch using private CGEvent sources so physical-takeover tracking remains clean.
use super::*;
use crate::input::{PointClick, PointDrag, RightClick, TextInput};
use crate::keys::KeyPress;

const CG_EVENT_SOURCE_PRIVATE: i32 = -1;
// Post permit-authorized private-source events at the login-session tap (`1`)
// downstream of `.hidSystemState` (`0`) so synthetic clicks and keystrokes
// deliver to the focused app without polluting physical HID takeover counters.
const CG_SESSION_EVENT_TAP: u32 = 1;
const CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
const CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
const CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
const CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
const CG_EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;
const CG_MOUSE_BUTTON_LEFT: u32 = 0;
const CG_MOUSE_BUTTON_RIGHT: u32 = 1;
const CG_MOUSE_EVENT_CLICK_STATE: u32 = 1;
const CG_FLAG_SHIFT: u64 = 1 << 17;
const CG_FLAG_CTRL: u64 = 1 << 18;
const CG_FLAG_ALT: u64 = 1 << 19;
const CG_FLAG_CMD: u64 = 1 << 20;
const RETURN_KEYCODE: u16 = 0x24;

#[repr(C)]
#[derive(Clone, Copy)]
struct CgPoint {
    x: f64,
    y: f64,
}

unsafe extern "C" {
    fn CGEventSourceCreate(state_id: i32) -> *const c_void;
    fn CGEventCreateKeyboardEvent(
        source: *const c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> *const c_void;
    fn CGEventCreateMouseEvent(
        source: *const c_void,
        mouse_type: u32,
        mouse_cursor_position: CgPoint,
        mouse_button: u32,
    ) -> *const c_void;
    fn CGEventSetFlags(event: *const c_void, flags: u64);
    fn CGEventKeyboardSetUnicodeString(
        event: *const c_void,
        string_length: usize,
        unicode_string: *const u16,
    );
    fn CGEventSetIntegerValueField(event: *const c_void, field: u32, value: i64);
    fn CGEventPost(tap: u32, event: *const c_void);
    fn AXUIElementCopyElementAtPosition(
        application: *const c_void,
        x: f32,
        y: f32,
        element: *mut *const c_void,
    ) -> i32;
}

fn mac_keycode(key: &str) -> Option<u16> {
    Some(match key {
        "a" => 0x00,
        "f" => 0x03,
        "z" => 0x06,
        "c" => 0x08,
        "r" => 0x0F,
        "t" => 0x11,
        "minus" => 0x1B,
        "plus" => 0x18,
        "0" => 0x1D,
        "]" => 0x1E,
        "[" => 0x21,
        "return" => 0x24,
        "l" => 0x25,
        "j" => 0x26,
        "k" => 0x28,
        "n" => 0x2D,
        "m" => 0x2E,
        "tab" => 0x30,
        "space" => 0x31,
        "escape" => 0x35,
        "home" => 0x73,
        "page_up" => 0x74,
        "end" => 0x77,
        "page_down" => 0x79,
        "left" => 0x7B,
        "right" => 0x7C,
        "down" => 0x7D,
        "up" => 0x7E,
        _ => return None,
    })
}

fn mac_flags(modifiers: &[String]) -> u64 {
    let mut flags = 0u64;
    for m in modifiers {
        match m.as_str() {
            "cmd" => flags |= CG_FLAG_CMD,
            "shift" => flags |= CG_FLAG_SHIFT,
            "alt" => flags |= CG_FLAG_ALT,
            "ctrl" => flags |= CG_FLAG_CTRL,
            _ => {}
        }
    }
    flags
}

fn is_navigation_chord(chord: &KeyPress) -> bool {
    match (chord.modifiers.as_slice(), chord.key.as_str()) {
        ([], "return") => true,
        ([m], "t" | "n" | "r" | "[" | "]" | "left" | "right") if m == "cmd" || m == "ctrl" => true,
        ([m], "left" | "right") if m == "alt" => true,
        _ => false,
    }
}

/// Bounded, interruptible settle after a Return submission or navigation chord
/// so slow page/view loads update `AXTitle` before the next snapshot runs,
/// while exiting early (`<= 360ms`) for ordinary non-navigating apps.
fn settle_navigation(
    w: &WindowInfo,
    before_title: &str,
    expect_load: bool,
    active: &impl Fn() -> bool,
) {
    let start = Instant::now();
    let mut saw_change = false;
    let mut stable_title = String::new();
    let mut stable_ticks = 0u8;
    let max_wait = Duration::from_millis(2200);
    let detect_window = Duration::from_millis(360);
    while start.elapsed() < max_wait {
        std::thread::sleep(Duration::from_millis(60));
        if !active() {
            return;
        }
        let now_title = check_scope(w, false)
            .ok()
            .and_then(|root| unsafe { ax_string(root.as_ptr(), "AXTitle") })
            .unwrap_or_default();
        if !now_title.is_empty() && now_title != before_title {
            saw_change = true;
            let lower = now_title.to_ascii_lowercase();
            let transient_blank = lower.starts_with("about:blank") || lower.starts_with("untitled");
            if !transient_blank && now_title == stable_title {
                stable_ticks += 1;
                if stable_ticks >= 3 {
                    return;
                }
            } else {
                stable_title = now_title;
                stable_ticks = 1;
            }
        } else if !saw_change && !expect_load && start.elapsed() >= detect_window {
            return;
        }
    }
}

/// Dispatch one validated keyboard chord to the verified focused window under
/// active Stop and physical-takeover protection.
pub(crate) fn press_key(
    w: &WindowInfo,
    chord: &KeyPress,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = KeyPress::parse(&chord.key, &chord.modifiers)?;
    let code = mac_keycode(&validated.key).ok_or(BLOCKED)?;
    let flags = mac_flags(&validated.modifiers);
    let root = check_scope(w, true)?;
    let before_title =
        unsafe { ax_string(root.as_ptr(), "AXTitle") }.unwrap_or_else(|| w.title.clone());
    guard(active)?;
    let source = unsafe { CfOwned::from_create(CGEventSourceCreate(CG_EVENT_SOURCE_PRIVATE)) }
        .ok_or(BLOCKED)?;
    let down =
        unsafe { CfOwned::from_create(CGEventCreateKeyboardEvent(source.as_ptr(), code, true)) }
            .ok_or(BLOCKED)?;
    let up =
        unsafe { CfOwned::from_create(CGEventCreateKeyboardEvent(source.as_ptr(), code, false)) }
            .ok_or(BLOCKED)?;
    if flags != 0 {
        unsafe {
            CGEventSetFlags(down.as_ptr(), flags);
            CGEventSetFlags(up.as_ptr(), flags);
        }
    }
    guard(active)?;
    unsafe {
        CGEventPost(CG_SESSION_EVENT_TAP, down.as_ptr());
    }
    std::thread::sleep(Duration::from_millis(24));
    // Always post key-up so a late cancellation never leaves a key stuck down.
    unsafe {
        CGEventPost(CG_SESSION_EVENT_TAP, up.as_ptr());
    }
    if is_navigation_chord(&validated) {
        settle_navigation(w, &before_title, false, active);
    } else {
        std::thread::sleep(Duration::from_millis(80));
    }
    if !active() {
        return Ok(None);
    }
    // Verify the target app/window still exists cleanly after the chord.
    let still_present = list_windows(std::process::id())
        .into_iter()
        .any(|win| win.pid == w.pid);
    Ok(still_present.then_some(1))
}

fn is_secure_or_sensitive_focus(pid: u32) -> bool {
    let Some(app) = (unsafe { CfOwned::from_create(AXUIElementCreateApplication(pid as i32)) })
    else {
        return false;
    };
    let Some(focused) = (unsafe { ax_attr(app.as_ptr(), "AXFocusedUIElement") }) else {
        return false;
    };
    if matches!(
        unsafe { ax_string(focused.as_ptr(), "AXRole") }.as_deref(),
        Some("AXSecureTextField")
    ) || matches!(
        unsafe { ax_string(focused.as_ptr(), "AXSubrole") }.as_deref(),
        Some("AXSecureTextField")
    ) {
        return true;
    }
    for attr in ["AXTitle", "AXDescription", "AXPlaceholderValue"] {
        if let Some(label) = unsafe { ax_string(focused.as_ptr(), attr) } {
            if !label.trim().is_empty() && crate::privacy::sensitive(&label) {
                return true;
            }
        }
    }
    false
}

/// Type validated non-sensitive Unicode text into the currently focused control
/// of the verified focused window, checking Stop and physical takeover between
/// bounded chunks so interruption takes effect immediately.
pub(crate) fn type_text(
    w: &WindowInfo,
    input: &TextInput,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = TextInput::parse(&input.text, input.submit)?;
    let root = check_scope(w, true)?;
    let before_title =
        unsafe { ax_string(root.as_ptr(), "AXTitle") }.unwrap_or_else(|| w.title.clone());
    if is_secure_or_sensitive_focus(w.pid) {
        return Err(BLOCKED);
    }
    guard(active)?;
    let source = unsafe { CfOwned::from_create(CGEventSourceCreate(CG_EVENT_SOURCE_PRIVATE)) }
        .ok_or(BLOCKED)?;
    let lines: Vec<&str> = validated.text.split('\n').collect();
    for (line_idx, line) in lines.iter().enumerate() {
        if line_idx > 0 {
            guard(active)?;
            // Use Shift+Return for internal line breaks so multi-line email/chat
            // bodies never prematurely submit a form before `submit: true`.
            let down = unsafe {
                CfOwned::from_create(CGEventCreateKeyboardEvent(
                    source.as_ptr(),
                    RETURN_KEYCODE,
                    true,
                ))
            }
            .ok_or(BLOCKED)?;
            let up = unsafe {
                CfOwned::from_create(CGEventCreateKeyboardEvent(
                    source.as_ptr(),
                    RETURN_KEYCODE,
                    false,
                ))
            }
            .ok_or(BLOCKED)?;
            unsafe {
                CGEventSetFlags(down.as_ptr(), CG_FLAG_SHIFT);
                CGEventSetFlags(up.as_ptr(), CG_FLAG_SHIFT);
                CGEventPost(CG_SESSION_EVENT_TAP, down.as_ptr());
            }
            std::thread::sleep(Duration::from_millis(18));
            unsafe {
                CGEventPost(CG_SESSION_EVENT_TAP, up.as_ptr());
            }
            std::thread::sleep(Duration::from_millis(18));
        }
        let utf16: Vec<u16> = line.encode_utf16().collect();
        for chunk in utf16.chunks(16) {
            guard(active)?;
            let down = unsafe {
                CfOwned::from_create(CGEventCreateKeyboardEvent(source.as_ptr(), 0, true))
            }
            .ok_or(BLOCKED)?;
            let up = unsafe {
                CfOwned::from_create(CGEventCreateKeyboardEvent(source.as_ptr(), 0, false))
            }
            .ok_or(BLOCKED)?;
            unsafe {
                CGEventKeyboardSetUnicodeString(down.as_ptr(), chunk.len(), chunk.as_ptr());
                CGEventKeyboardSetUnicodeString(up.as_ptr(), chunk.len(), chunk.as_ptr());
                CGEventPost(CG_SESSION_EVENT_TAP, down.as_ptr());
            }
            std::thread::sleep(Duration::from_millis(12));
            // Always post key-up so a late cancellation never leaves a key stuck.
            unsafe {
                CGEventPost(CG_SESSION_EVENT_TAP, up.as_ptr());
            }
            std::thread::sleep(Duration::from_millis(12));
        }
    }
    if validated.submit {
        guard(active)?;
        let down = unsafe {
            CfOwned::from_create(CGEventCreateKeyboardEvent(
                source.as_ptr(),
                RETURN_KEYCODE,
                true,
            ))
        }
        .ok_or(BLOCKED)?;
        let up = unsafe {
            CfOwned::from_create(CGEventCreateKeyboardEvent(
                source.as_ptr(),
                RETURN_KEYCODE,
                false,
            ))
        }
        .ok_or(BLOCKED)?;
        unsafe {
            CGEventPost(CG_SESSION_EVENT_TAP, down.as_ptr());
        }
        std::thread::sleep(Duration::from_millis(24));
        unsafe {
            CGEventPost(CG_SESSION_EVENT_TAP, up.as_ptr());
        }
        let expect_browser_load = before_title.to_ascii_lowercase().contains("new tab")
            || matches!(
                w.app_name.as_str(),
                "Google Chrome" | "Safari" | "Brave Browser" | "Microsoft Edge" | "Arc" | "Firefox"
            );
        settle_navigation(w, &before_title, expect_browser_load, active);
    } else {
        std::thread::sleep(Duration::from_millis(80));
    }
    if !active() {
        return Ok(None);
    }
    let still_present = list_windows(std::process::id())
        .into_iter()
        .any(|win| win.pid == w.pid);
    Ok(still_present.then_some(1))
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

fn post_click(source: &CfOwned, pt: CgPoint, click_state: i64) -> Result<()> {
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
    crate::macos::record_agent_cursor(pt.x, pt.y);
    unsafe {
        CGEventPost(CG_SESSION_EVENT_TAP, down.as_ptr());
    }
    std::thread::sleep(Duration::from_millis(24));
    unsafe {
        CGEventPost(CG_SESSION_EVENT_TAP, up.as_ptr());
    }
    Ok(())
}

/// Permit-checked coordinate click strictly inside the verified focused window
/// bounds (normalized 1..=999), with AX hit-test veto against secure fields and
/// consequential controls.
pub(super) fn click_point(
    w: &WindowInfo,
    click: &PointClick,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = PointClick::parse(click.x, click.y, click.double_click)?;
    let target = validated.screen_point(w.bounds).ok_or(CHANGED)?;
    let _root = check_scope(w, true)?;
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
    post_click(&source, pt, 1)?;
    if validated.double_click {
        std::thread::sleep(Duration::from_millis(40));
        guard(active)?;
        post_click(&source, pt, 2)?;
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
/// focused window bounds (normalized 1..=999), with AX hit-test veto against
/// secure fields and consequential controls.
pub(super) fn right_click_point(
    w: &WindowInfo,
    click: &RightClick,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = RightClick::parse(click.x, click.y)?;
    let target = validated.screen_point(w.bounds).ok_or(CHANGED)?;
    let _root = check_scope(w, true)?;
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
    crate::macos::record_agent_cursor(pt.x, pt.y);
    unsafe {
        CGEventPost(CG_SESSION_EVENT_TAP, down.as_ptr());
    }
    std::thread::sleep(Duration::from_millis(24));
    unsafe {
        CGEventPost(CG_SESSION_EVENT_TAP, up.as_ptr());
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

/// Permit-checked interpolated pointer drag strictly inside the verified
/// focused window bounds (normalized 1..=999), with AX hit-test vetoes along
/// the path and guaranteed left-button release on Stop or takeover.
pub(super) fn drag_point(
    w: &WindowInfo,
    drag: &PointDrag,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = PointDrag::parse(drag.from_x, drag.from_y, drag.to_x, drag.to_y)?;
    let (from, to) = validated.screen_points(w.bounds).ok_or(CHANGED)?;
    let _root = check_scope(w, true)?;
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
    // Pre-allocate a fallback release at start_pt so button-up is guaranteed.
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
    crate::macos::record_agent_cursor(last_pt.x, last_pt.y);
    unsafe {
        CGEventPost(CG_SESSION_EVENT_TAP, down.as_ptr());
    }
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
        crate::macos::record_agent_cursor(last_pt.x, last_pt.y);
        unsafe {
            CGEventPost(CG_SESSION_EVENT_TAP, drag_ev.as_ptr());
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    // Always release the left mouse button, even if cancelled mid-drag.
    crate::macos::record_agent_cursor(last_pt.x, last_pt.y);
    if let Some(up) = unsafe {
        CfOwned::from_create(CGEventCreateMouseEvent(
            source.as_ptr(),
            CG_EVENT_LEFT_MOUSE_UP,
            last_pt,
            CG_MOUSE_BUTTON_LEFT,
        ))
    } {
        unsafe {
            CGEventPost(CG_SESSION_EVENT_TAP, up.as_ptr());
        }
    } else {
        unsafe {
            CGEventPost(CG_SESSION_EVENT_TAP, fallback_up.as_ptr());
        }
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
/// inside the focused window bounds, used only when semantic `AXPress` is
/// unsupported by a web/Electron control.
pub(super) fn click_center(w: &WindowInfo, bounds: Rect, active: &impl Fn() -> bool) -> Result<()> {
    if !bounds.is_valid()
        || bounds.x < w.bounds.x
        || bounds.y < w.bounds.y
        || bounds.x + bounds.width > w.bounds.x + w.bounds.width
        || bounds.y + bounds.height > w.bounds.y + w.bounds.height
    {
        return Err(CHANGED);
    }
    let _root = check_scope(w, true)?;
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
    crate::macos::record_agent_cursor(pt.x, pt.y);
    unsafe {
        CGEventPost(CG_SESSION_EVENT_TAP, down.as_ptr());
    }
    std::thread::sleep(Duration::from_millis(24));
    unsafe {
        CGEventPost(CG_SESSION_EVENT_TAP, up.as_ptr());
    }
    Ok(())
}
