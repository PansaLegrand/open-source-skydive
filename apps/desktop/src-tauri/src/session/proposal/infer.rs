//! Cancellable observation and Pi planning. Return the proposal and its
//! native evidence to the session without arming any operation here.
use super::*;

pub(in crate::session) fn top_layer_signature(obs: &WindowObservation) -> Vec<String> {
    obs.elements
        .iter()
        .filter(|e| native::top_layer_of_id(&e.id).is_some())
        .take(32)
        .map(|e| format!("{}:{}:{}", e.id, e.label, e.enabled))
        .collect()
}

pub(super) async fn run(
    result_rt: Runtime,
    event_app: AppHandle,
    window: WebviewWindow,
    scope: TurnScope,
    inputs: Inputs,
) -> Answer<Outcome> {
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
    let Inputs {
        resume_worker,
        input,
        preview_id,
        task_turn,
        speech_window,
        image,
        cfg,
        history,
        selected_window,
        expected_window,
        guided,
        rev,
        progress,
        spoken_source,
        foreground_hint,
        launch_worker,
        approved,
        excerpt,
    } = inputs;
    let acting = continuing && priority.is_some();
    if priority.is_some_and(|p| !p.current()) {
        return Err("Window switch interrupted.");
    }
    let has_spoken_source = spoken_source.is_some();
    let fresh_turn = !advancing
        && !continuing
        && approved.is_none()
        && !has_spoken_source
        && attached.is_none()
        && speech_window.is_none()
        && !has_image
        && !reading
        && !smoke_requested();
    let mut obs = if let Some(source) = spoken_source {
        Some(focus::inspect_previous(window, source, rev).await?)
    } else if let Some(scope) = selected_window {
        let warm = if fresh_turn {
            lock_session(&result_rt)
                .target
                .warm_observation
                .take()
                .filter(|(at, sc, _)| *sc == scope && at.elapsed() <= Duration::from_millis(900))
                .map(|(_, _, obs)| obs)
        } else {
            lock_session(&result_rt).target.warm_observation = None;
            None
        };
        let can_retry_tick = fresh_turn || advancing;
        let fetched = tauri::async_runtime::spawn_blocking(move || {
            if let Some(mut cached) = warm {
                if let Ok(live_win) = Desktop.resolve_window(scope) {
                    if cached.window.same_surface(&live_win)
                        && cached.window.is_focused == live_win.is_focused
                    {
                        cached.window = live_win;
                        cached.revision = rev;
                        return Ok(Some(cached));
                    }
                }
            }
            match Desktop.snapshot(scope, rev) {
                Ok(obs) => Ok(Some(obs)),
                Err(first_err) if can_retry_tick => {
                    // If the previously attached window was closed by the user on a
                    // fresh turn, detach cleanly rather than dead-ending new commands.
                    if Desktop.resolve_window(scope).is_err() {
                        return if fresh_turn { Ok(None) } else { Err(first_err) };
                    }
                    // Live web pages can tick their tab title during inspection;
                    // retry once before failing.
                    std::thread::sleep(Duration::from_millis(120));
                    Desktop
                        .snapshot(scope, rev)
                        .map(Some)
                        .map_err(|_| first_err)
                }
                Err(err) => Err(err),
            }
        })
        .await
        .map_err(|_| "Window inspection interrupted.")??;
        if fetched.is_none() {
            let mut s = lock_session(&result_rt);
            if s.current(id) && s.target.selected_window == Some(scope) {
                s.target = Default::default();
                s.history.clear();
                s.reviews.undo = None;
            }
        }
        fetched
    } else {
        None
    };
    let mut progress = progress;
    if let Some(current) = obs.as_ref() {
        current.check_disclosure()?;
        if let Some(draft) = attached {
            let w = current.window.clone();
            if !tauri::async_runtime::spawn_blocking(move || draft.matches(&w))
                .await
                .unwrap_or(false)
            {
                return Err("The new draft changed or was saved. Choose the current window again.");
            }
        }
        let expected = expected_window
            .as_ref()
            .ok_or("Select a window before sharing.")?;
        let nav_advancing = advancing
            && progress
                .as_ref()
                .is_some_and(window_task::Task::allows_navigation_title_change);
        if (!advancing || nav_advancing)
            && !continuing
            && approved.is_none()
            && !has_spoken_source
            && attached.is_none()
        {
            if Scope::from(expected) != Scope::from(&current.window)
                || expected.app_name != current.window.app_name
            {
                return Err(
                    "The window or document changed. Choose the target again before sharing.",
                );
            }
            if nav_advancing {
                if let Some(run) = progress.as_mut() {
                    run.update_window(current.window.clone());
                }
            }
        } else {
            focus::check_identity(expected, &current.window)?;
        }
    }
    if let Some(excerpt) = &excerpt {
        excerpt.check(obs.as_ref().map(|f| &f.window))?;
    }
    let mut destination = approved.as_ref().and_then(|p| p.destination.clone());
    if acting {
        let current = obs.as_ref().ok_or("No verified window.")?;
        let expected = expected_window.as_ref().ok_or("The app window changed.")?;
        if expected.bounds != current.window.bounds || !current.semantic_available {
            return Err("The app window changed or its controls are unavailable.");
        }
        let windows = tauri::async_runtime::spawn_blocking(native::list_windows)
            .await
            .map_err(|_| "Window lookup interrupted.")?;
        destination = Some(continuation::action_target(expected, &windows, priority)?);
    }
    let resumed = if let Some(p) = &approved {
        if labels_only {
            p.check(obs.as_ref().map(|v| &v.window))?;
            None
        } else if p.kind == Kind::Window {
            let windows = tauri::async_runtime::spawn_blocking(native::list_windows)
                .await
                .map_err(|_| "Window lookup interrupted.")?;
            Some(resize::approved(
                &p.plan,
                destination.as_ref().ok_or("Missing window review.")?,
                obs.as_ref().ok_or("Missing reviewed window.")?,
                &windows,
            )?)
        } else {
            Some(p.resolve(obs.as_mut()).await?)
        }
    } else {
        None
    };
    let excerpt = if kind == Some(Kind::Excerpt) {
        let frame = obs.as_ref().ok_or("No source window.")?;
        let grant = approved.as_ref().ok_or("Missing source review.")?;
        Some(excerpt::approved(frame, &input, grant, &cfg).await?)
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
    if let Some(run) = progress.as_mut() {
        let current = obs.as_ref().ok_or("No current target.")?;
        run.check_window(&current.window, &native::capabilities())?;
        run.check_takeover(native::physical_input_age_ms())?;
        run.observe_window(current);
    }
    // A local scope decision, never an interpretation of free-form
    // wording. No image capture, Pi exchange, or outbound request
    // occurs until the user chooses the image or labels path.
    let local_profile = if voice_only && !voice_task && speech_window.is_some() {
        Some(agent::Profile::Guide)
    } else if contextual {
        Some(agent::Profile::Task)
    } else {
        None
    };
    if approved.is_none()
        && resume_worker.is_none()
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
        if let Some(profile) = local_profile
            .filter(|scope| obs.as_ref().is_some_and(|o| vision::local_offer(o, *scope)))
        {
            if let Some(grant) = &speech_window {
                grant.check(obs.as_ref())?;
            }

            return Ok(Outcome {
                source_evidence: None,
                destination: None,
                plan: Plan::ReadWindow {
                    source: agent::SourceKind::Frame,
                },
                fresh_obs: obs,
                review: None,
                row: None,
                checks: Vec::new(),
                remaining: None,
                launch_waiter: None,
                blank: None,
                region: None,
                grounded: false,
                binding: None,
                local_scope: Some(profile),
                choices: None,
            });
        }
    }
    let mut rows = Vec::new();
    if let Some(o) = obs.as_mut().filter(|o| {
        contextual
            && (!continuing || acting)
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
    let mut context = if resumed.is_some()
        || reading
        || resumed_guide
        || advancing
        || continuing
        || (voice_only && !voice_task)
        || smoke_requested()
    {
        agent::DesktopContext::default()
    } else {
        tauri::async_runtime::spawn_blocking(move || {
            let catalog = launcher::catalog();
            let foreground_app =
                foreground_hint.and_then(|name| launcher::resolve_in_catalog(&name, &catalog));
            agent::DesktopContext {
                platform: native::capabilities().platform,
                catalog,
                foreground_app,
                ..Default::default()
            }
        })
        .await
        .unwrap_or_default()
    };
    context.request_date = request_date;
    {
        let active_app = obs
            .as_ref()
            .map(|o| o.window.app_name.as_str())
            .or(context.foreground_app.as_deref());
        if let Some(app_name) = active_app {
            context.app_note = lock_session(&result_rt).app_notes.get_for_app(app_name);
        }
    }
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
    let mut paused = None;
    let mut evidence = agent::Evidence::default();
    let mut source_evidence = None;
    let mut plan = if reading {
        if !cfg.ready() || has_image || advancing || continuing || contextual {
            return Err("Review one source with a connected planner.");
        }
        let reviewed = excerpt.as_ref().ok_or("Missing source review.")?;
        let (answer, proof) = reviewed
            .answer(&result_rt, &event_app, id, &cfg, &input)
            .await?;
        source_evidence = Some(proof);
        answer
    } else if let Some(plan) = resumed {
        plan
    } else if continuing && !acting {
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
            return Err("Connect a planner in Settings to guide windows or interpret tasks.");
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
        let prompt = if acting {
            format!("VERIFIED_STEPS [verified app launch]. The user approved routine window actions only. Never repeat the launch or claim the whole task is complete. Original request: {input}")
        } else {
            progress
                .as_ref()
                .map_or_else(|| input.clone(), window_task::Task::prompt)
        };
        let preview = |preview: &Plan| {
            if let Some(correlation) = preview_id.filter(|_| !advancing && !continuing) {
                if lock_session(&result_rt).current(id)
                    && matches!(
                        preview,
                        Plan::GuideElement { .. }
                            | Plan::GuideRegion { .. }
                            | Plan::Answer { .. }
                            | Plan::Clarify { .. }
                    )
                {
                    let _ = event_app.emit_to(
                        "main",
                        "session:preview",
                        serde_json::json!({"id":correlation,"text":summarize_plan(preview)}),
                    );
                }
            }
        };
        let snapshot = obs.as_ref().filter(|_| !reading);
        let resume = if acting {
            Some(launch_worker.ok_or("The launch review expired.")?)
        } else if let Some(receipt) = task_turn {
            let waiting = progress
                .as_mut()
                .and_then(|task| task.paused.take())
                .ok_or("The original Pi conversation is unavailable. No step was retried.")?;
            Some((waiting, receipt))
        } else {
            None
        };
        let follow_up = progress.as_ref();
        let runtime = &result_rt;
        let can_inspect = contextual
            && !has_image
            && snapshot.is_some_and(|o| {
                o.semantic_available && o.elements.iter().any(native::has_binary_control_shape)
            });
        let approved_target = destination.as_ref().filter(|_| acting);
        let recheck_launch = || async {
            if let Some(target) = approved_target {
                let windows = tauri::async_runtime::spawn_blocking(native::list_windows)
                    .await
                    .map_err(|_| "Window lookup interrupted.")?;
                target.recheck(&windows)?;
                continuation::action_target(target.window(), &windows, priority)?;
                if !lock_session(runtime).current(id) {
                    return Err("Task stopped.");
                }
            }
            Ok(())
        };
        let inspect = |element_id: String| async move {
            recheck_launch().await?;
            let frame = snapshot
                .ok_or("Choose a window before inspecting a control.")?
                .clone();
            if let Some(run) = follow_up {
                run.recheck(runtime, id, &frame.window).await?;
            }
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
        let scroll_scope = follow_up
            .map(window_task::Task::scroll_scope)
            .unwrap_or_default();
        let watch_allowed = !cfg!(test)
            && !smoke_requested()
            && !has_image
            && image.is_none()
            && approved.is_none()
            && !acting
            && speech_window.is_none();
        let replanned_obs: std::sync::Mutex<Option<WindowObservation>> =
            std::sync::Mutex::new(None);
        let replanned_ref = &replanned_obs;
        let infer = |query: String, menu: agent::Menu, _| {
            let menu = menu
                .allow_revision(revisable)
                .with_scroll_scope(scroll_scope.clone());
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
                let latest_override = replanned_ref
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let active_obs = latest_override.as_ref().or(snapshot);
                if let Some(run) = follow_up {
                    run.recheck(rt, id, &active_obs.ok_or("Missing window.")?.window)
                        .await?;
                }
                recheck_launch().await?;
                if let Some(base_obs) =
                    active_obs.filter(|_| watch_allowed && latest_override.is_none())
                {
                    let base_layers = top_layer_signature(base_obs);
                    let watch_scope = Scope::from(&base_obs.window);
                    let base_win = base_obs.window.clone();
                    let mut primary = Box::pin(agent::plan_with_menu(
                        cfg,
                        &query,
                        history,
                        context,
                        Some(base_obs),
                        image,
                        menu.clone(),
                        true,
                        preview,
                    ));
                    let mut poll = tokio::time::interval(Duration::from_millis(180));
                    poll.tick().await;
                    let started = Instant::now();
                    let shifted = loop {
                        tokio::select! {
                            res = &mut primary => return res,
                            _ = poll.tick() => {
                                if started.elapsed() < Duration::from_millis(260) {
                                    continue;
                                }
                                if !lock_session(rt).current(id) {
                                    return Err("Task stopped.");
                                }
                                let probe = tauri::async_runtime::spawn_blocking(move || {
                                    Desktop.snapshot(watch_scope, rev).ok()
                                })
                                .await
                                .ok()
                                .flatten();
                                if let Some(fresh) = probe {
                                    if fresh.window.same_surface(&base_win)
                                        && fresh.window.title == base_win.title
                                        && fresh.window.bounds == base_win.bounds
                                        && fresh.semantic_available == base_obs.semantic_available
                                        && fresh.check_disclosure().is_ok()
                                        && top_layer_signature(&fresh) != base_layers
                                    {
                                        break fresh;
                                    }
                                }
                            }
                        }
                    };
                    drop(primary);
                    *replanned_ref.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(shifted.clone());
                    return agent::plan_with_menu(
                        cfg,
                        &query,
                        history,
                        context,
                        Some(&shifted),
                        image,
                        menu,
                        true,
                        preview,
                    )
                    .await;
                }
                agent::plan_with_menu(
                    cfg, &query, history, context, active_obs, image, menu, true, preview,
                )
                .await
            }
        };
        let mut bridge = pi::Bridge::new(&result_rt, &event_app, id)
            .scoped(profile)
            .desktop_feedback(
                labels_only,
                progress.as_ref().is_none_or(|task| task.has_room()),
            )
            .with_steps(contextual && !has_image && snapshot.is_some());
        if let Some(waiting) = resume_worker {
            bridge = bridge.restart(waiting);
        }
        if let Some((waiting, receipt)) = resume {
            bridge = bridge.resume(waiting, receipt);
        }
        let report = |checks: &[String]| {
            if let Some(correlation) = preview_id.filter(|_| !advancing && !continuing) {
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
        if acting {
            recheck_launch().await?;
            let (prior, bg) = {
                let s = lock_session(&result_rt);
                (s.execution.goal.history(), s.background_mode)
            };
            let run = window_task::Task::new(
                &input,
                &snapshot.ok_or("Missing window.")?.window,
                request_date,
            )?
            .with_prior(prior)
            .with_background(bg);
            run.allow(&result)?;
            progress = Some(run);
        }
        paused = waiting;
        evidence = checks;
        if let Some(fresh) = replanned_obs
            .into_inner()
            .unwrap_or_else(|e| e.into_inner())
        {
            obs = Some(fresh);
        }
        result
    };
    if resumed_guide && !matches!(plan, Plan::Answer { .. } | Plan::GuideElement { .. }) {
        return Err("Read-only guide exceeded the approved scope.");
    }
    let mut region = None;
    let mut grounded = false;
    if kind == Some(Kind::Frame) {
        let current = obs.as_ref().ok_or("No reviewed window.")?;
        let action_allowed = approved
            .as_ref()
            .is_some_and(|p| p.local_scope != Some(agent::Profile::Guide))
            && contextual
            && (!voice_only || voice_task);
        let (visual_plan, live_region, waiting) = vision::plan_with_frame(
            &result_rt,
            &event_app,
            id,
            &cfg,
            &input,
            current,
            action_allowed,
        )
        .await?;
        plan = visual_plan;
        region = live_region;
        if matches!(plan, Plan::WindowAction { .. } | Plan::WindowStep { .. }) {
            paused = waiting;
            grounded = false;
        } else {
            grounded = true;
        }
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
            return Err(
                "The last edit expired or the field changed. Select the exact text to replace.",
            );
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
        if !contextual || (continuing && !acting) || has_image {
            return Err("Choose a window for this task.");
        }
        let w = &obs.as_ref().ok_or("Select a window for this task.")?.window;
        let mut run = match progress {
            Some(run) => run,
            None => {
                let (prior, bg) = {
                    let s = lock_session(&result_rt);
                    (s.execution.goal.history(), s.background_mode)
                };
                let mut fresh = window_task::Task::new(&input, w, request_date)?
                    .with_prior(prior)
                    .with_background(bg);
                if let Some(o) = obs.as_ref() {
                    fresh.seed_observation(o);
                }
                fresh
            }
        };
        run.paused = Some(paused.take().ok_or("Missing Pi follow-up.")?);
        remaining = Some(run);
        plan = Plan::WindowAction { tool };
    } else if matches!(&plan, Plan::WindowAction { .. }) {
        // Retain the last verified position and takeover baseline through
        // the final permit, without resuming Pi after a terminal action.
        remaining = progress.map(window_task::Task::terminal);
    }
    if let (Some(grant), Plan::GuideElement { element_id, .. }) =
        (speech_window.as_ref().filter(|_| !voice_task), &plan)
    {
        let scope = grant.check(obs.as_ref())?;
        if !lock_session(&result_rt).current(id) {
            return Err("Request superseded.");
        }
        let current = tauri::async_runtime::spawn_blocking(move || Desktop.snapshot(scope, rev))
            .await
            .map_err(|_| "Window inspection interrupted.")??;
        grant.check(Some(&current))?;
        let unique = |observation: &WindowObservation| {
            let mut hits = observation.elements.iter().filter(|e| e.id == *element_id);
            let el = hits.next()?;
            (hits.next().is_none() && el.enabled && el.bounds.intersects(observation.window.bounds))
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
        .filter(|_| (!continuing || acting) && !has_image && contextual)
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
            if matches!(plan, Plan::WindowAction { .. }) {
                proof.check_selection(guided.as_ref(), current_guide.as_deref())?;
            }
            row = Some(proof);
        }
    }
    // Bind the completed proposal to a fresh native control and state.
    let checks = evidence.labels();
    let review = if (!continuing || acting)
        && (!advancing || matches!(plan, Plan::WindowAction { .. }))
        && contextual
        && !has_image
        && cfg!(any(target_os = "macos", target_os = "windows"))
        && matches!(
            plan,
            Plan::GuideElement { .. }
                | Plan::WindowAction {
                    tool: agent::WindowTool::Toggle { .. } | agent::WindowTool::SelectTab { .. }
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
                choices::Pending::capture(id, &observation, &ids, &rows, native::review_choices)
            })
            .await
            .ok()
            .and_then(Result::ok)
        }
        _ => None,
    };
    // A missing OS grant is recoverable. Preserve the typed reason instead
    // of collapsing it with unsupported editors or an interrupted probe.
    let blank = match &plan {
        Plan::CreateDocument { app, .. }
            if native::editor::Open::supports(app)
                && !smoke_requested()
                && !has_image
                && !continuing
                && !advancing
                && !reading
                && !resumed_guide
                && (!voice_only || voice_task) =>
        {
            let name = app.clone();
            let initial_task = lock_session(&result_rt).execution.goal.initial();
            let prepare = ((kind == Some(Kind::Create) && contextual)
                || (initial_task && scope.direct_document(&plan, &input)))
                && selected_window.is_none();
            tauri::async_runtime::spawn_blocking(move || {
                if prepare {
                    Some(native::editor::Open::prepare_checked(&name))
                } else {
                    // Before a typed review, check permissions only. Do not
                    // inspect or bind a source window until creation is approved.
                    native::editor::Blocker::access().map(Err)
                }
            })
            .await
            .map_err(|_| "The editor check was interrupted. Nothing was opened.")?
        }
        _ => None,
    };
    if let (Some(Err(issue)), Some(worker)) = (&blank, paused.as_mut()) {
        // Preflight is evidence for the waiting tool. It can produce only a
        // user-facing explanation, never an alternative grant or an effect.
        if !lock_session(&result_rt).current(id) {
            return Err("Task stopped.");
        }
        let facts = serde_json::json!({"missing_requirements":issue,"issued":false,"local_review_available":true,
            "creation_blocked":true,"launch_only_is_a_different_goal":true});
        worker.note = Some(pi::tools::explain(&cfg, &input, plan.decision(), facts).await?);
    }
    if matches!(&plan,Plan::WindowAction{tool} if tool.width_app().is_some()) {
        if kind.is_some()
            || grounded
            || continuing
            || advancing
            || has_image
            || !contextual
            || reading
            || resumed_guide
            || smoke_requested()
        {
            return Err("Choose the window in a separate task.");
        }
        let windows = tauri::async_runtime::spawn_blocking(native::list_windows)
            .await
            .map_err(|_| "Window lookup interrupted.")?;
        destination = resize::prepare(&mut plan, obs.as_ref().map(|o| &o.window), &windows)?;
    }
    Ok(Outcome {
        source_evidence,
        destination,
        plan,
        fresh_obs: obs,
        review,
        row,
        checks,
        remaining,
        launch_waiter: paused,
        blank,
        region,
        grounded,
        binding,
        local_scope: None,
        choices,
    })
}
