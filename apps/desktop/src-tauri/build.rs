#[path = "src/voice/build.rs"]
mod voice_build;
fn main() {
    for path in [
        "../pi",
        "../pi/catalog.json",
        "../pi/decisions.mjs",
        "../pi/functions.json",
        "../pi/functions.mjs",
        "../pi/loop.mjs",
        "../pi/tools.json",
        "../pi/worker.mjs",
        "../../../package-lock.json",
        "../../../scripts/build-pi.mjs",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    let pi = std::process::Command::new("node")
        .arg("../../../scripts/build-pi.mjs")
        .status()
        .expect("Install Node.js to bundle Pi Agent Core");
    assert!(
        pi.success(),
        "Pi build failed. Install dependencies with npm ci --ignore-scripts."
    );
    voice_build::compile();
    let commands = tauri_build::AppManifest::new().commands(&[
        "apply_proposal",
        "arm_step",
        "review_answer_draft",
        "prepare_document_copy",
        "save_document_copy",
        "cancel_step",
        "capture_selected_window",
        "complete_smoke",
        "configure",
        "dispatch_step",
        "emergency_stop",
        "expand_launcher",
        "shell_ready",
        "shell_action",
        "is_smoke",
        "list_desktop_windows",
        "live_status",
        "next_step",
        "observe_step",
        "overlay_ready",
        "propose",
        "reconcile_ack",
        "select_window",
        "monitor_reply",
        "planner_profile",
        "install_voice",
        "organize_file",
        "private_handoff",
        "preview_source",
        "review_destination",
        "resolve_choice",
        "session_status",
        "pi_exchange",
        "preview_text",
        "follow_guide",
        "set_ink_color",
        "show_practice",
        "start_assist",
        "start_live",
        "stop_live",
        "try_sample",
        "request_assist_permission",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(commands))
        .expect("desktop ACL");
}
