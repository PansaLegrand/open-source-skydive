#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Only the bundled practice editor can send these commands. No native input APIs.
use skydive_controller::{Controller, Decision, Mode, View};
use std::sync::Mutex;
use tauri::State;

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
        .invoke_handler(tauri::generate_handler![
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
