//! Offline replay with typed requests and scripted model results. The desktop
//! and planning transport are synthetic. Session decisions and receipts are real.
use super::*;
use native::FakeDesktop;
mod scroll;

fn observation(id: u64, app: &str, title: &str) -> WindowObservation {
    WindowObservation {
        window: WindowInfo {
            id,
            pid: id as u32 + 100,
            app_name: app.into(),
            title: title.into(),
            is_focused: false,
            ..tests::target()
        },
        revision: 1,
        captured_at_ms: 1,
        cursor: None,
        semantic_available: true,
        elements: vec![],
    }
}

fn rows(obs: &WindowObservation) -> Vec<(String, Rect)> {
    obs.elements
        .iter()
        .filter(|el| el.role == "AXRow")
        .map(|el| (el.label.clone(), el.bounds))
        .collect()
}

fn lookup(obs: &WindowObservation, w: &WindowInfo, name: &str) -> Answer<(Rect, u64)> {
    let el = obs
        .elements
        .iter()
        .find(|el| el.label == name && obs.window == *w)
        .ok_or(CHANGED)?;
    Ok((el.bounds, el.id.parse().map_err(|_| CHANGED)?))
}

fn bind_row(
    plan: &Plan,
    obs: &WindowObservation,
    prior: Option<&Reference>,
) -> Answer<Option<Reference>> {
    let row = match plan {
        Plan::GuideElement { element_id, .. }
        | Plan::WindowAction {
            tool: WindowTool::SelectRow { element_id },
        } => {
            let visible = rows(obs);
            let locate = |w: &WindowInfo, name: &str| lookup(obs, w, name);
            let fresh_id = prior.and_then(|p| p.current_id(obs, &visible, locate));
            let proof = Reference::capture(obs, element_id, &visible, locate)?;
            if matches!(plan, Plan::WindowAction { .. }) {
                proof.check_selection(prior, fresh_id.as_deref())?;
            }
            Some(proof)
        }
        _ => None,
    };
    Ok(row)
}

#[derive(PartialEq)]
enum InterruptAt {
    None,
    Preview,
    FocusPreview,
    FocusReceipt,
    ScopeChange,
    ScopeLost,
    ScopeLostAfterWrite,
    TakeoverAfterWrite,
    AwaitingReceipt,
}

struct Trial {
    rt: Runtime,
    desktop: FakeDesktop,
}

impl Trial {
    fn new() -> Self {
        let mut finder = observation(1, "Finder", "Reports");
        for (index, color) in ["Amber", "Beige", "Blue", "Coral", "Olive", "Red"]
            .iter()
            .enumerate()
        {
            finder.elements.push(UiElement {
                id: (10 + index).to_string(),
                label: format!("{color} Report.txt"),
                role: "AXRow".into(),
                enabled: true,
                value: None,
                bounds: Rect {
                    x: -740.,
                    y: 90. + 25. * index as f64,
                    width: 320.,
                    height: 22.,
                },
            });
        }
        let mut desktop = FakeDesktop::default();
        desktop.backend.observations = vec![
            finder,
            observation(2, "TextEdit", "Draft"),
            observation(3, "TextEdit", "Draft"),
        ];
        Self {
            rt: build_runtime(),
            desktop,
        }
    }

    // Simulate explicit detachment and review of the foreground candidate.
    // A same-title sibling cannot replace the observed window at adoption.
    fn choose(&mut self, index: usize) {
        let mut s = lock_session(&self.rt);
        s.stop_all();
        s.target = Default::default();
        for (i, obs) in self.desktop.backend.observations.iter_mut().enumerate() {
            obs.window.is_focused = i == index;
        }
        let windows = self.desktop.windows();
        let candidate = focus::Candidate::capture(&windows, 999, Instant::now()).unwrap();
        let turn = s.execution.active_id;
        let scope = candidate.scope();
        s.target.candidate = Some(candidate);
        let token = s.window_hint().unwrap().token;
        let mut fresh = self.desktop.snapshot(scope, 0).unwrap();
        fresh.revision = s.execution.revision + 1;
        let bystander = self.desktop.backend.observations[2].clone();
        assert!(s.adopt_hint(turn, token, bystander).is_err());
        assert!(s.scope().is_none());
        s.adopt_hint(turn, token, fresh).unwrap();
        assert_eq!(s.scope(), Some(scope));
        assert!(s.history.is_empty() && s.target.guided.is_none() && s.reviews.undo.is_none());
    }

