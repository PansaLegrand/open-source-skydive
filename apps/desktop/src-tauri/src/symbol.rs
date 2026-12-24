//! Native, nonactivating command surface. The Tauri webview is hidden until
//! typing, settings or an actionable explanation needs a focusable window.
use crate::{
    session::{self, Runtime},
    smoke_requested,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use self::windows as platform;
#[cfg(target_os = "macos")]
mod platform {
    use std::{
        ffi::{c_char, CString},
        sync::{mpsc::Sender, OnceLock},
    };
    unsafe extern "C" {
        fn skydive_panel_start(action: extern "C" fn(i32), approve: extern "C" fn(u64)) -> bool;
        fn skydive_panel_update(phase: i32, label: *const c_char, scope: *const c_char, token: u64);
        fn skydive_panel_close();
    }
    pub(super) static APPROVE: OnceLock<std::sync::mpsc::SyncSender<(u8, u64)>> = OnceLock::new();
    extern "C" fn approve(token: u64) {
        if let Some(tx) = APPROVE.get() {
            let _ = tx.try_send((8, token));
        }
    }
    static CALLBACK: OnceLock<Sender<u8>> = OnceLock::new();
    extern "C" fn event(code: i32) {
        if let (Some(tx), Ok(code)) = (CALLBACK.get(), u8::try_from(code)) {
            let _ = tx.send(code);
        }
    }
    pub(super) fn install(tx: Sender<u8>) -> bool {
        // SAFETY: setup runs on the AppKit thread and the callback is static.
        CALLBACK.set(tx).is_ok() && unsafe { skydive_panel_start(event, approve) }
    }
    pub(super) fn update(phase: u8, label: &str, scope: &str) {
        display(phase, label, scope, 0)
    }
    pub(super) fn display(phase: u8, label: &str, scope: &str, token: u64) {
        let (Ok(label), Ok(scope)) = (CString::new(label), CString::new(scope)) else {
            return;
        };
        // SAFETY: the bridge copies these strings before scheduling work.
        unsafe { skydive_panel_update(phase.into(), label.as_ptr(), scope.as_ptr(), token) }
    }
    pub(super) fn close() {
        unsafe { skydive_panel_close() }
    }
}
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    pub(super) fn install(_: std::sync::mpsc::Sender<u8>) -> bool {
        false
    }
    pub(super) fn update(_: u8, _: &str, _: &str) {}
    pub(super) fn close() {}
}
static AVAILABLE: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
static PROTECTED_DRAFT: AtomicBool = AtomicBool::new(false);

pub fn position(window: &WebviewWindow, width: f64) {
    if let Ok(Some(monitor)) = window
        .current_monitor()
        .or_else(|_| window.primary_monitor())
    {
        let work = monitor.work_area();
        let scale = monitor.scale_factor();
        let pos = work.position.to_logical::<f64>(scale);
        let size = work.size.to_logical::<f64>(scale);
        let _ = window.set_position(tauri::LogicalPosition::new(
            (pos.x + (size.width - width).max(0.) / 2.).round(),
            pos.y + 10.,
        ));
    }
}
fn show(app: &AppHandle, kind: impl serde::Serialize + Clone) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    if !OPEN.swap(true, Ordering::AcqRel) {
        position(&win, 460.);
    }
    let _ = win.unminimize();
    if win.show().is_err() {
        OPEN.store(false, Ordering::Release);
        return;
    }
    let _ = win.set_focus();
    let _ = app.emit_to("main", "symbol:open", kind);
}

pub fn collapse(window: &WebviewWindow) -> Result<(), &'static str> {
    if !AVAILABLE.load(Ordering::Acquire) {
        return Err("The desktop symbol is unavailable.");
    }
    window
        .hide()
        .map_err(|_| "Could not hide the request field.")?;
    OPEN.store(false, Ordering::Release);
    Ok(())
}

