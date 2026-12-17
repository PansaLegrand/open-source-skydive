use super::consent::Kind;
use super::*;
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
        attached,
        spoken_source,
        launch_worker,
        approved,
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
        if kind == Some(Kind::Excerpt) {
            request_date = None;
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
        let prior_candidate = if !continuing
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
        let guided = if !continuing && image.is_none() && contextual && spoken_source.is_none() {
            s.target.guided.take()
        } else {
            None
        };
        let id = s.begin_turn()?;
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
        // Keep this revocable on focus loss while inference is pending.
        s.target.candidate = prior_candidate;
        s.execution.revision += 1;
        (
            id,
            s.settings.clone(),
            if approved.is_some()
                || advancing
                || continuing
                || !contextual
                || spoken_source.is_some()
            {
                Vec::new()
            } else {
                s.history.clone()
            },
            if let Some(w) = resumed.as_ref() {
                Some(Scope::from(w))
            } else if (voice_only && speech_window.is_none()) || kind == Some(Kind::Create) {
                None
            } else {
                s.target.selected_window
            },
            resumed
                .or_else(|| spoken_source.as_ref().map(|c| c.window().clone()))
                .or_else(|| s.target.last_observation.as_ref().map(|o| o.window.clone())),
            guided,
            s.execution.revision,
            progress,
            if continuing {
                None
            } else if let Some(source) = &spoken_source {
                source.draft
            } else {
                s.target.attached_draft
            },
            spoken_source,
            launch_worker,
            approved,
            excerpt,
        )
    };

    let result_rt = Arc::clone(&state);
    let event_app = app.clone();
    let input = task.clone();

    let resumed_guide = labels_only
        && approved
            .as_ref()
            .is_some_and(|p| p.local_scope == Some(agent::Profile::Guide));
    let kind = approved.as_ref().filter(|_| !labels_only).map(|p| p.kind);
    let reading = reading || kind == Some(Kind::Excerpt);
    let contextual = contextual && !reading && !resumed_guide;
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
                if let Some(draft) = attached {
                    let w = current.window.clone();
                    if !tauri::async_runtime::spawn_blocking(move || draft.matches(&w))
                        .await
                        .unwrap_or(false)
                    {
                        return Err(
                            "The new draft changed or was saved. Choose the current window again.",
                        );
                    }
                }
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
            let resumed = if let Some(p) = &approved {
                if labels_only {
                    p.check(obs.as_ref().map(|v| &v.window))?;
                    None
                } else {
                    Some(p.resolve(obs.as_mut()).await?)
                }
            } else {
                None
            };
            let excerpt = if kind == Some(Kind::Excerpt) {
                let frame = obs.as_ref().ok_or("No source window.")?;
                Some(excerpt::approved(frame, &input).await?)
            } else {
                excerpt
            };
            let capture = if let Some(frame) = obs.as_ref().filter(|_| has_image) {
                let saved = lock_session(&result_rt)
                    .target
                    .capture
                    .clone()
                    .ok_or("Capture expired.")?;
                saved.checked(frame)?;
                Some(saved)
            } else {
                None
            };
            if let Some(run) = &progress {
                let current = obs.as_ref().ok_or("No current target.")?;
                run.check_window(&current.window, &native::capabilities())?;
                run.check_takeover(native::physical_input_age_ms())?;
            }
            // A local scope decision, never an interpretation of free-form
            // wording. No image capture, Pi exchange, or outbound request
            // occurs until the user chooses the image or labels path.
            let scope = if voice_only && !voice_task && speech_window.is_some() {
                Some(agent::Profile::Guide)
            } else if contextual {
                Some(agent::Profile::Task)
            } else {
                None
            };
            if approved.is_none()
                && !smoke_requested()
                && !continuing
                && !advancing
                && !has_image
                && !reading
                && guided.is_none()
                && attached.is_none()
                && cfg.ready()
                && lock_session(&result_rt)
                    .local
                    .as_ref()
                    .is_none_or(|w| w.vision)
            {
                if let Some(profile) = scope
                    .filter(|scope| obs.as_ref().is_some_and(|o| vision::local_offer(o, *scope)))
                {
                    if let Some(grant) = &speech_window {
                        grant.check(obs.as_ref())?;
                    }
                    let proposal = Plan::ReadWindow {
                        source: agent::SourceKind::Frame,
                    };
                    return Ok((
                        proposal,
                        obs,
                        None,
                        None,
                        Vec::new(),
                        None,
                        None,
                        None,
                        None,
                        false,
                        None,
                        Some(profile),
                        None,
                    ));
                }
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
                || resumed_guide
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
            let mut plan = if let Some(plan) = resumed.filter(|_| !reading) {
                plan
            } else if continuing {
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
                    reading || resumed_guide || (voice_only && !voice_task),
                    speech_window.is_some() || resumed_guide,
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
                let revisable = snapshot.is_some_and(|obs| {
                    let s = lock_session(&result_rt);
                    matches!(s.reviews.undo.as_ref(), Some(assist::Inverse::Text(previous))
                        if previous.can_revise(&obs.window))
                });
                let infer = |query: String, menu: agent::Menu, _| {
                    let menu = menu.allow_revision(revisable);
                    let query = match &excerpt {
                        Some(p) => p.prompt(&query),
                        None => query,
                    };
                    let (cfg, history, context, image, rt) = (
                        &cfg,
                        &history,
                        &context,
                        capture
                            .as_ref()
                            .map(|c| c.image())
                            .or_else(|| image.as_deref().map(agent::Image::Uploaded)),
                        &result_rt,
                    );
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
            if resumed_guide && !matches!(plan, Plan::Answer { .. } | Plan::GuideElement { .. }) {
                return Err("Read-only guide exceeded the approved scope.");
            }
            if labels_only
                && matches!(
                    plan,
                    Plan::ReadWindow {
                        source: agent::SourceKind::Frame
                    }
                )
            {
                plan = Plan::Answer {
                    text: "The labels were insufficient. No image was shared.".into(),
                };
            }
            let mut region = None;
            let mut grounded = false;
            if kind == Some(Kind::Frame) {
                let current = obs.as_ref().ok_or("No reviewed window.")?;
                (plan, region) =
                    vision::guide(&result_rt, &event_app, id, &cfg, &input, current).await?;
                grounded = true;
            }
            if matches!(
                &plan,
                Plan::WindowAction {
                    tool: agent::WindowTool::EditText { .. }
                }
            ) && kind != Some(Kind::Edit)
            {
                return Err("Approve the field edit before continuing.");
            }
            let binding = if matches!(&plan, Plan::EditDraft { .. }) {
                let w = obs
                    .as_ref()
                    .ok_or("Select the window containing the editable field first.")?
                    .window
                    .clone();
                Some(
                    tauri::async_runtime::spawn_blocking(move || native::buffer::element(&w))
                        .await
                        .map_err(|_| "Editor inspection interrupted.")??,
                )
            } else {
                None
            };
            if matches!(
                plan,
                Plan::EditDraft {
                    mode: native::buffer::Mode::ReviseLast,
                    ..
                }
            ) {
                let ok = binding
                    .as_ref()
                    .zip(obs.as_ref())
                    .is_some_and(|(field, obs)| {
                        let s = lock_session(&result_rt);
                        matches!(s.reviews.undo.as_ref(), Some(assist::Inverse::Text(last))
                        if last.matches_revision(&obs.window,&field.id))
                    });
                if !ok {
                    return Err("The last edit expired or the field changed. Select the exact text to replace.");
                }
            }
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
                    let rows = rows.clone();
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
            let choices = match &plan {
                Plan::Clarify { candidates, .. }
                    if contextual
                        && !grounded
                        && !has_image
                        && !advancing
                        && !continuing
                        && !smoke_requested() =>
                {
                    let observation = obs
                        .clone()
                        .ok_or("Select the window to clarify a control.")?;
                    let ids = candidates.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        choices::Pending::capture(
                            id,
                            &observation,
                            &ids,
                            &rows,
                            native::review_choices,
                        )
                    })
                    .await
                    .ok()
                    .and_then(Result::ok)
                }
                _ => None,
            };
            let blank = match &plan {
                Plan::CreateDocument { app, .. }
                    if kind == Some(Kind::Create)
                        && !smoke_requested()
                        && !has_image
                        && !continuing
                        && !advancing
                        && contextual
                        && selected_window.is_none() =>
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
            Ok((
                plan, obs, review, row, checks, remaining, paused, blank, region, grounded,
                binding, None, choices,
            ))
        });
        s.execution.in_flight = Some((id, h.abort_handle()));
        h
    };
    let plan_result = handle
        .await
        .unwrap_or(Err("Stopped. In-flight planner cancelled."));
    let (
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
    ) = match plan_result {
        Ok(p) => p,
        Err(e) => {
            let mut s = lock_session(&state);
            if s.execution
                .in_flight
                .as_ref()
                .is_some_and(|(fid, _)| *fid == id)
            {
                s.execution.in_flight = None;
                s.execution.pi = None;
                s.voice.voice_scope = None;
                s.target.candidate = None;
                if e == native::privacy::PRIVATE {
                    s.enter_private();
                }
            }
            return Err(e);
        }
    };

    let local_choices = choices.is_some();
    let more_steps = remaining.is_some();
    let mut consent_card = None;
    let (marks, assist_hint, target_app, action_label, automatic, can_follow) = {
        let mut s = lock_session(&state);
        if s.execution
            .in_flight
            .as_ref()
            .is_some_and(|(fid, _)| *fid == id)
        {
            s.execution.in_flight = None;
        }
        if s.execution.active_id != id || s.execution.issuing {
            return Err("Stopped. Superseded proposal discarded.");
        }
        if let Some(token) = speech_previous {
            s.check_spoken_target(id, token)?;
        }
        if let Some(obs) = fresh_obs {
            if continuing || speech_previous.is_some() {
                s.target.attached_draft = attached;
                s.target.selected_window = Some(Scope::from(&obs.window));
                s.history.clear();
                s.reviews.undo = None;
            }
            s.target.last_window_bounds = Some(obs.window.bounds);
            s.target.last_observation = Some(obs);
        }
        let (marks, tracked_region) = build_marks(
            &plan,
            s.target.last_observation.as_ref(),
            s.execution.revision,
            &s.ink_color,
        );

        s.reviews.transfer = document::transfer::Pending::from_plan(id, &plan, reading || grounded);
        if has_image || reading || grounded {
            s.remember_image_answer(id, &plan);
        }
        let offered = if local_scope.is_some() {
            Some(Kind::Frame)
        } else if kind.is_none()
            && !resumed_guide
            && !has_image
            && !reading
            && !continuing
            && !advancing
            && (!voice_only || voice_task)
            && !smoke_requested()
        {
            match &plan {
                Plan::CreateDocument { app, .. } if native::editor::Open::supports(app) => {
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
        if let Some(offer) = offered {
            let mut card = consent::stage(&mut s, id, &task, &plan, offer, binding)?;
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
            Plan::OpenForTask { app } => {
                let worker = launch_waiter.ok_or("Missing Pi launch follow-up.")?;
                s.arm_launch(id, app.clone())?;
                s.execution.launch_task = Some(continuation::LaunchTask::new(
                    id,
                    &task,
                    request_date,
                    worker,
                ));
            }
            Plan::OpenApp { app } => s.arm_launch(id, app.clone())?,
            Plan::CreateDocument { app, body } => {
                if let Some(open) = blank {
                    s.reviews.blank = Some(document::Job {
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
            grounded || has_image || continuing || resumed_guide || (voice_only && !voice_task),
        );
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
    let overlay_shown = !smoke_requested()
        && (grounded && !marks.is_empty() || marks.iter().any(|m| m.element_id.is_some()));
    Ok(ProposalReply {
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