    fn request(&mut self, text: &str, plan: Plan) -> Answer<ProposalReply> {
        self.propose(text, plan, None)
    }

    fn propose(
        &mut self,
        text: &str,
        plan: Plan,
        progress: Option<window_task::Task>,
    ) -> Answer<ProposalReply> {
        let (scope, rev) = {
            let mut s = lock_session(&self.rt);
            let turn = s.execution.active_id;
            if s.completed_guide(turn).is_some() {
                s.interrupt_for_edit(Some(turn));
                assert!(s.target.active_marks.is_empty());
            }
            (s.scope().unwrap(), s.execution.revision + 1)
        };
        let mut obs = self.desktop.snapshot(scope, rev)?;
        obs.revision = rev;
        proposal::publish_typed(&self.rt, text, plan, obs, progress, bind_row)
    }

    fn guide(&mut self, text: &str, id: &str) -> OverlayMark {
        let reply = self
            .request(
                text,
                Plan::GuideElement {
                    element_id: id.into(),
                    label: "Report".into(),
                    instruction: "Look here".into(),
                },
            )
            .unwrap();
        assert_eq!(reply.automatic, None);
        assert_eq!(reply.marks.len(), 1);
        let mut s = lock_session(&self.rt);
        assert!(s.take_tool(reply.id, None).is_err());
        assert_eq!(s.history[s.history.len() - 2].content, text);
        s.target.active_marks[0].clone()
    }

    fn act(&mut self, text: &str, tool: WindowTool, interrupt: InterruptAt) -> Answer<String> {
        let reply = self.request(text, Plan::WindowAction { tool })?;
        self.perform(reply, interrupt)
    }

    fn perform(&mut self, reply: ProposalReply, interrupt: InterruptAt) -> Answer<String> {
        assert_eq!(reply.automatic, Some(routine::Automatic::Window));
        let (intent, token, scope, activation, guard, follow_up) = {
            let mut s = lock_session(&self.rt);
            let pending = s.reviews.pending_tool.as_ref();
            let guard = Guard::new(pending);
            let activation = pending.and_then(|p| p.activation.clone());
            let intent = s.take_tool(reply.id, None)?;
            assert!(s.take_tool(reply.id, None).is_err());
            let scope = s.scope().unwrap();
            let follow_up = if s.execution.window_task.is_some() {
                Some(s.take_step(reply.id, &intent, &self.desktop.resolve_window(scope)?)?)
            } else {
                None
            };
            let token = s.begin_assist_turn(reply.id)?;
            s.execution.assist = Some(Run {
                guard: guard.clone(),
                token,
            });
            (intent, token, scope, activation, guard, follow_up)
        };
        let generation = guard.gate.generation();
        if let Some((proof, priority)) = activation {
            self.desktop
                .backend
                .observations
                .iter_mut()
                .find(|o| Scope::from(&o.window) == scope)
                .unwrap()
                .revision = lock_session(&self.rt).execution.revision + 1;
            if interrupt == InterruptAt::FocusPreview {
                guard.gate.interrupt(Interrupt::Mouse);
            }
            activation::issue(
                &self.rt,
                token,
                &proof,
                &guard,
                generation,
                || priority.current(),
                |permit, alive| {
                    let result = native::focus::activate_fake(&mut self.desktop, permit, alive);
                    if interrupt == InterruptAt::FocusReceipt {
                        lock_session(&self.rt).stop_all();
                    }
                    result
                },
            )?;
        }
        let step = {
            let mut s = lock_session(&self.rt);
            let previous = s.target.guided.take();
            let window = self.desktop.resolve_window(scope)?;
            let mut undo_after = None;
            let (op, _, caption) = match &intent {
                WindowTool::ScrollDown { element_id } | WindowTool::ScrollUp { element_id } => {
                    let down = matches!(intent, WindowTool::ScrollDown { .. });
                    let op = self.desktop.read_scroll(&window, element_id, down)?;
                    scroll_preview(op)
                }
                WindowTool::SelectRow { element_id } => {
                    let obs = self.desktop.snapshot(scope, 0)?;
                    prepare_row(
                        &window,
                        previous.as_ref(),
                        element_id,
                        &rows(&obs),
                        |w, name| lookup(&obs, w, name),
                    )?
                }
                _ => prepare_resize(&window, &intent, s.reviews.undo.as_ref(), &mut undo_after)?,
            };
            // The fixture's next fresh view is the dispatch revision.
            self.desktop
                .backend
                .observations
                .iter_mut()
                .find(|o| o.window == window)
                .unwrap()
                .revision = s.execution.revision + 1;
            dispatch::Step {
                target: dispatch::Target::bind(&s, window.clone(), None)?,
                intent,
                action: SemanticAction { window, op },
                caption,
                undo_after,
                follow_up,
            }
        };
        if interrupt == InterruptAt::Preview {
            guard.gate.interrupt(Interrupt::Mouse);
        }
        if interrupt == InterruptAt::ScopeChange {
            // Deliberately withhold the usual Stop signal. The final scope
            // check must independently reject the previously selected window.
            lock_session(&self.rt).target.selected_window =
                Some(Scope::from(&self.desktop.backend.observations[2].window));
        }
        if interrupt == InterruptAt::ScopeLost {
            let mut s = lock_session(&self.rt);
            s.target.selected_window = None;
            s.target.last_observation = None;
        }
        let result = step.dispatch(
            &self.rt,
            token,
            &guard,
            generation,
            || guard.valid(generation),
            |permit, active, scroll| {
                assert!(active());
                let window = permit.operation().window.clone();
                let receipt = self.desktop.execute(permit);
                if interrupt == InterruptAt::ScopeLostAfterWrite {
                    let mut s = lock_session(&self.rt);
                    s.target.selected_window = None;
                    s.target.last_observation = None;
                }
                if interrupt == InterruptAt::TakeoverAfterWrite {
                    guard.gate.interrupt(Interrupt::Mouse);
                }
                if interrupt == InterruptAt::AwaitingReceipt {
                    let mut s = lock_session(&self.rt);
                    s.stop_all();
                    assert!(!active());
                    assert_eq!(s.controller_status(), ("issuing", None));
                    assert!(s.begin_turn().is_err());
                }
                dispatch::Readback::collect(receipt, scroll, active, |id, down| {
                    self.desktop.read_scroll(&window, id, down)
                })
            },
        );
        let mut s = lock_session(&self.rt);
        assert!(!s.execution.issuing);
        if s.current(token) {
            s.execution.assist.take();
            s.record_tool_result(reply.id, &result);
        }
        result
    }
}

