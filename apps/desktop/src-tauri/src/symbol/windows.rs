//! Nonactivating Windows symbol. The UI thread owns the popup and GDI objects.
//! The host supplies plain status text and receives only intent/stop events.
use ::windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            BeginPaint, CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, DrawTextW,
            EndPaint, FillRect, GetMonitorInfoW, GetStockObject, InvalidateRect, MonitorFromWindow,
            Polygon, RoundRect, SelectObject, SetBkMode, SetTextColor, SetWindowRgn,
            CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_CENTER, DT_END_ELLIPSIS,
            DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, MONITORINFO,
            MONITOR_DEFAULTTONEAREST, NULL_PEN, OUT_DEFAULT_PRECIS, PAINTSTRUCT, TRANSPARENT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{
                GetDpiForWindow, SetThreadDpiAwarenessContext,
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            },
            Input::KeyboardAndMouse::{
                RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_SPACE,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
                GetCursorPos, GetMessageW, GetWindowRect, IsWindowVisible, LoadCursorW,
                PostMessageW, PostQuitMessage, RegisterClassW, SetWindowDisplayAffinity,
                SetWindowPos, SetWindowTextW, ShowWindow, UnregisterClassW, HWND_TOPMOST, IDC_HAND,
                MA_NOACTIVATE, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
                WDA_EXCLUDEFROMCAPTURE, WM_APP, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE,
                WM_DPICHANGED, WM_ERASEBKGND, WM_HOTKEY, WM_LBUTTONDOWN, WM_MOUSEACTIVATE,
                WM_PAINT, WM_RBUTTONUP, WM_SETTINGCHANGE, WNDCLASSW, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
};
use std::{
    sync::{
        mpsc::{self, Sender},
        Mutex,
    },
    time::{Duration, Instant},
};

const REFRESH: u32 = WM_APP + 1;
const HIDE: u8 = 5;
const HOTKEY: i32 = 1;
const BG: COLORREF = COLORREF(0x362f10);
const MINT: COLORREF = COLORREF(0xdbf6ac);

#[derive(Clone, Default, PartialEq)]
struct View {
    state: u8,
    title: String,
    detail: String,
}

impl View {
    fn active(&self) -> bool {
        matches!(self.state, 1..=3 | 6)
    }

    fn size(&self, dpi: u32) -> (i32, i32) {
        let (w, h) = match self.state {
            0 => (44, 44),
            4 => (248, 54),
            _ => (328, 56),
        };
        (px(w, dpi), px(h, dpi))
    }

    fn action(&self, x: i32, width: i32, dpi: u32) -> u8 {
        if self.active() && x >= width - px(88, dpi) {
            3
        } else {
            1
        }
    }
}

fn px(units: i32, dpi: u32) -> i32 {
    (units * (dpi.clamp(96, 960) as i32) + 48) / 96
}

// Coalesce updates in one slot. No raw pointers, strings or command arguments
// travel through the window message queue. Release the lock before UI callbacks.
struct Panel {
    hwnd: isize,
    events: Sender<u8>,
    view: View,
    posted: bool,
}
static PANEL: Mutex<Option<Panel>> = Mutex::new(None);

fn panel() -> std::sync::MutexGuard<'static, Option<Panel>> {
    PANEL.lock().unwrap_or_else(|err| err.into_inner())
}

pub(super) fn install(events: Sender<u8>) -> bool {
    let (tx, rx) = mpsc::sync_channel(0);
    std::thread::Builder::new()
        .name("skydive-symbol".into())
        .spawn(move || {
            if !run(events, &tx) {
                let _ = tx.send(false);
            }
        })
        .is_ok()
        && rx.recv_timeout(Duration::from_secs(3)).unwrap_or(false)
}

pub(super) fn update(state: u8, title: &str, detail: &str) {
    let clean = |s: &str| -> String { s.chars().filter(|c| !c.is_control()).take(96).collect() };
    let view = View {
        state,
        title: clean(title),
        detail: clean(detail),
    };
    let mut lock = panel();
    let Some(p) = lock.as_mut() else {
        return;
    };
    if p.view == view {
        return;
    }
    if !p.posted {
        // SAFETY: the UI thread retires the handle under this lock on shutdown.
        p.posted =
            unsafe { PostMessageW(Some(HWND(p.hwnd as *mut _)), REFRESH, WPARAM(0), LPARAM(0)) }
                .is_ok();
        if !p.posted {
            // Keep the previous view so an identical request can retry.
            // The host must stop active work and surface its fallback.
            let _ = p.events.send(7);
            return;
        }
    }
    p.view = view;
}

