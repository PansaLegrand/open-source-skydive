//! Permit-checked Windows keyboard chord, Unicode text-typing, and normalized
//! window-coordinate pointer synthesis (`SendInput`) under Per-Monitor V2 DPI,
//! UIA password/consequential hit-test vetoes, and synthetic-tick tracking so
//! `GetLastInputInfo` physical-takeover preemption remains accurate.
use crate::input::{PointClick, PointDrag, RightClick, TextInput};
use crate::keys::KeyPress;
use crate::{Rect, UiElement, WindowInfo};
use ::windows::Win32::{
    Foundation::HWND,
    UI::{
        Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
            KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
            MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
            MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_RETURN,
            VK_SHIFT,
        },
        WindowsAndMessaging::{
            GetForegroundWindow, GetGUIThreadInfo, GetSystemMetrics, GetWindowLongW,
            GetWindowThreadProcessId, ES_PASSWORD, GUITHREADINFO, GWL_STYLE, SM_CXVIRTUALSCREEN,
            SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        },
    },
};
use std::time::Duration;

type Result<T> = std::result::Result<T, &'static str>;

const CHANGED: &str = "Window changed or is no longer focused. Check the selected target.";
const BLOCKED: &str = "This input target is protected, consequential, or unavailable.";
const STOPPED: &str = "Cancelled before dispatch.";

fn guard(active: &impl Fn() -> bool) -> Result<()> {
    if !active() {
        return Err(STOPPED);
    }
    Ok(())
}

fn win_vk(key: &str) -> Option<VIRTUAL_KEY> {
    let code = match key {
        "space" => 0x20,
        "return" => 0x0D,
        "escape" => 0x1B,
        "tab" => 0x09,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "page_up" => 0x21,
        "page_down" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "0" => 0x30,
        "a" => 0x41,
        "c" => 0x43,
        "f" => 0x46,
        "j" => 0x4A,
        "k" => 0x4B,
        "l" => 0x4C,
        "m" => 0x4D,
        "n" => 0x4E,
        "r" => 0x52,
        "t" => 0x54,
        "z" => 0x5A,
        "plus" => 0xBB,
        "minus" => 0xBD,
        "[" => 0xDB,
        "]" => 0xDD,
        _ => return None,
    };
    Some(VIRTUAL_KEY(code))
}

/// Map canonical modifiers to non-OS-escaping Win32 virtual keys.
/// Note: `"cmd"` maps to `VK_CONTROL` (never `VK_LWIN`, which would trigger OS
/// shell shortcuts like `Win+L` or `Win+R`).
fn win_modifiers(modifiers: &[String]) -> Vec<VIRTUAL_KEY> {
    let mut out = Vec::with_capacity(modifiers.len());
    for m in modifiers {
        let vk = match m.as_str() {
            "ctrl" | "cmd" => VK_CONTROL,
            "shift" => VK_SHIFT,
            "alt" => VK_MENU,
            _ => continue,
        };
        if !out.contains(&vk) {
            out.push(vk);
        }
    }
    out
}

