//! macOS P1 native adapter: CoreGraphics window listing, AXUIElement semantic
//! queries, non-prompting permission checks, scoped single-window capture, and
//! global Escape state inspection. Zero external Rust crate overhead.
pub(crate) mod actions;
pub(super) mod focus;
mod group;
mod structure;
pub(crate) mod transient_verify;
mod traverse;
pub(crate) use group::guide_surface;
pub(crate) use transient_verify::verify_transient_ax_for_pid;
pub(crate) use traverse::{focus_pid, point_ax_chain};
pub(crate) mod document;
pub(crate) use actions::{
    control_target, execute_semantic, physical_input_age_ms, read_scroll, review_choices,
    review_control, review_rows, row_target, tracked_row, visible_controls, visible_rows,
};

use super::{CapabilityReport, CapturedFrame, Point, Rect, UiElement, WindowInfo};
use std::ffi::{c_char, c_void, CStr};
use std::hash::{DefaultHasher, Hash, Hasher};

extern "C" {
    fn skydive_capture_supported() -> bool;
    fn skydive_capture_window_with_digest(
        id: u32,
        pid: i32,
        buffer: *mut u8,
        capacity: isize,
        digest_out: *mut u8,
        digest_ok: *mut bool,
    ) -> isize;
}

const CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const CF_NUMBER_SINT32: isize = 3;
const CF_NUMBER_SINT64: isize = 4;

const CG_WINDOW_LIST_ON_SCREEN_ONLY: u32 = 1 << 0;
const CG_WINDOW_LIST_EXCLUDE_DESKTOP: u32 = 1 << 4;
const CG_NULL_WINDOW_ID: u32 = 0;

const CG_EVENT_SOURCE_COMBINED_SESSION: i32 = 0;
const MAC_KEYCODE_ESCAPE: u16 = 0x35;

const AX_ERROR_SUCCESS: i32 = 0;
const AX_VALUE_CGPOINT: u32 = 1;
const AX_VALUE_CGSIZE: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: *const c_void);
    fn CFRetain(cf: *const c_void) -> *const c_void;
    fn CFHash(cf: *const c_void) -> usize;
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, idx: isize) -> *const c_void;
    fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external: u8,
    ) -> *const c_void;
    fn CFStringGetLength(s: *const c_void) -> isize;
    fn CFStringGetMaximumSizeForEncoding(len: isize, encoding: u32) -> isize;
    fn CFStringGetCString(s: *const c_void, buf: *mut c_char, buf_size: isize, encoding: u32)
        -> u8;
    fn CFNumberGetValue(num: *const c_void, the_type: isize, value_ptr: *mut c_void) -> u8;
    fn CFBooleanGetValue(b: *const c_void) -> u8;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn skydive_event_access() -> bool;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *const c_void;
    fn CGRectMakeWithDictionaryRepresentation(dict: *const c_void, rect: *mut CGRect) -> bool;
    fn CGEventCreate(source: *const c_void) -> *const c_void;
    fn CGEventGetLocation(event: *const c_void) -> CGPoint;
    fn CGEventSourceKeyState(state_id: i32, key: u16) -> bool;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXUIElementCreateSystemWide() -> *const c_void;
    fn AXUIElementGetTypeID() -> usize;
    fn AXUIElementSetMessagingTimeout(el: *const c_void, seconds: f32) -> i32;
    fn AXUIElementGetPid(el: *const c_void, pid: *mut i32) -> i32;
    fn AXValueGetTypeID() -> usize;
    fn AXUIElementCreateApplication(pid: i32) -> *const c_void;
    fn AXUIElementCopyAttributeValue(
        element: *const c_void,
        attribute: *const c_void,
        value: *mut *const c_void,
    ) -> i32;
    fn AXValueGetValue(value: *const c_void, value_type: u32, value_ptr: *mut c_void) -> u8;
}

/// Owning wrapper for CoreFoundation / AXUIElement references so every Create/Copy
/// reference is released on all return paths.
struct CfOwned(*const c_void);

