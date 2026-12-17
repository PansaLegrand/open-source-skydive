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

    let local_choices = choices.is_some();
    let more_steps = remaining.is_some();
    let mut consent_card = None;
    let (marks, assist_hint, target_app, action_label, automatic, can_follow) = {
        if !s.current(id) || s.execution.issuing {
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
    drop(s);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn request(id: u64) -> TurnScope {
        TurnScope {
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

    fn completed(plan: Plan) -> Outcome {
        Outcome {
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
