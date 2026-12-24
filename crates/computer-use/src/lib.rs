//! Cross-platform native desktop observation, capability reporting, global stop
//! detection, and nonactivating click-through overlay management.
//!
//! Guide is read-only. Assist admits only bounded platform-specific operations.
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
pub mod blank;
pub mod browser;
pub mod buffer;
mod changes;
pub mod compose;
pub mod document;
pub use changes::Changes;
mod driver;
pub mod editor;
mod fake;
#[cfg(any(windows, test))]
mod file_rows;
pub mod focus;
pub mod input;
pub mod keys;
pub mod press;
pub mod privacy;
#[cfg(any(windows, test))]
mod uia_web;
pub use fake::{FakeDesktop, FakeWindow};
pub mod grounding;
pub mod group;
mod scroll;
mod semantic;
pub use driver::*;
pub use scroll::Scroll;
pub use semantic::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::document::{
    document_readiness, document_transition, DocumentReadiness, SurfaceChange,
};
#[cfg(target_os = "windows")]
mod windows;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn is_valid(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 1.0
            && self.height > 1.0
    }

    /// Convert a `[left, top, right, bottom]` rectangle normalized to `0..=1000`
    /// into screen-space coordinates relative to `container`.
    pub fn from_normalized_in(container: Rect, norm: [u16; 4]) -> Rect {
        let [l, t, r, b] = norm;
        let x = container.x + (f64::from(l) / 1000.0) * container.width;
        let y = container.y + (f64::from(t) / 1000.0) * container.height;
        let width = (f64::from(r.saturating_sub(l)) / 1000.0) * container.width;
        let height = (f64::from(b.saturating_sub(t)) / 1000.0) * container.height;
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub fn intersects(&self, other: Rect) -> bool {
        self.x < other.x + other.width
            && self.x + self.width > other.x
            && self.y < other.y + other.height
            && self.y + self.height > other.y
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CapabilityReport {
    pub platform: &'static str,
    pub window_listing: bool,
    pub accessibility: bool,
    pub screen_capture: bool,
    pub overlay: bool,
    pub global_stop: bool,
    pub input_post_allowed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WindowInfo {
    pub id: u64,
    pub pid: u32,
    pub app_name: String,
    pub title: String,
    pub bounds: Rect,
    pub is_focused: bool,
}

pub fn chrome_base_title(s: &str) -> &str {
    s.find(" - Google Chrome")
        .or_else(|| s.find(" – Google Chrome"))
        .map_or(s, |idx| &s[..idx])
}

pub fn normalized_window_title(s: &str) -> &str {
    let mut t = s.trim();
    for prefix in ["● ", "• "] {
        if let Some(rest) = t.strip_prefix(prefix) {
            t = rest.trim_start();
        }
    }
    for suffix in [" — Edited", " - Edited", " – Edited", " ●", " •"] {
        if let Some(rest) = t.strip_suffix(suffix) {
            t = rest.trim_end();
        }
    }
    t
}

impl WindowInfo {
    /// Compare window titles while normalizing Google Chrome's `AXTitle`
    /// profile suffix (`" - Google Chrome - <Profile>"`) and standard
    /// AppKit/editor dirty markers (`" — Edited"`, `"● "`).
    pub fn same_title(&self, other: &Self) -> bool {
        self.title == other.title
            || normalized_window_title(&self.title) == normalized_window_title(&other.title)
            || (self.app_name == "Google Chrome"
                && other.app_name == "Google Chrome"
                && chrome_base_title(&self.title) == chrome_base_title(&other.title))
    }

    /// Compare two observations of the same window, normalizing Google Chrome's
    /// `AXTitle` profile suffix (`" - Google Chrome - <Profile>"`) against
    /// CoreGraphics' `kCGWindowName` when Screen Recording is active.
    pub fn same_surface(&self, other: &Self) -> bool {
        self.id == other.id
            && self.pid == other.pid
            && self.app_name == other.app_name
            && self.is_focused == other.is_focused
            && self.bounds == other.bounds
            && self.same_title(other)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UiElement {
    pub id: String,
    pub role: String,
    pub label: String,
    pub value: Option<String>,
    pub bounds: Rect,
    pub enabled: bool,
}

impl UiElement {
    /// Pre-dispatch identity check: compares `(id, role, label, enabled)` and
    /// `bounds` within `±2.0 pt` subpixel tolerance while deliberately ignoring
    /// `value` so live field previews or counters do not cause false aborts.
    pub fn same_target(&self, other: &Self) -> bool {
        self.id == other.id
            && self.role == other.role
            && self.label == other.label
            && self.enabled == other.enabled
            && (self.bounds.x - other.bounds.x).abs() <= 2.0
            && (self.bounds.y - other.bounds.y).abs() <= 2.0
            && (self.bounds.width - other.bounds.width).abs() <= 2.0
            && (self.bounds.height - other.bounds.height).abs() <= 2.0
    }
}

/// Extract the transient top-layer container kind (`"menu"`, `"popover"`,
/// `"sheet"`, or `"dialog"`) encoded in an `ax:<layer>_<hash>` element ID.
pub fn top_layer_of_id(id: &str) -> Option<&'static str> {
    let rest = id.strip_prefix("ax:")?;
    ["menu", "popover", "sheet", "dialog"]
        .into_iter()
        .find(|&layer| {
            rest.strip_prefix(layer)
                .is_some_and(|tail| tail.starts_with('_'))
        })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WindowObservation {
    pub window: WindowInfo,
    pub revision: u64,
    pub captured_at_ms: u64,
    pub elements: Vec<UiElement>,
    pub cursor: Option<Point>,
    pub semantic_available: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct OverlayMark {
    pub revision: u64,
    pub window_id: u64,
    pub element_id: Option<String>,
    pub label: String,
    pub instruction: String,
    pub bounds: Rect,
    pub color: String,
    pub badge: Option<u8>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    UserButton,
    DoubleEscape,
    WindowInvalidated,
    PermissionRevoked,
}

/// Detects two distinct Escape presses within 1,000 ms (matching Skydive's
/// global double-Esc kill switch). Rising-edge triggered so holding Escape does
/// not false-fire.
#[derive(Debug, Default)]
pub struct DoubleEscapeDetector {
    was_down: bool,
    last_press: Option<Instant>,
}

impl DoubleEscapeDetector {
    pub const WINDOW: Duration = Duration::from_millis(1000);

    pub fn update(&mut self, is_down: bool, now: Instant) -> bool {
        let pressed = is_down && !self.was_down;
        self.was_down = is_down;
        if !pressed {
            return false;
        }
        if let Some(prev) = self.last_press {
            if now.duration_since(prev) <= Self::WINDOW {
                self.last_press = None;
                return true;
            }
        }
        self.last_press = Some(now);
        false
    }
}

pub fn now_ms() -> u64 {
    static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn capabilities() -> CapabilityReport {
    #[cfg(target_os = "macos")]
    {
        macos::capabilities()
    }
    #[cfg(target_os = "windows")]
    {
        windows::capabilities()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        CapabilityReport {
            platform: std::env::consts::OS,
            window_listing: false,
            accessibility: false,
            screen_capture: false,
            overlay: false,
            global_stop: false,
            input_post_allowed: false,
        }
    }
}

/// Enumerates visible normal desktop windows, always excluding this process's own PID.
pub fn list_windows() -> Vec<WindowInfo> {
    let self_pid = std::process::id();
    #[cfg(target_os = "macos")]
    {
        macos::list_windows(self_pid)
    }
    #[cfg(target_os = "windows")]
    {
        windows::list_windows(self_pid)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = self_pid;
        Vec::new()
    }
}

pub fn find_window(window_id: u64) -> Option<WindowInfo> {
    list_windows().into_iter().find(|w| w.id == window_id)
}

pub fn cursor_position() -> Option<Point> {
    #[cfg(target_os = "macos")]
    {
        macos::cursor_position()
    }
    #[cfg(target_os = "windows")]
    {
        windows::cursor_position()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

/// For opt-in walkthroughs only. No event posting or key logging.
pub fn primary_button_down() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::primary_button_down()
    }
    #[cfg(target_os = "windows")]
    {
        windows::primary_button_down()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

pub fn is_escape_down() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::is_escape_down()
    }
    #[cfg(target_os = "windows")]
    {
        windows::is_escape_down()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

/// Queries live semantic elements for a specific user-selected window.
/// Returns `(elements, semantic_available)`.
pub fn query_elements(window: &WindowInfo) -> (Vec<UiElement>, bool) {
    #[cfg(target_os = "macos")]
    {
        macos::query_elements(window)
    }
    #[cfg(target_os = "windows")]
    {
        windows::query_elements(window)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = window;
        (Vec::new(), false)
    }
}

/// Raw scoped window capture plus an optional pre-encode 16x16 luma digest.
/// Do not derive Debug or Serialize: media payloads stay out of logs.
pub struct CapturedFrame {
    pub jpeg: Vec<u8>,
    pub digest: Option<[u8; 256]>,
}

/// Captures raw JPEG bytes and an optional pre-encode 16x16 luma digest for
/// `window_id` only (never the full desktop).
pub fn capture_window_frame(window_id: u64) -> Result<CapturedFrame, &'static str> {
    if find_window(window_id).is_none() {
        return Err("Selected window is no longer available.");
    }
    #[cfg(target_os = "macos")]
    {
        macos::capture_window_frame(window_id)
    }
    #[cfg(target_os = "windows")]
    {
        windows::capture::frame(window_id)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = window_id;
        Err("Scoped capture is unavailable on this platform.")
    }
}

/// Captures a single scoped JPEG data URL of `window_id` only (never the full
/// desktop), returning `Err` if Screen Recording permission is absent or capture fails.
pub fn capture_window_jpeg(window_id: u64) -> Result<String, &'static str> {
    capture_window_frame(window_id).map(|frame| encode_jpeg_data_url(&frame.jpeg))
}

pub fn encode_jpeg_data_url(jpeg: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", encode_base64(jpeg))
}

/// Separate opt-in from labels. Never returns form field values or logs.
pub fn document_excerpt(expected: &WindowInfo) -> Result<String, &'static str> {
    const LOST: &str = "No stable readable text in this window. Your request is still here.";
    let current = || {
        find_window(expected.id).is_some_and(|w| {
            w.pid == expected.pid
                && w.title == expected.title
                && w.bounds == expected.bounds
                && w.app_name == expected.app_name
        })
    };
    if !current() {
        return Err(LOST);
    }
    #[cfg(target_os = "macos")]
    let parts = macos::document_text(expected);
    #[cfg(target_os = "windows")]
    let parts = windows::uia::document_text(expected);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let parts: Option<Vec<String>> = None;
    let parts = parts.ok_or(LOST)?;
    let text = parts
        .join("\n")
        .trim()
        .chars()
        .take(6000)
        .collect::<String>();
    if text.is_empty() || !current() {
        return Err(LOST);
    }
    Ok(text)
}

pub fn observe_window(window_id: u64, revision: u64) -> Result<WindowObservation, &'static str> {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut window = find_window(window_id).ok_or("Selected window is no longer visible.")?;
    #[cfg(target_os = "macos")]
    macos::fill_missing_title(&mut window);
    #[cfg(windows)]
    let (elements, semantic_available) = windows::uia::observation(&window);
    #[cfg(not(windows))]
    let (elements, semantic_available) = query_elements(&window);
    Ok(WindowObservation {
        window,
        revision,
        captured_at_ms: now_ms(),
        elements,
        cursor: cursor_position(),
        semantic_available,
    })
}

/// Encode bytes as standard base64 without adding an external crate.
pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Independent, local-only readback of a focused application by bundle identity.
#[cfg(target_os = "macos")]
pub fn request_pages_access() -> bool {
    unsafe extern "C" {
        fn skydive_request_pages_access() -> bool;
    }
    unsafe { skydive_request_pages_access() }
}

#[cfg(target_os = "macos")]
pub fn request_assist_permission(accessibility: bool) {
    unsafe extern "C" {
        fn skydive_request_assist_permission(accessibility: bool);
    }
    // SAFETY: the bridge takes a single scalar and requests only one OS prompt.
    unsafe { skydive_request_assist_permission(accessibility) }
}

#[cfg(target_os = "macos")]
pub fn open_privacy_pane(kind: i32) {
    unsafe extern "C" {
        fn skydive_open_privacy_pane(kind: i32);
    }
    unsafe { skydive_open_privacy_pane(kind) }
}

#[cfg(target_os = "macos")]
pub fn reports_bundle() -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn skydive_reports_available(path: *const std::ffi::c_char) -> bool;
    }
    let executable = std::env::current_exe().ok()?.canonicalize().ok()?;
    let directory = executable.ancestors().nth(4)?;
    let path = directory.join("Skydive Reports.app");
    let raw = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: the bridge only borrows this NUL-terminated path for this call.
    unsafe { skydive_reports_available(raw.as_ptr()) }.then_some(path)
}

pub fn is_reports_window(window: &WindowInfo) -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn skydive_display_controls_owner(pid: i32) -> bool;
        }
        // CoreGraphics may withhold the title without Screen Recording.
        // The executable and running process must still match the package.
        (window.title.is_empty() || window.title == "Skydive Reports")
            && i32::try_from(window.pid).is_ok_and(|pid| {
                // SAFETY: scalar PID, verified by Security.framework against this package.
                unsafe { skydive_display_controls_owner(pid) }
            })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        false
    }
}