impl CfOwned {
    unsafe fn from_create(ptr: *const c_void) -> Option<Self> {
        if ptr.is_null() {
            None
        } else {
            Some(Self(ptr))
        }
    }

    unsafe fn from_retain(ptr: *const c_void) -> Option<Self> {
        if ptr.is_null() {
            None
        } else {
            Some(Self(CFRetain(ptr)))
        }
    }

    fn as_ptr(&self) -> *const c_void {
        self.0
    }
}

impl Drop for CfOwned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

fn cf_str(s: &str) -> Option<CfOwned> {
    unsafe {
        CfOwned::from_create(CFStringCreateWithBytes(
            std::ptr::null(),
            s.as_ptr(),
            s.len() as isize,
            CF_STRING_ENCODING_UTF8,
            0,
        ))
    }
}

unsafe fn cf_to_string(ptr: *const c_void) -> Option<String> {
    if ptr.is_null() || CFGetTypeID(ptr) != CFStringGetTypeID() {
        return None;
    }
    let len = CFStringGetLength(ptr);
    if len < 0 {
        return None;
    }
    let cap = CFStringGetMaximumSizeForEncoding(len, CF_STRING_ENCODING_UTF8) + 1;
    if cap <= 0 || cap > 65_536 {
        return None;
    }
    let mut buf = vec![0u8; cap as usize];
    if CFStringGetCString(
        ptr,
        buf.as_mut_ptr().cast::<c_char>(),
        cap,
        CF_STRING_ENCODING_UTF8,
    ) == 0
    {
        return None;
    }
    let value = CStr::from_ptr(buf.as_ptr().cast::<c_char>())
        .to_str()
        .ok()?;
    // A C string stopping at an embedded NUL cannot prove an exact AX label.
    (value.encode_utf16().count() == len as usize).then(|| value.to_owned())
}

unsafe fn cf_to_i64(ptr: *const c_void) -> Option<i64> {
    if ptr.is_null() || CFGetTypeID(ptr) != CFNumberGetTypeID() {
        return None;
    }
    let mut out: i64 = 0;
    if CFNumberGetValue(ptr, CF_NUMBER_SINT64, (&raw mut out).cast()) != 0 {
        return Some(out);
    }
    let mut out32: i32 = 0;
    if CFNumberGetValue(ptr, CF_NUMBER_SINT32, (&raw mut out32).cast()) != 0 {
        return Some(i64::from(out32));
    }
    None
}

unsafe fn cf_to_bool(ptr: *const c_void) -> Option<bool> {
    if ptr.is_null() || CFGetTypeID(ptr) != CFBooleanGetTypeID() {
        return None;
    }
    Some(CFBooleanGetValue(ptr) != 0)
}

unsafe fn dict_val(dict: *const c_void, key: &str) -> *const c_void {
    let Some(k) = cf_str(key) else {
        return std::ptr::null();
    };
    CFDictionaryGetValue(dict, k.as_ptr())
}

// Stop only observes one key. Never block its priority thread on AX trust
// checks or on the fallback probe. This hint cannot authorize a mutation.
// Every action and input-age check still needs fresh effective access.
static STOP_LISTENING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn event_access() -> bool {
    // SAFETY: the native preflight takes no arguments and schedules no event delivery.
    let available = unsafe { skydive_event_access() };
    STOP_LISTENING.store(available, std::sync::atomic::Ordering::Release);
    available
}

pub fn capabilities() -> CapabilityReport {
    let screen_capture = unsafe { skydive_capture_supported() && CGPreflightScreenCaptureAccess() };
    let accessibility = unsafe { AXIsProcessTrusted() != 0 };
    let listen_access = event_access();
    CapabilityReport {
        platform: "macos",
        window_listing: true,
        accessibility,
        screen_capture,
        overlay: true,
        global_stop: listen_access,
        input_post_allowed: false,
    }
}

