//! Trusted desktop session owner.
//!
//! Unites `skydive_controller::Controller`, scoped window observation, live
//! click-through overlay tracking, global double-Escape interruption, and
//! genuinely abortable async planner requests.
pub(crate) mod app_notes;
pub(crate) mod assist;
pub(crate) mod choices;
#[cfg(all(test, debug_assertions))]
pub(crate) mod composition;
mod confirm;
mod consent;
pub(crate) mod continuation;
pub(crate) mod copies;
pub(crate) mod decide;
pub(crate) mod document;
pub(crate) mod excerpt;
pub(crate) mod focus;
pub(crate) mod goal;
pub(crate) mod handsfree;
#[cfg(any(test, debug_assertions))]
mod isolated;
mod local;
#[cfg(any(target_os = "macos", windows))]
pub(crate) mod organize;
pub(crate) mod pi;
pub(crate) mod playback;
pub(crate) mod privacy;
mod routine;
mod search;
pub(crate) mod setup;
pub(crate) mod sources;
#[cfg(all(test, debug_assertions))]
mod studio;
pub(crate) mod window_task;
pub(crate) mod workspace;
use crate::{
    agent::{self, Answer, Plan, Settings, Turn},
    launcher, listening, live,
    native::{
        self, CapabilityReport, Desktop, DisplaySurface, DoubleEscapeDetector, InputActuator,
        OverlayMark, Rect, Scope, SemanticSurface, StopReason, UserPriorityMonitor, WindowInfo,
        WindowObservation,
    },
    overlay, smoke_requested,
};
use serde::{Deserialize, Serialize};
use skydive_controller::{ActionPermit, Armed, Controller, ControllerState, Decision, Mode, View};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State, WebviewWindow};
use tokio::task::AbortHandle;

// Rolling window keeps the latest 20 messages (10 user/assistant exchanges)
// so long conversations stay within model context limits.
// TODO: Replace rolling window with structured LLM conversation compression.
const MAX_HISTORY_MESSAGES: usize = 20;
const DEFAULT_INK: &str = "#ffe05c";

fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

