//! Trusted desktop session owner.
//!
//! Unites `skydive_controller::Controller`, scoped window observation, live
//! click-through overlay tracking, global double-Escape interruption, and
//! genuinely abortable async planner requests.
pub(crate) mod assist;
pub(crate) mod continuation;
pub(crate) mod copies;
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
pub(crate) mod setup;
pub(crate) mod sources;
pub(crate) mod window_task;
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

const MAX_HISTORY_TURNS: usize = 6;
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
    pub voice_engine: Option<&'static str>,
    pub speech_card: Option<handsfree::Card>,
    pub voice_window_grant: Option<u64>,
    pub speech_partial: Option<String>,
    pub capabilities: CapabilityReport,
}

#[derive(Clone, Serialize)]
pub struct ProposalReply {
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

#[derive(Clone)]
struct TrackedRegion;

pub struct Session {
    private: bool,
    controller: Controller,
    settings: Arc<Settings>,
    local: Option<local::Worker>,
    next_id: u64,
    active_id: u64,
    revision: u64,
    issuing: bool,
    selected_window: Option<Scope>,
    candidate: Option<focus::Candidate>,
    suggestion: Option<focus::Suggestion>,
    pub(crate) feedback: Option<(Instant, bool)>,
    capture: Option<(Scope, String, WindowObservation)>,
    pub(crate) live_config: live::Config,
    pub(crate) live: Option<listening::Running>,
    assist: Option<assist::Run>,
    pub(crate) handsfree: Option<handsfree::Run>,
    speech_card: Option<handsfree::Card>,
    voice_scope: Option<VoiceScope>,
    copy: Option<copies::Pending>,
    image_answer: Option<copies::ImageAnswer>,
    undo: Option<assist::Inverse>,
    guided: Option<assist::Reference>,
    control_review: Option<assist::ControlReview>,
    pending_tool: Option<assist::PendingTool>,
    last_observation: Option<WindowObservation>,
    last_window_bounds: Option<Rect>,
    active_marks: Vec<OverlayMark>,
    playback: Option<playback::Monitor>,
    reply_turn: Option<u64>,
    guide_request: Option<(String, Instant)>,
    excerpt: Option<excerpt::Preview>,

    launch_task: Option<continuation::LaunchTask>,
    window_task: Option<window_task::Progress>,
    pending_action: Option<(u64, Armed<launcher::Launch>, View, Instant)>,
    blank: Option<document::Job>,
    in_flight: Option<(u64, AbortHandle)>,
    pi: Option<pi::Waiting>,
    history: Vec<Turn>,
    history_turn: Option<u64>,
    ink_color: String,
}

pub type Runtime = Arc<Mutex<Session>>;

pub(crate) fn lock_session(rt: &Runtime) -> std::sync::MutexGuard<'_, Session> {
    rt.lock().unwrap_or_else(|e| e.into_inner())
}

/// RAII guard guaranteeing `issuing` resets to `false` even if an async IPC
/// future is cancelled or panics before completion.
struct IssuingGuard {
    rt: Runtime,
}

impl Drop for IssuingGuard {
    fn drop(&mut self) {
        lock_session(&self.rt).issuing = false;
    }
}

impl Session {
    pub fn new() -> Self {
        let config = if smoke_requested() {
            Settings::default()
        } else {
            Settings::from_env()
        };
        Self {
            private: false,
            controller: Controller::default(),
            settings: Arc::new(config),
            local: None,
            next_id: 0,
            active_id: 0,
            revision: 1,
            issuing: false,
            live_config: if smoke_requested() {
                live::Config::default()
            } else {
                live::Config::from_env()
            },
            live: None,
            assist: None,
            handsfree: None,
            speech_card: None,
            voice_scope: None,
            copy: None,
            image_answer: None,
            undo: None,
            guided: None,
            control_review: None,
            pending_tool: None,
            capture: None,
            selected_window: None,
            candidate: None,
            suggestion: None,
            feedback: None,
            last_observation: None,
            last_window_bounds: None,
            active_marks: Vec::new(),
            playback: None,
            reply_turn: None,
            guide_request: None,
            excerpt: None,

            launch_task: None,
            window_task: None,
            pending_action: None,
            blank: None,
            in_flight: None,
            pi: None,
            history: Vec::new(),
            history_turn: None,
            ink_color: DEFAULT_INK.to_owned(),
        }
    }

    fn alloc_id(&mut self) -> u64 {
        self.next_id = self.next_id.max(self.controller.last_id()) + 1;
        self.next_id
    }

    fn abort_in_flight(&mut self) {
        self.pi = None;
        if let Some((_, handle)) = self.in_flight.take() {
            handle.abort();
        }
    }

    pub(crate) fn current(&self, id: u64) -> bool {
        !self.private
            && self.active_id == id
            && self.handsfree.as_ref().is_none_or(handsfree::Run::current)
    }
    pub(crate) fn check_live_scope(&self) -> Answer<()> {
        self.last_observation
            .as_ref()
            .ok_or("Select a clean window.")?
            .check_disclosure()
    }
    pub(crate) fn scope(&self) -> Option<Scope> {
        self.selected_window
    }
    // Check the caller's snapshot and allocate the new turn under the same
    // lock. Stop or a window change can beat an async IPC request to the host.
    fn begin_assist_turn(&mut self, expected_turn: u64) -> Answer<u64> {
        if !self.current(expected_turn) {
            return Err("Assist request expired. Check the selected window and try again.");
        }
        let previous = self.guided.take();
        let id = self.begin_turn()?;
        self.guided = previous;
        Ok(id)
    }

