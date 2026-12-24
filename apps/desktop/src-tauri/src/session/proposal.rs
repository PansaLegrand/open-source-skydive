//! Validate the request and bind a single cancellable turn before doing any
//! observation or inference. Only a completed, still-current turn can publish.
use super::consent::Kind;
use super::*;

mod infer;
mod publish;
mod resize;

#[cfg(test)]
pub(in crate::session) use infer::top_layer_signature;
#[cfg(test)]
pub(super) use publish::tests::{publish_resize, publish_typed};

/// Native decisions shared by the worker and the session that receives it.
/// Neither Pi nor the provider can change the scope during inference.
#[derive(Clone, Copy)]
struct TurnScope {
    priority: Option<assist::Priority>,
    id: u64,
    request_date: Option<time::Date>,
    continuing: bool,
    advancing: bool,
    voice_only: bool,
    voice_task: bool,
    speech_previous: Option<u64>,
    labels_only: bool,
    attached: Option<native::editor::Draft>,
    resumed_guide: bool,
    kind: Option<Kind>,
    reading: bool,
    contextual: bool,
    has_image: bool,
}

impl TurnScope {
    // An initial typed or spoken task can create one new unsaved document.
    // Only literal, non-sensitive text from this request can be inserted.
    fn direct_document(self, plan: &Plan, task: &str) -> bool {
        (!self.voice_only || (self.voice_task && !self.contextual))
            && self.speech_previous.is_none()
            && self.kind.is_none()
            && !self.reading
            && !self.has_image
            && !self.advancing
            && !self.continuing
            && !self.resumed_guide
            && !native::privacy::sensitive(task)
            && matches!(plan, Plan::CreateDocument { app, body } if native::editor::Open::supports(app)
                && body.as_deref().is_none_or(|text| native::editor::valid_text(text) && !native::privacy::sensitive(text)))
    }
}

struct Inputs {
    resume_worker: Option<pi::Paused>,
    input: String,
    preview_id: Option<u64>,
    task_turn: Option<u64>,
    speech_window: Option<SpeechWindow>,
    image: Option<String>,
    cfg: Arc<Settings>,
    history: Vec<Turn>,
    selected_window: Option<Scope>,
    expected_window: Option<WindowInfo>,
    guided: Option<assist::Reference>,
    rev: u64,
    progress: Option<window_task::Task>,
    spoken_source: Option<focus::Candidate>,
    foreground_hint: Option<String>,
    launch_worker: Option<(pi::Paused, u64)>,
    approved: Option<consent::Pending>,
    excerpt: Option<excerpt::Preview>,
}

