//! Windows native adapter: selected-window UIA observation, Win32 window enumeration,
//! physical cursor position, and global Escape key state polling. Coordinates
//! are physical virtual-screen pixels, including negative monitor origins.
pub(crate) mod capture;
pub(crate) mod editor;
pub(crate) mod explorer;
mod group;
pub(crate) mod input;
mod resize;
pub(crate) mod word;
pub(crate) use group::guide_surface;
pub(crate) mod uia;
use super::{CapabilityReport, Point, Rect, WindowInfo};
pub(crate) use resize::{
    execute_semantic, focus_candidate, physical_input_age_ms, priority_sample,
};
use std::ffi::c_void;
use std::path::Path;
pub(crate) use uia::query_elements;

const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const VK_ESCAPE: i32 = 0x1B;

#[repr(C)]
#[derive(Default)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Default)]
struct WinPoint {
    x: i32,
    y: i32,
}

type EnumWindowsProc = unsafe extern "system" fn(hwnd: isize, lparam: isize) -> i32;

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(cb: EnumWindowsProc, lparam: isize) -> i32;
    fn IsWindowVisible(hwnd: isize) -> i32;
    fn IsIconic(hwnd: isize) -> i32;
    fn GetWindowTextLengthW(hwnd: isize) -> i32;
    fn GetWindowTextW(hwnd: isize, buf: *mut u16, max_count: i32) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    fn GetForegroundWindow() -> isize;
    fn GetPhysicalCursorPos(pt: *mut WinPoint) -> i32;
    fn GetAsyncKeyState(vkey: i32) -> i16;
}

const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;
const DWMWA_CLOAKED: u32 = 14;

#[link(name = "dwmapi")]
extern "system" {
    fn DwmGetWindowAttribute(hwnd: isize, attribute: u32, value: *mut c_void, size: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(
        process: *mut c_void,
        flags: u32,
        exe_name: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

struct EnumState {
    self_pid: u32,
    foreground: isize,
    windows: Vec<WindowInfo>,
}

fn process_path(pid: u32) -> String {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return String::new();
        }
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &raw mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }
}
fn process_name(pid: u32) -> String {
    Path::new(&process_path(pid))
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_owned()
}

unsafe extern "system" fn enum_cb(hwnd: isize, lparam: isize) -> i32 {
    let state = &mut *(lparam as *mut EnumState);
    if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
        return 1;
    }
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &raw mut pid);
    if pid == 0 || pid == state.self_pid {
        return 1;
    }
    // IsWindowVisible alone includes windows on another virtual desktop.
    let mut cloaked = 0u32;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        (&raw mut cloaked).cast(),
        std::mem::size_of::<u32>() as u32,
    ) != 0
        || cloaked != 0
    {
        return 1;
    }
    let title_len = GetWindowTextLengthW(hwnd);
    if title_len <= 0 {
        return 1;
    }
    let mut title_buf = vec![0u16; (title_len as usize).min(256) + 1];
    let got = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
    if got <= 0 {
        return 1;
    }
    let title = String::from_utf16_lossy(&title_buf[..got as usize])
        .trim()
        .to_owned();
    if title.is_empty() {
        return 1;
    }
    let mut rect = WinRect::default();
    // GetWindowRect includes invisible resize borders and may be virtualized.
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        (&raw mut rect).cast(),
        std::mem::size_of::<WinRect>() as u32,
    ) != 0
    {
        return 1;
    }
    let bounds = Rect {
        x: f64::from(rect.left),
        y: f64::from(rect.top),
        width: f64::from(rect.right) - f64::from(rect.left),
        height: f64::from(rect.bottom) - f64::from(rect.top),
    };
    if !bounds.is_valid() || bounds.width < 120.0 || bounds.height < 80.0 {
        return 1;
    }
    let app_name = process_name(pid);
    let mut owner = 0u32;
    if GetWindowThreadProcessId(hwnd, &raw mut owner) == 0 || owner != pid {
        return 1;
    }
    state.windows.push(WindowInfo {
        // Windows uses 32 significant handle bits. Avoid sign-extension
        // producing a value outside JavaScript's safe integer range.
        id: u64::from(hwnd as u32),
        pid,
        app_name: if app_name.is_empty() {
            "Unknown application".to_owned()
        } else {
            app_name
        },
        title,
        bounds,
        is_focused: hwnd == state.foreground,
    });
    1
}

pub fn capabilities() -> CapabilityReport {
    CapabilityReport {
        platform: "windows",
        window_listing: true,
        // Report COM readiness separately from each window’s semantic availability.
        accessibility: uia::available(),
        screen_capture: unsafe { GetForegroundWindow() != 0 },
        overlay: true,
        // Do not claim keyboard access on an unavailable input desktop.
        global_stop: unsafe { GetForegroundWindow() != 0 },
        input_post_allowed: false,
    }
}

pub fn list_windows(self_pid: u32) -> Vec<WindowInfo> {
    let mut state = EnumState {
        self_pid,
        foreground: unsafe { GetForegroundWindow() },
        windows: Vec::new(),
    };
    unsafe {
        EnumWindows(enum_cb, (&raw mut state) as isize);
    }
    state.windows
}

pub fn cursor_position() -> Option<Point> {
    let mut pt = WinPoint::default();
    if unsafe { GetPhysicalCursorPos(&raw mut pt) } != 0 {
        Some(Point {
            x: f64::from(pt.x),
            y: f64::from(pt.y),
        })
    } else {
        None
    }
}

pub(super) fn primary_button_down() -> bool {
    unsafe { GetAsyncKeyState(1) < 0 }
}
pub fn is_escape_down() -> bool {
    unsafe { (GetAsyncKeyState(VK_ESCAPE) as u16 & 0x8000) != 0 }
}