pub fn yield_composer(window: &WebviewWindow) -> Result<(), &'static str> {
    #[cfg(target_os = "macos")]
    {
        if !AVAILABLE.load(Ordering::Acquire) {
            return Err("The symbol is unavailable.");
        }
        unsafe extern "C" {
            fn skydive_yield_composer(expected: *mut std::ffi::c_void) -> bool;
        }
        let expected = window
            .ns_window()
            .map_err(|_| "The request field changed.")?;
        // SAFETY: AppKit compares this opaque identity with its own key window.
        // It neither dereferences nor retains the caller's pointer.
        let hidden = unsafe { skydive_yield_composer(expected) };
        if hidden || !window.is_visible().unwrap_or(true) {
            OPEN.store(false, Ordering::Release);
        }
        hidden
            .then_some(())
            .ok_or("The active app changed. No action was sent.")
    }
    #[cfg(not(target_os = "macos"))]
    collapse(window)
}

pub fn close() {
    platform::close();
}

// The popup can be intentionally hidden while the composer is focused.
// The Windows hotkey must consult the actual session, never that hidden view.
fn shortcut(phase: u8) -> u8 {
    if matches!(phase, 1..=3 | 6) {
        3
    } else {
        1
    }
}

#[test]
fn shortcut_stops_work_even_with_a_visible_composer() {
    for phase in [1, 2, 3, 6] {
        assert_eq!(shortcut(phase), 3);
    }
    for phase in [0, 4] {
        assert_eq!(shortcut(phase), 1);
    }
}

pub fn install(app: &AppHandle, rt: Runtime) {
    if smoke_requested() {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let (tx, _rx) = mpsc::channel();
            assert!(platform::install(tx), "Native symbol could not start");
            #[cfg(target_os = "windows")]
            {
                assert!(platform::smoke_visible(true), "Cold-start symbol missing");
                platform::update(5, "", "");
                assert!(platform::smoke_visible(false), "Symbol did not hide");
                platform::update(0, "", "");
                assert!(
                    platform::smoke_visible(true),
                    "Wrong collapsed symbol bounds"
                );
            }
            platform::update(5, "", "");
        }
        show(app, "type");
        return;
    }
    let (tx, rx) = mpsc::channel::<u8>();
    if !platform::install(tx) {
        show(app, "type");
        return;
    }
    AVAILABLE.store(true, Ordering::Release);
    let host = app.clone();
    let control = rt.clone();
    // Dispatch Stop on its own receiver. A speech readiness check or a Tauri
    // focus request may block, but neither may delay revoking a pending permit.
    let (normal, events) = mpsc::sync_channel::<(u8, u64)>(4);
    #[cfg(target_os = "macos")]
    let _ = platform::APPROVE.set(normal.clone());
    let priority_rt = control.clone();
    let priority_host = host.clone();
    let priority = std::thread::Builder::new()
        .name("skydive-stop".into())
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                let event = if event == 6 {
                    shortcut(session::panel_status(&priority_rt).0)
                } else {
                    event
                };
                if event == 7 {
                    session::panel_stop(&priority_host, &priority_rt);
                    AVAILABLE.store(false, Ordering::Release);
                    let _ = normal.try_send((7, session::current_turn(&priority_rt)));
                } else if event == 3 {
                    session::panel_stop(&priority_host, &priority_rt);
                } else if event == 9 {
                    crate::voice::flush_active_utterance();
                } else if event == 10 {
                    crate::voice::set_hold_to_talk(true);
                } else if event == 5 {
                    session::shutdown(&priority_rt);
                    priority_host.exit(0);
                    break;
                } else {
                    let _ = normal.try_send((event, session::current_turn(&priority_rt)));
                }
            }
        });
    let task = std::thread::Builder::new()
        .name("skydive-control".into())
        .spawn(move || {
            while let Ok((event, turn)) = events.recv() {
                if event == 7 {
                    close();
                    show(&host, "type");
                    let _ = host.emit_to(
                        "main",
                        "symbol:notice",
                        "The symbol stopped responding. Keeping the request field open.",
                    );
                    continue;
                }
                if turn != session::current_turn(&control) {
                    continue;
                }
                if matches!(event, 1 | 2) && !OPEN.load(Ordering::Acquire) {
                    session::focus::remember(&control, turn);
                    if turn != session::current_turn(&control) {
                        continue;
                    }
                }
                match event {
                    1 => {
                        session::warm_selected_window(&control);
                        show(&host, "type");
                    }
                    2 => {
                        session::warm_selected_window(&control);
                        // The visible composer owns the microphone gesture and its
                        // disclosure. Only the original turn can start listening.
                        if session::lock_session(&control).voice.handsfree.is_some() {
                            session::mute_handsfree(&host, &control);
                        } else if OPEN.load(Ordering::Acquire) {
                            let _ = host.emit_to("main", "symbol:voice-request", turn);
                        } else if PROTECTED_DRAFT.load(Ordering::Acquire) {
                            show(&host, "type");
                            let _ = host.emit_to(
                                "main",
                                "symbol:notice",
                                "Finish or clear the draft before starting voice.",
                            );
                        } else {
                            show(&host, serde_json::json!({ "voice_turn": turn }));
                        }
                    }

                    4 => show(&host, "settings"),
                    _ => {}
                }
            }
        });
    if task.is_err() || priority.is_err() {
        AVAILABLE.store(false, Ordering::Release);
        close();
        show(app, "type");
        return;
    }
    // Developer trials can open a fresh composer even with multiple copies
    // of the symbol on the current desktop. No target, text or grant is set.
    #[cfg(debug_assertions)]
    if std::env::args().skip(1).eq(["--compose"]) {
        show(app, "type");
    }
    let composer = app.get_webview_window("main");
    tauri::async_runtime::spawn(async move {
        let mut previous = None;
        loop {
            let activity = session::panel_status(&rt);
            let mut visible = OPEN.load(Ordering::Acquire);
            if visible && activity.0 != 0 {
                visible = composer.as_ref().is_some_and(|w| {
                    w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(true)
                });
            }
            let state = if visible { (5, "", "") } else { activity };
            let target = if state.0 == 2 {
                session::handsfree::panel_target(&rt)
            } else {
                None
            };
            let next = (state, target);
            if previous.as_ref() != Some(&next) {
                #[cfg(target_os = "macos")]
                if let Some((token, title, detail)) = &next.1 {
                    platform::display(2, title, detail, *token);
                } else {
                    platform::update(state.0, state.1, state.2);
                }
                #[cfg(not(target_os = "macos"))]
                if let Some((0, title, detail)) = &next.1 {
                    platform::update(2, title, detail);
                } else {
                    platform::update(state.0, state.1, state.2);
                }
                previous = Some(next);
            }
            tokio::time::sleep(Duration::from_millis(45)).await;
        }
    });
}

