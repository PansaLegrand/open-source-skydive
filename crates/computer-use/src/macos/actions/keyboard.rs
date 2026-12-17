//! Permit-checked macOS native keyboard chord and verified-center mouse click
//! dispatch using private CGEvent sources so physical-takeover tracking remains clean.
use super::*;
use crate::keys::KeyPress;

const CG_EVENT_SOURCE_PRIVATE: i32 = -1;
const CG_HID_EVENT_TAP: u32 = 0;
const CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
const CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
const CG_MOUSE_BUTTON_LEFT: u32 = 0;
const CG_FLAG_SHIFT: u64 = 1 << 17;
const CG_FLAG_CTRL: u64 = 1 << 18;
const CG_FLAG_ALT: u64 = 1 << 19;
const CG_FLAG_CMD: u64 = 1 << 20;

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
    fn CGEventPost(tap: u32, event: *const c_void);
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

/// Dispatch one validated keyboard chord to the verified focused window under
/// active Stop and physical-takeover protection.
pub(super) fn press_key(
    w: &WindowInfo,
    chord: &KeyPress,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = KeyPress::parse(&chord.key, &chord.modifiers)?;
    let code = mac_keycode(&validated.key).ok_or(BLOCKED)?;
    let flags = mac_flags(&validated.modifiers);
    let _root = check_scope(w, true)?;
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
        CGEventPost(CG_HID_EVENT_TAP, down.as_ptr());
    }
    std::thread::sleep(Duration::from_millis(24));
    // Always post key-up so a late cancellation never leaves a key stuck down.
    unsafe {
        CGEventPost(CG_HID_EVENT_TAP, up.as_ptr());
    }
    std::thread::sleep(Duration::from_millis(80));
    if !active() {
        return Ok(None);
    }
    // Verify the target app/window still exists cleanly after the chord.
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
    unsafe {
        CGEventPost(CG_HID_EVENT_TAP, down.as_ptr());
    }
    std::thread::sleep(Duration::from_millis(24));
    unsafe {
        CGEventPost(CG_HID_EVENT_TAP, up.as_ptr());
    }
    Ok(())
}