pub(super) fn on_screen_windows(self_pid: u32) -> Vec<WindowInfo> {
    let mut result = Vec::new();
    let Some(arr) = (unsafe {
        CfOwned::from_create(CGWindowListCopyWindowInfo(
            CG_WINDOW_LIST_ON_SCREEN_ONLY | CG_WINDOW_LIST_EXCLUDE_DESKTOP,
            CG_NULL_WINDOW_ID,
        ))
    }) else {
        return result;
    };

    let count = unsafe { CFArrayGetCount(arr.as_ptr()) };
    for i in 0..count {
        let dict = unsafe { CFArrayGetValueAtIndex(arr.as_ptr(), i) };
        if dict.is_null() {
            continue;
        }
        let layer = unsafe { cf_to_i64(dict_val(dict, "kCGWindowLayer")) }.unwrap_or(-1);
        if layer != 0 {
            continue;
        }
        let pid = unsafe { cf_to_i64(dict_val(dict, "kCGWindowOwnerPID")) }.unwrap_or(0);
        if !(1..=i64::from(i32::MAX)).contains(&pid) || pid as u32 == self_pid {
            continue;
        }
        let wid = unsafe { cf_to_i64(dict_val(dict, "kCGWindowNumber")) }.unwrap_or(0);
        if !(1..=i64::from(u32::MAX)).contains(&wid) {
            continue;
        }
        let bounds_dict = unsafe { dict_val(dict, "kCGWindowBounds") };
        if bounds_dict.is_null() {
            continue;
        }
        let mut rect = CGRect::default();
        if !unsafe { CGRectMakeWithDictionaryRepresentation(bounds_dict, &raw mut rect) } {
            continue;
        }
        let bounds = Rect {
            x: rect.origin.x,
            y: rect.origin.y,
            width: rect.size.width,
            height: rect.size.height,
        };
        // Skip tiny utility or invisible helper windows.
        if !bounds.is_valid() || bounds.width < 120.0 || bounds.height < 80.0 {
            continue;
        }
        let app_name =
            unsafe { cf_to_string(dict_val(dict, "kCGWindowOwnerName")) }.unwrap_or_default();
        if app_name.is_empty() || app_name == "Window Server" || app_name == "Dock" {
            continue;
        }
        let title = unsafe { cf_to_string(dict_val(dict, "kCGWindowName")) }.unwrap_or_default();
        result.push(WindowInfo {
            id: wid as u64,
            pid: pid as u32,
            app_name,
            title,
            bounds,
            is_focused: false,
        });
    }
    result
}

pub fn list_windows(self_pid: u32) -> Vec<WindowInfo> {
    let mut result = on_screen_windows(self_pid);
    // Front-to-back order is not focus, especially when the launcher is excluded.
    // Prefer a unique non-empty title match first; otherwise, when multiple
    // windows of the focused PID share identical bounds and CoreGraphics
    // withholds `kCGWindowName` as "", the topmost Z-order match is active.
    if let Some((pid, bounds, title)) = focused_window() {
        let exact_titled = (!title.is_empty())
            .then(|| {
                let mut hits = result.iter().enumerate().filter(|(_, w)| {
                    w.pid == pid && !w.title.is_empty() && matches_scope(w, bounds, &title)
                });
                let (idx, _) = hits.next()?;
                hits.next().is_none().then_some(idx)
            })
            .flatten();
        let chosen = exact_titled.or_else(|| {
            result
                .iter()
                .position(|w| w.pid == pid && matches_scope(w, bounds, &title))
        });
        if let Some(idx) = chosen {
            result[idx].is_focused = true;
            if result[idx].title.is_empty() && !title.is_empty() {
                result[idx].title = title;
            }
        }
    }
    result
}

pub fn cursor_position() -> Option<Point> {
    let ev = unsafe { CfOwned::from_create(CGEventCreate(std::ptr::null())) }?;
    let pt = unsafe { CGEventGetLocation(ev.as_ptr()) };
    if pt.x.is_finite() && pt.y.is_finite() {
        Some(Point { x: pt.x, y: pt.y })
    } else {
        None
    }
}

