//! Only typed, width-only changes on an already foreground Windows window.
//! No activation, pointer/keyboard events, placement writes, or retries.
use crate::{Rect, SemanticAction, SemanticOp, WindowInfo};
use ::windows::Win32::{
    Foundation::{GetLastError, SetLastError, ERROR_SUCCESS, HWND, RECT},
    Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONULL,
    },
    System::SystemInformation::GetTickCount64,
    UI::{
        HiDpi::{
            GetAwarenessFromDpiAwarenessContext, GetDpiForWindow, GetThreadDpiAwarenessContext,
            GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_PER_MONITOR_AWARE,
        },
        Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
        WindowsAndMessaging::{
            GetAncestor, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongW,
            GetWindowRect, GetWindowThreadProcessId, IsHungAppWindow, IsZoomed, SetWindowPos,
            GA_ROOTOWNER, GUITHREADINFO, GUI_INMENUMODE, GUI_INMOVESIZE, GUI_POPUPMENUMODE,
            GUI_SYSTEMMENUMODE, GWL_EXSTYLE, GWL_STYLE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOZORDER, WS_CAPTION, WS_CHILD, WS_DISABLED,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
            WS_MAXIMIZE, WS_MINIMIZE, WS_POPUP, WS_THICKFRAME, WS_VISIBLE,
        },
    },
};
use skydive_controller::ActionPermit;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

const CHANGED: &str = "Window changed, unavailable or unsupported. Check the selected window.";
const STOPPED: &str = "Cancelled before resize.";
const LIMIT: &str = "Resize needs an 80 px change within 320–4096 px and one monitor's work area.";
const READBACK: Duration = Duration::from_millis(450);

fn input_stamp() -> Option<u32> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: caller-owned fixed-size struct, no key or pointer data.
    unsafe {
        GetLastInputInfo(&raw mut info)
            .as_bool()
            .then_some(info.dwTime)
    }
}

fn tick_age(now: u32, last: u32) -> Option<u64> {
    // LASTINPUTINFO uses a wrapping 32-bit tick. Reject a future or ambiguous stamp.
    let age = now.wrapping_sub(last);
    (age <= i32::MAX as u32).then_some(u64::from(age))
}

static LAST: Mutex<Option<(u32, Instant)>> = Mutex::new(None);

fn monitored_input() -> Option<(u32, Instant)> {
    // The session tick can go backwards, including on injected events.
    // Once sampled, every change restarts the local quiet interval.
    let mut last = LAST.lock().ok()?;
    let stamp = input_stamp()?;
    let now = Instant::now();
    let since = match *last {
        Some((old, when)) if old == stamp => when,
        Some(_) => now,
        // SAFETY: pure system uptime query. No event data is retained.
        None => now.checked_sub(Duration::from_millis(tick_age(
            unsafe { GetTickCount64() } as u32,
            stamp,
        )?))?,
    };
    *last = Some((stamp, since));
    Some((stamp, since))
}

fn settle_synthetic_stamp(
    pre: u32,
    tick_before: u32,
    ok: bool,
    mut read_stamp: impl FnMut() -> Option<u32>,
    mut wait: impl FnMut(),
) -> u32 {
    let mut post = read_stamp().unwrap_or(pre);
    // `SendInput` injects into the Windows raw-input queue; CSRSS may update
    // `LASTINPUTINFO.dwTime` a few milliseconds after `SendInput` returns.
    // When the human was idle from an earlier tick (`tick_before != pre`), poll
    // briefly under `LAST` so the synthetic tick is absorbed instead of falsely
    // tripping physical takeover on the next `active()` check.
    if ok && post == pre && tick_before != pre {
        for _ in 0..12 {
            wait();
            let current = read_stamp().unwrap_or(pre);
            if current != pre {
                post = current;
                break;
            }
        }
    }
    post
}

