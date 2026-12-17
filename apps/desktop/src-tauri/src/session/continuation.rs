//! Carry an original request across one verified app launch. Only an
//! explicit review can disclose the new scope. Guidance and action grants
//! are separate. A launch receipt alone never permits a window change.
use super::*;

const EXPIRED: &str = "This launch review expired or changed. Choose the window again.";
const LIMIT: Duration = Duration::from_secs(60);

struct LaunchReview {
    app: String,
    expires: Instant,
    scope: Option<Scope>,
    planner: std::sync::Weak<Settings>,
}

pub(super) struct LaunchTask {
    review: Option<LaunchReview>,
    turn: u64,
    request: String,
    pub(super) request_date: Option<time::Date>,
    pub(super) worker: pi::Paused,
    target: Option<(WindowInfo, Instant)>,
}

impl LaunchTask {
    pub(super) fn new(
        turn: u64,
        request: &str,
        request_date: Option<time::Date>,
        worker: pi::Paused,
    ) -> Self {
        Self {
            review: None,
            turn,
            request: request.into(),
            request_date,
            worker,
            target: None,
        }
    }
}

impl Session {
    // Only the explicit launch is routine. Preserve this task and check the
    // exact worker, application and planner before resuming after launch.
    pub(super) fn launch_matches(&self, id: u64, app: &str) -> bool {
        self.execution.launch_task.as_ref().is_some_and(|task| {
            task.turn == id
                && !native::privacy::sensitive(&task.request)
                && !native::privacy::sensitive(app)
                && task.worker.task == task.request
                && task.review.as_ref().is_some_and(|r| {
                    r.app == app
                        && r.expires > Instant::now()
                        && r.scope == self.scope()
                        && r.planner.ptr_eq(&Arc::downgrade(&self.settings))
                })
        })
    }
    pub(super) fn offer_launch(
        &mut self,
        id: u64,
        request: &str,
        app: &str,
        date: Option<time::Date>,
        worker: pi::Paused,
    ) -> Answer<()> {
        if !self.current(id)
            || self.execution.issuing
            || self.execution.launch_task.is_some()
            || self.reviews.pending_action.is_some()
            || self.controller.state() != ControllerState::Idle
        {
            return Err(EXPIRED);
        }
        let mut task = LaunchTask::new(id, request, date, worker);
        task.review = Some(LaunchReview {
            app: launcher::validate_name(app)?,
            expires: Instant::now() + Duration::from_secs(30),
            scope: self.scope(),
            planner: Arc::downgrade(&self.settings),
        });
        self.execution.launch_task = Some(task);
        Ok(())
    }

    pub(super) fn check_launch_review(
        &mut self,
        id: u64,
        reviewed_task: Option<&str>,
    ) -> Answer<()> {
        if !self.current(id) || self.execution.issuing {
            return Err(EXPIRED);
        }
        let Some(task) = self.execution.launch_task.as_ref() else {
            // A direct launch or a separate B10 fallback already has its own ticket.
            return if reviewed_task.is_none() {
                Ok(())
            } else {
                Err(EXPIRED)
            };
        };
        if task.turn != id || task.review.is_none() {
            return Err(EXPIRED);
        }
        let mut task = self.execution.launch_task.take().ok_or(EXPIRED)?;
        let review = task.review.take().ok_or(EXPIRED)?;
        if reviewed_task != Some(task.request.as_str())
            || Instant::now() >= review.expires
            || self.scope() != review.scope
            || !review.planner.ptr_eq(&Arc::downgrade(&self.settings))
            || self.target.capture.is_some()
            || self.voice.handsfree.is_some()
            || self.voice.live.is_some()
            || self.execution.in_flight.is_some()
            || self.controller.state() != ControllerState::Idle
        {
            return Err(EXPIRED);
        }
        self.arm_launch(id, review.app)?;
        self.execution.launch_task = Some(task);
        Ok(())
    }

    pub(super) fn settle_launch_task(
        &mut self,
        id: u64,
        outcome: Decision,
        window: Option<WindowInfo>,
    ) {
        if !self.current(id) {
            return;
        }
        if let Some(task) = self.execution.launch_task.as_mut().filter(|t| t.turn == id) {
            if task.review.is_none() && outcome == Decision::Verified {
                if let Some(window) = window {
                    task.target = Some((window, Instant::now() + LIMIT));
                    return;
                }
            }
            self.execution.launch_task = None;
        }
    }
    pub(super) fn continuation_window(&self) -> Option<&WindowInfo> {
        let task = self.execution.launch_task.as_ref()?;
        let (w, expires) = task.target.as_ref()?;
        (self.current(task.turn)
            && Instant::now() < *expires
            && !self.execution.issuing
            && self.controller.state() == ControllerState::Idle)
            .then_some(w)
    }
    pub(super) fn accept_continuation(
        &mut self,
        turn: u64,
        request: &str,
    ) -> Answer<(WindowInfo, LaunchTask)> {
        if !self.current(turn)
            || self.voice.live.is_some()
            || self.target.capture.is_some()
            || self.voice.handsfree.is_some()
            || self.execution.in_flight.is_some()
        {
            return Err(EXPIRED);
        }
        let w = self.continuation_window().ok_or(EXPIRED)?.clone();
        let task = self.execution.launch_task.take().ok_or(EXPIRED)?;
        if task.request != request {
            return Err(EXPIRED);
        }
        Ok((w, task))
    }
}

