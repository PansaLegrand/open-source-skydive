//! Trusted desktop session owner.
//!
//! Unites `skydive_controller::Controller`, scoped window observation, live
//! click-through overlay tracking, global double-Escape interruption, and
//! genuinely abortable async planner requests.
pub(crate) mod assist;
pub(crate) mod choices;
mod consent;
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

#[derive(Clone)]
struct TrackedRegion;

mod owners;
mod vision;
pub struct Session {
    pub(crate) target: owners::TargetState,
    pub(crate) execution: owners::TurnExecution,
    pub(crate) voice: owners::VoiceDuplexState,
    pub(crate) reviews: owners::ReviewLedger,

    private: bool,
    controller: Controller,
    settings: Arc<Settings>,
    local: Option<local::Worker>,
    pub(crate) live_config: live::Config,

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
        Self {
            target: Default::default(),
            execution: owners::TurnExecution {
                revision: 1,
                ..Default::default()
            },
            voice: Default::default(),
            reviews: Default::default(),
            private: false,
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
            starting_voice: self
                .voice
                .handsfree
                .as_ref()
                .is_some_and(|v| !v.listening()),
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
        Plan::MoveFiles { .. } => "Proposed a reviewed local file move".into(),
        Plan::ReadWindow { .. } => "Proposed reading the selected window".into(),
        Plan::EditDraft { .. } => "Proposed an unsaved text edit".into(),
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
        Plan::MoveFiles { .. }
        | Plan::ReadWindow { .. }
        | Plan::EditDraft { .. }
        | Plan::OpenApp { .. }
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
        if s.execution.issuing || s.voice.live.is_some() || s.execution.assist.is_some() {
            return Err("Finish the active operation first.");
        }
        s.stop_all();
        s.reviews.undo = None;
        s.target.attached_draft = None;
        s.target.selected_window = None;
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

pub(crate) mod proposal;

impl Session {
    fn arm_launch(&mut self, id: u64, name: String) -> Answer<()> {
        let view = View {
            window: 0,
            revision: self.execution.revision,
            target: hash_str(&name),
        };
        let ticket = self
            .controller
            .arm_action(id, Mode::Act, view, 1, launcher::Launch(name))
            .ok_or("Controller busy. Reconcile before launching.")?;
        self.reviews.pending_action =
            Some((id, ticket, view, Instant::now() + Duration::from_secs(30)));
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
) -> Answer<String> {
    check_main(&window)?;
    if smoke_requested() {
        return Err("Effects are disabled during smoke tests.");
    }
    if lock_session(&state).reviews.blank.is_some() {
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
            if s.execution.issuing || !s.current(id){return Err("Launch cancelled or superseded.")}
            let Some((issued,ticket,view,expires))=s.reviews.pending_action.take() else{return Err("Proposal expired.")};
            if issued!=id || Instant::now()>=expires{s.controller.cancel_through(id);return Err("Proposal expired. Ask again.");}
            let current=View{revision:s.execution.revision,..view};
            let permit=s.controller.authorize(ticket,current).map_err(|d|d.as_str())?;
            s.execution.issuing=true;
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
        s.execution.revision+=1;
        let after=View{revision:s.execution.revision,..view};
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
        let live = s.voice.live.is_some();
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
        if expected.is_some_and(|id| id != s.execution.active_id) {
            return Err("Request changed. Try again.");
        }
        (s.execution.active_id, s.voice.handsfree.is_some())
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
    lock_session(rt).execution.active_id
}

pub(crate) fn panel_status(rt: &Runtime) -> (u8, &'static str, &'static str) {
    let mut s = lock_session(rt);
    let copy_waiting = s.copy_waiting();
    if let Some(live) = s.voice.live.as_ref() {
        return if live.capturing() {
            (2, "Sharing", "Gemini · mic + window")
        } else {
            (1, "Connecting", "Gemini Live")
        };
    }
    if let Some(h) = s.voice.handsfree.as_ref() {
        if !h.listening() {
            return (1, "Starting microphone", "On device");
        }
        let detail = if h.transcribing() {
            "Transcribing locally"
        } else if let Some(card) = s.visible_voice() {
            card.hint()
        } else if s.reviews.pending_action.is_some() {
            "On device · Review"
        } else if s.execution.assist.is_some() || s.execution.issuing {
            "On device · Working"
        } else {
            "On device"
        };
        return (2, "Listening", detail);
    }
    if s.private {
        return (1, "Private", "Sharing paused");
    }
    if s.voice.playback.is_some() {
        return (2, "Speaking", "Local mic on");
    }
    if s.execution.issuing {
        return (1, "Checking", "Local action");
    }
    if s.execution.assist.is_some() {
        return (1, "Assisting", "Selected window");
    }
    if s.execution.in_flight.is_some() {
        return (1, "Thinking", "Planner request");
    }
    if s.reviews.blank.is_some()
        || copy_waiting
        || s.reviews.pending_action.is_some()
        || s.reviews.control_review.is_some()
        || s.target.suggestion.is_some()
        || s.reviews.pending_tool.is_some()
        || s.continuation_window().is_some()
    {
        return (3, "Review request", "Click to review");
    }
    if s.controller_status().1.is_some() {
        return (3, "Check outcome", "Click to inspect");
    }
    if !s.target.active_marks.is_empty() {
        return (1, "Guiding", "Selected window");
    }
    if let Some((when, ok)) = s.execution.feedback {
        if when.elapsed() < Duration::from_secs(4) {
            return (4, if ok { "Done" } else { "Paused" }, "Click for details");
        }
    }
    (0, "", "")
}

fn snapshot_key(marks: &[OverlayMark]) -> Option<(u64, u64)> {
    marks.first().map(|m| (m.window_id, m.revision))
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
                    let live = s.voice.live.is_some();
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
                    .zip(s.target.last_observation.as_ref())
                    .filter(|_| !s.target.active_marks.is_empty())
                    .map(|(scope, obs)| {
                        (
                            scope,
                            s.execution.active_id,
                            obs.window.clone(),
                            s.target.active_marks.clone(),
                            s.target.guided.clone(),
                            s.target.region.clone(),
                            s.target.walk_root.clone(),
                        )
                    })
            };
            let Some((scope, id, expected, mut marks, guide, region, walk)) = data else {
                if shown.take().is_some() {
                    overlay::hide(&app)
                }
                continue;
            };
            let grouped = walk.is_some();
            let prior = snapshot_key(&marks);
            let probe = tauri::async_runtime::spawn_blocking(move || {
                if let Some(root) = walk {
                    let Some(current) = root.snapshot(id)? else {
                        return Ok(None);
                    };
                    let window = &current.window;
                    let ok = if let Some(region) = &region {
                        region.valid(window)
                    } else {
                        marks.iter_mut().all(|m| {
                            if m.window_id != window.id {
                                return false;
                            }
                            let mut hits = current
                                .elements
                                .iter()
                                .filter(|e| Some(&e.id) == m.element_id.as_ref());
                            let Some(target) = hits.next() else {
                                return false;
                            };
                            if hits.next().is_some() || !target.enabled {
                                return false;
                            }
                            m.bounds = target.bounds;
                            true
                        })
                    };
                    return Ok(Some((window.bounds, marks, ok)));
                }
                let win = Desktop.resolve_window(scope)?;
                if !win.is_focused {
                    return Ok(None);
                }
                focus::check_identity(&expected, &win)?;
                if let Some(region) = region {
                    let valid = region.valid(&win);
                    if Desktop.resolve_window(scope)? != win {
                        return Ok(None);
                    }
                    return Ok(Some((win.bounds, marks, valid)));
                }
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
                    s.reviews.undo = None;
                    s.target.attached_draft = None;
                    s.target.selected_window = None;
                    s.target.last_observation = None;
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
                if prior != snapshot_key(&s.target.active_marks)
                    || grouped != s.target.walk_root.is_some()
                {
                    continue;
                }
                if !ok && grouped && s.execution.in_flight.is_some() {
                    drop(s);
                    shown = None;
                    overlay::hide(&app);
                    continue;
                }
                if !ok {
                    s.reviews.control_review = None;
                    if let Some(row) = s.target.guided.as_mut() {
                        row.invalidate();
                    }
                    s.target.active_marks.clear();
                    drop(s);
                    shown = None;
                    overlay::hide(&app);
                    continue;
                }
                s.target.active_marks = marks.clone();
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
        let stopped = s.execution.active_id;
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
                s.execution.issuing = true;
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
        lock_session(&rt).execution.issuing = true;
        {
            let _guard = IssuingGuard {
                rt: Arc::clone(&rt),
            };
            assert!(lock_session(&rt).execution.issuing);
        }
        assert!(!lock_session(&rt).execution.issuing);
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
            s.execution.in_flight = Some((id, handle.abort_handle()));
            s.target.active_marks.push(OverlayMark {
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
            assert!(s.execution.in_flight.is_none());
            assert!(s.target.active_marks.is_empty());
            assert!(s.reviews.pending_action.is_none());
            let err = handle.await.unwrap_err();
            assert!(err.is_cancelled());
        });
    }
}