#[cfg(target_os = "macos")]
pub fn frontmost_bundle_pid(path: &std::path::Path) -> Option<u32> {
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn skydive_active_bundle_pid(path: *const std::ffi::c_char) -> i32;
    }
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: Swift reads this NUL-terminated buffer synchronously and never retains it.
    let pid = unsafe { skydive_active_bundle_pid(name.as_ptr()) };
    (pid > 0).then_some(pid as u32)
}

/// Cooperatively request foreground focus for `pid` on macOS (`NSRunningApplication`
/// + `AXFrontmost` + `AXRaise`), no-op on other platforms.
pub fn focus_pid(pid: u32) {
    #[cfg(target_os = "macos")]
    {
        macos::focus_pid(pid);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
    }
}

/// Probe up to 3 levels of live Accessibility hierarchy (`role("label")`) at
/// the center of normalized `rect` (`0..=1000`) inside `window`.
pub fn point_ax_chain(window: &WindowInfo, rect: [u16; 4]) -> Option<String> {
    let [l, t, r, b] = rect;
    if !window.bounds.is_valid() || l >= r || t >= b || r > 1000 || b > 1000 {
        return None;
    }
    let sub = Rect::from_normalized_in(window.bounds, rect);
    let cx = sub.x + sub.width * 0.5;
    let cy = sub.y + sub.height * 0.5;
    #[cfg(target_os = "macos")]
    {
        macos::point_ax_chain(window.pid, cx, cy)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (cx, cy);
        None
    }
}