#[cfg(test)]
pub(crate) fn prompt(request: &str) -> String {
    format!("VERIFIED_LAUNCH. The app is open. This is a read-only follow-up to the original request. Use only current observed IDs. Return guide_element or clarify for the next visible step, or answer with a precise blocker. No new launch, inspection, change or claim of reading an unseen report. Original request: {request}")
}

pub(super) fn action_target(
    expected: &WindowInfo,
    windows: &[WindowInfo],
    priority: Option<assist::Priority>,
) -> Answer<native::focus::Focus> {
    if !priority.is_some_and(|p| p.current())
        || windows
            .iter()
            .any(|w| w.is_focused && Scope::from(w) != Scope::from(expected))
    {
        return Err("You took over or the window changed. No further action ran.");
    }
    native::focus::Focus::bind(expected, windows)
}

pub(crate) fn check(plan: &Plan) -> Answer<()> {
    match plan {
        Plan::Answer { .. } | Plan::GuideElement { .. } | Plan::Clarify { .. } => Ok(()),
        _ => Err("The app opened, but the next step needs a separate request. Nothing else ran."),
    }
}

pub(super) const CHANGED: &str = "The window kept changing. Check it and ask for a fresh guide.";

// The host only compares granted observations. Pi decides whether to
// request another model turn within the single refresh budget.
pub(super) fn unchanged(
    before: &WindowObservation,
    after: &WindowObservation,
    proposal: &Plan,
) -> Answer<bool> {
    check(proposal)?;
    focus::check_identity(&before.window, &after.window)?;
    if before.window.bounds != after.window.bounds
        || before.semantic_available != after.semantic_available
        || after.captured_at_ms < before.captured_at_ms
    {
        return Err(CHANGED);
    }
    if before.elements != after.elements {
        return Ok(false);
    }
    let unique = |id: &str| {
        let mut hits = after.elements.iter().filter(|e| e.id == id);
        after.semantic_available
            && hits.next().is_some_and(|e| {
                e.enabled && e.bounds.is_valid() && e.bounds.intersects(after.window.bounds)
            })
            && hits.next().is_none()
    };
    match proposal {
        Plan::GuideElement { element_id, .. } if !unique(element_id) => Err(CHANGED),
        Plan::Clarify { candidates, .. } if !candidates.iter().all(|id| unique(id)) => Err(CHANGED),
        _ => Ok(true),
    }
}

