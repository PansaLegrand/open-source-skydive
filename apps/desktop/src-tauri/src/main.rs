#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! The local launcher and the isolated practice window have separate capabilities.
mod agent;
mod launcher;
mod notion;
mod workflow;
use skydive_controller::{Controller, Decision, Mode, View};
use std::sync::Mutex;
use tauri::{Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

#[tauri::command]
async fn launch_application(window: WebviewWindow, text: String) -> Result<String, &'static str> {
    workflow::check(&window)?;
    tauri::async_runtime::spawn_blocking(move || launcher::submit(&text, smoke_requested()))
        .await
        .map_err(|_| "The launcher stopped.")?
}

#[tauri::command]
async fn show_practice(app: tauri::AppHandle) -> Result<(), String> {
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

type Session = Mutex<Controller>;
fn view(revision: u64, target: u64) -> View {
    View {
        window: 1,
        revision,
        target,
    }
}

#[tauri::command]
fn arm_step(
    session: State<'_, Session>,
    id: u64,
    revision: u64,
    target: u64,
    expected: u64,
) -> bool {
    session
        .lock()
        .unwrap()
        .arm(id, Mode::Act, view(revision, target), expected)
}
#[tauri::command]
fn dispatch_step(session: State<'_, Session>, id: u64, revision: u64, target: u64) -> bool {
    session.lock().unwrap().dispatch(id, view(revision, target)) == Decision::Permit
}
#[tauri::command]
fn observe_step(
    session: State<'_, Session>,
    id: u64,
    revision: u64,
    target: u64,
    result: u64,
) -> bool {
    session
        .lock()
        .unwrap()
        .observe(id, view(revision, target), Some(result))
        == Decision::Verified
}
#[tauri::command]
fn cancel_step(session: State<'_, Session>, id: u64) {
    session.lock().unwrap().cancel_through(id);
}

// IDs remain monotonic across WebView reloads. They are local to this process.
static ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
#[tauri::command]
fn next_step() -> u64 {
    ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
fn smoke_requested() -> bool {
    std::env::args().any(|arg| arg == "--smoke-test")
}
#[tauri::command]
fn is_smoke() -> bool {
    smoke_requested()
}
#[tauri::command]
fn complete_smoke(app: tauri::AppHandle, passed: bool) {
    if smoke_requested() {
        println!("practice smoke passed={passed}");
        app.exit(if passed { 0 } else { 1 });
    }
}

fn main() {
    tauri::Builder::default()
        .manage(Session::default())
        .manage(workflow::Runtime::new(workflow::Workflow::new()))
        .invoke_handler(tauri::generate_handler![
            workflow::connections,
            workflow::configure,
            workflow::supersede,
            workflow::propose,
            workflow::apply_proposal,
            launch_application,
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