#[tokio::test]
async fn typed_correction_reorder_takeover_then_selection_and_scoped_undo() {
    let mut trial = Trial::new();
    trial.choose(0);
    let first = trial.guide("Find the second report", "11");
    let reports = &mut trial.desktop.backend.observations[0];
    let finder = Scope::from(&reports.window);
    assert_eq!(first.bounds, reports.elements[1].bounds);
    reports.elements.reverse();
    for (index, el) in reports.elements.iter_mut().enumerate() {
        el.bounds.y = 90. + 25. * index as f64;
    }
    let blue = reports.elements[3].bounds;
    let corrected = trial.guide("Wait, the blue one", "12");
    assert_ne!(first.bounds, corrected.bounds);
    assert_eq!(corrected.bounds, blue);
    assert!(trial.desktop.issued.is_empty());
    let select = || WindowTool::SelectRow {
        element_id: "12".into(),
    };
    assert_eq!(
        trial.act("Select it", select(), InterruptAt::Preview),
        Err(STOPPED)
    );
    assert!(trial.desktop.issued.is_empty());
    assert!(!trial.desktop.state.contains_key(&finder));

    trial.guide("Find the blue report", "12");
    let receipt = trial.act("Select it", select(), InterruptAt::None).unwrap();
    assert_eq!(receipt, "Verified Blue Report.txt.");
    assert_eq!(trial.desktop.state[&finder].selected.as_deref(), Some("12"));
    assert_eq!(trial.desktop.issued.len(), 1);

    let review = trial.review_width().unwrap();
    let reply = trial.approve_width(review, true).unwrap();
    let mut before = trial.desktop.windows();
    before[1].is_focused = true;
    let selected = Scope::from(&before[1]);
    let body = ("Synthetic draft".encode_utf16().collect(), (0, 0));
    trial
        .desktop
        .state
        .entry(selected)
        .or_default()
        .buffers
        .insert(4, body.clone());
    trial.perform(reply, InterruptAt::None).unwrap();
    assert_eq!(trial.desktop.issued.len(), 3); // selection, focus, resize
    let mut larger = before.clone();
    larger[1].bounds.width += 80.;
    assert_eq!(trial.desktop.windows(), larger);
    trial
        .act("Undo", WindowTool::Undo, InterruptAt::None)
        .unwrap();
    assert_eq!(trial.desktop.windows(), before);
    assert_eq!(trial.desktop.state[&selected].buffers[&4], body);
    assert_eq!(trial.desktop.state[&finder].selected.as_deref(), Some("12"));
    assert!(trial
        .act("Undo", WindowTool::Undo, InterruptAt::None)
        .is_err());
    assert_eq!(trial.desktop.issued.len(), 4);
}