pub(super) fn primary_button_down() -> bool {
    unsafe extern "C" {
        fn CGEventSourceButtonState(source: i32, button: u32) -> bool;
    }
    unsafe { event_access() && CGEventSourceButtonState(CG_EVENT_SOURCE_COMBINED_SESSION, 0) }
}
pub fn is_escape_down() -> bool {
    unsafe {
        STOP_LISTENING.load(std::sync::atomic::Ordering::Acquire)
            && CGEventSourceKeyState(CG_EVENT_SOURCE_COMBINED_SESSION, MAC_KEYCODE_ESCAPE)
    }
}

static AGENT_CURSOR: std::sync::Mutex<Option<(crate::Point, std::time::Instant)>> =
    std::sync::Mutex::new(None);

pub(crate) fn record_agent_cursor(x: f64, y: f64) {
    if let Ok(mut guard) = AGENT_CURSOR.lock() {
        *guard = Some((crate::Point { x, y }, std::time::Instant::now()));
    }
}

pub(crate) fn matches_recent_agent_cursor(p: crate::Point) -> bool {
    AGENT_CURSOR
        .lock()
        .ok()
        .and_then(|g| *g)
        .is_some_and(|(pt, at)| {
            at.elapsed() < std::time::Duration::from_secs(30)
                && (pt.x - p.x).hypot(pt.y - p.y) <= 2.0
        })
}

unsafe fn ax_attr_result(el: *const c_void, attr: &str) -> Result<CfOwned, i32> {
    let key = cf_str(attr).ok_or(-1)?;
    // The key and retained element are identical across attempts. Copy
    // never posts input. Action dispatch still requires a separate permit.
    structure::read(attr, || {
        let mut out: *const c_void = std::ptr::null();
        let code = AXUIElementCopyAttributeValue(el, key.as_ptr(), &raw mut out);
        if code != AX_ERROR_SUCCESS {
            return Err(code);
        }
        CfOwned::from_create(out).ok_or(-1)
    })
}

unsafe fn ax_attr(el: *const c_void, attr: &str) -> Option<CfOwned> {
    ax_attr_result(el, attr).ok()
}

unsafe fn ax_string(el: *const c_void, attr: &str) -> Option<String> {
    let val = ax_attr(el, attr)?;
    cf_to_string(val.as_ptr()).filter(|s| !s.trim().is_empty())
}

unsafe fn ax_bounds(el: *const c_void) -> Option<Rect> {
    let pos_val = ax_attr(el, "AXPosition")?;
    let size_val = ax_attr(el, "AXSize")?;
    let mut pos = CGPoint::default();
    let mut size = CGSize::default();
    if CFGetTypeID(pos_val.as_ptr()) != AXValueGetTypeID()
        || CFGetTypeID(size_val.as_ptr()) != AXValueGetTypeID()
        || AXValueGetValue(pos_val.as_ptr(), AX_VALUE_CGPOINT, (&raw mut pos).cast()) == 0
    {
        return None;
    }
    if AXValueGetValue(size_val.as_ptr(), AX_VALUE_CGSIZE, (&raw mut size).cast()) == 0 {
        return None;
    }
    let r = Rect {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
    };
    if r.is_valid() {
        Some(r)
    } else {
        None
    }
}

fn is_interactive_role(role: &str) -> bool {
    matches!(
        role,
        "AXButton"
            | "AXPopUpButton"
            | "AXMenuButton"
            | "AXMenuItem"
            | "AXMenuBarItem"
            | "AXCheckBox"
            | "AXRadioButton"
            | "AXTextField"
            | "AXTextArea"
            | "AXComboBox"
            | "AXSearchField"
            | "AXTab"
            | "AXTabButton"
            | "AXLink"
            | "AXDisclosureTriangle"
            | "AXSlider"
            | "AXScrollBar"
            | "AXIncrementor"
            | "AXToolbarButton"
    )
}

// Limit individual messaging calls on each AX object rather than changing the
// application's or other sessions' global timeout. Never cast a non-element.
fn prepare_ax_timeout(el: *const c_void, secs: f32) -> bool {
    unsafe {
        !el.is_null()
            && CFGetTypeID(el) == AXUIElementGetTypeID()
            && AXUIElementSetMessagingTimeout(el, secs) == AX_ERROR_SUCCESS
    }
}

fn prepare_ax(el: *const c_void) -> bool {
    prepare_ax_timeout(el, 0.12)
}

