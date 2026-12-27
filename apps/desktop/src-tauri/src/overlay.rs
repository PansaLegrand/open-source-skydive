//! One nonactivating, click-through surface. The host owns scope and visibility.
use crate::native::{OverlayMark, Rect};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const LABEL: &str = "overlay";
const PADDING: f64 = 44.0;

#[derive(Clone, Serialize)]
pub(crate) struct OverlayPayload {
    sequence: u64,
    origin_x: f64,
    origin_y: f64,
    scale: f64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    moved: bool,
    marks: Vec<OverlayMark>,
}

/// Strip markdown `[label](url)` and `<scheme:...>` autolinks from overlay
/// callouts so untrusted screen/model strings always render as plain text.
pub(crate) fn strip_overlay_links(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(close_bracket) = raw[i + 1..].find(']') {
                let label_end = i + 1 + close_bracket;
                if raw[label_end + 1..].starts_with('(') {
                    if let Some(close_paren) = raw[label_end + 2..].find(')') {
                        let label = &raw[i + 1..label_end];
                        if !label.contains('\n') {
                            out.push_str(label);
                            i = label_end + 2 + close_paren + 1;
                            continue;
                        }
                    }
                }
            }
        } else if bytes[i] == b'<' {
            if let Some(close_angle) = raw[i + 1..].find('>') {
                let inner = &raw[i + 1..i + 1 + close_angle];
                if inner.contains(':') && !inner.chars().any(char::is_whitespace) {
                    out.push_str(inner);
                    i = i + 1 + close_angle + 1;
                    continue;
                }
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Reject overlay callouts that ask the user to type or reveal a password,
/// passcode, PIN, or verification/2FA code on screen (preventing untrusted
/// page content from spoofing a system credential prompt via Guide ink).
pub(crate) fn overlay_asks_for_secret(text: &str) -> bool {
    let folded = crate::native::privacy::fold_unicode(text).to_ascii_lowercase();
    let words: Vec<&str> = folded
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        return false;
    }
    let has_verb = words.iter().any(|w| {
        matches!(
            *w,
            "enter"
                | "re-enter"
                | "reenter"
                | "type"
                | "give"
                | "send"
                | "share"
                | "tell"
                | "provide"
                | "paste"
                | "input"
                | "write"
                | "confirm"
                | "submit"
                | "reveal"
        )
    }) || folded.contains("what is your")
        || folded.contains("what's your");
    if !has_verb {
        return false;
    }
    let has_secret_noun = words.iter().any(|w| {
        matches!(
            *w,
            "password" | "passwords" | "passcode" | "passcodes" | "passphrase" | "pin" | "2fa"
        )
    }) || [
        "verification code",
        "security code",
        "one-time code",
        "one time code",
        "login code",
        "sms code",
        "authentication code",
    ]
    .iter()
    .any(|phrase| folded.contains(phrase));
    has_secret_noun
}

// Window creation and WebView script startup are asynchronous. Remember only
// the current frame so the first marks cannot get lost before JS subscribes.
// Never hold this lock across a Tauri call, which can require the main thread.
static FRAME: Mutex<(u64, Option<OverlayPayload>)> = Mutex::new((0, None));

fn invalidate() -> u64 {
    let mut cache = FRAME.lock().unwrap_or_else(|e| e.into_inner());
    cache.0 += 1;
    cache.1 = None;
    cache.0
}

#[tauri::command]
pub(crate) fn overlay_ready(window: WebviewWindow) -> Result<Option<OverlayPayload>, &'static str> {
    if window.label() != LABEL
        || window.url().ok().as_ref().map(|u| u.path()) != Some("/overlay.html")
    {
        return Err("Only the overlay may read guide marks.");
    }
    Ok(FRAME.lock().unwrap_or_else(|e| e.into_inner()).1.clone())
}

fn overlay_frame(window_bounds: Rect) -> Rect {
    Rect {
        x: window_bounds.x - PADDING,
        y: window_bounds.y - PADDING,
        width: (window_bounds.width + PADDING * 2.).max(200.),
        height: (window_bounds.height + PADDING * 2.).max(160.),
    }
}