// Standalone probes replay the legacy flow without a WebView.
// Only completed, read-only planning is repeatable. A missing response or a
// changed window ends the turn. Do not carry an ID or a preview to the next view.
#[cfg(test)]
pub(crate) async fn stable_guidance<P, Observe>(
    mut before: WindowObservation,
    current: impl Fn() -> bool,
    mut plan: impl FnMut(WindowObservation) -> P,
    mut observe: impl FnMut(Scope) -> Observe,
) -> Answer<(Plan, WindowObservation)>
where
    P: std::future::Future<Output = Answer<Plan>>,
    Observe: std::future::Future<Output = Answer<WindowObservation>>,
{
    let scope = Scope::from(&before.window);
    for _ in 0..2 {
        if !current() {
            return Err(EXPIRED);
        }
        let proposal = plan(before.clone()).await?;
        check(&proposal)?;
        if !current() {
            return Err(EXPIRED);
        }
        let after = observe(scope).await?;
        if !current() {
            return Err(EXPIRED);
        }
        if unchanged(&before, &after, &proposal)? {
            return Ok((proposal, after));
        }
        before = after;
    }
    Err(CHANGED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::future::ready;

    fn frame(n: u64) -> WindowObservation {
        let w = assist::tests::target();
        WindowObservation {
            revision: n,
            captured_at_ms: n,
            semantic_available: true,
            cursor: None,
            elements: vec![native::UiElement {
                id: format!("report-{n}"),
                label: "Daily report".into(),
                role: "AXLink".into(),
                bounds: w.bounds,
                enabled: true,
                value: None,
            }],
            window: w,
        }
    }
    fn guide(o: WindowObservation) -> Plan {
        Plan::GuideElement {
            element_id: o.elements[0].id.clone(),
            label: "Report".into(),
            instruction: "Look here".into(),
        }
    }

    #[tokio::test]
    async fn changed_controls_discard_the_first_guide_and_replan_once() {
        let mut ids = vec![];
        let (proposal, after) = stable_guidance(
            frame(1),
            || true,
            |o| {
                ids.push(o.elements[0].id.clone());
                ready(Ok(guide(o)))
            },
            |_| ready(Ok(frame(2))),
        )
        .await
        .unwrap();
        assert_eq!(ids, ["report-1", "report-2"]);
        assert_eq!(proposal, guide(frame(2)));
        assert_eq!(after, frame(2));
    }

    #[tokio::test]
    async fn stop_scope_loss_missing_results_and_repeated_drift_never_continue() {
        for mode in 0..9 {
            let current = Cell::new(true);
            let calls = Cell::new(0);
            let reads = Cell::new(0);
            let result = stable_guidance(
                frame(1),
                || current.get(),
                |o| {
                    calls.set(calls.get() + 1);
                    if mode == 0 {
                        current.set(false);
                    }
                    ready(match mode {
                        1 => Err("no provider result"),
                        2 => Ok(Plan::OpenApp {
                            app: "Browser".into(),
                        }),
                        _ => Ok(guide(o)),
                    })
                },
                |_| {
                    reads.set(reads.get() + 1);
                    let mut after = frame(1 + reads.get());
                    match mode {
                        3 => after.window.title.push('x'),
                        4 => after.window.pid += 1,
                        5 => current.set(false),
                        6 => return ready(Err("no observation")),
                        7 => after.semantic_available = false,
                        _ => {}
                    }
                    ready(Ok(after))
                },
            )
            .await;
            assert!(result.is_err());
            assert_eq!(calls.get(), if mode == 8 { 2 } else { 1 });
            if mode < 3 {
                assert_eq!(reads.get(), 0);
            }
        }
    }
    #[tokio::test]
    async fn stable_turn_has_one_call_and_no_disabled_or_ambiguous_mark() {
        for mode in 0..3 {
            let mut o = frame(1);
            match mode {
                1 => o.elements[0].enabled = false,
                2 => o.elements.push(o.elements[0].clone()),
                _ => {}
            }
            let mut calls = 0;
            let result = stable_guidance(
                o.clone(),
                || true,
                |v| {
                    calls += 1;
                    ready(Ok(guide(v)))
                },
                |_| ready(Ok(o.clone())),
            )
            .await;
            assert_eq!(calls, 1);
            assert_eq!(result.is_ok(), mode == 0);
        }
    }

    const TASK: &str = "Open my browser, find yesterday’s sales report and summarize it in Word.";
    fn launch() -> (Session, u64) {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        s.execution.launch_task = Some(LaunchTask::new(
            id,
            TASK,
            Some(time::Date::from_calendar_date(2025, time::Month::December, 31).unwrap()),
            pi::test_pause().0,
        ));
        (s, id)
    }
    #[test]
    fn a_question_misclassified_as_a_compound_launch_cannot_arm_by_itself() {
        let question = "How would I open a new document in an editor?";
        for case in 0..7 {
            let mut s = Session::new();
            let id = s.begin_turn().unwrap();
            let (worker, mut rx) = pi::test_pause();
            s.offer_launch(id, question, "Editor", None, worker)
                .unwrap();
            assert_eq!(s.controller.state(), ControllerState::Idle);
            assert!(s.reviews.pending_action.is_none() && s.continuation_window().is_none());
            let echo = match case {
                0 => None,
                1 => Some("A different task"),
                2 => {
                    s.stop_all();
                    Some(question)
                }
                3 => {
                    s.target.selected_window = Some(Scope { id: 4, pid: 5 });
                    Some(question)
                }
                4 => {
                    s.settings = Arc::new(Settings::default());
                    Some(question)
                }
                5 => {
                    s.execution
                        .launch_task
                        .as_mut()
                        .unwrap()
                        .review
                        .as_mut()
                        .unwrap()
                        .expires = Instant::now();
                    Some(question)
                }
                _ => Some(question),
            };
            let accepted = s.check_launch_review(id, echo).is_ok();
            assert_eq!(accepted, case == 6);
            assert_eq!(s.reviews.pending_action.is_some(), accepted);
            assert!(s.check_launch_review(id, Some(question)).is_err());
            if !accepted {
                assert!(matches!(
                    rx.try_recv(),
                    Err(tokio::sync::oneshot::error::TryRecvError::Closed)
                ));
                assert_eq!(s.controller.state(), ControllerState::Idle);
            }
        }
    }

    #[test]
    fn only_verified_launch_and_one_exact_review_can_continue() {
        for outcome in [
            Decision::Unknown,
            Decision::Mismatch,
            Decision::Cancelled,
            Decision::Pending,
        ] {
            let (mut s, id) = launch();
            s.settle_launch_task(id, outcome, Some(assist::tests::target()));
            assert!(s.accept_continuation(id, TASK).is_err());
        }
        let (mut s, id) = launch();
        s.settle_launch_task(id, Decision::Verified, None);
        assert!(s.continuation_window().is_none());
        let (mut s, id) = launch();
        assert!(s.accept_continuation(id, TASK).is_err());
        s.settle_launch_task(id, Decision::Verified, Some(assist::tests::target()));
        assert!(s.scope().is_none());
        assert!(s.accept_continuation(id + 1, TASK).is_err());
        let (w, launch) = s.accept_continuation(id, TASK).unwrap();
        assert_eq!(launch.request_date.unwrap().to_string(), "2025-12-31");
        assert_eq!(w, assist::tests::target());
        assert!(s.accept_continuation(id, TASK).is_err());
    }

    #[test]
    fn changed_request_expiry_stop_and_late_completion_retire_continuation() {
        for mode in 0..5 {
            let (mut s, id) = launch();
            if mode == 0 {
                s.stop_all();
            }
            s.settle_launch_task(id, Decision::Verified, Some(assist::tests::target()));
            match mode {
                1 => s.stop_all(),
                2 => {
                    s.begin_turn().unwrap();
                }
                3 => {
                    s.execution
                        .launch_task
                        .as_mut()
                        .unwrap()
                        .target
                        .as_mut()
                        .unwrap()
                        .1 = Instant::now()
                }
                4 => assert!(s.accept_continuation(id, "other").is_err()),
                _ => {}
            }
            assert!(s.accept_continuation(id, TASK).is_err());
        }
    }

    #[tokio::test]
    async fn launch_waiter_is_retired_on_stop_mismatch_or_denied_scope() {
        for mode in 0..4 {
            let (mut s, id) = launch();
            let (worker, mut response) = pi::test_pause();
            s.execution.launch_task.as_mut().unwrap().worker = worker;
            s.settle_launch_task(
                id,
                if mode == 0 {
                    Decision::Mismatch
                } else {
                    Decision::Verified
                },
                Some(assist::tests::target()),
            );
            if mode != 0 {
                assert!(matches!(
                    response.try_recv(),
                    Err(tokio::sync::oneshot::error::TryRecvError::Empty)
                ));
                match mode {
                    1 => s.stop_all(),
                    2 => {
                        assert!(s.accept_continuation(id, "new request").is_err());
                    }
                    _ => {
                        let (_, grant) = s.accept_continuation(id, TASK).unwrap();
                        assert!(s.accept_continuation(id, TASK).is_err());
                        drop(grant);
                    }
                }
            }
            assert!(response.await.is_err());
        }
    }

    #[test]
    fn no_second_effect_or_control_probe_in_read_only_follow_up() {
        for p in [
            Plan::OpenForTask {
                app: "Browser".into(),
            },
            Plan::OpenApp {
                app: "Browser".into(),
            },
            Plan::InspectControl {
                element_id: "ax:1".into(),
            },
            Plan::WindowAction {
                tool: agent::WindowTool::Wider { app: None },
            },
            Plan::WriteDocument {
                title: None,
                body: String::new(),
            },
        ] {
            assert!(check(&p).is_err());
        }
        assert!(check(&Plan::GuideElement {
            element_id: "ax:1".into(),
            label: "Reports".into(),
            instruction: "Look here".into()
        })
        .is_ok());
    }
}

#[test]
fn window_actions_need_the_original_target_and_uninterrupted_grant() {
    let w = assist::tests::target();
    let mut other = w.clone();
    other.id += 1;
    other.pid += 1;
    other.app_name = "Other".into();
    other.is_focused = true;
    let live = Some(assist::Priority::Synthetic(true));
    assert!(action_target(&w, std::slice::from_ref(&w), live).is_ok());
    for priority in [None, Some(assist::Priority::Synthetic(false))] {
        assert!(action_target(&w, std::slice::from_ref(&w), priority).is_err());
    }
    assert!(action_target(&w, &[w.clone(), other], live).is_err());
    let mut changed = w.clone();
    changed.title.push_str(" changed");
    assert!(action_target(&w, &[changed], live).is_err());
}