fn focused_window() -> Option<(u32, Rect, String)> {
    unsafe extern "C" {
        fn skydive_frontmost_pid() -> i32;
    }
    unsafe {
        if AXIsProcessTrusted() == 0 {
            return None;
        }
        let system = CfOwned::from_create(AXUIElementCreateSystemWide())?;
        // Use a 250ms timeout on app/window root resolution so heavy browsers
        // loading SPAs (e.g. YouTube) do not time out at 40ms and report unfocused.
        let mut pid = 0;
        let app = ax_attr(system.as_ptr(), "AXFocusedApplication")
            .filter(|a| {
                prepare_ax_timeout(a.as_ptr(), 0.25)
                    && AXUIElementGetPid(a.as_ptr(), &raw mut pid) == AX_ERROR_SUCCESS
                    && pid > 0
            })
            .or_else(|| {
                let front = skydive_frontmost_pid();
                if front <= 0 {
                    return None;
                }
                pid = front;
                let a = CfOwned::from_create(AXUIElementCreateApplication(front))?;
                prepare_ax_timeout(a.as_ptr(), 0.25).then_some(a)
            })?;
        if pid <= 0 || pid as u32 == std::process::id() {
            return None;
        }
        let win = ax_attr(app.as_ptr(), "AXFocusedWindow")
            .or_else(|| ax_attr(app.as_ptr(), "AXMainWindow"))?;
        if !prepare_ax_timeout(win.as_ptr(), 0.25) {
            return None;
        }
        Some((
            pid as u32,
            ax_bounds(win.as_ptr())?,
            ax_string(win.as_ptr(), "AXTitle").unwrap_or_default(),
        ))
    }
}

fn chrome_base_title(s: &str) -> &str {
    s.find(" - Google Chrome")
        .or_else(|| s.find(" – Google Chrome"))
        .map_or(s, |idx| &s[..idx])
}

// AX does not publish a CGWindowID for every window. Accept only one candidate
// with matching geometry, rejecting conflicting titles rather than guessing.
fn matches_scope(window: &WindowInfo, other: Rect, title: &str) -> bool {
    let b = window.bounds;
    (b.x - other.x).abs() <= 3.0
        && (b.y - other.y).abs() <= 3.0
        && (b.width - other.width).abs() <= 3.0
        && (b.height - other.height).abs() <= 3.0
        && (window.title.is_empty()
            || title.is_empty()
            || window.title == title
            || (window.app_name == "Google Chrome"
                && chrome_base_title(&window.title) == chrome_base_title(title)))
}

/// Populate `window.title` from macOS Accessibility (`AXTitle`) when CoreGraphics
/// withholds `kCGWindowName` (e.g. when Screen Recording is not granted).
pub(crate) fn fill_missing_title(window: &mut WindowInfo) {
    if !window.title.is_empty() {
        return;
    }
    if let Some(root) = ax_root(window) {
        if let Some(title) = unsafe { ax_string(root.as_ptr(), "AXTitle") } {
            window.title = title;
        }
    }
}