fn position(win: &WebviewWindow, frame: Rect) -> tauri::Result<f64> {
    // Win32 bounds are physical desktop pixels. Query DPI after moving the
    // overlay so the WebView can convert physical offsets to CSS pixels.
    #[cfg(target_os = "windows")]
    {
        win.set_position(tauri::PhysicalPosition::new(
            frame.x.round() as i32,
            frame.y.round() as i32,
        ))?;
        win.set_size(tauri::PhysicalSize::new(
            frame.width.round() as u32,
            frame.height.round() as u32,
        ))?;
        win.scale_factor()
    }
    #[cfg(not(target_os = "windows"))]
    {
        // CoreGraphics and AX report screen positions in points, including
        // negative origins for displays to the left of the main display.
        win.set_position(tauri::LogicalPosition::new(frame.x, frame.y))?;
        win.set_size(tauri::LogicalSize::new(frame.width, frame.height))?;
        Ok(1.)
    }
}

pub fn show(app: &AppHandle, window_bounds: Rect, marks: Vec<OverlayMark>) -> Result<(), String> {
    if marks.is_empty() {
        hide(app);
        return Ok(());
    }
    show_while(app, window_bounds, marks, || true).map(drop)
}

/// A provisional speaker hint is the only owner allowed to retire its own
/// frame. A later Assist preview or planner overlay has a different sequence.
pub fn retire(app: &AppHandle, owner: u64) {
    let next = {
        let mut cache = FRAME.lock().unwrap_or_else(|e| e.into_inner());
        if cache.0 != owner {
            return;
        }
        cache.0 += 1;
        cache.1 = None;
        cache.0
    };
    clear(app, next);
}

pub fn show_while(
    app: &AppHandle,
    window_bounds: Rect,
    mut marks: Vec<OverlayMark>,
    valid: impl Fn() -> bool,
) -> Result<u64, String> {
    if !valid() || marks.is_empty() {
        return Err("Guide expired.".into());
    }
    if marks
        .iter()
        .any(|m| overlay_asks_for_secret(&m.label) || overlay_asks_for_secret(&m.instruction))
    {
        hide(app);
        return Err("Guide text cannot request credentials on screen.".into());
    }
    for m in &mut marks {
        m.label = strip_overlay_links(&m.label);
        m.instruction = strip_overlay_links(&m.instruction);
    }
    if !window_bounds.is_valid()
        || marks.len() > 4
        || marks
            .iter()
            .any(|m| !m.bounds.is_valid() || !m.bounds.intersects(window_bounds))
    {
        hide(app);
        return Err("Target bounds unavailable.".into());
    }
    let tracked_wid = marks[0].window_id;
    let sequence = invalidate();
    let frame = overlay_frame(window_bounds);
    let win = if let Some(existing) = app.get_webview_window(LABEL) {
        existing
    } else {
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("overlay.html".into()))
            .title("Guide Overlay")
            .visible(false)
            .transparent(true)
            .decorations(false)
            .shadow(false)
            .always_on_top(true)
            .focused(false)
            .focusable(false)
            .skip_taskbar(true)
            .resizable(false)
            .content_protected(true)
            .build()
            .map_err(|_| "Could not create the guide overlay.")?
    };

    let paint = || -> tauri::Result<()> {
        win.set_ignore_cursor_events(true)?;
        win.set_focusable(false)?;
        win.set_content_protected(true)?;
        let scale = position(&win, frame)?;
        if !valid() {
            return Ok(());
        }
        let payload = OverlayPayload {
            sequence,
            origin_x: frame.x,
            origin_y: frame.y,
            scale,
            moved: false,
            marks,
        };
        {
            let mut cache = FRAME.lock().unwrap_or_else(|e| e.into_inner());
            if cache.0 != sequence {
                return Ok(());
            }
            cache.1 = Some(payload.clone());
        }
        win.emit_to(LABEL, "overlay:marks", payload)?;
        win.show()?;
        let stale = FRAME.lock().unwrap_or_else(|e| e.into_inner()).1.is_none();
        if stale {
            win.hide()?;
        }
        Ok(())
    };
    if paint().is_err() || !valid() {
        retire(app, sequence);
        return Err("Guide overlay unavailable or expired.".into());
    }
    if !crate::smoke_requested() && tracked_wid > 0 {
        spawn_window_follower(app.clone(), sequence, tracked_wid, window_bounds);
    }
    Ok(sequence)
}