/// Run one synchronous permit-authorized `SendInput` batch while preserving
/// the existing human-input quiet interval. If any physical input arrived
/// before `f()` runs, resets the quiet interval and refuses to dispatch.
pub(super) fn with_synthetic_input(f: impl FnOnce() -> bool) -> bool {
    let Ok(mut last) = LAST.lock() else {
        return false;
    };
    let Some(pre) = input_stamp() else {
        return false;
    };
    let now = Instant::now();
    let when = match *last {
        Some((old, quiet_since)) if old == pre => quiet_since,
        Some(_) => {
            *last = Some((pre, now));
            return false;
        }
        None => {
            let Some(age) = tick_age(unsafe { GetTickCount64() } as u32, pre) else {
                return false;
            };
            let Some(quiet_since) = now.checked_sub(Duration::from_millis(age)) else {
                return false;
            };
            quiet_since
        }
    };
    let tick_before = unsafe { GetTickCount64() } as u32;
    let ok = f();
    let post = settle_synthetic_stamp(pre, tick_before, ok, input_stamp, || {
        std::thread::sleep(Duration::from_millis(1));
    });
    *last = Some((post, when));
    ok
}

pub(crate) fn physical_input_age_ms() -> Option<u64> {
    let (_, since) = monitored_input()?;
    Some(since.elapsed().as_millis() as u64)
}

/// Preserve the exact last-input stamp and the start of its quiet interval.
/// Sample the same monitor as later width checks, including on approval.
pub(crate) fn priority_sample() -> Option<(u32, Instant)> {
    let sample = monitored_input()?;
    tick_age(unsafe { GetTickCount64() } as u32, sample.0)?;
    Some(sample)
}

pub(super) struct PhysicalPixels(DPI_AWARENESS_CONTEXT);
impl PhysicalPixels {
    pub(super) fn enter() -> Option<Self> {
        // SAFETY: thread-local only. An unaware (-1) previous context is valid.
        let old =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if old.0.is_null() {
            return None;
        }
        let restore = Self(old);
        let mode = unsafe { GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()) };
        (mode == DPI_AWARENESS_PER_MONITOR_AWARE).then_some(restore)
    }
}
impl Drop for PhysicalPixels {
    fn drop(&mut self) {
        // SAFETY: this non-Send guard restores the same thread's prior context.
        unsafe {
            let _ = SetThreadDpiAwarenessContext(self.0);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Frame {
    visible: Rect,
    outer: RECT,
    work: RECT,
    monitor: HMONITOR,
    dpi: u32,
    thread: u32,
    class: [u16; 256],
}

impl Frame {
    fn supported(&self) -> bool {
        let r = self.visible;
        let work = self.work;
        if !r.is_valid()
            || r.width.fract() != 0.
            || !(320.0..=4096.0).contains(&r.width)
            || r.x < f64::from(work.left)
            || r.y < f64::from(work.top)
            || r.x + r.width > f64::from(work.right)
            || r.y + r.height > f64::from(work.bottom)
            || (r.width == f64::from(work.right) - f64::from(work.left)
                && r.height == f64::from(work.bottom) - f64::from(work.top))
        {
            return false;
        }
        // DWM omits invisible borders. A large or negative inset indicates a
        // stale frame or DPI mismatch. Never convert client area to frame size.
        let f = self.outer;
        [
            r.x - f64::from(f.left),
            r.y - f64::from(f.top),
            f64::from(f.right) - (r.x + r.width),
            f64::from(f.bottom) - (r.y + r.height),
        ]
        .into_iter()
        .all(|d| (0.0..=64.0).contains(&d))
    }
    fn with_width(&self, width: u32) -> Option<Self> {
        if !self.supported() || !crate::semantic::allowed_size(self.visible, width) {
            return None;
        }
        let delta = width as i32 - self.visible.width as i32;
        let mut next = self.clone();
        next.visible.width = f64::from(width);
        next.outer.right = next.outer.right.checked_add(delta)?;
        next.supported().then_some(next)
    }
}

fn normal_style(style: u32, extra: u32) -> bool {
    let required = (WS_CAPTION | WS_THICKFRAME | WS_VISIBLE).0;
    let blocked = (WS_CHILD | WS_POPUP | WS_DISABLED | WS_MAXIMIZE | WS_MINIMIZE).0;
    let special =
        (WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT).0;
    style & required == required && style & blocked == 0 && extra & special == 0
}

/// Reuse the width driver's structural restrictions before a separately
/// authorized handoff. The normal foreground checks still run for resize.
pub(crate) fn focus_candidate(window: &WindowInfo, hwnd: HWND) -> bool {
    let Some(_pixels) = PhysicalPixels::enter() else {
        return false;
    };
    // SAFETY: synchronous metadata checks on one public HWND.
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        SetLastError(ERROR_SUCCESS);
        let extra = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        (extra != 0 || GetLastError() == ERROR_SUCCESS)
            && normal_style(style, extra)
            && GetAncestor(hwnd, GA_ROOTOWNER) == hwnd
            && !IsZoomed(hwnd).as_bool()
            && !IsHungAppWindow(hwnd).as_bool()
            && GetAwarenessFromDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd))
                == DPI_AWARENESS_PER_MONITOR_AWARE
            && super::uia::current(window, hwnd)
    }
}

