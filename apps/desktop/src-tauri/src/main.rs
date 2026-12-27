#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Desktop host separating the trusted window guide / launcher (`main`),
//! the nonactivating click-through overlay (`overlay`), and the isolated offline
//! practice editor (`practice`).
mod agent;
mod launcher;
mod listening;
mod live;
mod vault;
mod voice;
use skydive_computer_use as native;
mod overlay;
mod session;
mod symbol;

use skydive_controller::{Controller, Mode, View};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
use tauri::{Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

type PracticeSession = Mutex<Controller>;

fn check_practice(w: &WebviewWindow) -> Result<(), &'static str> {
    if w.label() != "practice"
        || !matches!(
            w.url().ok().as_ref().map(|u| u.path()),
            Some("/" | "/index.html")
        )
    {
        return Err("Command restricted to the isolated practice window.");
    }
    Ok(())
}

#[tauri::command]
fn expand_launcher(
    window: WebviewWindow,
    expanded: bool,
    height: Option<u32>,
) -> Result<(), &'static str> {
    session::check_main(&window)?;
    let width = if expanded { 514.0 } else { 460.0 };
    let height = f64::from(height.unwrap_or(66).clamp(66, 680));
    let size = window.inner_size().ok().and_then(|size| {
        window
            .scale_factor()
            .ok()
            .map(|scale| size.to_logical::<f64>(scale))
    });
    if size.is_none_or(|s| s.width != width) {
        symbol::position(&window, width);
    }
    window
        .set_size(tauri::LogicalSize::new(width, height))
        .map_err(|_| "Window resize unavailable")
}

#[tauri::command]
async fn show_practice(window: WebviewWindow, app: tauri::AppHandle) -> Result<(), String> {
    session::check_main(&window).map_err(str::to_owned)?;
    if let Some(view) = app.get_webview_window("practice") {
        view.unminimize().map_err(|e| e.to_string())?;
        return view.set_focus().map_err(|e| e.to_string());
    }
    WebviewWindowBuilder::new(&app, "practice", WebviewUrl::App("index.html".into()))
        .title("Practice · Open Source Skydive")
        .inner_size(1080., 910.)
        .min_inner_size(660., 590.)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn practice_view(revision: u64, target: u64) -> View {
    View {
        window: 1,
        revision,
        target,
    }
}

// Separate monotonic step IDs for the isolated practice editor.
static PRACTICE_ID: AtomicU64 = AtomicU64::new(1);

#[tauri::command]
fn next_step(window: WebviewWindow) -> Result<u64, &'static str> {
    check_practice(&window)?;
    Ok(PRACTICE_ID.fetch_add(1, Ordering::Relaxed))
}

#[tauri::command]
fn arm_step(
    window: WebviewWindow,
    session: State<'_, PracticeSession>,
    id: u64,
    revision: u64,
    target: u64,
    expected: u64,
) -> Result<bool, &'static str> {
    check_practice(&window)?;
    Ok(session.lock().unwrap_or_else(|e| e.into_inner()).arm(
        id,
        Mode::Act,
        practice_view(revision, target),
        expected,
    ))
}

#[tauri::command]
fn dispatch_step(
    window: WebviewWindow,
    session: State<'_, PracticeSession>,
    id: u64,
    revision: u64,
    target: u64,
) -> Result<&'static str, &'static str> {
    check_practice(&window)?;
    Ok(session
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .dispatch(id, practice_view(revision, target))
        .as_str())
}

#[tauri::command]
fn observe_step(
    window: WebviewWindow,
    session: State<'_, PracticeSession>,
    id: u64,
    revision: u64,
    target: u64,
    result: Option<u64>,
) -> Result<&'static str, &'static str> {
    check_practice(&window)?;
    Ok(session
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .observe(id, practice_view(revision, target), result)
        .as_str())
}

#[tauri::command]
fn cancel_step(
    window: WebviewWindow,
    session: State<'_, PracticeSession>,
    id: u64,
) -> Result<(), &'static str> {
    check_practice(&window)?;
    session
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .cancel_through(id);
    Ok(())
}