#[tauri::command]
pub fn shell_action(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, Runtime>,
    action: String,
    expected_turn: u64,
) -> Result<(), &'static str> {
    session::check_main(&window)?;
    if smoke_requested() {
        return Err("Shell actions are disabled in the smoke test.");
    }
    match action.as_str() {
        "collapse" | "collapse_protected" => {
            PROTECTED_DRAFT.store(action == "collapse_protected", Ordering::Release);
            collapse(&window)
        }
        "type" => {
            show(&app, "type");
            Ok(())
        }
        "voice" => session::toggle_handsfree(&app, &state, Some(expected_turn)),
        "voice_flush" => {
            crate::voice::flush_active_utterance();
            Ok(())
        }
        "background_on" | "background_off" => {
            session::lock_session(&state).background_mode = action == "background_on";
            Ok(())
        }
        "mute" => {
            if session::current_turn(&state) != expected_turn {
                return Err("Voice session changed.");
            }
            session::mute_handsfree(&app, &state);
            Ok(())
        }
        "quit" => {
            session::shutdown(&state);
            app.exit(0);
            Ok(())
        }
        _ => Err("Unsupported shell action."),
    }
}

#[derive(serde::Serialize)]
pub struct ShellReady {
    symbol: bool,
    open: bool,
}

#[tauri::command]
pub fn shell_ready(window: WebviewWindow) -> Result<ShellReady, &'static str> {
    session::check_main(&window)?;
    Ok(ShellReady {
        symbol: AVAILABLE.load(Ordering::Acquire),
        open: OPEN.load(Ordering::Acquire),
    })
}