#[cfg(target_os = "macos")]
pub fn verify_transient_ax_for_pid(pid: u32, scenario: &str) -> Result<serde_json::Value, String> {
    macos::verify_transient_ax_for_pid(pid, scenario)
}

#[cfg(test)]
mod gate_corpus_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_target_ignores_value_drift_and_subpixel_jitter_only() {
        let base = UiElement {
            id: "ax:dialog_1a2b".into(),
            role: "AXTextField".into(),
            label: "Search".into(),
            value: Some("old".into()),
            bounds: Rect {
                x: 100.0,
                y: 200.0,
                width: 300.0,
                height: 32.0,
            },
            enabled: true,
        };
        assert_eq!(top_layer_of_id(&base.id), Some("dialog"));
        assert_eq!(top_layer_of_id("ax:menu_99ff"), Some("menu"));
        assert_eq!(top_layer_of_id("ax:99ff"), None);

        let jittered = UiElement {
            value: Some("live preview".into()),
            bounds: Rect {
                x: 101.5,
                y: 198.5,
                width: 301.0,
                height: 32.5,
            },
            ..base.clone()
        };
        assert!(base.same_target(&jittered));

        let moved = UiElement {
            bounds: Rect {
                x: 108.0,
                ..base.bounds
            },
            ..base.clone()
        };
        assert!(!base.same_target(&moved));
    }

    #[test]
    fn double_escape_triggers_within_one_second_and_ignores_hold() {
        let t0 = Instant::now();
        let mut det = DoubleEscapeDetector::default();
        assert!(!det.update(false, t0));
        assert!(!det.update(true, t0 + Duration::from_millis(10)));
        // Holding the key down must not trigger a second press.
        assert!(!det.update(true, t0 + Duration::from_millis(50)));
        assert!(!det.update(false, t0 + Duration::from_millis(80)));
        // Second press within 1000ms triggers stop and resets state.
        assert!(det.update(true, t0 + Duration::from_millis(300)));
        assert!(!det.update(false, t0 + Duration::from_millis(350)));
        // A third press starts a fresh sequence.
        assert!(!det.update(true, t0 + Duration::from_millis(500)));
        assert!(!det.update(false, t0 + Duration::from_millis(550)));
        // Too slow (> 1000ms) does not trigger.
        assert!(!det.update(true, t0 + Duration::from_millis(1700)));
    }

    #[test]
    fn rect_normalization_scales_to_window_bounds() {
        let win = Rect {
            x: 100.0,
            y: 50.0,
            width: 1000.0,
            height: 500.0,
        };
        let mapped = Rect::from_normalized_in(win, [100, 200, 300, 400]);
        assert_eq!(
            mapped,
            Rect {
                x: 200.0,
                y: 150.0,
                width: 200.0,
                height: 100.0,
            }
        );
        assert!(mapped.is_valid());
        assert!(mapped.intersects(win));
    }

    #[test]
    fn capabilities_never_allow_input_posting_in_guide_mode() {
        let caps = capabilities();
        assert!(!caps.input_post_allowed);
    }

    #[test]
    fn list_windows_excludes_self_process() {
        let self_pid = std::process::id();
        for w in list_windows() {
            assert_ne!(w.pid, self_pid);
            assert!(w.bounds.is_valid());
        }
    }

    #[test]
    fn base64_encoder_matches_rfc4648() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    }
}