    pub(crate) fn begin_turn(&mut self) -> Answer<u64> {
        if self.private {
            return Err("Resume from private mode before starting a new task.");
        }
        if self.assist.is_some() {
            return Err("End Local Assist first.");
        }
        if self.live.is_some() {
            return Err("End Live first.");
        }
        if self.issuing {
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
        self.clear_suggestion();
        self.launch_task = None;
        self.window_task = None;
        self.copy = None;
        self.image_answer = None;
        self.speech_card = None;
        self.feedback = None;
        self.guided = None;
        self.control_review = None;
        self.pending_tool = None;
        self.abort_in_flight();
        let id = self.alloc_id();
        self.controller.cancel_through(id.saturating_sub(1));
        self.active_id = id;
        self.pending_action = None;
        self.blank = None;
        self.active_marks.clear();
        self.guide_request = None;
        self.playback = None;
        self.reply_turn = None;
        self.excerpt = None;

        Ok(id)
    }

    // A completed guide is a constraint for the next request, never an
    // operation. Pending selections also hold a row but cannot pass this gate.
    fn completed_guide(&self, turn: u64) -> Option<assist::Reference> {
        if !self.current(turn)
            || self.history_turn != Some(turn)
            || self.scope().is_none()
            || self.pending_tool.is_some()
            || self.pending_action.is_some()
            || self.in_flight.is_some()
            || self.handsfree.is_some()
            || self.assist.is_some()
            || self.issuing
            || self.capture.is_some()
            || self.live.is_some()
        {
            return None;
        }
        self.guided.clone()
    }

    fn interrupt_for_edit(&mut self, editing_turn: Option<u64>) {
        let guide = editing_turn.and_then(|turn| self.completed_guide(turn));
        self.stop_all();
        self.guided = guide;
    }

    fn stop_all(&mut self) {
        self.voice_scope = None;
        self.launch_task = None;
        self.window_task = None;
        self.copy = None;
        self.image_answer = None;
        self.clear_suggestion();
        self.feedback = None;
        self.handsfree.take();
        self.speech_card = None;
        self.guided = None;
        self.control_review = None;
        self.pending_tool = None;
        self.capture = None;
        self.live.take();
        self.assist.take();
        self.abort_in_flight();
        let id = self.alloc_id();
        self.controller.cancel_through(id);
        self.active_id = id;
        self.pending_action = None;
        self.blank = None;
        self.active_marks.clear();
        self.guide_request = None;
        self.playback = None;
        self.reply_turn = None;
        self.excerpt = None;
    }

    fn push_history(&mut self, user_task: &str, assistant_summary: String) {
        self.history_turn = Some(self.active_id);
        self.history.push(Turn {
            role: "user".into(),
            content: user_task.chars().take(500).collect(),
        });
        self.history.push(Turn {
            role: "assistant".into(),
            content: assistant_summary.chars().take(500).collect(),
        });
        let max_msgs = MAX_HISTORY_TURNS * 2;
        if self.history.len() > max_msgs {
            let excess = self.history.len() - max_msgs;
            self.history.drain(0..excess);
        }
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
        if self.issuing {
            return Err("Wait for the current action to finish before reconciling.");
        }
        if !self.controller.acknowledge_reconciled(id) {
            return Err("No matching pending action to reconcile.");
        }
        self.pending_action = None;
        self.blank = None;
        Ok(())
    }

    fn controller_status(&self) -> (&'static str, Option<u64>) {
        // Authorization reserves a receipt before native dispatch. Only an
        // unresolved outcome after the worker exits may be acknowledged.
        if self.issuing {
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
            turn_id: self.active_id,
            protocol: self.settings.protocol,
            assisting: self.assist.is_some(),
            listening: self
                .handsfree
                .as_ref()
                .is_some_and(handsfree::Run::listening),
            voice_engine: crate::voice::LocalSpeech::engine(),
            starting_voice: self.handsfree.as_ref().is_some_and(|v| !v.listening()),
            speech_card: self.visible_voice().cloned(),
            voice_window_grant: self.voice_grant(),
            speech_partial: self
                .handsfree
                .as_ref()
                .and_then(|h| h.partial(self.active_id))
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
            selected_window: self.last_observation.as_ref().map(|o| o.window.clone()),
            element_count: self
                .last_observation
                .as_ref()
                .map(|o| o.elements.len())
                .unwrap_or(0),
            semantic_available: self
                .last_observation
                .as_ref()
                .is_some_and(|o| o.semantic_available),
            active_mark_count: self.active_marks.len(),
            controller_state,
            pending_reconciliation_id,
            capabilities: native::capabilities(),
        }
    }
}

pub fn build_runtime() -> Runtime {
    Arc::new(Mutex::new(Session::new()))
}

pub(crate) fn summarize_plan(plan: &Plan) -> String {
    match plan {
        Plan::GuideElement {
            element_id,
            label,
            instruction,
        } => format!("Guided element {element_id} ({label}): {instruction}"),
        Plan::GuideRegion {
            label, instruction, ..
        } => format!("Guided region ({label}): {instruction}"),
        Plan::Clarify {
            question,
            candidates,
        } => format!("Clarified ({}): {question}", candidates.join(", ")),
        Plan::OpenForTask { app } => format!("Proposed opening {app} as a first step"),
        Plan::FollowLink { .. } => "Proposed following a scoped link".into(),
        Plan::OpenApp { app } => format!("Proposed opening {app}"),
        Plan::CreateDocument { app, .. } => format!("Requested a new document in {app}"),
        Plan::InspectControl { .. } => "Inspecting selected control".into(),
        Plan::WindowStep { tool } | Plan::WindowAction { tool } => format!("Proposed {tool:?}"),
        Plan::WriteDocument { title, .. } => match title {
            Some(t) => format!("Prepared Word document “{t}.docx”"),
            None => "Prepared blank Word document".into(),
        },
        Plan::EditDocumentCopy { from, to, .. } => {
            format!("Prepared replacement “{from}” → “{to}”")
        }
        Plan::DraftMessage { .. } => "Prepared an unsent local message draft".into(),
        Plan::Answer { text } => text.clone(),
    }
}

fn build_marks(
    plan: &Plan,
    obs: Option<&WindowObservation>,
    revision: u64,
    ink_color: &str,
) -> (Vec<OverlayMark>, Option<TrackedRegion>) {
    let Some(obs) = obs else {
        return (Vec::new(), None);
    };
    let mut marks = Vec::new();
    let mut tracked_region = None;
    match plan {
        Plan::GuideElement {
            element_id,
            label,
            instruction,
        } => {
            if let Some(el) = obs.elements.iter().find(|e| e.id == *element_id) {
                marks.push(OverlayMark {
                    revision,
                    window_id: obs.window.id,
                    element_id: Some(el.id.clone()),
                    label: label.clone(),
                    instruction: instruction.clone(),
                    bounds: el.bounds,
                    color: ink_color.to_owned(),
                    badge: None,
                });
            }
        }
        Plan::Clarify {
            question,
            candidates,
        } => {
            for (idx, cid) in candidates.iter().enumerate() {
                if let Some(el) = obs.elements.iter().find(|e| e.id == *cid) {
                    marks.push(OverlayMark {
                        revision,
                        window_id: obs.window.id,
                        element_id: Some(el.id.clone()),
                        label: el.label.clone(),
                        instruction: if idx == 0 {
                            question.clone()
                        } else {
                            String::new()
                        },
                        bounds: el.bounds,
                        color: ink_color.to_owned(),
                        badge: Some((idx + 1) as u8),
                    });
                }
            }
        }
        Plan::GuideRegion {
            label,
            instruction,
            rect,
        } => {
            let bounds = Rect::from_normalized_in(obs.window.bounds, *rect);
            if bounds.is_valid() {
                marks.push(OverlayMark {
                    revision,
                    window_id: obs.window.id,
                    element_id: None,
                    label: label.clone(),
                    instruction: instruction.clone(),
                    bounds,
                    color: ink_color.to_owned(),
                    badge: None,
                });
                tracked_region = Some(TrackedRegion);
            }
        }
        Plan::OpenApp { .. }
        | Plan::FollowLink { .. }
        | Plan::OpenForTask { .. }
        | Plan::CreateDocument { .. }
        | Plan::InspectControl { .. }
        | Plan::WindowStep { .. }
        | Plan::WindowAction { .. }
        | Plan::DraftMessage { .. }
        | Plan::WriteDocument { .. }
        | Plan::EditDocumentCopy { .. }
        | Plan::Answer { .. } => {}
    }
    (marks, tracked_region)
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
        if s.issuing || s.live.is_some() || s.assist.is_some() {
            return Err("Finish the active operation first.");
        }
        s.stop_all();
        s.undo = None;
        s.selected_window = None;
        s.last_observation = None;
        s.last_window_bounds = None;
        s.history.clear();
        s.revision += 1;
        if window_id.is_none() {
            return Ok(s.status());
        }
        (s.active_id, s.revision)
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
    s.selected_window = Some(target);
    s.last_window_bounds = Some(obs.window.bounds);
    s.last_observation = Some(obs);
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
        let target = s.scope().ok_or("Choose a window first.")?;
        let id = s.begin_turn()?;
        s.capture = None;
        (target, id)
    };
    let (jpeg, observed) = tauri::async_runtime::spawn_blocking(move || {
        let before = Desktop.snapshot(target, id)?;
        before.check_disclosure()?;
        let frame = Desktop.capture_frame(target)?;
        let after = Desktop.snapshot(target, id)?;
        if before.window != after.window
            || before.elements != after.elements
            || before.semantic_available != after.semantic_available
        {
            return Err("The window changed during capture. Review a fresh frame.");
        }
        let marks = native::grounding::badges(&after);
        let jpeg = native::grounding::annotate(frame, &marks)
            .ok_or("Could not prepare a scoped capture.")?;
        Ok((native::encode_jpeg_data_url(&jpeg), after))
    })
    .await
    .map_err(|_| "Scoped capture interrupted.")??;
    let mut s = lock_session(&state);
    if !s.current(id) || s.scope() != Some(target) {
        return Err("Capture superseded.");
    }
    s.capture = Some((target, jpeg.clone(), observed));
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
    s.capture = None;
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
        let grant = self.voice_scope.as_ref()?;
        let w = grant.window.check(self.last_observation.as_ref()).ok()?;
        (self.scope() == Some(w)
            && grant.planner.ptr_eq(&Arc::downgrade(&self.settings))
            && self.capture.is_none()
            && self.live.is_none())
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

fn attach_row_labels(o: &mut WindowObservation, rows: &[(String, Rect)]) {
    for el in o.elements.iter_mut().filter(|e| e.role == "AXRow") {
        let mut matches = rows.iter().filter(|(_, bounds)| *bounds == el.bounds);
        if let Some((name, _)) = matches.next().filter(|(name, _)| {
            matches.next().is_none() && name.len() <= 192 && !name.chars().any(char::is_control)
        }) {
            el.label = name.clone();
        } else {
            el.enabled = false;
        }
    }
}

// Each argument is a separate, versioned Tauri IPC field.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn propose(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    task: String,
    expected_turn: u64,
    image: Option<String>,
    preview_id: Option<u64>,
    speech_turn: Option<u64>,
    speech_window: Option<SpeechWindow>,
    speech_previous: Option<u64>,
    speech_plan: Option<bool>,
    speech_sharing: Option<SpeechSharing>,
    continue_turn: Option<u64>,
    task_turn: Option<u64>,
    excerpt_turn: Option<u64>,
) -> Answer<ProposalReply> {
    check_main(&window)?;
    overlay::hide(&app);

    if task.trim().is_empty() || task.len() > 16384 {
        return Err("Enter a request up to 16 KB.");
    }
    let continuing = continue_turn.is_some();
    let advancing = task_turn.is_some();
    if advancing
        && (continuing
            || speech_turn.is_some()
            || speech_plan.is_some()
            || speech_window.is_some()
            || image.is_some())
    {
        return Err("This review cannot change the task scope.");
    }
    if continuing
        && (speech_turn.is_some()
            || speech_window.is_some()
            || speech_plan.is_some()
            || image.is_some())
    {
        return Err("Review this launch separately.");
    }
    let voice_only = speech_turn.is_some();
    let voice_task = speech_plan.unwrap_or(false);
    if speech_previous.is_some() && (!voice_task || speech_window.is_some() || smoke_requested()) {
        return Err("Review one spoken window task first.");
    }
    if speech_sharing.is_some() && (!voice_task || speech_window.is_none() || smoke_requested()) {
        return Err("Choose a spoken task in the selected window first.");
    }
    if voice_task && (!voice_only || image.is_some()) {
        return Err("Review the spoken task first.");
    }
    // Capture once, before desktop inspection or inference. The app-launch
    // continuation keeps the original day even across a midnight boundary.
    let mut request_date =
        if excerpt_turn.is_some() || continuing || (voice_only && !voice_task) || smoke_requested()
        {
            None
        } else {
            time::OffsetDateTime::now_local().ok().map(|d| d.date())
        };
    let scoped_task = voice_task && (speech_window.is_some() || speech_previous.is_some());
    let reading = excerpt_turn.is_some();
    if reading
        && (voice_only
            || advancing
            || continuing
            || image.is_some()
            || speech_window.is_some()
            || speech_plan.is_some())
    {
        return Err("Share this text separately.");
    }
    let contextual = (!voice_only || scoped_task) && !reading;
    let (
        id,
        cfg,
        history,
        selected_window,
        expected_window,
        guided,
        rev,
        progress,
        spoken_source,
        launch_worker,
        excerpt,
    ) = {
        let mut s = lock_session(&state);
        if !s.current(expected_turn) {
            return Err("This request was stopped or superseded. Nothing was sent.");
        }
        if let Some(SpeechSharing::Continue { id }) = &speech_sharing {
            if s.voice_grant() != Some(*id) {
                return Err("Voice window sharing ended. Review this request again.");
            }
        }
        if let Some(local) = s.local.as_mut() {
            if !local.alive() {
                return Err("The local planner exited. Restart it in Settings.");
            }
            if image.is_some() && !local.vision {
                return Err("This offline profile has no verified vision projector.");
            }
        }
        let excerpt = excerpt_turn
            .map(|turn| excerpt::take(&mut s, turn, &task))
            .transpose()?;
        let progress = task_turn.map(|turn| s.take_next(turn, &task)).transpose()?;
        if let Some(run) = &progress {
            request_date = run.date();
        }
        let (resumed, launch_worker) = if let Some(turn) = continue_turn {
            let (target, launch) = s.accept_continuation(turn, &task)?;
            request_date = launch.request_date;
            (Some(target), Some((launch.worker, turn)))
        } else {
            (None, None)
        };
        if let Some(grant) = &speech_window {
            if !voice_only || Some(grant.check(s.last_observation.as_ref())?) != s.scope() {
                return Err("Review the named window and question first.");
            }
        }
        // A hint is local to this reviewed final utterance. Echoing a token
        // cannot select a different window, bypass transcript review or add history.
        let spoken_source = speech_previous
            .map(|token| s.spoken_candidate(expected_turn, token))
            .transpose()?;
        if let Some(turn) = speech_turn {
            s.accept_spoken_question(turn, &task, image.is_some() || preview_id.is_some())?;
        } else if s.handsfree.is_some() {
            return Err("Mute local speech before sharing anything with a planner.");
        }
        if let (Some(target), Some(data)) = (s.scope(), image.as_ref()) {
            if !s
                .capture
                .as_ref()
                .is_some_and(|(scope, stored, _)| *scope == target && stored == data)
            {
                return Err(
                    "Image does not match this window. Capture again or clear the selection.",
                );
            }
        }
        let prior_candidate = if !continuing
            && (!voice_only || voice_task)
            && image.is_none()
            && s.in_flight.is_none()
        {
            s.candidate.take()
        } else {
            None
        };
        // Carry the verified reference through exactly one planning turn.
        // Selection still requires fresh identity and list checks at dispatch.
        let guided = if !continuing && image.is_none() && contextual && spoken_source.is_none() {
            s.guided.take()
        } else {
            None
        };
        let id = s.begin_turn()?;
        // Explicit, in-memory choice for this exact connection and window.
        // An ordinary later request never inherits additional disclosure.
        if let (Some(SpeechSharing::Begin {}), Some(target)) = (&speech_sharing, &speech_window) {
            s.voice_scope = Some(VoiceScope {
                id,
                window: target.clone(),
                planner: Arc::downgrade(&s.settings),
            });
        } else if speech_sharing.is_none() && !advancing {
            s.voice_scope = None;
        }
        // Keep this revocable on focus loss while inference is pending.
        s.candidate = prior_candidate;
        s.revision += 1;
        (
            id,
            s.settings.clone(),
            if advancing || continuing || !contextual || spoken_source.is_some() {
                Vec::new()
            } else {
                s.history.clone()
            },
            if let Some(w) = resumed.as_ref() {
                Some(Scope::from(w))
            } else if voice_only && speech_window.is_none() {
                None
            } else {
                s.selected_window
            },
            resumed
                .or_else(|| spoken_source.as_ref().map(|c| c.window().clone()))
                .or_else(|| s.last_observation.as_ref().map(|o| o.window.clone())),
            guided,
            s.revision,
            progress,
            spoken_source,
            launch_worker,
            excerpt,
        )
    };

    let result_rt = Arc::clone(&state);
    let event_app = app.clone();
    let input = task.clone();

    let has_image = image.is_some();
    let handle = {
        // Install cancellation authority before spawning any slow accessibility
        // work. The task checks the same generation before disclosing observations.
        let mut s = lock_session(&state);
        if !s.current(id) {
            return Err("Request superseded.");
        }
        let h = tokio::spawn(async move {
            let mut obs = if let Some(source) = spoken_source {
                Some(focus::inspect_previous(window, source, rev).await?)
            } else if let Some(scope) = selected_window {
                Some(
                    tauri::async_runtime::spawn_blocking(move || Desktop.snapshot(scope, rev))
                        .await
                        .map_err(|_| "Window inspection interrupted.")??,
                )
            } else {
                None
            };
            if let Some(current) = obs.as_ref() {
                current.check_disclosure()?;
                focus::check_identity(
                    expected_window
                        .as_ref()
                        .ok_or("Select a window before sharing.")?,
                    &current.window,
                )?;
            }
            if let Some(excerpt) = &excerpt {
                excerpt.check(obs.as_ref().map(|f| &f.window))?;
            }
            if let Some(frame) = obs.as_ref().filter(|_| has_image) {
                let s = lock_session(&result_rt);
                let (_, _, approved) = s.capture.as_ref().ok_or("Capture expired.")?;
                if approved.window.bounds != frame.window.bounds
                    || approved.window.title != frame.window.title
                    || approved.elements != frame.elements
                    || approved.semantic_available != frame.semantic_available
                {
                    return Err("The controls changed since capture. Review a new image.");
                }
            }
            if let Some(run) = &progress {
                let current = obs.as_ref().ok_or("No current target.")?;
                run.check_window(&current.window, &native::capabilities())?;
                run.check_takeover(native::physical_input_age_ms())?;
            }
            let mut rows = Vec::new();
            if let Some(o) = obs.as_mut().filter(|o| {
                contextual
                    && !continuing
                    && !has_image
                    && o.semantic_available
                    && o.elements.iter().any(|e| e.role == "AXRow")
            }) {
                let w = o.window.clone();
                rows = tauri::async_runtime::spawn_blocking(move || native::review_rows(&w))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default();
                attach_row_labels(o, &rows);
            }
            // Update the transient history sent to this model call. A slot
            // from the old AX tree may now refer to a different report.
            let mut history = history;
            let mut current_guide = None;
            if let Some(prior) = &guided {
                if let Some(frame) = &obs {
                    let (prior, frame, rows) = (prior.clone(), frame.clone(), rows.clone());
                    current_guide = tauri::async_runtime::spawn_blocking(move || {
                        prior.current_id(&frame, &rows, native::review_row)
                    })
                    .await
                    .ok()
                    .flatten();
                }
                if let Some(last) = history.last_mut().filter(|t| t.role == "assistant") {
                    last.content = prior.summary(current_guide.as_deref());
                }
            }
            let mut context = if reading
                || advancing
                || continuing
                || (voice_only && !voice_task)
                || smoke_requested()
            {
                agent::DesktopContext::default()
            } else {
                tauri::async_runtime::spawn_blocking(|| agent::DesktopContext {
                    platform: native::capabilities().platform,
                    catalog: launcher::catalog(),
                    ..Default::default()
                })
                .await
                .unwrap_or_default()
            };
            context.request_date = request_date;
            if !lock_session(&result_rt).current(id) {
                return Err("Request superseded.");
            }
            if let Some(token) = speech_previous {
                lock_session(&result_rt).check_spoken_target(id, token)?;
            }
            if let Some(grant) = &speech_window {
                grant.check(obs.as_ref())?;
            }
            #[cfg(debug_assertions)]
            if smoke_requested() {
                pi::compare_smoke(&result_rt, &event_app, id).await?;
            }
            let mut progress = progress;
            let mut paused = None;
            let mut evidence = agent::Evidence::default();
            let mut plan = if continuing {
                let frame = obs.as_mut().ok_or("The launched window is unavailable.")?;
                let (worker, receipt) = launch_worker.ok_or("The original Pi session expired.")?;
                pi::Bridge::new(&result_rt, &event_app, id)
                    .resume(worker, receipt)
                    .launched(frame)
                    .run(
                        &input,
                        false,
                        |query, menu, observed| {
                            let (cfg, context) = (&cfg, &context);
                            async move {
                                let current = observed.ok_or("Missing window observation.")?;
                                agent::plan_with_menu(
                                    cfg,
                                    &query,
                                    &[],
                                    context,
                                    Some(&current),
                                    None,
                                    menu,
                                    true,
                                    |_| {},
                                )
                                .await
                            }
                        },
                        pi::no_read,
                        |_| {},
                    )
                    .await?
                    .0
            } else {
                if !cfg.ready() && !smoke_requested() {
                    return Err(
                        "Connect a planner in Settings to guide windows or interpret tasks.",
                    );
                }
                let profile = match (
                    has_image,
                    reading || (voice_only && !voice_task),
                    speech_window.is_some(),
                ) {
                    (true, _, _) => agent::Profile::Vision,
                    (_, true, true) => agent::Profile::Guide,
                    (_, true, false) => agent::Profile::Text,
                    _ => agent::Profile::Task,
                };
                let prompt = progress
                    .as_ref()
                    .map_or_else(|| input.clone(), window_task::Task::prompt);
                let preview = |preview: &Plan| {
                    if let Some(correlation) = preview_id.filter(|_| !advancing) {
                        if lock_session(&result_rt).current(id)
                            && matches!(
                                preview,
                                Plan::GuideElement { .. }
                                    | Plan::GuideRegion { .. }
                                    | Plan::Answer { .. }
                                    | Plan::Clarify { .. }
                            )
                        {
                            let _=event_app.emit_to("main","session:preview",serde_json::json!({"id":correlation,"text":summarize_plan(preview)}));
                        }
                    }
                };
                let snapshot = obs.as_ref().filter(|_| !reading);
                let can_inspect = contextual
                    && !has_image
                    && snapshot.is_some_and(|o| {
                        o.semantic_available
                            && o.elements.iter().any(native::has_binary_control_shape)
                    });
                let inspect = |element_id: String| async move {
                    let frame = snapshot
                        .ok_or("Choose a window before inspecting a control.")?
                        .clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        agent::Inspection::read(&frame, &element_id, native::review_control)
                    })
                    .await
                    .map_err(|_| "Inspection interrupted.")?
                };
                let infer = |query: String, menu: agent::Menu, _| {
                    let query = match &excerpt {
                        Some(p) => p.prompt(&query),
                        None => query,
                    };
                    let (cfg, history, context, image, rt) =
                        (&cfg, &history, &context, image.as_deref(), &result_rt);
                    async move {
                        if smoke_requested() {
                            return agent::smoke_proposal(&query);
                        }
                        if let Some(token) = speech_previous {
                            lock_session(rt).check_spoken_target(id, token)?;
                        }
                        agent::plan_with_menu(
                            cfg, &query, history, context, snapshot, image, menu, true, preview,
                        )
                        .await
                    }
                };
                let mut bridge = pi::Bridge::new(&result_rt, &event_app, id)
                    .scoped(profile)
                    .with_steps(contextual && !has_image && snapshot.is_some());
                if let Some(receipt) = task_turn {
                    let waiting = progress
                        .as_mut()
                        .and_then(|task| task.paused.take())
                        .ok_or(
                            "The original Pi conversation is unavailable. No step was retried.",
                        )?;
                    bridge = bridge.resume(waiting, receipt);
                }
                let report = |checks: &[String]| {
                    if let Some(correlation) = preview_id.filter(|_| !advancing) {
                        let message = serde_json::json!({
                            "id": correlation,
                            "text": format!("Checked {}", checks.join(" · "))
                        });
                        let _ = event_app.emit_to("main", "session:preview", message);
                    }
                };
                let (result, checks, waiting) = bridge
                    .run(&prompt, can_inspect, infer, inspect, report)
                    .await?;
                paused = waiting;
                evidence = checks;
                result
            };
            if voice_only && !voice_task && !voice_response_allowed(&plan, speech_window.as_ref()) {
                return Err("The reply exceeded the approved guidance. No action was taken.");
            }
            if let Some(run) = &progress {
                run.allow(&plan)?;
                run.check_takeover(native::physical_input_age_ms())?;
            }
            let mut remaining = None;
            if let Plan::WindowStep { tool } = plan {
                if !contextual || continuing || has_image {
                    return Err("Choose a window for this task.");
                }
                let w = &obs.as_ref().ok_or("Select a window for this task.")?.window;
                let mut run = match progress {
                    Some(run) => run,
                    None => window_task::Task::new(&input, w, request_date)?,
                };
                run.paused = Some(paused.take().ok_or("Missing Pi follow-up.")?);
                remaining = Some(run);
                plan = Plan::WindowAction { tool };
            }
            if !smoke_requested() {
                match &mut plan {
                    Plan::OpenApp { app }
                    | Plan::OpenForTask { app }
                    | Plan::CreateDocument { app, .. } => {
                        let query = app.clone();
                        let resolved = tauri::async_runtime::spawn_blocking(move || {
                            launcher::resolve_installed(&query, false)
                        })
                        .await
                        .map_err(|_| "App lookup interrupted.")?;
                        match resolved {
                            Ok(canonical) => *app = canonical,
                            Err(_) => plan = Plan::Answer {
                                text: format!("I couldn’t find an installed app matching “{app}” on this device."),
                            },
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(grant), Plan::GuideElement { element_id, .. }) =
                (speech_window.as_ref().filter(|_| !voice_task), &plan)
            {
                let scope = grant.check(obs.as_ref())?;
                if !lock_session(&result_rt).current(id) {
                    return Err("Request superseded.");
                }
                let current =
                    tauri::async_runtime::spawn_blocking(move || Desktop.snapshot(scope, rev))
                        .await
                        .map_err(|_| "Window inspection interrupted.")??;
                grant.check(Some(&current))?;
                let unique = |observation: &WindowObservation| {
                    let mut hits = observation.elements.iter().filter(|e| e.id == *element_id);
                    let el = hits.next()?;
                    (hits.next().is_none()
                        && el.enabled
                        && el.bounds.intersects(observation.window.bounds))
                    .then(|| el.clone())
                };
                let prior = obs.as_ref().and_then(unique);
                if prior.is_none() || prior != unique(&current) {
                    return Err("That control moved or changed. Ask for a new guide.");
                }
            }
            let mut row = None;
            if let Some(o) = obs
                .as_ref()
                .filter(|_| !continuing && !has_image && contextual)
            {
                let target = match &plan {
                    Plan::WindowAction {
                        tool: agent::WindowTool::SelectRow { element_id },
                    }
                    | Plan::GuideElement { element_id, .. } => Some(element_id),
                    _ => None,
                };
                if let Some(id) =
                    target.filter(|id| o.elements.iter().any(|e| e.id == **id && e.role == "AXRow"))
                {
                    let reviewed_id = id.clone();
                    let copy = o.clone();
                    let proof = tauri::async_runtime::spawn_blocking(move || {
                        assist::Reference::capture(&copy, &reviewed_id, &rows, native::review_row)
                    })
                    .await
                    .map_err(|_| "Row inspection interrupted.")??;
                    if matches!(plan, Plan::WindowAction { .. })
                        && guided.as_ref().is_some_and(|prior| {
                            current_guide.as_deref() != Some(id.as_str())
                                || !proof.matches_prior(prior)
                        })
                    {
                        return Err(
                            "The guided item changed. Review a fresh guide before selecting.",
                        );
                    }
                    row = Some(proof);
                }
            }
            // Bind the completed proposal to a fresh native control and state.
            let checks = evidence.labels();
            let review = if !continuing
                && (!advancing || matches!(plan, Plan::WindowAction { .. }))
                && contextual
                && !has_image
                && cfg!(any(target_os = "macos", target_os = "windows"))
                && matches!(
                    plan,
                    Plan::GuideElement { .. }
                        | Plan::WindowAction {
                            tool: agent::WindowTool::Toggle { .. }
                                | agent::WindowTool::SelectTab { .. }
                        }
                )
                && lock_session(&result_rt).current(id)
            {
                let review_plan = plan.clone();
                let review_obs = obs.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let caps = native::capabilities();
                    if !caps.accessibility || !caps.global_stop {
                        return None;
                    }
                    assist::ControlReview::capture(
                        id,
                        &review_plan,
                        review_obs.as_ref(),
                        has_image,
                        native::review_control,
                    )?
                    .bind(evidence)
                })
                .await
                .ok()
                .flatten()
            } else {
                None
            };
            let blank = match &plan {
                Plan::CreateDocument { app, .. }
                    if cfg!(debug_assertions)
                        && !smoke_requested()
                        && !has_image
                        && !continuing
                        && !advancing
                        && contextual
                        && selected_window.is_none()
                        && std::env::var("SKY_B10_DISPOSABLE").as_deref() == Ok("1") =>
                {
                    let name = app.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        native::editor::Open::prepare(&name)
                    })
                    .await
                    .ok()
                    .flatten()
                }
                _ => None,
            };
            Ok((plan, obs, review, row, checks, remaining, paused, blank))
        });
        s.in_flight = Some((id, h.abort_handle()));
        h
    };
    let plan_result = handle
        .await
        .unwrap_or(Err("Stopped. In-flight planner cancelled."));
    let (plan, fresh_obs, review, row, checks, remaining, launch_waiter, blank) = match plan_result
    {
        Ok(p) => p,
        Err(e) => {
            let mut s = lock_session(&state);
            if s.in_flight.as_ref().is_some_and(|(fid, _)| *fid == id) {
                s.in_flight = None;
                s.pi = None;
                s.voice_scope = None;
                s.candidate = None;
                if e == native::privacy::PRIVATE {
                    s.enter_private();
                }
            }
            return Err(e);
        }
    };

    let more_steps = remaining.is_some();
    let (marks, assist_hint, target_app, action_label, automatic, can_follow) = {
        let mut s = lock_session(&state);
        if s.in_flight.as_ref().is_some_and(|(fid, _)| *fid == id) {
            s.in_flight = None;
        }
        if s.active_id != id || s.issuing {
            return Err("Stopped. Superseded proposal discarded.");
        }
        if let Some(token) = speech_previous {
            s.check_spoken_target(id, token)?;
        }
        if let Some(obs) = fresh_obs {
            if continuing || speech_previous.is_some() {
                s.selected_window = Some(Scope::from(&obs.window));
                s.history.clear();
                s.undo = None;
            }
            s.last_window_bounds = Some(obs.window.bounds);
            s.last_observation = Some(obs);
        }
        let (marks, tracked_region) =
            build_marks(&plan, s.last_observation.as_ref(), s.revision, &s.ink_color);

        if has_image || reading {
            s.remember_image_answer(id, &plan);
        }
        let saved_candidate = s.candidate.take();
        s.guided = row;
        let mut action_label = None;
        let mut target_app = None;
        match &plan {
            Plan::OpenForTask { app } => {
                let worker = launch_waiter.ok_or("Missing Pi launch follow-up.")?;
                s.arm_launch(id, app.clone())?;
                s.launch_task = Some(continuation::LaunchTask::new(
                    id,
                    &task,
                    request_date,
                    worker,
                ));
            }
            Plan::OpenApp { app } => s.arm_launch(id, app.clone())?,
            Plan::CreateDocument { app, body } => {
                if let Some(open) = blank {
                    s.blank = Some(document::Job {
                        turn: id,
                        open,
                        body: body.clone(),
                        until: Instant::now() + Duration::from_secs(30),
                    });
                    action_label = Some(format!("New unsaved document in {app}"));
                } else {
                    document::arm_offer(&mut s, id, app.clone())?
                }
            }
            Plan::WriteDocument { title, body } => s.arm_copy_for_turn(
                id,
                copies::Request::Create {
                    title: title.clone(),
                    body: body.clone(),
                },
            ),
            Plan::EditDocumentCopy { from, to, kind } => {
                let static_kind = match kind.as_deref() {
                    Some("docx") => Some("docx"),
                    Some("pptx") => Some("pptx"),
                    _ => None,
                };
                s.arm_copy_for_turn(
                    id,
                    copies::Request::Replace {
                        from: from.clone(),
                        to: to.clone(),
                        kind: static_kind,
                    },
                );
            }
            Plan::WindowAction { tool } => {
                let label = tool.describe(s.last_observation.as_ref())?;
                match tool {
                    agent::WindowTool::Toggle { .. } | agent::WindowTool::SelectTab { .. }
                        if review.is_none() =>
                    {
                        return Err(
                            "This control cannot be changed safely. Ask for a guide instead.",
                        )
                    }
                    agent::WindowTool::SelectRow { .. } if s.guided.is_none() => {
                        return Err("This row cannot be verified.")
                    }
                    _ => {}
                }
                if let Some(cand) = saved_candidate {
                    target_app = s.suggest_with_candidate(cand, tool.clone());
                }
                action_label = Some(review.as_ref().map(|r| r.hint().effect).unwrap_or(label));
                if s.selected_window.is_some() || target_app.is_some() {
                    s.window_task = remaining.map(|task| window_task::Progress::Pending {
                        turn: id,
                        task,
                        tool: tool.clone(),
                    });
                    s.pending_tool = Some(assist::PendingTool {
                        tool: tool.clone(),
                        expires: Instant::now() + Duration::from_secs(30),
                    });
                }
            }
            _ => {}
        }
        // Pixel estimates are drawn only on the exact frozen thumbnail.
        // Moving a window cannot prove that the content inside it has not changed.
        if tracked_region.is_none() {
            s.active_marks = marks.clone();
        }
        s.control_review = review
            .filter(|_| s.capture.is_none() && (marks.len() == 1 || s.pending_tool.is_some()));
        let assist_hint = s.control_review.as_ref().map(assist::ControlReview::hint);
        if contextual {
            let summary = match &plan {
                Plan::GuideElement { element_id, .. } => s
                    .last_observation
                    .as_ref()
                    .and_then(|o| o.elements.iter().find(|e| &e.id == element_id))
                    .map(|e| format!("Guided observed {:?} ({})", e.label, e.id))
                    .unwrap_or_else(|| summarize_plan(&plan)),
                _ => action_label
                    .as_ref()
                    .map(|label| format!("Proposed {label}"))
                    .unwrap_or_else(|| summarize_plan(&plan)),
            };
            s.push_history(&task, summary);
        }
        let automatic = s.automatic(
            id,
            &plan,
            has_image || continuing || (voice_only && !voice_task),
        );
        if matches!(
            plan,
            Plan::Answer { .. }
                | Plan::GuideElement { .. }
                | Plan::GuideRegion { .. }
                | Plan::Clarify { .. }
        ) {
            s.reply_turn = Some(id);
        }
        let can_follow = !smoke_requested()
            && !has_image
            && !advancing
            && !continuing
            && s.guided.is_none()
            && s.scope().is_some()
            && marks.len() == 1
            && matches!(plan, Plan::GuideElement { .. })
            && task.len() <= 2500;
        if can_follow {
            s.guide_request = Some((task.clone(), Instant::now() + Duration::from_secs(60)));
        }
        (
            marks,
            assist_hint,
            target_app,
            action_label,
            automatic,
            can_follow,
        )
    };
    let overlay_shown = !smoke_requested() && marks.iter().any(|m| m.element_id.is_some());
    Ok(ProposalReply {
        id,
        plan,
        marks,
        overlay_shown,
        excerpt_answer: reading,
        can_follow,
        assist_hint,
        target_app,
        action_label,
        checks,
        more_steps,
        automatic,
    })
}

