//! Permit-checked macOS native keyboard chord and AX-first text typing
//! using private CGEvent sources (`kCGSessionEventTap` when focused, or
//! `CGEventPostToPid` in Background Mode) so takeover tracking remains clean.
use super::*;
use crate::input::TextInput;
use crate::keys::KeyPress;

const CG_EVENT_SOURCE_PRIVATE: i32 = -1;
// Post permit-authorized private-source events at the login-session tap (`1`)
// downstream of `.hidSystemState` (`0`) when focused, or directly to `w.pid`
// via `CGEventPostToPid` when acting in Background Mode (`!w.is_focused`).
const CG_SESSION_EVENT_TAP: u32 = 1;
const CG_FLAG_SHIFT: u64 = 1 << 17;
const CG_FLAG_CTRL: u64 = 1 << 18;
const CG_FLAG_ALT: u64 = 1 << 19;
const CG_FLAG_CMD: u64 = 1 << 20;
const RETURN_KEYCODE: u16 = 0x24;

unsafe extern "C" {
    fn CGEventSourceCreate(state_id: i32) -> *const c_void;
    fn CGEventCreateKeyboardEvent(
        source: *const c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> *const c_void;
    fn CGEventSetFlags(event: *const c_void, flags: u64);
    fn CGEventKeyboardSetUnicodeString(
        event: *const c_void,
        string_length: usize,
        unicode_string: *const u16,
    );
    fn CGEventPost(tap: u32, event: *const c_void);
    fn CGEventPostToPid(pid: i32, event: *const c_void);
}

fn post_key_event(w: &WindowInfo, event: &CfOwned) {
    if w.is_focused {
        unsafe { CGEventPost(CG_SESSION_EVENT_TAP, event.as_ptr()) };
    } else {
        unsafe { CGEventPostToPid(w.pid as i32, event.as_ptr()) };
    }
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
        "backspace" => 0x33,
        "escape" => 0x35,
        "home" => 0x73,
        "page_up" => 0x74,
        "delete" => 0x75,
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

#[derive(PartialEq, Eq)]
struct UiSignature {
    title: String,
    url: Option<String>,
    focus: Option<usize>,
    tree: u64,
}

fn capture_ui_signature(w: &WindowInfo, root: &CfOwned) -> UiSignature {
    UiSignature {
        title: unsafe { ax_string(root.as_ptr(), "AXTitle") }.unwrap_or_default(),
        url: traverse::active_web_url(root),
        focus: traverse::focused_element_hash(w.pid),
        tree: traverse::quick_tree_fingerprint(root),
    }
}

/// Event-driven UI reaction + quiescence settle after a Return submission or
/// navigation chord: watches `(AXTitle, AXURL, AXFocusedUIElement, structural
/// tree fingerprint)` every 45 ms so SPA DOM changes without `AXTitle` mutations
/// settle cleanly after 2 stable ticks, while instant local UIs exit in <= 240 ms.
fn settle_navigation(
    w: &WindowInfo,
    before: &UiSignature,
    expect_load: bool,
    active: &impl Fn() -> bool,
) {
    let start = Instant::now();
    let mut saw_change = false;
    let mut last_sig: Option<UiSignature> = None;
    let mut stable_ticks = 0u8;
    let max_wait = Duration::from_millis(2000);
    let detect_window = Duration::from_millis(240);
    while start.elapsed() < max_wait {
        std::thread::sleep(Duration::from_millis(45));
        if !active() {
            return;
        }
        let Ok(root) = check_scope(w, false) else {
            return;
        };
        let now = capture_ui_signature(w, &root);
        if &now != before {
            saw_change = true;
            let lower = now.title.to_ascii_lowercase();
            let transient_blank = lower.starts_with("about:blank") || lower.starts_with("untitled");
            if !transient_blank && last_sig.as_ref() == Some(&now) {
                stable_ticks += 1;
                if stable_ticks >= 2 {
                    return;
                }
            } else {
                last_sig = Some(now);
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
    let root = check_scope(w, w.is_focused)?;
    let before_sig = capture_ui_signature(w, &root);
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
    post_key_event(w, &down);
    std::thread::sleep(Duration::from_millis(24));
    // Always post key-up so a late cancellation never leaves a key stuck down.
    post_key_event(w, &up);
    if is_navigation_chord(&validated) {
        settle_navigation(w, &before_sig, false, active);
    } else {
        std::thread::sleep(Duration::from_millis(55));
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

fn focused_element_for_window(pid: u32, root: &CfOwned) -> Option<CfOwned> {
    if let Some(app) = unsafe { CfOwned::from_create(AXUIElementCreateApplication(pid as i32)) } {
        if prepare_ax(app.as_ptr()) {
            if let Some(focused) = unsafe { ax_attr(app.as_ptr(), "AXFocusedUIElement") } {
                if prepare_ax(focused.as_ptr()) && identity(&focused, pid) {
                    return Some(focused);
                }
            }
        }
    }
    // Background windows retain their focused responder on `AXWindow` even
    // while another application owns `frontmostApplication`.
    let focused = unsafe { ax_attr(root.as_ptr(), "AXFocusedUIElement") }?;
    (prepare_ax(focused.as_ptr()) && identity(&focused, pid)).then_some(focused)
}

fn is_secure_or_sensitive_focus(pid: u32, root: &CfOwned) -> bool {
    let Some(focused) = focused_element_for_window(pid, root) else {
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

#[repr(C)]
#[derive(Default)]
struct AxRange {
    location: isize,
    length: isize,
}
const AX_CFRANGE_TYPE: u32 = 4;

fn normalize_ax_text(s: &str) -> String {
    s.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\u{00A0}', " ")
}

fn occurrence_count(needle: &str, haystack: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    haystack.matches(needle).count()
}

fn did_ax_insert(text: &str, before: &str, after: &str, require_count_increase: bool) -> bool {
    let norm_text = normalize_ax_text(text);
    if norm_text.is_empty() {
        return false;
    }
    let norm_before = normalize_ax_text(before);
    let norm_after = normalize_ax_text(after);
    if norm_after == norm_before || !norm_after.contains(&norm_text) {
        return false;
    }
    if require_count_increase && norm_before.contains(&norm_text) {
        return occurrence_count(&norm_text, &norm_after)
            > occurrence_count(&norm_text, &norm_before);
    }
    true
}

fn wait_for_ax_value(
    focused: &CfOwned,
    active: &impl Fn() -> bool,
    mut accept: impl FnMut(&str) -> bool,
) -> bool {
    for attempt in 0..=20 {
        if !active() {
            return false;
        }
        if let Some(after) = unsafe { ax_string(focused.as_ptr(), "AXValue") } {
            if accept(&after) {
                return true;
            }
        }
        if attempt < 20 {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    false
}

fn full_selection_matches(focused: &CfOwned, before_utf16_len: usize) -> bool {
    if before_utf16_len == 0 {
        return false;
    }
    let Some(raw) = (unsafe { ax_attr(focused.as_ptr(), "AXSelectedTextRange") }) else {
        return false;
    };
    let mut range = AxRange::default();
    unsafe {
        CFGetTypeID(raw.as_ptr()) == AXValueGetTypeID()
            && AXValueGetValue(raw.as_ptr(), AX_CFRANGE_TYPE, (&raw mut range).cast()) != 0
            && range.location == 0
            && usize::try_from(range.length).ok() == Some(before_utf16_len)
    }
}

/// Attempt direct Accessibility text insertion (`AXSelectedText`, then `AXValue`)
/// on the focused editable control of `pid`, verifying the new `AXValue` within
/// 200 ms so IMEs, dead keys, or unfocused responder chains cannot swallow text.
fn try_ax_insert_focused(pid: u32, root: &CfOwned, text: &str, active: &impl Fn() -> bool) -> bool {
    let Some(focused) = focused_element_for_window(pid, root) else {
        return false;
    };
    let role = unsafe { ax_string(focused.as_ptr(), "AXRole") }.unwrap_or_default();
    if !matches!(
        role.as_str(),
        "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox"
    ) {
        return false;
    }
    if matches!(
        unsafe { ax_string(focused.as_ptr(), "AXSubrole") }.as_deref(),
        Some("AXSecureTextField")
    ) {
        return false;
    }
    if matches!(role.as_str(), "AXTextField" | "AXSearchField") && text.contains('\n') {
        // Multi-line Shift+Return inside single-line role wrappers (e.g. chat boxes)
        // falls back to Shift+Return key synthesis below.
        return false;
    }
    let before = unsafe { ax_string(focused.as_ptr(), "AXValue") }.unwrap_or_default();
    let before_utf16 = before.encode_utf16().count();
    let replacing_all = full_selection_matches(&focused, before_utf16);
    let expected_norm = normalize_ax_text(text);

    // 1) Replace selection / insert at caret via `AXSelectedText`.
    if let (Ok(attr), Some(val)) = (writable(&focused, "AXSelectedText"), cf_str(text)) {
        if active()
            && unsafe {
                AXUIElementSetAttributeValue(focused.as_ptr(), attr.as_ptr(), val.as_ptr())
            } == AX_ERROR_SUCCESS
        {
            let verified = wait_for_ax_value(&focused, active, |after| {
                if replacing_all {
                    normalize_ax_text(after) == expected_norm
                } else {
                    did_ax_insert(text, &before, after, false)
                }
            });
            if verified {
                return true;
            }
        }
    }

    // 2) Set full `AXValue` (stripping Chromium/Electron empty-block `"\n"` sentinel).
    let empty_sentinel = (before == "\n" || before == "\r\n") && !text.starts_with('\n');
    let next_value = if replacing_all || empty_sentinel || before.is_empty() {
        text.to_owned()
    } else {
        format!("{before}{text}")
    };
    if let (Ok(attr), Some(val)) = (writable(&focused, "AXValue"), cf_str(&next_value)) {
        if active()
            && unsafe {
                AXUIElementSetAttributeValue(focused.as_ptr(), attr.as_ptr(), val.as_ptr())
            } == AX_ERROR_SUCCESS
        {
            let verified = wait_for_ax_value(&focused, active, |after| {
                if replacing_all || empty_sentinel || before.is_empty() {
                    normalize_ax_text(after) == expected_norm
                        || did_ax_insert(text, &before, after, false)
                } else {
                    did_ax_insert(text, &before, after, true)
                }
            });
            if verified {
                return true;
            }
        }
    }
    false
}

/// Type validated non-sensitive Unicode text into the currently focused control
/// of the verified focused window: tries verified Accessibility insertion first
/// (`AXSelectedText` / `AXValue`), falling back to bounded `kCGSessionEventTap`
/// Unicode synthesis when AX text setters are unavailable.
pub(crate) fn type_text(
    w: &WindowInfo,
    input: &TextInput,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let validated = TextInput::parse(&input.text, input.submit)?;
    let root = check_scope(w, w.is_focused)?;
    let before_sig = capture_ui_signature(w, &root);
    if is_secure_or_sensitive_focus(w.pid, &root) {
        return Err(BLOCKED);
    }
    guard(active)?;
    let source = unsafe { CfOwned::from_create(CGEventSourceCreate(CG_EVENT_SOURCE_PRIVATE)) }
        .ok_or(BLOCKED)?;
    let inserted_via_ax = try_ax_insert_focused(w.pid, &root, &validated.text, active);
    if !inserted_via_ax {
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
                }
                post_key_event(w, &down);
                std::thread::sleep(Duration::from_millis(16));
                post_key_event(w, &up);
                std::thread::sleep(Duration::from_millis(16));
            }
            let utf16: Vec<u16> = line.encode_utf16().collect();
            for chunk in utf16.chunks(8) {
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
                }
                post_key_event(w, &down);
                std::thread::sleep(Duration::from_millis(10));
                // Always post key-up so a late cancellation never leaves a key stuck.
                post_key_event(w, &up);
                std::thread::sleep(Duration::from_millis(10));
            }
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
        post_key_event(w, &down);
        std::thread::sleep(Duration::from_millis(24));
        post_key_event(w, &up);
        let expect_browser_load = before_sig.title.to_ascii_lowercase().contains("new tab")
            || matches!(
                w.app_name.as_str(),
                "Google Chrome" | "Safari" | "Brave Browser" | "Microsoft Edge" | "Arc" | "Firefox"
            );
        settle_navigation(w, &before_sig, expect_browser_load, active);
    } else {
        std::thread::sleep(Duration::from_millis(55));
    }
    if !active() {
        return Ok(None);
    }
    let still_present = list_windows(std::process::id())
        .into_iter()
        .any(|win| win.pid == w.pid);
    Ok(still_present.then_some(1))
}

#[cfg(test)]
mod ax_insert_tests {
    use super::*;

    #[test]
    fn ax_insert_readback_handles_empty_sentinels_nbsp_and_repeated_substrings() {
        assert!(did_ax_insert("hello world", "", "hello world", false));
        // Chromium/Electron contenteditable empty-block "\n" sentinel & trailing newline.
        assert!(did_ax_insert(
            "hello\u{00A0}world",
            "\n",
            "hello world\n",
            false
        ));
        assert!(did_ax_insert("line1\nline2", "", "line1\r\nline2", false));
        // Appending duplicate word requires occurrence count to increase when setting AXValue.
        assert!(!did_ax_insert("hello", "hello ", "hello ", true));
        assert!(did_ax_insert("hello", "hello ", "hello hello", true));
        assert!(!did_ax_insert("", "abc", "abc", false));
    }
}