fn ax_root_with_enhanced(window: &WindowInfo, enhance: bool) -> Option<(CfOwned, bool)> {
    unsafe {
        if AXIsProcessTrusted() == 0 || window.pid == std::process::id() || window.pid == 0 {
            return None;
        }
        let app = CfOwned::from_create(AXUIElementCreateApplication(
            i32::try_from(window.pid).ok()?,
        ))?;
        if !prepare_ax_timeout(app.as_ptr(), 0.25) {
            return None;
        }
        let freshly_enhanced = enhance && traverse::ensure_enhanced_ui(app.as_ptr(), window.pid);
        if window.is_focused {
            if let Some(focused) = ax_attr(app.as_ptr(), "AXFocusedWindow")
                .or_else(|| ax_attr(app.as_ptr(), "AXMainWindow"))
            {
                if prepare_ax(focused.as_ptr())
                    && ax_attr(focused.as_ptr(), "AXMinimized").and_then(|v| cf_to_bool(v.as_ptr()))
                        != Some(true)
                {
                    if let Some(bounds) = ax_bounds(focused.as_ptr()) {
                        let title = ax_string(focused.as_ptr(), "AXTitle").unwrap_or_default();
                        if matches_scope(window, bounds, &title) {
                            return Some((focused, freshly_enhanced));
                        }
                    }
                }
            }
        }
        let windows = ax_attr(app.as_ptr(), "AXWindows")?;
        if CFGetTypeID(windows.as_ptr()) != CFArrayGetTypeID() {
            return None;
        }
        let count = CFArrayGetCount(windows.as_ptr());
        if !(1..=128).contains(&count) {
            return None;
        }
        let mut root = None;
        let mut ambiguous = false;
        for i in 0..count {
            let candidate = CFArrayGetValueAtIndex(windows.as_ptr(), i);
            if !prepare_ax(candidate) {
                return None;
            }
            if ax_attr(candidate, "AXMinimized").and_then(|v| cf_to_bool(v.as_ptr())) == Some(true)
            {
                continue;
            }
            // A missing candidate frame may be the intended window. Do not
            // silently substitute a different candidate at the same location.
            let bounds = ax_bounds(candidate)?;
            if !matches_scope(window, bounds, "") {
                continue;
            }
            let title = ax_string(candidate, "AXTitle").unwrap_or_default();
            if !matches_scope(window, bounds, &title) {
                continue;
            }
            if root.is_some() {
                ambiguous = true;
                break;
            }
            root = CfOwned::from_retain(candidate);
        }
        // When another Desktop Space holds a second maximized window of the same
        // app with identical geometry, AXFocusedWindow uniquely identifies the
        // frontmost active window when `window.is_focused` is true.
        if ambiguous {
            root = None;
            if window.is_focused {
                if let Some(focused) = ax_attr(app.as_ptr(), "AXFocusedWindow") {
                    if prepare_ax(focused.as_ptr()) {
                        if let Some(bounds) = ax_bounds(focused.as_ptr()) {
                            let title = ax_string(focused.as_ptr(), "AXTitle").unwrap_or_default();
                            if matches_scope(window, bounds, &title) {
                                root = Some(focused);
                            }
                        }
                    }
                }
            }
        }
        root.map(|r| (r, freshly_enhanced))
    }
}

fn ax_root(window: &WindowInfo) -> Option<CfOwned> {
    ax_root_with_enhanced(window, false).map(|(root, _)| root)
}

fn element_id(
    window: &WindowInfo,
    path: &str,
    role: &str,
    label: &str,
    identifier: Option<&str>,
    native: usize,
) -> String {
    // A path alone can silently point to another row after the list changes.
    // Keep bounds out of the fingerprint so the same object can still move.
    let mut hash = DefaultHasher::new();
    (window.pid, window.id, path, role, label, identifier, native).hash(&mut hash);
    format!("ax:{:016x}", hash.finish())
}

const AX_ERROR_ATTRIBUTE_UNSUPPORTED: i32 = -25205;

// AppKit table rows can expose selection without an AXEnabled attribute.
// Never turn an explicit false, a malformed value or a failed AX read into true.
fn usable_element(
    role: &str,
    enabled: Result<bool, i32>,
    selectable: impl FnOnce() -> bool,
) -> bool {
    match enabled {
        Ok(value) => value,
        Err(AX_ERROR_ATTRIBUTE_UNSUPPORTED) if role == "AXRow" => selectable(),
        Err(_) => false,
    }
}

fn element_enabled(node: &CfOwned, role: &str) -> bool {
    // SAFETY: retained AX handles and type-checked boolean values.
    let enabled = unsafe {
        ax_attr_result(node.as_ptr(), "AXEnabled").and_then(|v| cf_to_bool(v.as_ptr()).ok_or(-1))
    };
    usable_element(role, enabled, || {
        let selected =
            unsafe { ax_attr(node.as_ptr(), "AXSelected").and_then(|v| cf_to_bool(v.as_ptr())) };
        selected.is_some() && actions::writable(node, "AXSelected").is_ok()
    })
}