#[tokio::test]
async fn typed_selection_refuses_replaced_item_or_stale_row_before_dispatch() {
    for replaced in [true, false] {
        let mut trial = Trial::new();
        trial.choose(0);
        trial.guide("Find the blue report", "12");
        let id = if replaced {
            trial.desktop.backend.observations[0].elements[2].id = "100".into();
            "100"
        } else {
            "11"
        };
        assert!(trial
            .act(
                "Select it",
                WindowTool::SelectRow {
                    element_id: id.into()
                },
                InterruptAt::None
            )
            .is_err());
        assert!(trial.desktop.issued.is_empty());
        let s = lock_session(&trial.rt);
        assert!(s.execution.in_flight.is_none() && s.reviews.pending_tool.is_none());
        assert!(s.target.guided.is_none() && s.target.active_marks.is_empty());
    }
}

#[tokio::test]
async fn typed_preview_cannot_dispatch_after_a_scope_change() {
    let mut trial = Trial::new();
    trial.choose(1);
    let before = trial.desktop.windows();
    assert_eq!(
        trial.act(
            "Wider",
            WindowTool::Wider { app: None },
            InterruptAt::ScopeChange
        ),
        Err(CHANGED)
    );
    assert!(trial.desktop.issued.is_empty());
    assert_eq!(trial.desktop.windows(), before);
    assert_eq!(lock_session(&trial.rt).controller_status(), ("idle", None));
}

#[tokio::test]
async fn typed_stop_during_readback_preserves_missing_receipt_and_retires_late_undo() {
    for lost in [true, false] {
        let mut trial = Trial::new();
        trial.choose(1);
        trial.desktop.lose_readback = lost;
        assert!(trial
            .act(
                "Wider",
                WindowTool::Wider { app: None },
                InterruptAt::AwaitingReceipt
            )
            .is_err());
        assert_eq!(trial.desktop.issued.len(), 1);
        let mut s = lock_session(&trial.rt);
        assert!(s.reviews.undo.is_none());
        assert!(!s.next_ready());
        if lost {
            let id = trial.desktop.issued[0];
            assert_eq!(s.controller_status(), ("pending_reconciliation", Some(id)));
            assert!(s.begin_turn().is_err());
            assert!(s.reconcile(id + 1).is_err());
            s.reconcile(id).unwrap();
        }
        assert_eq!(s.controller_status(), ("idle", None));
    }
}

const WIDTH_REQUEST: &str = "Make the TextEdit window wider";
impl Trial {
    fn review_width(&mut self) -> Answer<u64> {
        // Composer takes focus. Close no real windows. Keep an unrelated
        // window with exactly the same title as the requested editor.
        self.desktop.backend.observations[2].window.app_name = "Bystander".into();
        self.desktop.backend.observations[0].window.is_focused = false;
        let original = self.desktop.backend.observations[0].clone();
        let p = proposal::publish_resize(
            &self.rt,
            WIDTH_REQUEST,
            original.clone(),
            &self.desktop.windows(),
            Ok(Plan::WindowAction {
                tool: WindowTool::Wider {
                    app: Some("TextEdit".into()),
                },
            }),
        )?;
        assert_eq!(p.automatic, Some(routine::Automatic::Consent));
        let card = p.review.unwrap();
        assert_eq!(card.kind, consent::Kind::Window);
        assert_eq!(card.target, "TextEdit · Draft");
        let s = lock_session(&self.rt);
        assert_eq!(s.scope(), Some(Scope::from(&original.window)));
        assert!(s.reviews.pending_tool.is_none());
        Ok(p.id)
    }
    fn approve_width(&self, turn: u64, current: bool) -> Answer<ProposalReply> {
        proposal::publish_resize(
            &self.rt,
            WIDTH_REQUEST,
            self.desktop.backend.observations[1].clone(),
            &self.desktop.windows(),
            Err((turn, current)),
        )
    }
}