impl Session {
    fn arm_launch(&mut self, id: u64, name: String) -> Answer<()> {
        let view = View {
            window: 0,
            revision: self.revision,
            target: hash_str(&name),
        };
        let ticket = self
            .controller
            .arm_action(id, Mode::Act, view, 1, launcher::Launch(name))
            .ok_or("Controller busy. Reconcile before launching.")?;
        self.pending_action = Some((id, ticket, view, Instant::now() + Duration::from_secs(30)));
        Ok(())
    }
}

struct Launcher<'a> {
    session: &'a Runtime,
    id: u64,
}
impl InputActuator for Launcher<'_> {
    type Op = launcher::Launch;
    type Receipt = Answer<launcher::Receipt>;
    fn execute(&mut self, permit: ActionPermit<launcher::Launch>) -> Self::Receipt {
        launcher::execute(permit, || lock_session(self.session).current(self.id))
    }
}

#[tauri::command]
pub fn request_assist_permission(window: WebviewWindow, permission: String) -> Answer<()> {
    check_main(&window)?;
    if smoke_requested() {
        return Err("No permission requests during a smoke test.");
    }
    #[cfg(target_os = "macos")]
    {
        let accessibility = match permission.as_str() {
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
        if !s.current(expected_turn) || s.capture.is_some() || s.selected_window.is_some() {
            return Err("Clear the current target and try again.");
        }
        let id = s.begin_turn()?;
        s.revision += 1;
        s.arm_launch(id, launcher::REPORTS_REQUEST.to_string())?;
        (id, s.revision)
    };
    execute_launch(&app, &state, id).await?;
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
    s.undo = None;
    s.selected_window = Some(Scope::from(&obs.window));
    s.last_window_bounds = Some(obs.window.bounds);
    s.last_observation = Some(obs);
    Ok(s.status())
}

#[tauri::command]
pub async fn apply_proposal(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    id: u64,
) -> Answer<String> {
    check_main(&window)?;
    if smoke_requested() {
        return Err("Effects are disabled during smoke tests.");
    }
    if lock_session(&state).blank.is_some() {
        return document::create_blank(Arc::clone(&state), id).await;
    }
    execute_launch(&app, &state, id).await
}

async fn execute_launch(app: &AppHandle, state: &Runtime, id: u64) -> Answer<String> {
    overlay::hide(app);
    let rt = Arc::clone(state);
    // The worker owns the guard and the receipt. Losing the IPC caller must not
    // lose reconciliation or release authority while the action is in progress.
    tauri::async_runtime::spawn_blocking(move||{
        let before=Desktop.windows();
        let (permit,view)={
            let mut s=lock_session(&rt);
            if s.issuing || !s.current(id){return Err("Launch cancelled or superseded.")}
            let Some((issued,ticket,view,expires))=s.pending_action.take() else{return Err("Proposal expired.")};
            if issued!=id || Instant::now()>=expires{s.controller.cancel_through(id);return Err("Proposal expired. Ask again.");}
            let current=View{revision:s.revision,..view};
            let permit=s.controller.authorize(ticket,current).map_err(|d|d.as_str())?;
            s.issuing=true;
            (permit,view)
        };
        let _guard=IssuingGuard{rt:rt.clone()};
        let name=permit.operation().0.clone();
        let requested=Launcher{session:&rt,id}.execute(permit);
        let (evidence,observed_target) = match &requested {
            Ok(receipt) => receipt.observe(&before, || lock_session(&rt).current(id)),
            // A locally rejected request was never accepted by the launcher.
            Err(_) => (Some(0),None),
        };
        let mut s=lock_session(&rt);
        s.revision+=1;
        let after=View{revision:s.revision,..view};
        let outcome=s.controller.observe(id,after,evidence);
        s.settle_launch_task(id,outcome,observed_target);
        let result=if let Err(reason)=requested {Err(reason)} else if outcome == Decision::Verified {
            Ok(format!("{} is open.", goal::display_name(&name)))
        } else {
            Err("I couldn’t verify the app window. Check whether it opened before continuing. I won’t launch it again.")
        };
        s.record_tool_result(id,&result);
        result
    }).await.map_err(|_|"Launch interrupted. Check its outcome before retrying.")?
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

pub(crate) fn panel_stop(app: &AppHandle, rt: &Runtime) {
    let live = {
        let mut s = lock_session(rt);
        let live = s.live.is_some();
        s.stop_all();
        live
    };
    emit_stop(app, StopReason::UserButton);
    if live {
        listening::notify(app, "closed", "Stopped locally.");
    }
}

pub(crate) fn mute_handsfree(app: &AppHandle, rt: &Runtime) {
    let turn = handsfree::mute(rt);
    let _ = app.emit_to(
        "main",
        "handsfree:update",
        serde_json::json!({"phase":"muted","turn":turn,"text":"Local voice muted."}),
    );
}

pub(crate) fn toggle_handsfree(app: &AppHandle, rt: &Runtime, expected: Option<u64>) -> Answer<()> {
    let (turn, active) = {
        let s = lock_session(rt);
        if expected.is_some_and(|id| id != s.active_id) {
            return Err("Request changed. Try again.");
        }
        (s.active_id, s.handsfree.is_some())
    };
    if active {
        mute_handsfree(app, rt);
        return Ok(());
    }
    if let Some(message) = crate::voice::LocalSpeech::unavailable() {
        return Err(message);
    }
    handsfree::start(app, rt, turn).map(|_| ())
}

pub(crate) fn current_turn(rt: &Runtime) -> u64 {
    lock_session(rt).active_id
}

pub(crate) fn panel_status(rt: &Runtime) -> (u8, &'static str, &'static str) {
    let mut s = lock_session(rt);
    let copy_waiting = s.copy_waiting();
    if let Some(live) = s.live.as_ref() {
        return if live.capturing() {
            (2, "Sharing", "Gemini · mic + window")
        } else {
            (1, "Connecting", "Gemini Live")
        };
    }
    if let Some(h) = s.handsfree.as_ref() {
        if !h.listening() {
            return (1, "Starting microphone", "On device");
        }
        let detail = if h.transcribing() {
            "Transcribing locally"
        } else if let Some(card) = s.visible_voice() {
            card.hint()
        } else if s.pending_action.is_some() {
            "On device · Review"
        } else if s.assist.is_some() || s.issuing {
            "On device · Working"
        } else {
            "On device"
        };
        return (2, "Listening", detail);
    }
    if s.private {
        return (1, "Private", "Sharing paused");
    }
    if s.playback.is_some() {
        return (2, "Speaking", "Local mic on");
    }
    if s.issuing {
        return (1, "Checking", "Local action");
    }
    if s.assist.is_some() {
        return (1, "Assisting", "Selected window");
    }
    if s.in_flight.is_some() {
        return (1, "Thinking", "Planner request");
    }
    if s.blank.is_some()
        || copy_waiting
        || s.pending_action.is_some()
        || s.control_review.is_some()
        || s.suggestion.is_some()
        || s.pending_tool.is_some()
        || s.continuation_window().is_some()
    {
        return (3, "Review request", "Click to review");
    }
    if s.controller_status().1.is_some() {
        return (3, "Check outcome", "Click to inspect");
    }
    if !s.active_marks.is_empty() {
        return (1, "Guiding", "Selected window");
    }
    if let Some((when, ok)) = s.feedback {
        if when.elapsed() < Duration::from_secs(4) {
            return (4, if ok { "Done" } else { "Paused" }, "Click for details");
        }
    }
    (0, "", "")
}

pub fn spawn_native_loop(app: AppHandle, rt: Runtime) {
    if smoke_requested() {
        return;
    }

    // Keep the priority path separate from accessibility calls and slow windows.
    let (sapp, srt) = (app.clone(), rt.clone());
    tauri::async_runtime::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_millis(12));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut esc = DoubleEscapeDetector::default();
        loop {
            timer.tick().await;
            if panel_status(&srt).0 == 0 {
                esc = DoubleEscapeDetector::default();
                continue;
            }
            if esc.update(Desktop.escape_down(), Instant::now()) {
                let live = {
                    let mut s = lock_session(&srt);
                    let live = s.live.is_some();
                    s.stop_all();
                    live
                };
                emit_stop(&sapp, StopReason::DoubleEscape);
                if live {
                    listening::notify(&sapp, "closed", "Stopped locally.")
                }
            }
        }
    });

    tauri::async_runtime::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_millis(60));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut shown: Option<(u64, Rect, Vec<OverlayMark>)> = None;
        loop {
            timer.tick().await;
            let data = {
                let s = lock_session(&rt);
                s.scope()
                    .zip(s.last_observation.as_ref())
                    .filter(|_| !s.active_marks.is_empty())
                    .map(|(scope, obs)| {
                        (
                            scope,
                            s.active_id,
                            obs.window.clone(),
                            s.active_marks.clone(),
                            s.guided.clone(),
                        )
                    })
            };
            let Some((scope, id, expected, mut marks, guide)) = data else {
                if shown.take().is_some() {
                    overlay::hide(&app)
                }
                continue;
            };
            let probe = tauri::async_runtime::spawn_blocking(move || {
                let win = Desktop.resolve_window(scope)?;
                if !win.is_focused {
                    return Ok(None);
                }
                focus::check_identity(&expected, &win)?;
                if let Some(reference) = guide {
                    let ok = match marks.as_mut_slice() {
                        [mark] => reference.track(&win, mark, native::tracked_row).is_ok(),
                        _ => false,
                    };
                    // An AX scan can outlive the foreground window it inspected.
                    let current = Desktop.resolve_window(scope)?;
                    focus::check_identity(&expected, &current)?;
                    if !current.is_focused || current.bounds != win.bounds {
                        return Ok(None);
                    }
                    return Ok(Some((win.bounds, marks, ok)));
                }
                let obs = Desktop.snapshot(scope, 0)?;
                if !obs.window.is_focused {
                    return Ok(None);
                }
                focus::check_identity(&expected, &obs.window)?;
                let ok = marks.iter_mut().all(|m| {
                    let Some(target) = m.element_id.as_ref() else {
                        return false;
                    };
                    let mut candidates = obs
                        .elements
                        .iter()
                        .filter(|el| el.id == *target && el.bounds.intersects(obs.window.bounds));
                    let Some(el) = candidates.next() else {
                        return false;
                    };
                    if candidates.next().is_some() {
                        return false;
                    }
                    m.bounds = el.bounds;
                    true
                });
                Ok::<_, &'static str>(Some((obs.window.bounds, marks, ok)))
            })
            .await;
            if !lock_session(&rt).current(id) {
                continue;
            }
            let (bounds, marks, ok) = match probe {
                Ok(Ok(Some(frame))) => frame,
                Ok(Ok(None)) => {
                    if shown.take().is_some() {
                        overlay::hide(&app)
                    }
                    continue;
                }
                _ => {
                    let mut s = lock_session(&rt);
                    if !s.current(id) {
                        continue;
                    }
                    s.stop_all();
                    s.undo = None;
                    s.selected_window = None;
                    s.last_observation = None;
                    s.history.clear();
                    drop(s);
                    shown = None;
                    emit_stop(&app, StopReason::WindowInvalidated);
                    continue;
                }
            };
            {
                let mut s = lock_session(&rt);
                if !s.current(id) || s.scope() != Some(scope) {
                    continue;
                }
                if !ok {
                    s.control_review = None;
                    if let Some(row) = s.guided.as_mut() {
                        row.invalidate();
                    }
                    s.active_marks.clear();
                    drop(s);
                    shown = None;
                    overlay::hide(&app);
                    continue;
                }
                s.active_marks = marks.clone();
            }
            let frame = (id, bounds, marks);
            if shown.as_ref() != Some(&frame) {
                if overlay::show(&app, frame.1, frame.2.clone()).is_ok()
                    && lock_session(&rt).current(id)
                {
                    shown = Some(frame);
                } else {
                    shown = None;
                    overlay::hide(&app);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_window_scope_is_explicit_and_cannot_authorize_an_action() {
        let w = assist::tests::target();
        let mut approval = SpeechWindow {
            id: w.id,
            pid: w.pid,
            title: w.title.clone(),
            app_name: w.app_name.clone(),
        };
        let obs = WindowObservation {
            window: w.clone(),
            revision: 1,
            captured_at_ms: 0,
            elements: vec![],
            semantic_available: true,
            cursor: None,
        };
        assert_eq!(approval.check(Some(&obs)), Ok(Scope::from(&w)));
        assert!(approval.check(None).is_err());
        let guide = Plan::GuideElement {
            element_id: "control".into(),
            instruction: "Here".into(),
            label: "Save".into(),
        };
        assert!(!voice_response_allowed(&guide, None));
        assert!(voice_response_allowed(&guide, Some(&approval)));
        for plan in [
            Plan::OpenApp {
                app: "Pages".into(),
            },
            Plan::CreateDocument {
                app: "Pages".into(),
                body: None,
            },
        ] {
            assert!(!voice_response_allowed(&plan, Some(&approval)));
        }
        approval.pid += 1;
        assert!(approval.check(Some(&obs)).is_err());
        approval.pid -= 1;
        approval.title.clear();
        assert!(approval.check(Some(&obs)).is_err());
        approval.title = "another".into();
        assert!(approval.check(Some(&obs)).is_err());
    }

    #[test]
    fn native_receipts_only_update_the_originating_turn_once() {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        s.push_history("open browser", "proposed launch".into());
        s.record_tool_result(id + 1, &Ok("wrong turn".into()));
        assert_eq!(s.history.last().unwrap().content, "proposed launch");
        s.record_tool_result(id, &Err("unverified"));
        s.record_tool_result(id, &Ok("late duplicate".into()));
        assert_eq!(
            s.history.last().unwrap().content,
            "proposed launch · Native result: unverified"
        );
    }
    #[test]
    fn assist_cannot_restart_from_an_ipc_request_superseded_by_stop_or_a_new_turn() {
        let mut s = Session::new();
        let previous = s.begin_turn().unwrap();
        s.stop_all();
        let stopped = s.active_id;
        assert!(s.begin_assist_turn(previous).is_err());
        assert!(s.current(stopped));
        let fresh = s.begin_assist_turn(stopped).unwrap();
        assert!(s.begin_assist_turn(stopped).is_err());
        assert!(s.current(fresh));
    }

    #[test]
    fn stop_cannot_discard_a_receipt_while_the_worker_is_observing() {
        for (evidence, decision) in [
            (Some(1), Decision::Verified),
            (Some(0), Decision::Mismatch),
            (None, Decision::Unknown),
        ] {
            let rt = build_runtime();
            let view = View {
                window: 8,
                target: 4,
                revision: 1,
            };
            let id = {
                let mut s = lock_session(&rt);
                let id = s.begin_turn().unwrap();
                assert!(s.controller.arm(id, Mode::Act, view, 1));
                assert_eq!(s.controller.dispatch(id, view), Decision::Permit);
                s.issuing = true;
                id
            };
            let guard = IssuingGuard {
                rt: Arc::clone(&rt),
            };
            {
                let mut s = lock_session(&rt);
                s.stop_all();
                assert_eq!(s.controller_status(), ("issuing", None));
                assert!(s.reconcile(id).is_err());
                assert!(s.begin_turn().is_err());
                let after = View {
                    revision: 2,
                    ..view
                };
                assert_eq!(s.controller.observe(id, after, evidence), decision);
                assert!(s.reconcile(id).is_err());
            }
            drop(guard);
            let mut s = lock_session(&rt);
            if decision == Decision::Unknown {
                assert_eq!(s.controller_status(), ("pending_reconciliation", Some(id)));
                assert!(s.begin_turn().is_err());
                assert!(s.reconcile(id).is_ok());
            }
            assert_eq!(s.controller_status(), ("idle", None));
            assert!(s.reconcile(id).is_err());
            assert!(s.begin_turn().is_ok());
        }
    }

    #[test]
    fn session_uses_controller_and_enforces_single_use_and_reconciliation() {
        let mut s = Session::new();
        let id1 = s.begin_turn().unwrap();
        let view = View {
            window: 0,
            revision: 1,
            target: hash_str("Notion"),
        };
        assert!(s.controller.arm(id1, Mode::Act, view, 1));
        assert_eq!(s.controller.dispatch(id1, view), Decision::Permit);
        // Simulate unknown outcome -> blocks new turns until human explicitly reconciles.
        assert_eq!(
            s.controller.observe(
                id1,
                View {
                    revision: 2,
                    ..view
                },
                None
            ),
            Decision::Unknown
        );
        assert!(s.begin_turn().is_err());
        assert!(s.controller.acknowledge_reconciled(id1));
        assert!(s.begin_turn().is_ok());
    }

    #[test]
    fn issuing_guard_clears_lock_on_drop() {
        let rt = build_runtime();
        lock_session(&rt).issuing = true;
        {
            let _guard = IssuingGuard {
                rt: Arc::clone(&rt),
            };
            assert!(lock_session(&rt).issuing);
        }
        assert!(!lock_session(&rt).issuing);
    }

    #[test]
    fn sample_requires_both_grants_but_no_screen_capture() {
        for accessibility in [true, false] {
            for global_stop in [true, false] {
                let mut caps = CapabilityReport {
                    platform: "macos",
                    window_listing: true,
                    accessibility,
                    screen_capture: false,
                    overlay: true,
                    global_stop,
                    input_post_allowed: false,
                };
                assert_eq!(sample_ready(&caps), accessibility && global_stop);
                caps.platform = "windows";
                assert!(!sample_ready(&caps));
            }
        }
    }

    #[test]
    fn stop_all_aborts_in_flight_task_and_clears_marks() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        rt.block_on(async {
            let mut s = Session::new();
            let id = s.begin_turn().unwrap();
            let handle = tokio::spawn(async {
                tokio::time::sleep(Duration::from_secs(60)).await;
            });
            s.in_flight = Some((id, handle.abort_handle()));
            s.active_marks.push(OverlayMark {
                revision: 1,
                window_id: 9,
                element_id: Some("ax:0.1".into()),
                label: "Format".into(),
                instruction: "Open Format".into(),
                bounds: Rect {
                    x: 10.0,
                    y: 10.0,
                    width: 80.0,
                    height: 30.0,
                },
                color: DEFAULT_INK.into(),
                badge: None,
            });
            s.stop_all();
            assert!(s.in_flight.is_none());
            assert!(s.active_marks.is_empty());
            assert!(s.pending_action.is_none());
            let err = handle.await.unwrap_err();
            assert!(err.is_cancelled());
        });
    }
}
