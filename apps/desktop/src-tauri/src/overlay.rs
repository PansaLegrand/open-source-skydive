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
    marks: Vec<OverlayMark>,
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
    marks: Vec<OverlayMark>,
    valid: impl Fn() -> bool,
) -> Result<u64, String> {
    if !valid() || marks.is_empty() {
        return Err("Guide expired.".into());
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
    Ok(sequence)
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
                marks: vec![],
            },
        );
    }
}
