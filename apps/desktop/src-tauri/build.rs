#[path = "src/voice/build.rs"]
mod voice_build;
fn main() {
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
        "session_status",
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