pub fn check_main(w: &WebviewWindow) -> Answer<()> {
    if w.label() != "main" || w.url().ok().as_ref().map(|u| u.path()) != Some("/launcher.html") {
        return Err("Use the desktop launcher window.");
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct ConfigureInput {
    #[serde(default)]
    pub protocol: Option<agent::Protocol>,
    pub base: String,
    pub model: String,
    pub key: String,
    #[serde(default)]
    pub clear_key: bool,
    #[serde(default)]
    pub disconnect: bool,
}

#[derive(Clone, Serialize)]
pub struct SessionStatus {
    pub private: bool,
    pub turn_id: u64,
    pub protocol: agent::Protocol,
    pub planner_connected: bool,
    pub has_key: bool,
    pub model: String,
    pub selected_window: Option<WindowInfo>,
    pub previous_window: Option<focus::WindowHint>,
    pub continuation_window: Option<WindowInfo>,
    pub next_step_ready: bool,
    pub element_count: usize,
    pub semantic_available: bool,
    pub active_mark_count: usize,
    pub controller_state: &'static str,
    pub pending_reconciliation_id: Option<u64>,
    pub assisting: bool,
    pub listening: bool,
    pub starting_voice: bool,
    pub stopping_voice: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_error: Option<&'static str>,
    pub voice_engine: Option<&'static str>,
    pub(crate) voice_activity: Option<handsfree::Activity>,
    pub speech_card: Option<handsfree::Card>,
    pub voice_window_grant: Option<u64>,
    pub speech_partial: Option<String>,
    pub background_mode: bool,
    pub app_notes: std::collections::BTreeMap<String, String>,
    pub capabilities: CapabilityReport,
}

#[derive(Clone, Serialize)]
pub struct ProposalReply {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_evidence: Option<agent::source::Evidence>,
    pub launch_review: bool,
    pub local_choices: bool,
    pub review: Option<consent::Card>,
    pub id: u64,
    pub plan: Plan,
    pub marks: Vec<OverlayMark>,
    pub overlay_shown: bool,
    pub can_follow: bool,
    pub excerpt_answer: bool,
    pub assist_hint: Option<assist::ReviewHint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_app: Option<String>,
    pub action_label: Option<String>,
    pub checks: Vec<String>,
    pub more_steps: bool,
    pub automatic: Option<routine::Automatic>,
}

#[derive(Clone, Serialize)]
struct StoppedEvent {
    reason: StopReason,
}

mod compression;
mod guide;
mod monitor;
mod panel;
pub(crate) use guide::summarize_plan;
use guide::{attach_row_labels, build_marks};
pub use monitor::spawn_native_loop;
pub(crate) use panel::{current_turn, mute_handsfree, panel_status, panel_stop, toggle_handsfree};

mod owners;
mod vision;
pub struct Session {
    pub(crate) target: owners::TargetState,
    pub(crate) execution: owners::TurnExecution,
    pub(crate) voice: owners::VoiceDuplexState,
    pub(crate) reviews: owners::ReviewLedger,

    private: bool,
    pub(crate) background_mode: bool,
    controller: Controller,
    settings: Arc<Settings>,
    local: Option<local::Worker>,
    pub(crate) live_config: live::Config,

    history: Vec<Turn>,
    history_turn: Option<u64>,
    ink_color: String,
    pub(crate) app_notes: app_notes::AppNotes,
}

pub type Runtime = Arc<Mutex<Session>>;

pub(crate) fn lock_session(rt: &Runtime) -> std::sync::MutexGuard<'_, Session> {
    rt.lock().unwrap_or_else(|e| e.into_inner())
}

/// Asynchronously pre-warm the Accessibility observation of an already-attached
/// `selected_window` on composer wake or speech decoding so Turn 1 planning
/// starts with 0 ms cold AX traversal wait. Never inspects unapproved windows.
pub(crate) fn warm_selected_window(rt: &Runtime) {
    if smoke_requested() {
        return;
    }
    let (scope, rev) = {
        let s = lock_session(rt);
        let Some(scope) = s.target.selected_window else {
            return;
        };
        if s.private
            || s.execution.issuing
            || s.execution.assist.is_some()
            || s.execution.in_flight.is_some()
            || s.target
                .warm_observation
                .as_ref()
                .is_some_and(|(at, sc, _)| {
                    *sc == scope && at.elapsed() < Duration::from_millis(600)
                })
        {
            return;
        }
        (scope, s.execution.revision)
    };
    let rt = Arc::clone(rt);
    let _ = std::thread::Builder::new()
        .name("warm-obs".into())
        .spawn(move || {
            if let Ok(obs) = Desktop.snapshot(scope, rev) {
                if obs.check_disclosure().is_ok() {
                    let mut s = lock_session(&rt);
                    if !s.private && s.target.selected_window == Some(scope) {
                        s.target.warm_observation = Some((Instant::now(), scope, obs));
                    }
                }
            }
        });
}

/// RAII guard guaranteeing `issuing` resets to `false` even if an async IPC
/// future is cancelled or panics before completion.
struct IssuingGuard {
    rt: Runtime,
}

impl Drop for IssuingGuard {
    fn drop(&mut self) {
        lock_session(&self.rt).execution.issuing = false;
    }
}

impl Session {
    pub fn new() -> Self {
        let config = if smoke_requested() {
            Settings::default()
        } else {
            Settings::from_env()
        };
        let background_mode = !smoke_requested()
            && std::env::var("SKY_BACKGROUND_MODE")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        Self {
            target: Default::default(),
            execution: owners::TurnExecution {
                revision: 1,
                ..Default::default()
            },
            voice: Default::default(),
            reviews: Default::default(),
            private: false,
            background_mode,
            controller: Controller::default(),
            settings: Arc::new(config),
            local: None,
            live_config: if smoke_requested() {
                live::Config::default()
            } else {
                live::Config::from_env()
            },

            history: Vec::new(),
            history_turn: None,
            ink_color: DEFAULT_INK.to_owned(),
            app_notes: Default::default(),
        }
    }

    fn alloc_id(&mut self) -> u64 {
        self.execution.next_id = self.execution.next_id.max(self.controller.last_id()) + 1;
        self.execution.next_id
    }

    fn retire_proposals(&mut self) {
        self.clear_suggestion();
        self.execution.abort();
        self.target.clear_guidance();
        self.voice.retire_reply();
        self.reviews.retire();
    }

    pub(crate) fn current(&self, id: u64) -> bool {
        !self.private
            && self.execution.active_id == id
            && self
                .voice
                .handsfree
                .as_ref()
                .is_none_or(handsfree::Run::current)
    }
    pub(crate) fn check_live_scope(&self) -> Answer<()> {
        self.target
            .last_observation
            .as_ref()
            .ok_or("Select a clean window.")?
            .check_disclosure()
    }
    pub(crate) fn scope(&self) -> Option<Scope> {
        self.target.selected_window
    }
    // Check the caller's snapshot and allocate the new turn under the same
    // lock. Stop or a window change can beat an async IPC request to the host.
    fn begin_assist_turn(&mut self, expected_turn: u64) -> Answer<u64> {
        if !self.current(expected_turn) {
            return Err("Assist request expired. Check the selected window and try again.");
        }
        let previous = self.target.guided.take();
        let id = self.begin_turn()?;
        self.target.guided = previous;
        Ok(id)
    }

    pub(crate) fn begin_turn(&mut self) -> Answer<u64> {
        if self.private {
            return Err("Resume from private mode before starting a new task.");
        }
        if self.execution.assist.is_some() {
            return Err("End Local Assist first.");
        }
        if self.voice.live.is_some() {
            return Err("End Live first.");
        }
        if self.execution.issuing {
            return Err("Wait for the current action to finish.");
        }
        if matches!(
            self.controller.state(),
            ControllerState::PendingReconciliation { .. }
        ) {
            return Err(
                "Previous action outcome is unknown. Reconcile before starting a new step.",
            );
        }
        self.retire_proposals();
        let id = self.alloc_id();
        self.controller.cancel_through(id.saturating_sub(1));
        self.execution.active_id = id;
        Ok(id)
    }

    // A completed guide is a constraint for the next request, never an
    // operation. Pending selections also hold a row but cannot pass this gate.
    fn completed_guide(&self, turn: u64) -> Option<assist::Reference> {
        if !self.current(turn)
            || self.history_turn != Some(turn)
            || self.scope().is_none()
            || self.reviews.pending_tool.is_some()
            || self.reviews.pending_action.is_some()
            || self.execution.in_flight.is_some()
            || self.voice.handsfree.is_some()
            || self.execution.assist.is_some()
            || self.execution.issuing
            || self.target.capture.is_some()
            || self.voice.live.is_some()
        {
            return None;
        }
        self.target.guided.clone()
    }

    fn interrupt_for_edit(&mut self, editing_turn: Option<u64>) {
        let guide = editing_turn.and_then(|turn| self.completed_guide(turn));
        let candidate = guide.as_ref().and_then(|_| self.take_guide_return());
        self.stop_all();
        self.target.guided = guide;
        self.target.candidate = candidate;
    }

    fn stop_all(&mut self) {
        crate::voice::native_tts_stop();
        self.retire_proposals();
        self.voice = Default::default();
        self.target.capture = None;
        self.execution.assist.take();
        let id = self.alloc_id();
        self.controller.cancel_through(id);
        self.execution.active_id = id;
    }

    fn push_history(&mut self, user_task: &str, assistant_summary: String) {
        self.history_turn = Some(self.execution.active_id);
        self.history.push(Turn {
            role: "user".into(),
            content: user_task.chars().take(500).collect(),
        });
        self.history.push(Turn {
            role: "assistant".into(),
            content: assistant_summary.chars().take(500).collect(),
        });
        compression::compact_turns(&mut self.history, MAX_HISTORY_MESSAGES);
    }

    fn record_tool_result(&mut self, turn: u64, result: &Answer<String>) {
        if self.history_turn != Some(turn) {
            return;
        }
        self.history_turn = None;
        if let Some(last) = self.history.last_mut().filter(|t| t.role == "assistant") {
            let message = match result {
                Ok(v) => v.as_str(),
                Err(e) => e,
            };
            last.content = format!(
                "{} · Native result: {}",
                last.content,
                message.chars().take(250).collect::<String>()
            );
        }
    }

    fn reconcile(&mut self, id: u64) -> Answer<()> {
        if self.execution.issuing {
            return Err("Wait for the current action to finish before reconciling.");
        }
        if !self.controller.acknowledge_reconciled(id) {
            return Err("No matching pending action to reconcile.");
        }
        self.reviews.pending_action = None;
        self.reviews.blank = None;
        Ok(())
    }

    fn controller_status(&self) -> (&'static str, Option<u64>) {
        // Authorization reserves a receipt before native dispatch. Only an
        // unresolved outcome after the worker exits may be acknowledged.
        if self.execution.issuing {
            return ("issuing", None);
        }
        match self.controller.state() {
            ControllerState::Idle => ("idle", None),
            ControllerState::Armed { .. } => ("armed", None),
            ControllerState::PendingReconciliation { id, .. } => {
                ("pending_reconciliation", Some(id))
            }
        }
    }

    fn status(&self) -> SessionStatus {
        let (controller_state, pending_reconciliation_id) = self.controller_status();
        SessionStatus {
            private: self.private,
            turn_id: self.execution.active_id,
            protocol: self.settings.protocol,
            assisting: self.execution.assist.is_some(),
            listening: self
                .voice
                .handsfree
                .as_ref()
                .is_some_and(handsfree::Run::listening),
            voice_engine: crate::voice::LocalSpeech::engine(),
            voice_activity: self.voice_activity(),
            starting_voice: self
                .voice
                .handsfree
                .as_ref()
                .is_some_and(|v| !v.listening() && !v.stopping()),
            stopping_voice: self
                .voice
                .handsfree
                .as_ref()
                .is_some_and(handsfree::Run::stopping),
            voice_error: self.voice_failure(),
            speech_card: self.visible_voice().cloned(),
            voice_window_grant: self.voice_grant(),
            speech_partial: self
                .voice
                .handsfree
                .as_ref()
                .and_then(|h| h.partial(self.execution.active_id))
                .map(|(_, s)| s.to_owned()),
            planner_connected: self.settings.ready(),
            has_key: !self.settings.key.is_empty(),
            model: if self.settings.ready() {
                self.settings.model.clone()
            } else {
                String::new()
            },
            continuation_window: self.continuation_window().cloned(),
            next_step_ready: self.next_ready(),
            previous_window: self.window_hint(),
            selected_window: self
                .target
                .last_observation
                .as_ref()
                .map(|o| o.window.clone()),
            element_count: self
                .target
                .last_observation
                .as_ref()
                .map(|o| o.elements.len())
                .unwrap_or(0),
            semantic_available: self
                .target
                .last_observation
                .as_ref()
                .is_some_and(|o| o.semantic_available),
            active_mark_count: self.target.active_marks.len(),
            background_mode: self.background_mode,
            app_notes: self.app_notes.snapshot(),
            controller_state,
            pending_reconciliation_id,
            capabilities: native::capabilities(),
        }
    }
}

pub fn build_runtime() -> Runtime {
    Arc::new(Mutex::new(Session::new()))
}

#[tauri::command]
pub fn session_status(window: WebviewWindow, state: State<'_, Runtime>) -> Answer<SessionStatus> {
    check_main(&window)?;
    Ok(lock_session(&state).status())
}

#[tauri::command]
pub async fn list_desktop_windows(window: WebviewWindow) -> Answer<Vec<WindowInfo>> {
    check_main(&window)?;
    if smoke_requested() {
        return Ok(Vec::new());
    }
    tauri::async_runtime::spawn_blocking(native::list_windows)
        .await
        .map_err(|_| "Could not enumerate desktop windows.")
}

#[tauri::command]
pub async fn select_window(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    window_id: Option<u64>,
    window_pid: Option<u32>,
    previous_token: Option<u64>,
    expected_turn: Option<u64>,
) -> Answer<SessionStatus> {
    check_main(&window)?;
    if let Some(token) = previous_token {
        if window_id.is_some() || window_pid.is_some() || smoke_requested() {
            return Err("Choose one window.");
        }
        return focus::select_previous(
            window,
            &state,
            expected_turn.ok_or("Missing window selection.")?,
            token,
        )
        .await;
    }
    overlay::hide(&app);
    let (id, rev) = {
        let mut s = lock_session(&state);
        if s.execution.issuing || s.voice.live.is_some() || s.execution.assist.is_some() {
            return Err("Finish the active operation first.");
        }
        s.stop_all();
        s.reviews.undo = None;
        s.target.attached_draft = None;
        s.target.selected_window = None;
        s.target.session_owned_window = false;
        s.target.last_observation = None;
        s.target.last_window_bounds = None;
        s.history.clear();
        s.execution.revision += 1;
        if window_id.is_none() {
            return Ok(s.status());
        }
        (s.execution.active_id, s.execution.revision)
    };
    let target = Scope {
        id: window_id.ok_or("Select a window.")?,
        pid: window_pid.ok_or("Select a valid window.")?,
    };
    let obs = tauri::async_runtime::spawn_blocking(move || Desktop.snapshot(target, rev))
        .await
        .map_err(|_| "Window inspection interrupted.")??;
    let mut s = lock_session(&state);
    if !s.current(id) {
        return Err("Window selection superseded.");
    }
    s.target.selected_window = Some(target);
    s.target.session_owned_window = true;
    s.target.last_window_bounds = Some(obs.window.bounds);
    s.target.last_observation = Some(obs);
    Ok(s.status())
}

#[tauri::command]
pub async fn capture_selected_window(
    window: WebviewWindow,
    state: State<'_, Runtime>,
) -> Answer<String> {
    check_main(&window)?;
    let (target, id) = {
        let mut s = lock_session(&state);
        let w = s
            .target
            .last_observation
            .clone()
            .ok_or("Choose a window first.")?;
        let id = s.begin_turn()?;
        s.target.capture = None;
        (w, id)
    };
    let capture = vision::Capture::take(&state, id, target).await?;
    let mut s = lock_session(&state);
    if !s.current(id) || s.scope() != Some(capture.scope) {
        return Err("Capture superseded.");
    }
    let jpeg = capture.data.clone();
    s.target.capture = Some(Arc::new(capture));
    Ok(jpeg)
}

#[tauri::command]
pub fn configure(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    config: ConfigureInput,
) -> Answer<SessionStatus> {
    check_main(&window)?;
    overlay::hide(&app);
    let mut s = lock_session(&state);
    let next = if config.disconnect {
        Settings::default()
    } else {
        let prev = &s.settings;
        let base_input = config.base.trim();
        let next_base = if base_input.is_empty() {
            prev.base.clone()
        } else {
            base_input.to_owned()
        };
        let model_input = config.model.trim();
        let next_model = if model_input.is_empty() {
            prev.model.clone()
        } else {
            model_input.to_owned()
        };
        // Never carry a stored key across a changed API origin.
        let origin_preserved = !next_base.is_empty()
            && !prev.base.is_empty()
            && agent::same_origin(&prev.base, &next_base);
        let key_input = config.key.trim();
        let next_key = if config.clear_key {
            String::new()
        } else if !key_input.is_empty() {
            key_input.to_owned()
        } else if origin_preserved {
            prev.key.clone()
        } else {
            String::new()
        };
        let candidate = Settings {
            protocol: config.protocol.unwrap_or(prev.protocol),
            base: next_base,
            model: next_model,
            key: next_key,
        };
        if !candidate.ready() {
            return Err("Enter a trusted HTTPS (or loopback HTTP) API root and a model ID.");
        }
        candidate
    };
    s.begin_turn()?;
    s.target.capture = None;
    s.local = None;
    s.settings = Arc::new(next);
    s.history.clear();
    Ok(s.status())
}

#[tauri::command]
pub fn set_ink_color(
    window: WebviewWindow,
    state: State<'_, Runtime>,
    color: String,
) -> Answer<()> {
    check_main(&window)?;
    if !matches!(color.as_str(), "#ffe05c" | "#80edc9" | "#ffaccc") {
        return Err("Unsupported ink color.");
    }
    lock_session(&state).ink_color = color;
    Ok(())
}

#[tauri::command]
pub fn emergency_stop(
    editing_turn: Option<u64>,
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
) -> Answer<SessionStatus> {
    check_main(&window)?;
    let status = {
        let mut s = lock_session(&state);
        s.interrupt_for_edit(editing_turn);
        s.status()
    };
    overlay::hide(&app);
    Ok(status)
}

#[tauri::command]
pub fn reconcile_ack(
    window: WebviewWindow,
    state: State<'_, Runtime>,
    id: u64,
) -> Answer<SessionStatus> {
    check_main(&window)?;
    let mut s = lock_session(&state);
    s.reconcile(id)?;
    Ok(s.status())
}

/// Independent consent to disclose semantic context. The renderer can only
/// echo a selection already held by the host, never introduce a target.
struct VoiceScope {
    id: u64,
    window: SpeechWindow,
    planner: std::sync::Weak<Settings>,
}

impl Session {
    fn voice_grant(&self) -> Option<u64> {
        let grant = self.voice.voice_scope.as_ref()?;
        let w = grant
            .window
            .check(self.target.last_observation.as_ref())
            .ok()?;
        (self.scope() == Some(w)
            && grant.planner.ptr_eq(&Arc::downgrade(&self.settings))
            && self.target.capture.is_none()
            && self.voice.live.is_none())
        .then_some(grant.id)
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SpeechSharing {
    Begin {},
    Continue { id: u64 },
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct SpeechWindow {
    id: u64,
    pid: u32,
    app_name: String,
    title: String,
}

impl SpeechWindow {
    fn check(&self, obs: Option<&WindowObservation>) -> Answer<Scope> {
        let stale = "The selected window changed. No guidance can be attached to it.";
        let w = &obs.ok_or(stale)?.window;
        if self.title.trim().is_empty()
            || self.app_name.trim().is_empty()
            || w.id != self.id
            || w.pid != self.pid
            || w.title != self.title
            || w.app_name != self.app_name
        {
            return Err(stale);
        }
        Ok(Scope::from(w))
    }
}

fn voice_response_allowed(plan: &Plan, approved: Option<&SpeechWindow>) -> bool {
    matches!(plan, Plan::Answer { .. })
        || (approved.is_some() && matches!(plan, Plan::GuideElement { .. }))
}

pub(crate) mod proposal;

mod launch;
use launch::execute_launch;

#[tauri::command]
pub async fn request_assist_permission(window: WebviewWindow, permission: String) -> Answer<()> {
    check_main(&window)?;
    if smoke_requested() {
        return Err("No permission requests during a smoke test.");
    }
    #[cfg(target_os = "macos")]
    {
        let accessibility = match permission.as_str() {
            "pages"=>return tauri::async_runtime::spawn_blocking(native::request_pages_access).await
                .ok().filter(|v|*v).map(|_|()).ok_or("Use a bundled app with Pages running. Check Automation access in System Settings."),
            "screen" => {
                native::open_privacy_pane(2);
                return Ok(());
            }
            "accessibility" => true,
            "input" => false,
            _ => return Err("Unknown permission."),
        };
        native::request_assist_permission(accessibility);
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = permission;
        Err("This setup is only available on macOS.")
    }
}

fn sample_ready(caps: &CapabilityReport) -> bool {
    caps.platform == "macos" && caps.accessibility && caps.global_stop
}

/// Move only our launcher, and only when the sample has room beside it.
/// Keep the desktop arrangement unchanged for regular window selection.
fn place_beside_sample(window: &WebviewWindow, target: Rect) {
    let Ok(Some(monitor)) = window.primary_monitor() else {
        return;
    };
    let scale = monitor.scale_factor();
    let work = monitor.work_area();
    let origin = work.position.to_logical::<f64>(scale);
    let size = work.size.to_logical::<f64>(scale);
    let Ok(width) = window
        .outer_size()
        .map(|s| s.to_logical::<f64>(scale).width)
    else {
        return;
    };
    let x = target.x - width - 16.;
    if x < origin.x
        || target.x + target.width > origin.x + size.width
        || target.y < origin.y
        || target.y + target.height > origin.y + size.height
    {
        return;
    }
    let height = 680_f64.min(size.height);
    let y =
        (target.y + (target.height - height) / 2.).clamp(origin.y, origin.y + size.height - height);
    let _ = window.set_position(tauri::LogicalPosition::new(x, y));
}

/// Launch a single, pinned, synthetic target via the normal one-shot controller.
/// The webview supplies no path, process, app name or command.
#[tauri::command]
pub async fn try_sample(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    expected_turn: u64,
) -> Answer<SessionStatus> {
    check_main(&window)?;
    if smoke_requested() || !cfg!(target_os = "macos") {
        return Err("The sample needs both packaged Mac apps.");
    }
    if !sample_ready(&native::capabilities()) {
        return Err("Allow Accessibility, then check again for global Stop access.");
    }
    let (id, rev) = {
        let mut s = lock_session(&state);
        if !s.current(expected_turn)
            || s.target.capture.is_some()
            || s.target.selected_window.is_some()
        {
            return Err("Clear the current target and try again.");
        }
        let id = s.begin_turn()?;
        s.execution.revision += 1;
        s.arm_launch(id, launcher::REPORTS_REQUEST.to_string())?;
        (id, s.execution.revision)
    };
    execute_launch(&app, &state, id, None).await?;
    let rt = Arc::clone(&state);
    let obs = tauri::async_runtime::spawn_blocking(move || {
        let selected = Desktop
            .windows()
            .into_iter()
            .find(|w| w.is_focused && native::is_reports_window(w))
            .ok_or("Select Skydive Reports after bringing it to the front.")?;
        if !lock_session(&rt).current(id) {
            return Err("Sample cancelled.");
        }
        // AppKit animates a new window into place. Only retry observation
        // of that exact scope. Never relaunch, focus, or issue a control here.
        let scope = Scope::from(&selected);
        for _ in 0..8 {
            if !lock_session(&rt).current(id) {
                return Err("Sample cancelled.");
            }
            if let Ok(obs) = Desktop.snapshot(scope, rev) {
                if !native::is_reports_window(&obs.window) {
                    return Err("Sample window changed.");
                }
                if obs.semantic_available && !obs.elements.is_empty()
                    || !native::capabilities().accessibility
                {
                    return Ok(obs);
                }
            }
            std::thread::sleep(Duration::from_millis(65));
        }
        Err("The sample is still opening. Refresh the list and select Skydive Reports.")
    })
    .await
    .map_err(|_| "Could not verify the sample.")??;
    if lock_session(&state).current(id) {
        place_beside_sample(&window, obs.window.bounds);
    }
    let mut s = lock_session(&state);
    if !s.current(id) {
        return Err("Sample cancelled.");
    }
    s.history.clear();
    s.reviews.undo = None;
    s.target.attached_draft = None;
    s.target.selected_window = Some(Scope::from(&obs.window));
    s.target.last_window_bounds = Some(obs.window.bounds);
    s.target.last_observation = Some(obs);
    Ok(s.status())
}

#[tauri::command]
pub async fn apply_proposal(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    id: u64,
    reviewed_task: Option<String>,
) -> Answer<document::Applied> {
    check_main(&window)?;
    if smoke_requested() {
        return Err("Effects are disabled during smoke tests.");
    }
    if lock_session(&state).reviews.search.is_some() {
        return search::apply(app, Arc::clone(&state), id, reviewed_task)
            .await
            .map(document::Applied::Agent);
    }
    if lock_session(&state).reviews.workspace.is_some() {
        return workspace::apply(app, Arc::clone(&state), id, reviewed_task)
            .await
            .map(document::Applied::Agent);
    }
    if reviewed_task.is_none() && lock_session(&state).reviews.blank.is_some() {
        return document::create_blank(app, Arc::clone(&state), id).await;
    }
    execute_launch(&app, &state, id, reviewed_task).await
}

pub fn shutdown(rt: &Runtime) {
    let mut s = lock_session(rt);
    s.stop_all();
    s.local = None;
}

fn emit_stop(app: &AppHandle, reason: StopReason) {
    overlay::hide(app);
    let _ = app.emit_to("main", "session:stopped", StoppedEvent { reason });
}

#[cfg(test)]
mod tests;