fn foreground(hwnd: HWND, pid: u32) -> Option<u32> {
    let mut owner = 0;
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: these are read-only system queries, using local output buffers.
    unsafe {
        let thread = GetWindowThreadProcessId(hwnd, Some(&raw mut owner));
        if owner != pid
            || thread == 0
            || GetForegroundWindow() != hwnd
            || GetAncestor(hwnd, GA_ROOTOWNER) != hwnd
            || IsZoomed(hwnd).as_bool()
            || IsHungAppWindow(hwnd).as_bool()
        {
            return None;
        }
        GetGUIThreadInfo(0, &raw mut gui).ok()?;
        let busy = (GUI_INMENUMODE | GUI_INMOVESIZE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE).0;
        (gui.hwndActive == hwnd
            && gui.flags.0 & busy == 0
            && gui.hwndCapture.is_invalid()
            && gui.hwndMenuOwner.is_invalid()
            && gui.hwndMoveSize.is_invalid())
        .then_some(thread)
    }
}

fn read(hwnd: HWND, expected: &WindowInfo) -> Option<Frame> {
    let thread = foreground(hwnd, expected.pid)?;
    let mut state = super::EnumState {
        self_pid: std::process::id(),
        foreground: hwnd.0 as isize,
        windows: Vec::new(),
    };
    let mut class = [0; 256];
    let mut outer = RECT::default();
    let mut display = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: reuse the adapter's visibility, cloaking, process, title and
    // DWM frame checks only on the exact foreground HWND. No UI messages.
    unsafe {
        super::enum_cb(hwnd.0 as isize, (&raw mut state) as isize);
        let w = state.windows.pop()?;
        if w.id != expected.id
            || w.pid != expected.pid
            || w.title != expected.title
            || w.app_name != expected.app_name
            || w.app_name == "Unknown application"
        {
            return None;
        }
        let n = GetClassNameW(hwnd, &mut class);
        if !(1..255).contains(&n) {
            return None;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        SetLastError(ERROR_SUCCESS);
        let extra = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (extra == 0 && GetLastError() != ERROR_SUCCESS)
            || !normal_style(style, extra)
            || GetAwarenessFromDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd))
                != DPI_AWARENESS_PER_MONITOR_AWARE
        {
            return None;
        }
        let dpi = GetDpiForWindow(hwnd);
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
        if dpi == 0 || monitor.is_invalid() || !GetMonitorInfoW(monitor, &raw mut display).as_bool()
        {
            return None;
        }
        GetWindowRect(hwnd, &raw mut outer).ok()?;
        Some(Frame {
            visible: w.bounds,
            outer,
            work: display.rcWork,
            monitor,
            dpi,
            thread,
            class,
        })
    }
}

