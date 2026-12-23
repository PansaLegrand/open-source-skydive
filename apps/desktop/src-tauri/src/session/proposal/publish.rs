//! Publish completed results under the session lock. Recheck the turn before
//! updating history, attaching guidance or arming a local operation.
use super::*;

pub(super) fn finish(
    state: &Runtime,
    scope: TurnScope,
    task: String,
    plan_result: Answer<Outcome>,
) -> Answer<ProposalReply> {
    let TurnScope {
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
    } = scope;
    let mut s = lock_session(state);
    // Consume only this worker's slot. A late failure must leave the new
    // turn intact, and a duplicate success must never arm another operation.
    if !matches!(s.execution.in_flight, Some((turn, _)) if turn == id) {
        return Err(plan_result
            .err()
            .unwrap_or("Stopped. Superseded proposal discarded."));
    }
    s.execution.in_flight = None;
    let Outcome {
        source_evidence,
        mut destination,
        plan,
        fresh_obs,
        review,
        row,
        checks,
        remaining,
        launch_waiter,
        blank,
        region,
        grounded,
        binding,
        local_scope,
        choices,
    } = match plan_result {
        Ok(p) => p,
        Err(e) => {
            s.execution.pi = None;
            s.voice.voice_scope = None;
            s.target.candidate = None;
            if e == native::privacy::PRIVATE {
                s.enter_private();
            }
            return Err(e);
        }
    };

    if reading != source_evidence.is_some()
        || (reading
            && (!matches!(plan, Plan::Answer { .. }) || contextual || grounded || has_image))
    {
        return Err("A source response must remain read-only.");
    }
    let supported_read = source_evidence
        .as_ref()
        .is_some_and(|proof| !proof.quotes.is_empty());
    let local_choices = choices.is_some();
    let more_steps = remaining
        .as_ref()
        .is_some_and(window_task::Task::more_steps);
    let mut consent_card = None;
    let (marks, assist_hint, target_app, action_label, automatic, can_follow) = {
        if !s.current(id) || s.execution.issuing {
            return Err("Stopped. Superseded proposal discarded.");
        }
        if let Some(token) = speech_previous {
            s.check_spoken_target(id, token)?;
        }
        let switching = kind == Some(Kind::Window);
        let acting = continuing && priority.is_some();
        if acting {
            let w = &fresh_obs.as_ref().ok_or("Missing window.")?.window;
            let dest = destination
                .as_ref()
                .ok_or("Missing launch review.")?
                .window();
            focus::check_identity(dest, w)?;
            if dest.bounds != w.bounds
                || !priority.is_some_and(|p| p.current())
                || has_image
                || grounded
                || advancing
                || reading
                || kind.is_some()
                || voice_only
                || !matches!(
                    plan,
                    Plan::WindowAction { .. }
                        | Plan::EditDraft { .. }
                        | Plan::Answer { .. }
                        | Plan::GuideElement { .. }
                        | Plan::Clarify { .. }
                )
            {
                return Err("The approved window changed. No action was sent.");
            }
            if matches!(plan, Plan::WindowAction { .. }) {
                let run = remaining
                    .as_ref()
                    .ok_or("No verified launch for this step.")?;
                run.allow(&plan)?;
            }
            s.target = Default::default();
            s.voice.voice_scope = None;
        }
        if switching {
            if !priority.is_some_and(|p| p.current()) {
                return Err("Window switch interrupted.");
            }
            let dest = destination
                .as_ref()
                .ok_or("Missing reviewed target.")?
                .window();
            let obs = fresh_obs.as_ref().ok_or("Missing target observation.")?;
            focus::check_identity(dest, &obs.window)?;
            obs.check_disclosure()?;
            if !matches!(
                plan,
                Plan::WindowAction {
                    tool: agent::WindowTool::Wider { app: None }
                        | agent::WindowTool::Narrower { app: None }
                }
            ) || dest.bounds != obs.window.bounds
                || remaining.is_some()
                || has_image
                || continuing
                || advancing
                || reading
                || grounded
            {
                return Err("The requested window changed.");
            }
            s.target = Default::default();
            s.voice.voice_scope = None;
            s.reviews.file_undo = None;
        }
        if let Some(obs) = fresh_obs {
            if switching || continuing || speech_previous.is_some() {
                s.target.attached_draft = attached;
                s.target.selected_window = Some(Scope::from(&obs.window));
                s.history.clear();
                s.reviews.undo = None;
            }
            s.target.last_window_bounds = Some(obs.window.bounds);
            s.target.last_observation = Some(obs);
        }
        s.target.resource_window = false;
        let (marks, tracked_region) = build_marks(
            &plan,
            s.target.last_observation.as_ref(),
            s.execution.revision,
            &s.ink_color,
        );

        s.reviews.transfer =
            document::transfer::Pending::from_plan(id, &plan, supported_read || grounded);
        if has_image || supported_read || grounded {
            s.remember_image_answer(id, &plan);
        }
        // A focused text change can end a verified sequence, but it never
        // inherits the preceding step's permission to edit a field.
        let final_edit = (acting || advancing) && matches!(plan, Plan::EditDraft { .. });
        let blocked = blank
            .as_ref()
            .and_then(|check| check.as_ref().err())
            .copied();
        let offered = if blocked.is_some() {
            if has_image
                || grounded
                || continuing
                || advancing
                || reading
                || resumed_guide
                || (voice_only && !voice_task)
                || !matches!(kind, None | Some(Kind::Create))
                || !matches!(&plan, Plan::CreateDocument{app,..} if native::editor::Open::supports(app))
            {
                return Err("Review this document request separately.");
            }
            Some(Kind::Create)
        } else if local_scope.is_some() {
            Some(Kind::Frame)
        } else if kind.is_none()
            && !resumed_guide
            && !has_image
            && !reading
            && ((!continuing && !advancing) || final_edit)
            && (!voice_only || voice_task)
            && !smoke_requested()
        {
            match &plan {
                Plan::WindowAction { tool } if tool.width_app().is_some() => Some(Kind::Window),
                Plan::CreateDocument { app, .. }
                    if native::editor::Open::supports(app)
                        && !(scope.direct_document(&plan, &task) && s.execution.goal.initial()) =>
                {
                    Some(Kind::Create)
                }
                Plan::EditDraft { .. } => Some(Kind::Edit),
                Plan::ReadWindow {
                    source: agent::SourceKind::Excerpt,
                } => Some(Kind::Excerpt),
                Plan::ReadWindow {
                    source: agent::SourceKind::Frame,
                } => Some(Kind::Frame),
                _ if !local_choices
                    && !labels_only
                    && fresh_visual_candidate(&s, contextual, &plan) =>
                {
                    Some(Kind::Frame)
                }
                _ => None,
            }
        } else {
            None
        };
        if offered == Some(Kind::Window) {
            consent_card = Some(consent::stage_window(
                &mut s,
                id,
                &task,
                &plan,
                destination
                    .take()
                    .ok_or("Review the requested window first.")?,
            )?);
        } else if let Some(offer) = offered {
            let mut card = consent::stage(&mut s, id, &task, &plan, offer, binding)?;
            if let Some(reason) = blocked {
                card.blocker = Some(reason);
                card.explanation = launch_waiter.as_ref().and_then(|w| w.note.clone());
                s.reviews
                    .consent
                    .as_mut()
                    .ok_or("Missing document review.")?
                    .launch_alternative = reason != native::editor::Blocker::PagesAutomation;
            }
            if offer == Kind::Excerpt {
                s.reviews
                    .consent
                    .as_mut()
                    .ok_or("Missing source review.")?
                    .request_date = request_date;
            }
            if let Some(scope) = local_scope {
                card.local_scope = Some(scope);
                card.detail = format!(
                    "This window has few or repeated labels. Nothing has been sent. {}",
                    card.detail
                );
                s.reviews
                    .consent
                    .as_mut()
                    .ok_or("Review expired.")?
                    .local_scope = Some(scope);
            }
            consent_card = Some(card);
        }
        if consent_card.is_none() {
            s.reviews.choices = choices;
        }
        let file_intent = match &plan {
            Plan::MoveFiles { folder, count } => Some(organize::Intent::Move {
                folder: folder.clone(),
                count: *count,
            }),
            Plan::WindowAction {
                tool: agent::WindowTool::Undo,
            } if s.reviews.undo.is_none() && s.scope().is_none() => {
                s.reviews.file_undo.map(organize::Intent::Undo)
            }
            _ => None,
        };
        if let Some(intent) = file_intent {
            if grounded
                || has_image
                || reading
                || advancing
                || continuing
                || (voice_only && !voice_task)
                || s.target.capture.is_some()
            {
                return Err("Choose files in a separate request.");
            }
            s.reviews.files = Some(organize::Request {
                turn: id,
                intent,
                until: Instant::now() + Duration::from_secs(120),
            });
        }
        // Keep an eligible handoff through the review. Losing composer
        // focus still clears it, and approval never extends its lifetime.
        let saved_candidate = if offered == Some(Kind::Edit) {
            None
        } else if consent_card.is_none()
            && (local_choices || (row.is_some() && matches!(plan, Plan::GuideElement { .. })))
        {
            s.target.candidate = s.take_guide_return();
            None
        } else {
            s.target.candidate.take()
        };
        s.target.guided = row;
        let mut action_label = None;
        let mut target_app = None;
        match &plan {
            Plan::WindowAction {
                tool: agent::WindowTool::RequestSearchScope { host, query },
            } => {
                if has_image
                    || grounded
                    || reading
                    || continuing
                    || advancing
                    || resumed_guide
                    || kind.is_some()
                    || (voice_only && !voice_task)
                    || smoke_requested()
                    || consent_card.is_some()
                    || remaining.is_some()
                {
                    return Err("Ask for the search separately without an image.");
                }
                search::stage(&mut s, id, &task, host, query)?;
                s.execution.agent = launch_waiter;
            }
            Plan::WindowAction {
                tool:
                    tool
                    @ (agent::WindowTool::ReadFolder { .. } | agent::WindowTool::ExportExcel { .. }),
            } => {
                if has_image
                    || grounded
                    || reading
                    || continuing
                    || advancing
                    || resumed_guide
                    || kind.is_some()
                    || (voice_only && !voice_task)
                    || smoke_requested()
                    || consent_card.is_some()
                    || remaining.is_some()
                {
                    return Err("Run folder and spreadsheet steps without an attached image.");
                }
                workspace::stage(&mut s, id, &task, tool)?;
                s.execution.agent = launch_waiter;
            }
            Plan::OpenForTask { app } => {
                let worker = launch_waiter.ok_or("Missing Pi launch follow-up.")?;
                if continuing
                    || advancing
                    || has_image
                    || grounded
                    || reading
                    || (voice_only && !voice_task)
                {
                    return Err("This request cannot open a new application.");
                }
                s.offer_launch(id, &task, app, request_date, worker)?;
            }
            Plan::OpenApp { app } => {
                s.arm_launch(id, app.clone())?;
                s.execution.agent = launch_waiter;
            }
            Plan::CreateDocument { app, body } => {
                if launch_waiter.is_some() {
                    s.execution.agent = launch_waiter;
                }
                if let Some(Ok(open)) = blank {
                    s.reviews.blank = Some(document::Job {
                        request: task.clone(),
                        app: app.clone(),
                        turn: id,
                        open,
                        body: body.clone(),
                        until: Instant::now() + Duration::from_secs(30),
                    });
                    action_label = Some(format!("New unsaved document in {app}"));
                } else if consent_card.is_none() {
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
            Plan::WindowAction {
                tool: agent::WindowTool::Undo,
            } if s.reviews.files.is_some() => {
                action_label = Some("Review restoring moved files".into());
            }
            Plan::WindowAction { tool } if tool.width_app().is_some() => {
                if offered != Some(Kind::Window) {
                    return Err("Approve the new window before continuing.");
                }
            }
            Plan::WindowAction { tool } => {
                let label = tool.describe(s.target.last_observation.as_ref())?;
                match tool {
                    agent::WindowTool::Toggle { .. } | agent::WindowTool::SelectTab { .. }
                        if review.is_none() =>
                    {
                        return Err(
                            "This control cannot be changed safely. Ask for a guide instead.",
                        )
                    }
                    agent::WindowTool::SelectRow { .. } if s.target.guided.is_none() => {
                        return Err("This row cannot be verified.")
                    }
                    _ => {}
                }
                if let Some(cand) = saved_candidate {
                    target_app = s.suggest_with_candidate(cand, tool.clone());
                }
                action_label = Some(review.as_ref().map(|r| r.hint().effect).unwrap_or(label));
                if s.target.selected_window.is_some() || target_app.is_some() {
                    s.execution.window_task =
                        remaining.map(|task| window_task::Progress::Pending {
                            turn: id,
                            task,
                            tool: tool.clone(),
                        });
                    s.reviews.pending_tool = Some(assist::PendingTool {
                        activation: if switching || acting {
                            destination.take().zip(priority)
                        } else {
                            None
                        },
                        tool: tool.clone(),
                        expires: Instant::now() + Duration::from_secs(30),
                    });
                }
            }
            _ => {}
        }
        // Static uploads stay on their thumbnail. A live region has an
        // expiring host proof rechecked by the overlay worker.
        let live_region = region.is_some();
        s.target.region = region;
        if tracked_region.is_none() || live_region {
            s.target.active_marks = marks.clone();
        }
        s.reviews.control_review = review.filter(|_| {
            s.target.capture.is_none() && (marks.len() == 1 || s.reviews.pending_tool.is_some())
        });
        let assist_hint = s
            .reviews
            .control_review
            .as_ref()
            .map(assist::ControlReview::hint);
        if contextual && !grounded && consent_card.is_none() {
            let summary = match &plan {
                Plan::GuideElement { element_id, .. } => s
                    .target
                    .last_observation
                    .as_ref()
                    .and_then(|o| agent::unique_element(o, element_id))
                    .map(|e| format!("Guided observed {:?} ({})", e.label, e.id))
                    .unwrap_or_else(|| summarize_plan(&plan)),
                _ => action_label
                    .as_ref()
                    .map(|label| format!("Proposed {label}"))
                    .unwrap_or_else(|| summarize_plan(&plan)),
            };
            s.push_history(&task, summary);
        }
        let mut automatic = s.automatic(
            id,
            &plan,
            grounded
                || has_image
                || (continuing && !acting)
                || resumed_guide
                || (voice_only && !voice_task),
        );
        if automatic.is_none()
            && blocked.is_none()
            && !grounded
            && !has_image
            && (!continuing || acting)
            && !resumed_guide
            && (!voice_only || voice_task)
            && !smoke_requested()
            && s.reviews
                .consent
                .as_ref()
                .is_some_and(|pending| pending.matches(&s, id, &plan))
        {
            automatic = Some(routine::Automatic::Consent);
        }
        if matches!(
            plan,
            Plan::Answer { .. }
                | Plan::GuideElement { .. }
                | Plan::GuideRegion { .. }
                | Plan::Clarify { .. }
        ) {
            s.voice.reply_turn = Some(id);
        }
        let can_follow = !smoke_requested()
            && !has_image
            && !advancing
            && !continuing
            && s.target.guided.is_none()
            && s.scope().is_some()
            && marks.len() == 1
            && (live_region || matches!(plan, Plan::GuideElement { .. }))
            && task.len() <= 2500;
        if can_follow {
            s.target.guide_request = Some((task.clone(), Instant::now() + Duration::from_secs(60)));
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
    drop(s);
    let overlay_shown = !smoke_requested()
        && (grounded && !marks.is_empty() || marks.iter().any(|m| m.element_id.is_some()));
    Ok(ProposalReply {
        source_evidence,
        launch_review: matches!(plan, Plan::OpenForTask { .. }) && automatic.is_none(),
        local_choices: local_choices && consent_card.is_none(),
        review: consent_card,
        id,
        plan,
        marks,
        overlay_shown,
        excerpt_answer: reading || grounded,
        can_follow,
        assist_hint,
        target_app,
        action_label,
        checks,
        more_steps,
        automatic,
    })
}

fn fresh_visual_candidate(s: &Session, contextual: bool, plan: &Plan) -> bool {
    contextual
        && s.local.as_ref().is_none_or(|w| w.vision)
        && s.target
            .last_observation
            .as_ref()
            .is_some_and(|o| vision::needed(true, o, plan))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    #[cfg(debug_assertions)]
    mod workflows;

    mod editor_recovery;
    mod resumed;
    #[cfg(all(target_os = "macos", debug_assertions))]
    mod spoken;
    fn request(id: u64) -> TurnScope {
        TurnScope {
            priority: None,
            id,
            request_date: None,
            continuing: false,
            advancing: false,
            voice_only: false,
            voice_task: false,
            speech_previous: None,
            labels_only: false,
            attached: None,
            resumed_guide: false,
            kind: None,
            reading: false,
            contextual: true,
            has_image: false,
        }
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[tokio::test]
    async fn ordinary_speech_is_one_task_without_extra_window_or_document_authority() {
        let app = if cfg!(windows) { "Notepad" } else { "Pages" };
        let blank = Plan::CreateDocument {
            app: app.into(),
            body: None,
        };
        let mut voice = request(1);
        voice.voice_only = true;
        voice.contextual = false;
        assert!(!voice.direct_document(&blank, "new document"));
        voice.voice_task = true;
        assert!(voice.direct_document(&blank, "new document"));
        assert!(request(1).direct_document(&blank, "new document"));
        for other in [
            TurnScope {
                contextual: true,
                ..voice
            },
            TurnScope {
                has_image: true,
                ..voice
            },
            TurnScope {
                continuing: true,
                ..voice
            },
            TurnScope {
                reading: true,
                ..voice
            },
            TurnScope {
                advancing: true,
                ..voice
            },
        ] {
            assert!(!other.direct_document(&blank, "new document"));
        }
        let draft = Plan::CreateDocument {
            app: app.into(),
            body: Some("Hello".into()),
        };
        for mode in [voice, request(1)] {
            assert!(mode.direct_document(&draft, "Write Hello in a new document"));
            assert!(mode.direct_document(&draft, "Write an introduction"));
            assert!(!mode.direct_document(&draft, "Write my password Hello"));
            assert!(!mode.direct_document(&blank, "New document for banking credentials"));
            assert!(!mode.direct_document(
                &Plan::CreateDocument {
                    app: app.into(),
                    body: Some("api_key=secret".into()),
                },
                "Write a config note"
            ));
        }
        assert!(!voice.direct_document(
            &Plan::CreateDocument {
                app: "Unknown".into(),
                body: None
            },
            "new document"
        ));

        // Simulate a failed preflight, a question and a routine launch.
        // No actual editor, network access or action dispatch.
        for (plan, automatic) in [
            (blank, None),
            (
                Plan::Answer {
                    text: "Use the Dock.".into(),
                },
                None,
            ),
            (
                Plan::OpenApp {
                    app: "Browser".into(),
                },
                Some(routine::Automatic::Launch),
            ),
        ] {
            let rt = build_runtime();
            let mut s = lock_session(&rt);
            voice.id = s.begin_turn().unwrap();
            s.execution.in_flight = Some((voice.id, tokio::spawn(async {}).abort_handle()));
            drop(s);
            let reply = finish(&rt, voice, "spoken task".into(), Ok(completed(plan))).unwrap();
            assert_eq!(reply.automatic, automatic);
            assert!(reply.review.is_none());
            let s = lock_session(&rt);
            assert!(s.history.is_empty() && s.reviews.blank.is_none());
        }
    }

    fn completed(plan: Plan) -> Outcome {
        Outcome {
            source_evidence: None,
            destination: None,
            plan,
            fresh_obs: None,
            review: None,
            row: None,
            checks: Vec::new(),
            remaining: None,
            launch_waiter: None,
            blank: None,
            region: None,
            grounded: false,
            binding: None,
            local_scope: None,
            choices: None,
        }
    }

    pub(in crate::session) fn publish_resize(
        rt: &Runtime,
        task: &str,
        fresh: WindowObservation,
        windows: &[WindowInfo],
        request_or_approval: Result<Plan, (u64, bool)>,
    ) -> Answer<ProposalReply> {
        let mut s = lock_session(rt);
        let mut req = request(0);
        let (plan, destination) = match request_or_approval {
            Ok(model) => {
                let mut ctx = agent::DesktopContext::default();
                ctx.catalog.apps = windows.iter().map(|w| w.app_name.clone()).collect();
                ctx.catalog.apps.sort();
                ctx.catalog.apps.dedup();
                let mut plan =
                    agent::validate_with_context(model, Some(&fresh), Some(&ctx), false)?;
                let next = resize::prepare(&mut plan, Some(&fresh.window), windows)?;
                (plan, next)
            }
            Err((turn, current)) => {
                let pending = consent::take(&mut s, turn, task)?;
                req.kind = Some(pending.kind);
                req.priority = Some(assist::Priority::Synthetic(current));
                let next = pending.destination.ok_or("Missing target.")?;
                let plan = resize::approved(&pending.plan, &next, &fresh, windows)?;
                (plan, Some(next))
            }
        };
        req.id = s.begin_turn()?;
        s.execution.revision += 1;
        s.execution.in_flight = Some((req.id, tokio::spawn(async {}).abort_handle()));
        drop(s);
        finish(
            rt,
            req,
            task.into(),
            Ok(Outcome {
                destination,
                fresh_obs: Some(fresh),
                ..completed(plan)
            }),
        )
    }

    // Inject the planner's structured result and synthetic observation only.
    // Use the normal turn, validator and publication path, including history,
    // mark construction, one-use review and routine-action eligibility.
    pub(in crate::session) fn publish_typed(
        rt: &Runtime,
        task: &str,
        plan: Plan,
        fresh: WindowObservation,
        progress: Option<window_task::Task>,
        bind_row: impl FnOnce(
            &Plan,
            &WindowObservation,
            Option<&assist::Reference>,
        ) -> Answer<Option<assist::Reference>>,
    ) -> Answer<ProposalReply> {
        let (id, prior) = {
            let mut s = lock_session(rt);
            focus::check_identity(
                &s.target
                    .last_observation
                    .as_ref()
                    .ok_or("Missing target")?
                    .window,
                &fresh.window,
            )?;
            let prior = s.target.guided.take();
            let id = s.begin_turn()?;
            s.execution.revision += 1;
            s.execution.in_flight = Some((id, tokio::spawn(async {}).abort_handle()));
            (id, prior)
        };
        let mut scope = request(id);
        scope.advancing = progress.is_some();
        let result = (|| {
            fresh.check_disclosure()?;
            let plan = agent::validate_with_context(plan, Some(&fresh), None, false)?;
            if let Some(run) = &progress {
                run.allow(&plan)?;
            }
            let (plan, remaining) = match plan {
                Plan::WindowStep { tool } => {
                    let run = match progress {
                        Some(run) => run,
                        None => window_task::Task::new(task, &fresh.window, None)?,
                    };
                    (Plan::WindowAction { tool }, Some(run))
                }
                Plan::WindowAction { .. } => (plan, progress.map(window_task::Task::terminal)),
                _ => (plan, None),
            };
            let row = bind_row(&plan, &fresh, prior.as_ref())?;
            Ok(Outcome {
                fresh_obs: Some(fresh),
                row,
                remaining,
                ..completed(plan)
            })
        })();
        finish(rt, scope, task.into(), result)
    }

    #[tokio::test]
    async fn reviewed_sources_cannot_arm_writes_after_stop_or_when_evidence_is_missing() {
        for mode in [
            "supported",
            "insufficient",
            "late",
            "missing",
            "mixed",
            "upgrade",
            "other",
        ] {
            let rt = build_runtime();
            let mut scope = {
                let mut s = lock_session(&rt);
                let id = s.begin_turn().unwrap();
                s.execution.in_flight = Some((id, tokio::spawn(async {}).abort_handle()));
                request(id)
            };
            scope.reading = mode != "other";
            scope.contextual = mode == "mixed";
            let (mut plan, evidence) = agent::source::test_answer(mode != "insufficient");
            if mode == "upgrade" {
                plan = Plan::OpenApp {
                    app: "Example".into(),
                };
            }
            let outcome = Outcome {
                source_evidence: (mode != "missing").then_some(evidence),
                ..completed(plan)
            };
            if mode == "late" {
                lock_session(&rt).stop_all();
            }
            let result = finish(&rt, scope, "Review".into(), Ok(outcome));
            assert_eq!(
                result.is_ok(),
                matches!(mode, "supported" | "insufficient"),
                "{mode}"
            );
            if let Ok(reply) = result {
                assert!(reply.excerpt_answer && reply.automatic.is_none());
            }
            let mut s = lock_session(&rt);
            assert!(s.history.is_empty() && s.reviews.pending_action.is_none());
            assert!(s.reviews.copy.is_none());
            assert_eq!(s.reviews.transfer.is_some(), mode == "supported");
            assert_eq!(s.reviews.image_answer.is_some(), mode == "supported");
            if mode == "supported" {
                s.stop_all();
                assert!(s.reviews.transfer.is_none());
            }
            assert!(s.draft_image_answer(scope.id, "Review".into()).is_err());
        }
    }

    #[tokio::test]
    async fn only_the_pending_turn_can_publish_once_even_after_late_success_or_failure() {
        let rt = build_runtime();
        let start = || {
            let mut s = lock_session(&rt);
            let id = s.begin_turn().unwrap();
            let worker = tokio::spawn(async {});
            s.execution.in_flight = Some((id, worker.abort_handle()));
            request(id)
        };
        let late = start();
        lock_session(&rt).stop_all();
        let next = start();
        let launch = || {
            Ok(completed(Plan::OpenApp {
                app: "Example".into(),
            }))
        };
        for result in [launch(), Err(native::privacy::PRIVATE)] {
            assert!(finish(&rt, late, "old".into(), result).is_err());
            let s = lock_session(&rt);
            assert!(s.current(next.id));
            assert_eq!(s.execution.in_flight.as_ref().unwrap().0, next.id);
            assert!(s.history.is_empty() && s.reviews.pending_action.is_none());
        }
        let reply = completed(Plan::Answer {
            text: "hello".into(),
        });
        assert!(finish(&rt, next, "new".into(), Ok(reply)).is_ok());
        assert!(finish(&rt, next, "new".into(), launch()).is_err());
        let s = lock_session(&rt);
        assert!(s.execution.in_flight.is_none() && s.reviews.pending_action.is_none());
        assert_eq!(s.history.len(), 2);
    }
}