#[tokio::test]
async fn changed_or_superseded_review_never_redirects_the_old_window() {
    for case in 0..7 {
        let mut trial = Trial::new();
        trial.choose(0);
        let review = trial.review_width().unwrap();
        match case {
            0 => trial.desktop.backend.observations[1].window.pid += 1,
            1 => trial.desktop.backend.observations[2].window.app_name = "TextEdit".into(),
            2 => trial.desktop.backend.observations[1].window.bounds.x += 5.,
            3 => lock_session(&trial.rt).stop_all(),
            4 => assert!(
                consent::take(&mut lock_session(&trial.rt), review, "Different request").is_err()
            ),
            5 => trial.desktop.backend.observations[1].window.title = "Password".into(),
            _ => {} // takeover while observing after approval
        }
        assert!(trial.approve_width(review, case != 6).is_err());
        assert!(trial.approve_width(review, true).is_err());
        let s = lock_session(&trial.rt);
        assert_eq!(s.scope().unwrap().id, 1);
        assert!(s.reviews.pending_tool.is_none());
        assert!(trial.desktop.issued.is_empty());
    }
}

#[tokio::test]
async fn preview_takeover_late_stop_and_missing_focus_receipt_never_issue_resize() {
    for case in 0..4 {
        let mut trial = Trial::new();
        trial.choose(0);
        let id = trial.review_width().unwrap();
        let reply = trial.approve_width(id, true).unwrap();
        assert!(trial.approve_width(id, true).is_err());
        trial.desktop.lose_readback = case == 2;
        let interrupt = match case {
            0 => InterruptAt::FocusPreview,
            1 => InterruptAt::FocusReceipt,
            2 => InterruptAt::None,
            _ => InterruptAt::Preview,
        };
        assert!(trial.perform(reply, interrupt).is_err());
        assert_eq!(trial.desktop.issued.len(), usize::from(case != 0));
        assert_eq!(trial.desktop.windows()[1].bounds.width, 580.);
        let mut s = lock_session(&trial.rt);
        s.stop_all();
        assert_eq!(s.controller_status().1.is_some(), case == 2);
        assert!(s.reviews.undo.is_none());
    }
}

#[tokio::test]
async fn losing_selected_scope_is_not_an_invocation_only_grant() {
    let mut trial = Trial::new();
    trial.choose(1);
    let before = trial.desktop.windows();
    let result = trial.act(
        "Wider",
        WindowTool::Wider { app: None },
        InterruptAt::ScopeLost,
    );
    assert_eq!(result, Err(CHANGED));
    assert!(trial.desktop.issued.is_empty());
    assert_eq!(trial.desktop.windows(), before);
}

#[tokio::test]
async fn a_retired_receipt_cannot_publish_a_success_or_an_inverse() {
    for interrupt in [
        InterruptAt::TakeoverAfterWrite,
        InterruptAt::ScopeLostAfterWrite,
    ] {
        let mut trial = Trial::new();
        trial.choose(1);
        let result = trial.act("Wider", WindowTool::Wider { app: None }, interrupt);
        assert_eq!(trial.desktop.issued.len(), 1);
        assert_eq!(trial.desktop.windows()[1].bounds.width, 660.);
        assert!(result.is_err(), "reported stale result {result:?}");
        let s = lock_session(&trial.rt);
        assert!(s.reviews.undo.is_none());
        assert_eq!(s.controller_status(), ("idle", None));
        assert!(!s.history.last().unwrap().content.contains("Verified"));
    }
}

#[tokio::test]
async fn reconciling_a_missing_result_cannot_revive_an_earlier_undo() {
    let mut trial = Trial::new();
    trial.choose(1);
    let widen = WindowTool::Wider { app: None };
    trial
        .act("Wider", widen.clone(), InterruptAt::None)
        .unwrap();
    assert!(lock_session(&trial.rt).reviews.undo.is_some());
    trial.desktop.lose_readback = true;
    assert!(trial.act("Wider again", widen, InterruptAt::None).is_err());
    let id = *trial.desktop.issued.last().unwrap();
    {
        let mut s = lock_session(&trial.rt);
        assert_eq!(s.controller_status(), ("pending_reconciliation", Some(id)));
        s.reconcile(id).unwrap();
    }
    // The person returns to the earlier width independently. Geometry
    // matching the first receipt cannot restore authority consumed by a later change.
    trial.desktop.lose_readback = false;
    trial.desktop.backend.observations[1].window.bounds.width = 660.;
    let result = trial.act("Undo", WindowTool::Undo, InterruptAt::None);
    assert!(result.is_err(), "replayed a stale inverse {result:?}");
    assert_eq!(trial.desktop.issued.len(), 2);
    assert_eq!(trial.desktop.windows()[1].bounds.width, 660.);
}