fn vk_event(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn unicode_event(unit: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: if up {
                    KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                } else {
                    KEYEVENTF_UNICODE
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn virtual_desktop_norm(px: f64, origin: i32, span: i32) -> Option<i32> {
    if !px.is_finite() || span <= 0 {
        return None;
    }
    let offset = px.round() - f64::from(origin);
    if !(0.0..f64::from(span)).contains(&offset) {
        return None;
    }
    let norm = ((offset * 65536.0 + 32768.0) / f64::from(span))
        .floor()
        .clamp(0.0, 65535.0) as i32;
    Some(norm)
}

fn mouse_abs_coords(px: f64, py: f64) -> Option<(i32, i32)> {
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    let dx = virtual_desktop_norm(px, vx, vw)?;
    let dy = virtual_desktop_norm(py, vy, vh)?;
    Some((dx, dy))
}

fn send_batch(inputs: &[INPUT]) -> bool {
    if inputs.is_empty() {
        return true;
    }
    super::resize::with_synthetic_input(|| {
        let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
        sent as usize == inputs.len()
    })
}

/// Unconditional release path (key-up / button-up) so a mid-gesture Stop or
/// physical takeover never leaves a modifier or mouse button held down, while
/// intentionally leaving `LAST` untouched so takeover detection stays tripped.
fn send_release_unconditional(inputs: &[INPUT]) {
    if !inputs.is_empty() {
        unsafe {
            let _ = SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }
}

fn check_foreground_window(w: &WindowInfo) -> Result<HWND> {
    if w.pid == 0 || w.pid == std::process::id() || w.id == 0 || w.id > u64::from(u32::MAX) {
        return Err(CHANGED);
    }
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() || u64::from(hwnd.0 as u32) != w.id || !super::uia::current(w, hwnd) {
        return Err(CHANGED);
    }
    let mut owner = 0u32;
    let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut owner)) };
    if thread == 0 || owner != w.pid {
        return Err(CHANGED);
    }
    Ok(hwnd)
}

fn win32_password_focus(hwnd: HWND) -> bool {
    let mut gui = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let thread = unsafe { GetWindowThreadProcessId(hwnd, None) };
    if thread == 0 || unsafe { GetGUIThreadInfo(thread, &raw mut gui) }.is_err() {
        return false;
    }
    if gui.hwndFocus.is_invalid() {
        return false;
    }
    let style = unsafe { GetWindowLongW(gui.hwndFocus, GWL_STYLE) } as u32;
    (style & (ES_PASSWORD as u32)) != 0
}

fn still_alive(pid: u32) -> bool {
    super::list_windows(std::process::id())
        .into_iter()
        .any(|win| win.pid == pid)
}

pub(crate) fn press_key(
    w: &WindowInfo,
    chord: &KeyPress,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = KeyPress::parse(&chord.key, &chord.modifiers)?;
    let key = win_vk(&validated.key).ok_or(BLOCKED)?;
    let mods = win_modifiers(&validated.modifiers);
    let _pixels = super::resize::PhysicalPixels::enter().ok_or(CHANGED)?;
    let _hwnd = check_foreground_window(w)?;
    guard(active)?;

    let mut down = Vec::with_capacity(mods.len() + 1);
    for &m in &mods {
        down.push(vk_event(m, false));
    }
    down.push(vk_event(key, false));

    let mut up = Vec::with_capacity(mods.len() + 1);
    up.push(vk_event(key, true));
    for &m in mods.iter().rev() {
        up.push(vk_event(m, true));
    }

    if !send_batch(&down) {
        return Err(STOPPED);
    }
    std::thread::sleep(Duration::from_millis(24));
    if active() {
        let _ = send_batch(&up);
    } else {
        send_release_unconditional(&up);
        return Ok(None);
    }
    std::thread::sleep(Duration::from_millis(80));
    if !active() {
        return Ok(None);
    }
    Ok(still_alive(w.pid).then_some(1))
}

pub(crate) fn type_text(
    w: &WindowInfo,
    input: &TextInput,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = TextInput::parse(&input.text, input.submit)?;
    let _pixels = super::resize::PhysicalPixels::enter().ok_or(CHANGED)?;
    let hwnd = check_foreground_window(w)?;
    if win32_password_focus(hwnd) || super::uia::is_password_focused() {
        return Err(BLOCKED);
    }
    guard(active)?;

    let lines: Vec<&str> = validated.text.split('\n').collect();
    for (line_idx, line) in lines.iter().enumerate() {
        if line_idx > 0 {
            guard(active)?;
            // Shift+Return inserts a soft newline without prematurely submitting forms.
            let down = [vk_event(VK_SHIFT, false), vk_event(VK_RETURN, false)];
            let up = [vk_event(VK_RETURN, true), vk_event(VK_SHIFT, true)];
            if !send_batch(&down) {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(16));
            if active() {
                let _ = send_batch(&up);
            } else {
                send_release_unconditional(&up);
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        let utf16: Vec<u16> = line.encode_utf16().collect();
        for chunk in utf16.chunks(16) {
            guard(active)?;
            let mut events = Vec::with_capacity(chunk.len() * 2);
            for &unit in chunk {
                events.push(unicode_event(unit, false));
                events.push(unicode_event(unit, true));
            }
            if !send_batch(&events) {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    }
    if validated.submit {
        guard(active)?;
        let down = [vk_event(VK_RETURN, false)];
        let up = [vk_event(VK_RETURN, true)];
        if !send_batch(&down) {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(24));
        if active() {
            let _ = send_batch(&up);
        } else {
            send_release_unconditional(&up);
            return Ok(None);
        }
    }
    std::thread::sleep(Duration::from_millis(80));
    if !active() {
        return Ok(None);
    }
    Ok(still_alive(w.pid).then_some(1))
}

fn post_mouse_button(dx: i32, dy: i32, right: bool, active: &impl Fn() -> bool) -> Result<bool> {
    let abs = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
    let (down_flag, up_flag) = if right {
        (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
    } else {
        (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
    };
    let down = [INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: abs | down_flag,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }];
    let up = [INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: abs | up_flag,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }];
    if !send_batch(&down) {
        return Err(STOPPED);
    }
    std::thread::sleep(Duration::from_millis(24));
    if active() {
        let _ = send_batch(&up);
        Ok(true)
    } else {
        send_release_unconditional(&up);
        Ok(false)
    }
}

pub(crate) fn click_point(
    w: &WindowInfo,
    click: &PointClick,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = PointClick::parse(click.x, click.y, click.double_click)?;
    let _pixels = super::resize::PhysicalPixels::enter().ok_or(CHANGED)?;
    let _hwnd = check_foreground_window(w)?;
    let pt = validated.screen_point(w.bounds).ok_or(CHANGED)?;
    if super::uia::hit_test_veto(pt.x.round() as i32, pt.y.round() as i32) {
        return Err(BLOCKED);
    }
    let (dx, dy) = mouse_abs_coords(pt.x, pt.y).ok_or(CHANGED)?;
    guard(active)?;
    if !post_mouse_button(dx, dy, false, active)? {
        return Ok(None);
    }
    if validated.double_click {
        std::thread::sleep(Duration::from_millis(40));
        if !active() || !post_mouse_button(dx, dy, false, active)? {
            return Ok(None);
        }
    }
    std::thread::sleep(Duration::from_millis(80));
    if !active() {
        return Ok(None);
    }
    Ok(still_alive(w.pid).then_some(1))
}

pub(crate) fn right_click_point(
    w: &WindowInfo,
    click: &RightClick,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = RightClick::parse(click.x, click.y)?;
    let _pixels = super::resize::PhysicalPixels::enter().ok_or(CHANGED)?;
    let _hwnd = check_foreground_window(w)?;
    let pt = validated.screen_point(w.bounds).ok_or(CHANGED)?;
    if super::uia::hit_test_veto(pt.x.round() as i32, pt.y.round() as i32) {
        return Err(BLOCKED);
    }
    let (dx, dy) = mouse_abs_coords(pt.x, pt.y).ok_or(CHANGED)?;
    guard(active)?;
    if !post_mouse_button(dx, dy, true, active)? {
        return Ok(None);
    }
    std::thread::sleep(Duration::from_millis(80));
    if !active() {
        return Ok(None);
    }
    Ok(still_alive(w.pid).then_some(1))
}

pub(crate) fn drag_point(
    w: &WindowInfo,
    drag: &PointDrag,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = PointDrag::parse(drag.from_x, drag.from_y, drag.to_x, drag.to_y)?;
    let _pixels = super::resize::PhysicalPixels::enter().ok_or(CHANGED)?;
    let _hwnd = check_foreground_window(w)?;
    let (from, to) = validated.screen_points(w.bounds).ok_or(CHANGED)?;
    for sample_idx in 0..=4 {
        let t = f64::from(sample_idx) / 4.0;
        let sx = (from.x + (to.x - from.x) * t).round() as i32;
        let sy = (from.y + (to.y - from.y) * t).round() as i32;
        if super::uia::hit_test_veto(sx, sy) {
            return Err(BLOCKED);
        }
    }
    let (start_dx, start_dy) = mouse_abs_coords(from.x, from.y).ok_or(CHANGED)?;
    let mut steps = Vec::with_capacity(6);
    for step in 1..=6 {
        let t = f64::from(step) / 6.0;
        let px = from.x + (to.x - from.x) * t;
        let py = from.y + (to.y - from.y) * t;
        steps.push(mouse_abs_coords(px, py).ok_or(CHANGED)?);
    }
    guard(active)?;

    let abs = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
    let down = [INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: start_dx,
                dy: start_dy,
                mouseData: 0,
                dwFlags: abs | MOUSEEVENTF_LEFTDOWN,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }];
    if !send_batch(&down) {
        return Err(STOPPED);
    }
    let mut last_dx = start_dx;
    let mut last_dy = start_dy;
    let mut completed = true;
    std::thread::sleep(Duration::from_millis(16));
    for (dx, dy) in steps {
        if !active() {
            completed = false;
            break;
        }
        let move_ev = [INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: abs,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }];
        if !send_batch(&move_ev) {
            completed = false;
            break;
        }
        last_dx = dx;
        last_dy = dy;
        std::thread::sleep(Duration::from_millis(16));
    }
    let up = [INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: last_dx,
                dy: last_dy,
                mouseData: 0,
                dwFlags: abs | MOUSEEVENTF_LEFTUP,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }];
    if completed && active() {
        let _ = send_batch(&up);
    } else {
        send_release_unconditional(&up);
        return Ok(None);
    }
    std::thread::sleep(Duration::from_millis(80));
    if !active() {
        return Ok(None);
    }
    Ok(still_alive(w.pid).then_some(1))
}

pub(super) fn click_center(w: &WindowInfo, bounds: Rect, active: &impl Fn() -> bool) -> Result<()> {
    if !bounds.is_valid() || !super::uia::inside(w.bounds, bounds) {
        return Err(CHANGED);
    }
    let _hwnd = check_foreground_window(w)?;
    let cx = bounds.x + bounds.width / 2.0;
    let cy = bounds.y + bounds.height / 2.0;
    if super::uia::hit_test_veto(cx.round() as i32, cy.round() as i32) {
        return Err(BLOCKED);
    }
    let (dx, dy) = mouse_abs_coords(cx, cy).ok_or(CHANGED)?;
    guard(active)?;
    let _ = post_mouse_button(dx, dy, false, active)?;
    Ok(())
}

pub(crate) fn focus_field(
    w: &WindowInfo,
    el: &UiElement,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    if !crate::input::focusable_field(el) {
        return Err(BLOCKED);
    }
    let _pixels = super::resize::PhysicalPixels::enter().ok_or(CHANGED)?;
    let _hwnd = check_foreground_window(w)?;
    guard(active)?;
    let focused = super::uia::focus_element(w, el, active).unwrap_or(false);
    if !focused {
        click_center(w, el.bounds, active)?;
    }
    std::thread::sleep(Duration::from_millis(60));
    if !active() {
        return Ok(None);
    }
    Ok(still_alive(w.pid).then_some(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_allowed_key_maps_to_a_win32_virtual_key_without_os_escape() {
        for &name in crate::keys::ALLOWED_KEYS {
            assert!(win_vk(name).is_some(), "missing Win32 VK for {name}");
        }
        let mods = vec!["cmd".to_owned(), "shift".to_owned()];
        let mapped = win_modifiers(&mods);
        assert_eq!(mapped, vec![VK_CONTROL, VK_SHIFT]);
        // Never emit VK_LWIN (0x5B) or VK_RWIN (0x5C).
        assert!(!mapped.contains(&VIRTUAL_KEY(0x5B)));
        assert!(!mapped.contains(&VIRTUAL_KEY(0x5C)));
    }

    #[test]
    fn virtual_desktop_normalization_handles_negative_monitor_origins() {
        for px in [-1920, -1420, -1, 0, 960, 1919] {
            let norm = virtual_desktop_norm(f64::from(px), -1920, 3840).unwrap();
            assert!((0..=65535).contains(&norm));
            let recovered = -1920 + ((i64::from(norm) * 3840) / 65536) as i32;
            assert_eq!(recovered, px);
        }
        assert!(virtual_desktop_norm(-1921.0, -1920, 3840).is_none());
        assert!(virtual_desktop_norm(1920.0, -1920, 3840).is_none());
        assert!(virtual_desktop_norm(0.0, 0, 0).is_none());
    }
}