fn spawn_window_follower(app: AppHandle, sequence: u64, window_id: u64, initial_bounds: Rect) {
    if crate::native::find_window(window_id).is_none() {
        return;
    }
    std::thread::spawn(move || {
        let mut last_bounds = initial_bounds;
        for _ in 0..600 {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if FRAME.lock().unwrap_or_else(|e| e.into_inner()).0 != sequence {
                return;
            }
            let Some(live) = crate::native::find_window(window_id) else {
                retire(&app, sequence);
                return;
            };
            let dx = live.bounds.x - last_bounds.x;
            let dy = live.bounds.y - last_bounds.y;
            let resized = (live.bounds.width - last_bounds.width).abs() >= 1.0
                || (live.bounds.height - last_bounds.height).abs() >= 1.0;
            if dx.abs() < 1.0 && dy.abs() < 1.0 && !resized {
                continue;
            }
            last_bounds = live.bounds;
            let Some(win) = app.get_webview_window(LABEL) else {
                return;
            };
            let next_frame = overlay_frame(live.bounds);
            let Ok(scale) = position(&win, next_frame) else {
                continue;
            };
            let updated = {
                let mut cache = FRAME.lock().unwrap_or_else(|e| e.into_inner());
                if cache.0 != sequence {
                    return;
                }
                if let Some(ref mut p) = cache.1 {
                    p.origin_x = next_frame.x;
                    p.origin_y = next_frame.y;
                    p.scale = scale;
                    p.moved = true;
                    for m in &mut p.marks {
                        m.bounds.x += dx;
                        m.bounds.y += dy;
                    }
                    Some(p.clone())
                } else {
                    None
                }
            };
            if let Some(payload) = updated {
                let _ = win.emit_to(LABEL, "overlay:marks", payload);
            }
        }
    });
}

pub fn hide(app: &AppHandle) {
    clear(app, invalidate());
}

fn clear(app: &AppHandle, sequence: u64) {
    if let Some(win) = app.get_webview_window(LABEL) {
        if FRAME.lock().unwrap_or_else(|e| e.into_inner()).0 != sequence {
            return;
        }
        let _ = win.hide();
        let _ = win.emit_to(
            LABEL,
            "overlay:marks",
            OverlayPayload {
                sequence,
                origin_x: 0.,
                origin_y: 0.,
                scale: 1.,
                moved: false,
                marks: vec![],
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_overlay_links_flattens_markdown_and_autolinks() {
        assert_eq!(
            strip_overlay_links(
                "Click [Account Settings](https://example.com/phish) or <https://example.org>"
            ),
            "Click Account Settings or https://example.org"
        );
        assert_eq!(
            strip_overlay_links("Press [⌘K] in Search"),
            "Press [⌘K] in Search"
        );
    }

    #[test]
    fn overlay_secret_filter_blocks_credential_prompts_and_allows_benign_guidance() {
        for phish in [
            "Enter your password to continue",
            "Please type the 2FA verification code here",
            "Paste your passcode into this box",
            "What's your PIN?",
            "Ｔｙｐｅ your pass\u{00ad}word below",
        ] {
            assert!(overlay_asks_for_secret(phish), "must block: {phish}");
        }
        for benign in [
            "Click the Search field and press Return",
            "Open Password Settings in System Settings",
            "Pin this tab to the left of the tab bar",
            "Select the Archive button",
        ] {
            assert!(!overlay_asks_for_secret(benign), "must allow: {benign}");
        }
    }
}