/// Only local evidence may accompany the validated proposal. No permits.
struct Outcome {
    source_evidence: Option<agent::source::Evidence>,
    destination: Option<native::focus::Focus>,
    plan: Plan,
    fresh_obs: Option<WindowObservation>,
    review: Option<assist::ControlReview>,
    row: Option<assist::Reference>,
    checks: Vec<String>,
    remaining: Option<window_task::Task>,
    launch_waiter: Option<pi::Paused>,
    blank: Option<Result<native::editor::Open, native::editor::Blocker>>,
    region: Option<vision::Region>,
    grounded: bool,
    binding: Option<native::UiElement>,
    local_scope: Option<agent::Profile>,
    choices: Option<choices::Pending>,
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
    continue_actions: Option<bool>,
    resume_goal: Option<u64>,
    task_turn: Option<u64>,
    excerpt_turn: Option<u64>,
    review_turn: Option<u64>,
    labels_only: Option<bool>,
) -> Answer<ProposalReply> {
    check_main(&window)?;
    let labels_only = labels_only.unwrap_or(false);
    if labels_only && review_turn.is_none() {
        return Err("Review this window first.");
    }
    overlay::hide(&app);

    if task.trim().is_empty() || task.len() > 16384 {
        return Err("Enter a request up to 16 KB.");
    }
    let continuing = continue_turn.is_some();
    let continue_actions = continue_actions.unwrap_or(false);
    if continue_actions && (!continuing || smoke_requested()) {
        return Err("Review one newly opened window before continuing.");
    }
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
    if resume_goal.is_some()
        && (resume_goal != Some(expected_turn)
            || voice_only
            || speech_window.is_some()
            || speech_plan.is_some()
            || review_turn.is_some()
            || continuing
            || advancing
            || image.is_some()
            || reading
            || smoke_requested())
    {
        return Err("Invalid continuation.");
    }
    let (scope, inputs) = {
        let mut s = lock_session(&state);
        if !s.current(expected_turn) {
            return Err("This request was stopped or superseded. Nothing was sent.");
        }
        let voice_session_window = voice_task
            && speech_window.is_none()
            && speech_previous.is_none()
            && s.target.session_owned_window
            && s.target.selected_window.is_some();
        let contextual = (!voice_only || scoped_task || voice_session_window) && !reading;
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
        let approved = if let Some(turn) = review_turn {
            if turn != expected_turn
                || voice_only
                || speech_window.is_some()
                || speech_plan.is_some()
                || speech_previous.is_some()
                || speech_sharing.is_some()
                || advancing
                || continuing
                || reading
                || image.is_some()
                || smoke_requested()
            {
                return Err("Review the original request separately.");
            }
            let pending = consent::take(&mut s, turn, &task)?;
            if labels_only && (pending.kind != Kind::Frame || pending.local_scope.is_none()) {
                return Err("The local review expired.");
            }
            if !labels_only
                && pending.kind == Kind::Frame
                && s.local.as_ref().is_some_and(|w| !w.vision)
            {
                return Err("No verified local vision projector.");
            }
            Some(pending)
        } else {
            None
        };
        let kind = approved.as_ref().map(|p| p.kind);
        // Start before any asynchronous observation. Input during an AX/UIA
        // delay or while waiting for the launcher must retire this approval.
        let priority = if kind == Some(Kind::Window) || continue_actions {
            Some(assist::Priority::Device(native::focus::Priority::capture()?))
        } else {
            None
        };
        if kind == Some(Kind::Excerpt) {
            request_date = approved.as_ref().and_then(|p| p.request_date);
        }
        let excerpt = excerpt_turn
            .map(|turn| excerpt::take(&mut s, turn, &task))
            .transpose()?;
        let progress = task_turn.map(|turn| s.take_next(turn, &task)).transpose()?;
        if let Some(run) = &progress {
            request_date = run.date();
        }
        let (resumed, launch_worker) =
            if let Some(dest) = approved.as_ref().and_then(|p| p.destination.as_ref()) {
                if kind != Some(Kind::Window) {
                    return Err("Invalid target review.");
                }
                (Some(dest.window().clone()), None)
            } else if let Some(turn) = continue_turn {
                let (target, launch) = s.accept_continuation(turn, &task)?;
                request_date = launch.request_date;
                (Some(target), Some((launch.worker, turn)))
            } else {
                (None, None)
            };
        if let Some(grant) = &speech_window {
            if !voice_only || Some(grant.check(s.target.last_observation.as_ref())?) != s.scope() {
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
        } else if s.voice.handsfree.is_some() {
            return Err("Mute local speech before sharing anything with a planner.");
        }
        if let (Some(target), Some(data)) = (s.scope(), image.as_ref()) {
            if !s
                .target
                .capture
                .as_ref()
                .is_some_and(|saved| saved.scope == target && &saved.data == data)
            {
                return Err(
                    "Image does not match this window. Capture again or clear the selection.",
                );
            }
        }
        let prior_candidate = if (resume_goal.is_none()
            || s.target
                .candidate
                .as_ref()
                .is_some_and(|c| c.draft.is_some()))
            && kind != Some(Kind::Window)
            && !continuing
            && (!voice_only || voice_task)
            && image.is_none()
            && s.execution.in_flight.is_none()
        {
            s.target.candidate.take()
        } else {
            None
        };
        // Carry the verified reference through exactly one planning turn.
        // Selection still requires fresh identity and list checks at dispatch.
        let guided = if resume_goal.is_none()
            && !continuing
            && image.is_none()
            && contextual
            && spoken_source.is_none()
        {
            s.target.guided.take()
        } else {
            None
        };
        // A local review binds the exact original task, planner and grant.
        // Carry only that worker across the turn change. Stop drops it.
        let parked = if kind == Some(Kind::Create) {
            s.execution.agent.take()
        } else {
            None
        };
        let (goal, resume_worker) = if let Some(turn) = resume_goal {
            let (goal, worker) = s.take_goal(turn, &task)?;
            (goal, Some(worker))
        } else if kind == Some(Kind::Create) {
            (std::mem::take(&mut s.execution.goal), None)
        } else {
            (Default::default(), None)
        };
        let id = s.begin_turn()?;
        let keep_resource = resume_goal.is_some() && s.target.resource_window;
        if resume_goal.is_some() {
            // A receipt is not an observation grant for an unrelated prior
            // window. Preserve only the newly opened resource window attached
            // by this turn (e.g. a verified search results window).
            let saved = keep_resource
                .then(|| {
                    s.target
                        .selected_window
                        .zip(s.target.last_observation.clone())
                        .zip(s.target.last_window_bounds)
                })
                .flatten();
            s.target = Default::default();
            if let Some(((scope, obs), bounds)) = saved {
                s.target.selected_window = Some(scope);
                s.target.last_observation = Some(obs);
                s.target.last_window_bounds = Some(bounds);
                s.target.resource_window = true;
                s.target.session_owned_window = true;
            }
            s.reviews.undo = None;
        }
        s.execution.goal = goal;
        s.execution.agent = parked;
        // Explicit, in-memory choice for this exact connection and window.
        // An ordinary later request never inherits additional disclosure.
        if let (Some(SpeechSharing::Begin {}), Some(target)) = (&speech_sharing, &speech_window) {
            s.voice.voice_scope = Some(VoiceScope {
                id,
                window: target.clone(),
                planner: Arc::downgrade(&s.settings),
            });
        } else if speech_sharing.is_none() && !advancing {
            s.voice.voice_scope = None;
        }
        let foreground_hint = prior_candidate
            .as_ref()
            .or_else(|| {
                s.voice
                    .handsfree
                    .as_ref()
                    .and_then(|h| h.foreground.as_ref())
            })
            .map(|c| c.window().app_name.clone())
            .filter(|name| !name.trim().is_empty() && !native::privacy::sensitive(name));
        // Keep this revocable on focus loss while inference is pending.
        s.target.candidate = prior_candidate;
        s.execution.revision += 1;
        let history = if resume_goal.is_some()
            || approved.is_some()
            || advancing
            || continuing
            || !contextual
            || spoken_source.is_some()
        {
            Vec::new()
        } else {
            s.history.clone()
        };
        let selected_window = if resume_goal.is_some() && !keep_resource {
            None
        } else if let Some(w) = resumed.as_ref() {
            Some(Scope::from(w))
        } else if (voice_only && speech_window.is_none() && !voice_session_window)
            || kind == Some(Kind::Create)
        {
            None
        } else {
            s.target.selected_window
        };
        let expected_window = resumed
            .or_else(|| spoken_source.as_ref().map(|c| c.window().clone()))
            .or_else(|| s.target.last_observation.as_ref().map(|o| o.window.clone()));
        let attached = if continuing || kind == Some(Kind::Window) {
            None
        } else if let Some(source) = &spoken_source {
            source.draft
        } else {
            s.target.attached_draft
        };
        let resumed_guide = labels_only
            && approved
                .as_ref()
                .is_some_and(|p| p.local_scope == Some(agent::Profile::Guide));
        let kind = approved.as_ref().filter(|_| !labels_only).map(|p| p.kind);
        let reading = reading || kind == Some(Kind::Excerpt);
        let contextual = contextual && !reading && !resumed_guide;
        let has_image = image.is_some();

        let scope = TurnScope {
            priority,
            id,
            request_date,
            continuing,
            advancing,
            voice_only,
            voice_task,
            speech_previous,
            labels_only,
            attached,
            resumed_guide,
            kind,
            reading,
            contextual,
            has_image,
        };
        let inputs = Inputs {
            resume_worker,
            input: task.clone(),
            preview_id,
            task_turn,
            speech_window,
            image,
            cfg: s.settings.clone(),
            history,
            selected_window,
            expected_window,
            guided,
            rev: s.execution.revision,
            progress,
            spoken_source,
            foreground_hint,
            launch_worker,
            approved,
            excerpt,
        };
        (scope, inputs)
    };
    let id = scope.id;
    let handle = {
        // Install cancellation authority before spawning any slow accessibility
        // work. The task checks the same generation before disclosing observations.
        let mut s = lock_session(&state);
        if !s.current(id) {
            return Err("Request superseded.");
        }

        let h = tokio::spawn(infer::run(Arc::clone(&state), app, window, scope, inputs));
        s.execution.in_flight = Some((id, h.abort_handle()));
        h
    };
    let plan_result = handle
        .await
        .unwrap_or(Err("Stopped. In-flight planner cancelled."));
    publish::finish(&state, scope, task, plan_result)
}