pub(crate) fn execute_semantic(
    permit: ActionPermit<SemanticAction>,
    current: impl Fn() -> bool,
) -> Result<Option<u64>, &'static str> {
    if !current() {
        return Err(STOPPED);
    }
    let approved = permit.view().window;
    let SemanticAction { window, op } = permit.into_operation();
    if let SemanticOp::SelectRow {
        ref name,
        bounds,
        binding,
    } = op
    {
        if window.id != approved || !window.is_focused {
            return Err(CHANGED);
        }
        return super::explorer::select(&window, name, bounds, binding, current);
    }
    if let SemanticOp::Edit(ref edit) = op {
        if window.id != approved {
            return Err(CHANGED);
        }
        let start = Instant::now();
        return super::editor::edit(&window, edit, &|| {
            current()
                && physical_input_age_ms()
                    .is_some_and(|a| u128::from(a) > start.elapsed().as_millis())
        });
    }
    if let SemanticOp::Press(ref item) = op {
        if window.id != approved || !window.is_focused {
            return Err(CHANGED);
        }
        return super::uia::press(&window, item, current);
    }
    if let SemanticOp::Scroll(ref scroll) = op {
        if window.id != approved {
            return Err(CHANGED);
        }
        return super::uia::scroll(&window, scroll, current);
    }
    if matches!(op, SemanticOp::InvokeElement { .. }) && window.id == approved {
        return super::uia::select(&window, &op, current);
    }
    if matches!(
        op,
        SemanticOp::FocusField(_)
            | SemanticOp::PressKey(_)
            | SemanticOp::TypeText(_)
            | SemanticOp::ClickPoint(_)
            | SemanticOp::RightClickPoint(_)
            | SemanticOp::DragPoint(_)
    ) {
        if window.id != approved || !window.is_focused {
            return Err(CHANGED);
        }
        let _ = monitored_input();
        let start = Instant::now();
        let active = || {
            current()
                && physical_input_age_ms()
                    .is_some_and(|a| u128::from(a) > start.elapsed().as_millis())
        };
        return match op {
            SemanticOp::FocusField(ref el) => super::input::focus_field(&window, el, &active),
            SemanticOp::PressKey(ref chord) => super::input::press_key(&window, chord, &active),
            SemanticOp::TypeText(ref text) => super::input::type_text(&window, text, &active),
            SemanticOp::ClickPoint(ref pt) => super::input::click_point(&window, pt, &active),
            SemanticOp::RightClickPoint(ref pt) => {
                super::input::right_click_point(&window, pt, &active)
            }
            SemanticOp::DragPoint(ref drag) => super::input::drag_point(&window, drag, &active),
            _ => Err(CHANGED),
        };
    }
    let SemanticOp::Resize { width } = op else {
        return Err("Unsupported semantic operation on Windows.");
    };
    // SAFETY: never bring the selected window forward. Use the actual handle
    // from USER32, validating its 32-bit public identity before any work.
    let hwnd = unsafe { GetForegroundWindow() };
    if window.pid == 0
        || window.pid == std::process::id()
        || !window.is_focused
        || window.id != approved
        || hwnd.is_invalid()
        || u64::from(hwnd.0 as u32) != approved
    {
        return Err(CHANGED);
    }
    let stamp = input_stamp().ok_or(STOPPED)?;
    let _pixels = PhysicalPixels::enter().ok_or(CHANGED)?;
    let before = read(hwnd, &window).ok_or(CHANGED)?;
    if before.visible != window.bounds {
        return Err(CHANGED);
    }
    let after = before.with_width(width).ok_or(LIMIT)?;
    let cx = after
        .outer
        .right
        .checked_sub(after.outer.left)
        .ok_or(LIMIT)?;
    let cy = after
        .outer
        .bottom
        .checked_sub(after.outer.top)
        .ok_or(LIMIT)?;
    if read(hwnd, &window).as_ref() != Some(&before)
        || foreground(hwnd, window.pid) != Some(before.thread)
    {
        return Err(CHANGED);
    }
    let flags = SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
    if input_stamp() != Some(stamp) || !current() {
        return Err(STOPPED);
    }
    // SAFETY: worker has its own input queue. Request one asynchronous size
    // change on a different process. No retry, activation, reordering or move.
    if unsafe { SetWindowPos(hwnd, None, 0, 0, cx, cy, flags) }.is_err() {
        return Ok(None);
    }
    // A successful post does not settle a receipt. Require two matching fresh
    // observations of both frames. A late/clamped/uncertain effect stays locked.
    let deadline = Instant::now() + READBACK;
    let mut matched = false;
    while Instant::now() < deadline {
        if input_stamp() != Some(stamp) {
            return Ok(None);
        }
        let Some(actual) = read(hwnd, &window) else {
            return Ok(None);
        };
        if actual == after {
            if matched && Instant::now() < deadline && input_stamp() == Some(stamp) {
                return Ok(Some(1));
            }
            matched = true;
        } else {
            matched = false;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    Ok(None)
}

#[cfg(test)]
mod tests;