// Guide may show a partial result. Control discovery must reject any partial
// scan, including an unreadable subtree, omitted sibling or time exhaustion.
fn walk_elements(
    window: &WindowInfo,
    root: CfOwned,
    visit: impl FnMut(&CfOwned, UiElement),
) -> bool {
    traverse::walk_with_budget(window, root, traverse::WalkBudget::STRICT, visit).complete
}

fn walk_rich_elements(
    window: &WindowInfo,
    root: CfOwned,
    visit: impl FnMut(&CfOwned, UiElement),
) -> traverse::WalkReport {
    traverse::walk_with_budget(window, root, traverse::WalkBudget::RICH, visit)
}

// Avoid traversing input controls and editable text. Static text is
// collected only from a visible AXWebArea or AXDocument for local preview.
pub(super) fn document_text(window: &WindowInfo) -> Option<Vec<String>> {
    let started = std::time::Instant::now();
    let root = ax_root(window)?;
    let mut stack = vec![(root, false)];
    let mut result = Vec::new();
    let mut n = 0;
    while let Some((node, in_doc)) = stack.pop() {
        if started.elapsed() > std::time::Duration::from_secs(2) || n >= 768 || result.len() >= 128
        {
            break;
        }
        n += 1;
        let mut pid = 0;
        let p = node.as_ptr();
        // SAFETY: every node is a retained AX reference bound to the selected PID.
        let document;
        unsafe {
            if !prepare_ax(p) || AXUIElementGetPid(p, &raw mut pid) != 0 || pid as u32 != window.pid
            {
                continue;
            }
            let Some(role) = ax_string(p, "AXRole") else {
                continue;
            };
            if ax_string(p, "AXSubrole").as_deref() == Some("AXSecureTextField") {
                continue;
            }
            document = in_doc || matches!(role.as_str(), "AXWebArea" | "AXDocument");
            if document && role == "AXStaticText" {
                if ax_bounds(p).is_some_and(|r| r.is_valid() && r.intersects(window.bounds)) {
                    if let Some(value) = ax_string(p, "AXValue").or_else(|| ax_string(p, "AXTitle"))
                    {
                        result.push(value.chars().take(1200).collect());
                    }
                }
                continue;
            }
            if !matches!(
                role.as_str(),
                "AXWindow"
                    | "AXGroup"
                    | "AXSplitGroup"
                    | "AXWebArea"
                    | "AXDocument"
                    | "AXScrollArea"
                    | "AXHeading"
                    | "AXList"
                    | "AXLink"
                    | "AXTable"
                    | "AXRow"
                    | "AXCell"
                    | "AXLayoutArea"
                    | "AXLayoutItem"
                    | "AXTabGroup"
            ) {
                continue;
            }
        }
        if let Some(children) = actions::children(&node, "AXChildren", 256) {
            stack.extend(children.into_iter().rev().map(|n| (n, document)));
        }
    }
    Some(result)
}

pub fn query_elements(window: &WindowInfo) -> (Vec<UiElement>, bool) {
    let Some((root, freshly_enhanced)) = ax_root_with_enhanced(window, true) else {
        return (Vec::new(), false);
    };
    let mut elements = Vec::new();
    let report = walk_rich_elements(window, root, |_, el| elements.push(el));
    if freshly_enhanced && report.web_elements < 5 {
        std::thread::sleep(std::time::Duration::from_millis(300));
        if let Some((retry_root, _)) = ax_root_with_enhanced(window, false) {
            elements.clear();
            walk_rich_elements(window, retry_root, |_, el| elements.push(el));
        }
    }

    if !list_windows(std::process::id())
        .iter()
        .any(|w| w.id == window.id && w.pid == window.pid && w.bounds == window.bounds)
        || unsafe { AXIsProcessTrusted() == 0 }
    {
        return (Vec::new(), false);
    }
    // Stable-sort transient top-layer controls (`menu`, `popover`, `sheet`,
    // `dialog`) into Group 0 ahead of background window controls so open modals
    // and dropdowns always appear first in the planner's element table.
    elements.sort_by_key(|el| u8::from(crate::top_layer_of_id(&el.id).is_none()));
    (elements, true)
}