/// Check real USER32 visibility instead of trusting the last requested view.
/// The popup's independent message loop processes hide/show while we wait.
pub(super) fn smoke_visible(visible: bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        let Some((handle, state, posted)) =
            panel().as_ref().map(|p| (p.hwnd, p.view.state, p.posted))
        else {
            return false;
        };
        if !posted && state == if visible { 0 } else { HIDE } {
            let hwnd = HWND(handle as *mut _);
            let mut rect = RECT::default();
            // SAFETY: read-only queries against the registered popup. A closed
            // window is a test failure even when checking the hidden state.
            unsafe {
                let dpi = GetDpiForWindow(hwnd);
                if dpi != 0
                    && GetWindowRect(hwnd, &raw mut rect).is_ok()
                    && IsWindowVisible(hwnd).as_bool() == visible
                {
                    let side = px(44, dpi);
                    if !visible
                        || (rect.right - rect.left == side && rect.bottom - rect.top == side)
                    {
                        return true;
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

pub(super) fn close() {
    if let Some(p) = panel().take() {
        // SAFETY: WM_CLOSE requests destruction on the owning thread.
        let _ =
            unsafe { PostMessageW(Some(HWND(p.hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

fn run(events: Sender<u8>, ready: &mpsc::SyncSender<bool>) -> bool {
    // SAFETY: this dedicated thread owns the window and its message loop.
    // No global hook or input injection. Cursor position is read once to pick
    // the initial display. All subsequent placement uses our own monitor.
    unsafe {
        if SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            .0
            .is_null()
        {
            return false;
        }
        let Ok(module) = GetModuleHandleW(None) else {
            return false;
        };
        let instance = HINSTANCE(module.0);
        let name = w!("OpenSourceSkydiveSymbol");
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
            lpszClassName: name,
            ..Default::default()
        };
        if RegisterClassW(&raw const class) == 0 {
            return false;
        }
        let mut point = POINT::default();
        let _ = GetCursorPos(&raw mut point);
        let handle = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            name,
            w!("Open Source Skydive"),
            WS_POPUP,
            point.x,
            point.y,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        );
        let Ok(hwnd) = handle else {
            let _ = UnregisterClassW(name, Some(instance));
            return false;
        };
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let shortcut = !crate::smoke_requested()
            && RegisterHotKey(
                Some(hwnd),
                HOTKEY,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                u32::from(VK_SPACE.0),
            )
            .is_ok();
        *panel() = Some(Panel {
            hwnd: hwnd.0 as isize,
            events,
            view: View::default(),
            posted: false,
        });
        let shown = place(hwnd, &View::default());
        let accepted = shown && ready.send(true).is_ok();
        if accepted {
            let mut msg = MSG::default();
            while GetMessageW(&raw mut msg, None, 0, 0).0 > 0 {
                DispatchMessageW(&raw const msg);
            }
        }
        if let Some(p) = panel().take() {
            // Failure or unexpected destruction must not leave invisible work.
            if p.view.active() {
                let _ = p.events.send(3);
            }
            if accepted {
                let _ = p.events.send(5);
            }
        }
        if shortcut {
            let _ = UnregisterHotKey(Some(hwnd), HOTKEY);
        }
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(name, Some(instance));
        shown
    }
}

fn place(hwnd: HWND, view: &View) -> bool {
    // SAFETY: called only for our own live popup on its UI thread. The region
    // transfers to USER32 on success. Idle occupies a real 44 DIP circle.
    unsafe {
        if view.state == HIDE {
            let _ = ShowWindow(hwnd, SW_HIDE);
            return true;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &raw mut info).as_bool() {
            return false;
        }
        let dpi = GetDpiForWindow(hwnd);
        let (width, height) = view.size(dpi);
        let area = info.rcWork;
        let x = area.left + (area.right - area.left - width) / 2;
        let y = area.top + px(8, dpi);
        if x < area.left || y + height > area.bottom {
            return false;
        }
        let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, height, height);
        if region.is_invalid() {
            return false;
        }
        if SetWindowRgn(hwnd, Some(region), false) == 0 {
            let _ = DeleteObject(region.into());
            return false;
        }
        if SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
        .is_err()
        {
            return false;
        }
        let accessible_name = if view.state == 0 {
            "Open Source Skydive · Click to type".to_owned()
        } else {
            format!(
                "Open Source Skydive · {} {}{}",
                view.title,
                view.detail,
                if view.active() { " · Stop" } else { "" }
            )
        };
        let text: Vec<u16> = accessible_name.encode_utf16().chain([0]).collect();
        let _ = SetWindowTextW(hwnd, PCWSTR(text.as_ptr()));
        let _ = InvalidateRect(Some(hwnd), None, false);
        true
    }
}

fn text(
    dc: HDC,
    rect: RECT,
    line: &str,
    dpi: u32,
    color: COLORREF,
    emphasis: bool,
    centered: bool,
) {
    let mut caption: Vec<u16> = line.encode_utf16().collect();
    if caption.is_empty() {
        return;
    }
    let mut bounds = rect;
    // SAFETY: the buffer lives until DrawTextW returns. Restore the previous
    // font before deleting the locally created one.
    unsafe {
        let font = CreateFontW(
            -px(if emphasis { 15 } else { 12 }, dpi),
            0,
            0,
            0,
            if emphasis { 600 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        );
        let old = SelectObject(dc, font.into());
        SetTextColor(dc, color);
        let align = if centered { DT_CENTER } else { DT_LEFT };
        DrawTextW(
            dc,
            &mut caption,
            &raw mut bounds,
            align | DT_NOPREFIX | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
        );
        let _ = SelectObject(dc, old);
        let _ = DeleteObject(font.into());
    }
}

fn paint(hwnd: HWND, view: &View) {
    // SAFETY: BeginPaint/EndPaint are paired on the UI thread. Stock objects
    // are borrowed. Owned GDI objects are deselected and explicitly deleted.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &raw mut ps);
        if !dc.is_invalid() {
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &raw mut r);
            let dpi = GetDpiForWindow(hwnd);
            let d = |v| px(v, dpi);
            let bg = CreateSolidBrush(BG);
            FillRect(dc, &raw const r, bg);
            let _ = DeleteObject(bg.into());
            let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
            let mark = CreateSolidBrush(MINT);
            let old_brush = SelectObject(dc, mark.into());
            let half = r.bottom / 2;
            let shape = [
                (10, -3),
                (18, -10),
                (34, -9),
                (27, 7),
                (20, 12),
                (20, 3),
                (28, -5),
                (17, 0),
            ];
            let wing = shape.map(|(x, y)| POINT {
                x: d(x),
                y: half + if y < 0 { -d(-y) } else { d(y) },
            });
            let _ = Polygon(dc, &wing);
            let _ = SelectObject(dc, old_brush);
            let _ = DeleteObject(mark.into());
            SetBkMode(dc, TRANSPARENT);
            if view.state != 0 {
                let mut right = r.right - d(15);
                if view.active() {
                    let stop = RECT {
                        left: r.right - d(86),
                        top: d(7),
                        right: r.right - d(7),
                        bottom: r.bottom - d(7),
                    };
                    right = stop.left - d(8);
                    let brush = CreateSolidBrush(COLORREF(0xe3edff));
                    let old = SelectObject(dc, brush.into());
                    let _ = RoundRect(
                        dc,
                        stop.left,
                        stop.top,
                        stop.right,
                        stop.bottom,
                        d(40),
                        d(40),
                    );
                    let _ = SelectObject(dc, old);
                    let _ = DeleteObject(brush.into());
                    text(dc, stop, "Stop", dpi, COLORREF(0x272f74), true, true);
                }
                let heading = RECT {
                    left: d(44),
                    top: d(3),
                    right,
                    bottom: if view.detail.is_empty() {
                        r.bottom - d(3)
                    } else {
                        half + d(3)
                    },
                };
                text(
                    dc,
                    heading,
                    &view.title,
                    dpi,
                    COLORREF(0xffffff),
                    true,
                    false,
                );
                text(
                    dc,
                    RECT {
                        top: half - d(1),
                        bottom: r.bottom - d(4),
                        ..heading
                    },
                    &view.detail,
                    dpi,
                    MINT,
                    false,
                    false,
                );
            }
            let _ = SelectObject(dc, old_pen);
        }
        let _ = EndPaint(hwnd, &raw const ps);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_CLOSE | WM_DESTROY => {
            // SAFETY: the message loop belongs to the calling thread.
            unsafe {
                PostQuitMessage(0);
            }
            return LRESULT(0);
        }
        REFRESH | WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED | WM_PAINT | WM_HOTKEY
        | WM_LBUTTONDOWN | WM_RBUTTONUP => {}
        // SAFETY: pass unchanged USER32 message data to the default handler.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    let (events, view) = {
        let mut lock = panel();
        let Some(p) = lock.as_mut().filter(|p| p.hwnd == hwnd.0 as isize) else {
            drop(lock);
            // SAFETY: creation/destruction messages before or after registration.
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        };
        if msg == REFRESH {
            p.posted = false;
        }
        (p.events.clone(), p.view.clone())
    };
    match msg {
        WM_PAINT => paint(hwnd, &view),
        WM_LBUTTONDOWN if view.state != HIDE => {
            let mut rect = RECT::default();
            // SAFETY: own client rectangle. LPARAM contains a signed client X.
            let action = unsafe {
                if GetClientRect(hwnd, &raw mut rect).is_err() {
                    return LRESULT(0);
                }
                view.action(i32::from(lp.0 as i16), rect.right, GetDpiForWindow(hwnd))
            };
            let _ = events.send(action);
        }
        WM_RBUTTONUP if view.state != HIDE => {
            let _ = events.send(4);
        }
        WM_HOTKEY if wp.0 == HOTKEY as usize => {
            // Hidden while typing does not imply idle. The host knows whether
            // a command must be stopped, even with the composer open.
            let _ = events.send(6);
        }
        REFRESH | WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE if !place(hwnd, &view) => {
            let _ = events.send(7);
        }
        _ => {}
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_native_bounds_and_stop_hit_test_scale_together() {
        let idle = View::default();
        assert_eq!(idle.size(96), (44, 44));
        assert_eq!(idle.size(144), (66, 66));
        assert_eq!(idle.action(43, 44, 96), 1);
        for dpi in [96, 120, 144, 192, 240] {
            for state in [1, 2, 3, 6] {
                let view = View {
                    state,
                    ..View::default()
                };
                let (width, _) = view.size(dpi);
                assert_eq!(view.action(px(16, dpi), width, dpi), 1);
                assert_eq!(view.action(width - px(46, dpi), width, dpi), 3);
            }
        }
    }
}