pub(crate) fn smoke_requested() -> bool {
    std::env::args().any(|arg| {
        matches!(
            arg.as_str(),
            "--smoke-test"
                | "--pi-trial-local"
                | "--pi-trial-live"
                | "--pi-report-local"
                | "--pi-report-live"
        )
    })
}

#[tauri::command]
fn is_smoke() -> bool {
    smoke_requested()
}

#[tauri::command]
fn complete_smoke(
    window: WebviewWindow,
    app: tauri::AppHandle,
    passed: bool,
    detail: Option<String>,
) {
    if smoke_requested() && matches!(window.label(), "main" | "practice") {
        if let Some(d) = detail {
            eprintln!("smoke detail ({}): {d}", window.label());
        }
        println!("practice smoke passed={passed}");
        app.exit(if passed { 0 } else { 1 });
    }
}

fn main() {
    // The installed app must report its own effective rights. A Terminal
    // process or a different bundle can have a completely different grant.
    #[cfg(all(target_os = "macos", debug_assertions))]
    if std::env::args().nth(1).as_deref() == Some("--verify-transient-ax") {
        let args: Vec<String> = std::env::args().collect();
        let pid = args.get(2).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        let scenario = args.get(3).map_or("menu", String::as_str);
        if pid == 0 {
            println!(
                "{}",
                serde_json::json!({ "ok": false, "error": "invalid pid" })
            );
            std::process::exit(1);
        }
        match native::verify_transient_ax_for_pid(pid, scenario) {
            Ok(report) => {
                println!("{report}");
                std::process::exit(0);
            }
            Err(reason) => {
                println!(
                    "{}",
                    serde_json::json!({ "ok": false, "scenario": scenario, "error": reason })
                );
                std::process::exit(1);
            }
        }
    }
    #[cfg(all(target_os = "macos", debug_assertions))]
    if std::env::args().skip(1).eq(["--check-preview-access"]) {
        let caps = native::capabilities();
        println!(
            "{}",
            serde_json::json!({
                "controls": caps.accessibility,
                "globalStop": caps.global_stop,
                "takeover": caps.global_stop && native::physical_input_age_ms().is_some()
            })
        );
        return;
    }
    #[cfg(all(target_os = "macos", debug_assertions))]
    let chrome_ax_verify = if std::env::args().nth(1).as_deref() == Some("--verify-chrome-ax") {
        let args: Vec<String> = std::env::args().collect();
        let pid = args.get(2).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        let query = args.get(3).cloned().unwrap_or_else(|| "sports".to_owned());
        if pid == 0 {
            println!(
                "{}",
                serde_json::json!({ "ok": false, "error": "invalid pid" })
            );
            std::process::exit(1);
        }
        Some((pid, query))
    } else {
        None
    };
    if std::env::args().nth(1).as_deref() == Some("--verify-voice-model") {
        match voice::verify_bundled_model() {
            Ok(()) => println!("Verified local Whisper Base. No microphone opened."),
            Err(reason) => {
                eprintln!("{reason}");
                std::process::exit(1);
            }
        }
        return;
    }
    // Read env config once before creating WebViews, launching apps, or starting threads.
    #[cfg(debug_assertions)]
    if let Some(kind) = std::env::args().nth(1).filter(|a| {
        matches!(
            a.as_str(),
            "--pi-trial-local" | "--pi-trial-live" | "--pi-report-local" | "--pi-report-live"
        )
    }) {
        if std::env::args().count() != 2
            || session::pi::trial::prepare(
                kind.ends_with("-live"),
                kind.starts_with("--pi-report-"),
            )
            .is_err()
        {
            eprintln!("Invalid Pi trial settings.");
            std::process::exit(1);
        }
    }
    skydive_local_asr::init_from_env();
    let runtime = session::build_runtime();
    if !smoke_requested() {
        session::setup::auto_restore_on_startup(&runtime);
    }
    for name in [
        "SKY_TEST_JPEG",
        "SKY_PI_TRIAL_SCOPE",
        "SKY_PI_EFFORT",
        "SKY_SHOW_REPORT",
        "SKY_LLM_BASE",
        "SKY_LLM_PROTOCOL",
        "SKY_LIVE_URL",
        "SKY_LIVE_MODEL",
        "SKY_LIVE_KEY",
        "SKY_LLM_KEY",
        "SKY_LLM_MODEL",
        "SKY_NOTION_TOKEN",
        "SKY_SPEECH_KEY",
        "SKY_SPEECH_BASE",
    ] {
        std::env::remove_var(name);
    }
    let loop_runtime = runtime.clone();

    let cleanup = runtime.clone();
    tauri::Builder::default()
        .on_window_event(move |win, event| {
            if win.label() == "main" && matches!(event, tauri::WindowEvent::Focused(false)) {
                session::focus::forget(&cleanup);
            }
            if win.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                symbol::close();
                session::shutdown(&cleanup);
                win.app_handle().exit(0);
            }
        })
        .manage(PracticeSession::default())
        .manage(runtime)
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            if !smoke_requested() {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            }
            if !smoke_requested() {
                if let Ok(dir) = app.path().app_local_data_dir() {
                    skydive_local_asr::set_install_folder(dir.join("voice"));
                    let notes_path = dir.join("app-notes.json");
                    session::app_notes::init_storage_path(notes_path.clone());
                    let loaded = session::app_notes::AppNotes::load_from_path(&notes_path);
                    session::lock_session(&loop_runtime).app_notes = loaded;
                }
            }
            symbol::install(app.handle(), loop_runtime.clone());
            session::spawn_native_loop(app.handle().clone(), loop_runtime);
            #[cfg(all(target_os = "macos", debug_assertions))]
            if let Some((pid, query)) = chrome_ax_verify {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    use std::io::Write;
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    if let Some(composer) = handle.get_webview_window("main") {
                        let _ = composer.show();
                        let _ = composer.set_focus();
                        std::thread::sleep(std::time::Duration::from_millis(150));
                        if composer.is_focused().unwrap_or(false) {
                            let _ = symbol::yield_composer(&composer);
                            std::thread::sleep(std::time::Duration::from_millis(80));
                        }
                    }
                    let code = match native::browser::search::verify_ax_search_for_pid(pid, &query)
                    {
                        Ok(links) => {
                            println!(
                                "{}",
                                serde_json::json!({ "ok": true, "resultLinks": links })
                            );
                            0
                        }
                        Err(reason) => {
                            println!("{}", serde_json::json!({ "ok": false, "error": reason }));
                            1
                        }
                    };
                    let _ = std::io::stdout().flush();
                    let _ = std::io::stderr().flush();
                    symbol::close();
                    std::process::exit(code);
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            session::playback::monitor_reply,
            session::setup::planner_profile,
            session::setup::install_voice,
            session::organize::organize_file,
            session::privacy::private_handoff,
            session::sources::preview_source,
            session::document::transfer::review_destination,
            session::choices::resolve_choice,
            session::session_status,
            session::pi::pi_exchange,
            session::excerpt::preview_text,
            session::pi::walk::follow_guide,
            session::assist::start_assist,
            session::list_desktop_windows,
            session::select_window,
            session::capture_selected_window,
            session::configure,
            session::set_ink_color,
            session::emergency_stop,
            session::reconcile_ack,
            session::copies::review_answer_draft,
            session::copies::prepare_document_copy,
            session::copies::save_document_copy,
            session::proposal::propose,
            session::apply_proposal,
            expand_launcher,
            symbol::shell_ready,
            symbol::shell_action,
            session::try_sample,
            session::request_assist_permission,
            overlay::overlay_ready,
            listening::live_status,
            listening::start_live,
            listening::stop_live,
            show_practice,
            next_step,
            arm_step,
            dispatch_step,
            observe_step,
            cancel_step,
            is_smoke,
            complete_smoke
        ])
        .run(tauri::generate_context!())
        .expect("desktop runtime");
}