pub fn capture_window_frame(window_id: u64) -> Result<CapturedFrame, &'static str> {
    if !unsafe { skydive_capture_supported() } {
        return Err("Scoped capture requires macOS 14 or newer.");
    }
    if !unsafe { CGPreflightScreenCaptureAccess() } {
        return Err("Allow Screen Recording in System Settings to capture this window.");
    }
    let changed = "The selected window changed during capture. Select it again.";
    let current = || {
        list_windows(std::process::id())
            .into_iter()
            .find(|w| w.id == window_id)
    };
    let before = current().ok_or(changed)?;
    let mut bytes = vec![0_u8; 2_800_000];
    let mut digest = [0_u8; 256];
    let mut digest_ok = false;
    // The Swift bridge copies synchronously only after ScreenCaptureKit has
    // finished. It never retains the pointers, including on timeout.
    let count = unsafe {
        skydive_capture_window_with_digest(
            window_id as u32,
            before.pid as i32,
            bytes.as_mut_ptr(),
            bytes.len() as isize,
            digest.as_mut_ptr(),
            &raw mut digest_ok,
        )
    };
    if count < 0 {
        return Err("Window capture timed out.");
    }
    if count == 0 || count as usize > bytes.len() {
        return Err("Could not capture this exact window. Check permissions and visibility.");
    }
    let after = current().ok_or(changed)?;
    if before.pid != after.pid
        || before.title != after.title
        || before.bounds != after.bounds
        || !unsafe { CGPreflightScreenCaptureAccess() }
    {
        return Err(changed);
    }
    bytes.truncate(count as usize);
    Ok(CapturedFrame {
        jpeg: bytes,
        digest: digest_ok.then_some(digest),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> WindowInfo {
        WindowInfo {
            id: 7,
            pid: 101,
            app_name: "Test".into(),
            title: "Report".into(),
            bounds: Rect {
                x: -800.,
                y: 80.,
                width: 640.,
                height: 360.,
            },
            is_focused: false,
        }
    }
    #[test]
    fn scope_rejects_moved_or_differently_named_windows() {
        let w = fixture();
        assert!(matches_scope(&w, w.bounds, "Report"));
        assert!(!matches_scope(&w, w.bounds, "Other"));
        assert!(!matches_scope(&w, w.bounds, "Report - Google Chrome"));
        let chrome = WindowInfo {
            app_name: "Google Chrome".into(),
            ..w.clone()
        };
        assert!(matches_scope(&chrome, w.bounds, "Report - Google Chrome"));
        assert!(matches_scope(
            &chrome,
            w.bounds,
            "Report - Google Chrome - Person 1"
        ));
        assert!(!matches_scope(
            &chrome,
            w.bounds,
            "Report 2 - Google Chrome"
        ));
        assert!(!matches_scope(&w, Rect { x: 15., ..w.bounds }, "Report"));
    }
    #[test]
    fn row_selection_evidence_is_only_for_an_unsupported_enabled_attribute() {
        let omitted = Err(AX_ERROR_ATTRIBUTE_UNSUPPORTED);
        assert!(usable_element("AXRow", omitted, || true));
        assert!(!usable_element("AXRow", omitted, || false));
        for role in ["AXButton", "AXCheckBox", "AXTextArea"] {
            assert!(!usable_element(role, omitted, || panic!("wrong role")));
        }
        for enabled in [Ok(false), Err(-25212), Err(-25204), Err(-1)] {
            assert!(!usable_element("AXRow", enabled, || panic!(
                "unsafe fallback"
            )));
        }
    }

    #[test]
    fn semantic_identity_follows_motion_but_rejects_replaced_rows() {
        let mut w = fixture();
        let id =
            |win: &WindowInfo, label: &str| element_id(win, "0.1", "AXButton", label, None, 42);
        let expected = id(&w, "Open");
        w.bounds.x = 140.;
        assert_eq!(id(&w, "Open"), expected);
        assert_ne!(id(&w, "Close"), expected);
        w.pid += 1;
        assert_ne!(id(&w, "Open"), expected);
    }
}
