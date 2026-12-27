//! A task has one selected window, a bounded list of verified receipts, and
//! at most one outstanding review. No future mutation is pre-authorized.
use super::*;
use agent::WindowTool;
use serde_json::json;

#[cfg(any(test, debug_assertions))]
#[derive(Debug)]
pub(super) struct SimulatedResize;

#[cfg(any(test, debug_assertions))]
impl skydive_controller::ActionPolicy for SimulatedResize {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        skydive_controller::RiskTier::Bounded
    }
}

// Structured history window sent to the planner so long tasks stay within LLM
// context limits without capping verified steps or losing earlier step receipts.
pub(crate) const ROLLING_WINDOW: usize = 20;
const STALE: &str = "The task changed or expired. Review the current window and ask again.";
const BLOCKED: &str = "This step exceeds the approved window task. No further action ran.";

pub(crate) struct Task {
    goal: String,
    window: WindowInfo,
    date: Option<time::Date>,
    prior_results: Vec<serde_json::Value>,
    last_effect: Option<Instant>,
    total_verified: usize,
    compressed_steps: compression::CompressedSteps,
    verified: Vec<(WindowTool, String)>,
    // Native evidence only. A model never supplies a scroll position.
    scroll: Option<Box<(WindowInfo, native::Scroll)>>,
    missed: u8,
    last_missed_tool: Option<WindowTool>,
    last_miss: Option<String>,
    terminal: bool,
    background: bool,
    tracker: decide::ObservationTracker,
    pub(super) paused: Option<pi::Paused>,
}

pub(super) enum Progress {
    Pending {
        turn: u64,
        task: Task,
        tool: WindowTool,
    },
    Ready {
        turn: u64,
        task: Task,
        until: Instant,
    },
}

impl Task {
    pub(crate) fn new(goal: &str, window: &WindowInfo, date: Option<time::Date>) -> Answer<Self> {
        if window.title.trim().is_empty()
            || window.app_name.trim().is_empty()
            || window.id == 0
            || window.pid == 0
        {
            return Err(STALE);
        }
        Ok(Self {
            goal: goal.into(),
            window: window.clone(),
            date,
            prior_results: vec![],
            last_effect: None,
            total_verified: 0,
            compressed_steps: Default::default(),
            verified: vec![],
            scroll: None,
            missed: 0,
            last_missed_tool: None,
            last_miss: None,
            terminal: false,
            background: false,
            tracker: Default::default(),
            paused: None,
        })
    }
    #[cfg(test)]
    pub(crate) fn simulate_verified_resize(self) -> String {
        self.simulated_receipt().0.prompt()
    }

    #[cfg(any(test, debug_assertions))]
    pub(super) fn simulated_receipt(self) -> (Self, u64) {
        let mut session = Session::new();
        let window = self.window.clone();
        let goal = self.goal.clone();
        session.target.selected_window = Some(Scope::from(&window));
        let id = session.begin_turn().unwrap();
        session.execution.window_task = Some(Progress::Pending {
            turn: id,
            task: self,
            tool: WindowTool::Wider { app: None },
        });
        let approved = session
            .take_step(id, &WindowTool::Wider { app: None }, &window)
            .unwrap();
        let turn = session.begin_assist_turn(id).unwrap();
        let action = session.alloc_id();
        let before = View {
            window: window.id,
            revision: 1,
            target: window.pid as u64,
        };
        let ticket = session
            .controller
            .arm_action(action, Mode::Act, before, 1, SimulatedResize)
            .unwrap();
        let permit = session.controller.authorize(ticket, before).unwrap();
        assert!(!session.next_ready());
        let decision = session.controller.observe(
            permit.id(),
            View {
                revision: 2,
                ..before
            },
            Some(1),
        );
        session.advance_verified(
            turn,
            approved,
            WindowTool::Wider { app: None },
            decision,
            "Verified width 800 → 880.",
        );
        let ready = session.take_next(turn, &goal).unwrap();
        assert!(session.take_next(turn, &goal).is_err());
        (ready, turn)
    }
    pub(super) fn date(&self) -> Option<time::Date> {
        self.date
    }
    pub(super) fn last_effect(&self) -> Option<Instant> {
        self.last_effect
    }
    pub(super) fn terminal(mut self) -> Self {
        self.terminal = true;
        self
    }
    pub(super) fn with_prior(mut self, prior: Vec<serde_json::Value>) -> Self {
        self.prior_results = prior;
        self
    }
    pub(super) fn with_background(mut self, background: bool) -> Self {
        self.background = background;
        self
    }
    pub(super) fn more_steps(&self) -> bool {
        !self.terminal
    }
    pub(super) fn check_takeover(&self, age: Option<u64>) -> Answer<()> {
        if self
            .last_effect
            .is_some_and(|at| age.is_none_or(|ms| u128::from(ms) <= at.elapsed().as_millis()))
        {
            return Err("Input changed during the task. Stopped before the next action.");
        }
        Ok(())
    }

    pub(super) fn check_window(&self, w: &WindowInfo, caps: &CapabilityReport) -> Answer<()> {
        focus::check_identity(&self.window, w)?;
        if (!self.background && !w.is_focused)
            || !caps.global_stop
            || !caps.window_listing
            || !caps.overlay
            || (caps.platform == "macos" && !caps.accessibility)
        {
            return Err("Window access or global Stop is unavailable. No follow-up was shared.");
        }
        Ok(())
    }
    // A new view can wait on row discovery, a Pi exchange or a previous
    // inspection. Recheck immediately before passing it to another reader.
    pub(super) async fn recheck(&self, rt: &Runtime, id: u64, expected: &WindowInfo) -> Answer<()> {
        let scope = Scope::from(expected);
        let (fresh, caps) = tauri::async_runtime::spawn_blocking(move || {
            let caps = native::capabilities();
            Desktop.resolve_window(scope).map(|w| (w, caps))
        })
        .await
        .map_err(|_| STALE)??;
        let s = lock_session(rt);
        let nav_title_allowed = self.allows_navigation_title_change()
            && fresh.app_name == expected.app_name
            && fresh.bounds == expected.bounds
            && (self.background || fresh.is_focused)
            && !fresh.title.trim().is_empty()
            && !native::privacy::sensitive(&fresh.title);
        if !s.current(id)
            || s.scope() != Some(scope)
            || (!expected.same_surface(&fresh) && !nav_title_allowed)
        {
            return Err(STALE);
        }
        if !nav_title_allowed {
            self.check_window(&fresh, &caps)?;
        } else if !caps.global_stop
            || !caps.window_listing
            || !caps.overlay
            || (caps.platform == "macos" && !caps.accessibility)
        {
            return Err("Window access or global Stop is unavailable. No follow-up was shared.");
        }
        self.check_takeover(native::physical_input_age_ms())
    }
    pub(super) fn prompt(&self) -> String {
        let results: Vec<_> = self
            .verified
            .iter()
            .map(|(tool, message)| json!({"tool":tool,"verified":message}))
            .collect();
        let constraint = if self.scroll.is_some() {
            "Verified scroll movement (act directly on any visible target control now, or if continuing to scroll immediately, continue on the same bar in the same direction)."
        } else {
            ""
        };
        let window_note = if self.total_verified > self.verified.len() {
            format!(
                " (showing latest {} of {} completed steps; earlier steps compressed below)",
                self.verified.len(),
                self.total_verified
            )
        } else {
            String::new()
        };
        let earlier = self
            .compressed_steps
            .summary()
            .map(|s| format!("\nEARLIER_VERIFIED_STEPS_SUMMARY: {s}"))
            .unwrap_or_default();
        let prior = if self.prior_results.is_empty() {
            String::new()
        } else {
            format!("\nVERIFIED_SCOPE_RESULTS: {}", json!(self.prior_results))
        };
        let miss = self
            .last_miss
            .as_deref()
            .map(|m| format!("\nPrior attempt notice: {m}"))
            .unwrap_or_default();
        let obs_note = self
            .tracker
            .note()
            .map(|n| format!("\n{n}"))
            .unwrap_or_default();
        format!("VERIFIED_STEPS{window_note} {}{earlier}{prior}\nOriginal request: {}\nCompleted steps: {}. {constraint} Act directly on any unhandled target control visible in the current view before scrolling, and decide what is still needed. Only report outcomes supported by receipts.{miss}{obs_note}",json!(results),self.goal,self.total_verified)
    }
    pub(super) fn seed_observation(&mut self, obs: &WindowObservation) {
        self.tracker.seed(obs);
    }
    pub(super) fn observe_window(&mut self, obs: &WindowObservation) {
        let last = self.verified.last().map(|(t, _)| t).cloned();
        self.tracker.observe(obs, last.as_ref());
    }
    pub(super) fn push_verified(&mut self, tool: WindowTool, message: String) {
        self.total_verified += 1;
        self.verified.push((tool, message));
        while self.verified.len() > ROLLING_WINDOW {
            let (old_tool, old_msg) = self.verified.remove(0);
            self.compressed_steps.record(&old_tool, &old_msg);
        }
    }
    /// True when the latest verified action in this task could legitimately
    /// trigger an asynchronous document/tab title update in the same window
    /// (such as pressing Return on a URL, opening a new tab, or clicking a link).
    pub(super) fn allows_navigation_title_change(&self) -> bool {
        self.verified.last().is_some_and(|(tool, _)| {
            matches!(
                tool,
                WindowTool::Press { .. }
                    | WindowTool::FocusField { .. }
                    | WindowTool::PressKey { .. }
                    | WindowTool::TypeText { .. }
                    | WindowTool::ClickPoint { .. }
                    | WindowTool::RightClickPoint { .. }
                    | WindowTool::DragPoint { .. }
                    | WindowTool::SelectTab { .. }
                    | WindowTool::Batch { .. }
            )
        })
    }

    /// Update the tracked window metadata after a verified in-window navigation
    /// or a same-process newly spawned foreground document window (such as
    /// `cmd+n` / `ctrl+n` or clicking `New Document` opening an `Untitled`
    /// window of the exact same `pid` and `app_name`), refusing bystander apps
    /// and sensitive/private titles.
    pub(super) fn update_window(&mut self, fresh: WindowInfo) {
        if fresh.pid == self.window.pid
            && fresh.app_name == self.window.app_name
            && !native::privacy::blocked_system_owner(&fresh.app_name)
            && fresh.bounds.is_valid()
            && !fresh.title.trim().is_empty()
            && !native::privacy::sensitive(&fresh.title)
            && (Scope::from(&fresh) == Scope::from(&self.window) || fresh.is_focused)
        {
            if fresh.id != self.window.id {
                self.scroll = None;
            }
            self.window = fresh;
        }
    }
    pub(super) fn has_room(&self) -> bool {
        true
    }
    pub(crate) fn allow(&self, proposal: &Plan) -> Answer<()> {
        let (tool, more) = match proposal {
            Plan::Answer { .. } | Plan::Clarify { .. } | Plan::GuideElement { .. } => return Ok(()),
            Plan::EditDraft { .. } => return Ok(()),
            Plan::WindowStep { tool } => (tool, true),
            Plan::WindowAction { tool } => (tool, false),
            _ => return Err(BLOCKED),
        };
        self.allow_tool(tool, more)
    }

    fn allow_tool(&self, tool: &WindowTool, _more: bool) -> Answer<()> {
        if let WindowTool::Batch { steps } = tool {
            if !(2..=5).contains(&steps.len())
                || !steps.iter().all(crate::agent::is_batchable_substep)
            {
                return Err(BLOCKED);
            }
            for step in steps {
                self.allow_tool(step, _more)?;
            }
            return Ok(());
        }
        if tool.width_app().is_some()
            || matches!(
                tool,
                WindowTool::Undo
                    | WindowTool::UndoResize
                    | WindowTool::RequestSearchScope { .. }
                    | WindowTool::ReadFolder { .. }
                    | WindowTool::ExportExcel { .. }
                    | WindowTool::EditText { .. }
            )
        {
            return Err(BLOCKED);
        }
        // Adjacent scroll repetitions (ignoring pure window resizes) require
        // the same bar, same direction, and an active scroll baseline. After an
        // intervening interactive step (such as clicking, toggling, typing, or
        // switching tabs), a fresh scroll sequence may begin.
        // Scroll-bar IDs never double as press/toggle targets.
        if scroll_tool(tool).is_some() {
            if let Some((last, _)) = self
                .verified
                .iter()
                .rev()
                .find(|(t, _)| !matches!(t, WindowTool::Wider { .. } | WindowTool::Narrower { .. }))
                .filter(|(t, _)| scroll_tool(t).is_some())
            {
                return (tool == last && self.scroll.is_some())
                    .then_some(())
                    .ok_or(BLOCKED);
            }
        } else if self
            .verified
            .iter()
            .any(|(old, _)| scroll_tool(old).is_some() && old.element_id() == tool.element_id())
        {
            return Err(BLOCKED);
        }
        Ok(())
    }

    // Recheck both the approved proposal and the newly resolved native
    // operation before minting its permit, including the final WindowAction.
    pub(super) fn check_dispatch(
        &self,
        tool: &WindowTool,
        window: &WindowInfo,
        operation: &native::SemanticOp,
    ) -> Answer<()> {
        self.allow_tool(tool, self.more_steps())?;
        focus::check_identity(&self.window, window)?;
        match (scroll_tool(tool), operation) {
            (Some((id, down)), native::SemanticOp::Scroll(op))
                if op.element.id == id && op.down == down =>
            {
                if let Some(previous) = self.scroll.as_deref() {
                    if &previous.0 != window || &previous.1 != op {
                        return Err(STALE);
                    }
                }
                Ok(())
            }
            (Some(_), _) | (_, native::SemanticOp::Scroll(_)) => Err(STALE),
            _ => Ok(()),
        }
    }

    /// Only called after a successful controller receipt. An unavailable
    /// follow-up reading (including an endpoint) disables repeated scroll.
    pub(super) fn remember_scroll(
        &mut self,
        before: Option<(WindowInfo, native::Scroll)>,
        after: Option<native::Scroll>,
    ) {
        self.scroll = before.zip(after).and_then(|((window, op), fresh)| {
            op.can_continue_at(&fresh)
                .then(|| Box::new((window, fresh)))
        });
    }

    pub(crate) fn scroll_scope(&self) -> crate::agent::ScrollScope {
        let Some((last, _)) = self
            .verified
            .iter()
            .rev()
            .find(|(t, _)| !matches!(t, WindowTool::Wider { .. } | WindowTool::Narrower { .. }))
            .filter(|(t, _)| scroll_tool(t).is_some())
        else {
            return crate::agent::ScrollScope::Any;
        };
        match (scroll_tool(last), self.scroll.is_some()) {
            (Some((bar, down)), true) => crate::agent::ScrollScope::Continue {
                bar: bar.to_owned(),
                down,
            },
            _ => crate::agent::ScrollScope::BlockedUntilAction,
        }
    }
}

fn scroll_tool(tool: &WindowTool) -> Option<(&str, bool)> {
    match tool {
        WindowTool::ScrollDown { element_id } => Some((element_id, true)),
        WindowTool::ScrollUp { element_id } => Some((element_id, false)),
        _ => None,
    }
}

/// Resolve the active post-action window for `before` after a verified mutation.
/// Preserves `before` when it remains focused, or adopts a unique newly focused
/// main window of the exact same `(pid, app_name)` (for example after `cmd+n` /
/// `ctrl+n` or clicking `New Document` opens a new document window). Refuses
/// unfocused windows, tiny utility popups, empty/sensitive titles, and other PIDs.
#[cfg(test)]
pub(super) fn resolve_post_action_window(
    before: &WindowInfo,
    prior_same_pid_ids: &[u64],
    windows: &[WindowInfo],
) -> Option<WindowInfo> {
    resolve_post_action_window_mode(before, prior_same_pid_ids, windows, false)
}

pub(super) fn resolve_post_action_window_mode(
    before: &WindowInfo,
    prior_same_pid_ids: &[u64],
    windows: &[WindowInfo],
    allow_background: bool,
) -> Option<WindowInfo> {
    let eligible = |w: &WindowInfo| {
        w.pid == before.pid
            && w.app_name == before.app_name
            && !native::privacy::blocked_system_owner(&w.app_name)
            && w.bounds.is_valid()
            && !w.title.trim().is_empty()
            && !native::privacy::sensitive(&w.title)
    };
    if let Some(same) = windows
        .iter()
        .find(|w| w.id == before.id && (w.is_focused || allow_background) && eligible(w))
    {
        let mut next = same.clone();
        if allow_background && !before.is_focused {
            next.is_focused = false;
        }
        return Some(next);
    }
    let is_main_frame = |w: &WindowInfo| w.bounds.width >= 240.0 && w.bounds.height >= 160.0;
    let spawned: Vec<&WindowInfo> = windows
        .iter()
        .filter(|w| {
            w.id != before.id
                && w.is_focused
                && eligible(w)
                && is_main_frame(w)
                && !prior_same_pid_ids.contains(&w.id)
        })
        .collect();
    if spawned.len() == 1 {
        return Some(spawned[0].clone());
    }
    if !spawned.is_empty() {
        return None;
    }
    let focused_same_pid: Vec<&WindowInfo> = windows
        .iter()
        .filter(|w| w.is_focused && eligible(w) && is_main_frame(w))
        .collect();
    (focused_same_pid.len() == 1).then(|| focused_same_pid[0].clone())
}

impl Session {
    pub(super) fn take_step(
        &mut self,
        turn: u64,
        tool: &WindowTool,
        w: &WindowInfo,
    ) -> Answer<Task> {
        if !self.current(turn) || self.scope() != Some(Scope::from(w)) {
            return Err(STALE);
        }
        let Some(Progress::Pending {
            turn: expected,
            task,
            tool: reviewed,
        }) = self.execution.window_task.take()
        else {
            return Err(STALE);
        };
        if turn != expected || tool != &reviewed {
            return Err(STALE);
        }
        focus::check_identity(&task.window, w)?;
        Ok(task)
    }

    // The caller settles a native controller receipt first. A late completion,
    // failure, mismatch or unknown outcome can never start the next turn.
    pub(super) fn advance_verified(
        &mut self,
        turn: u64,
        mut task: Task,
        tool: WindowTool,
        decision: Decision,
        message: &str,
    ) {
        if task.more_steps()
            && decision == Decision::Verified
            && self.current(turn)
            && self.scope() == Some(Scope::from(&task.window))
            && self.controller.state() == ControllerState::Idle
            && self.execution.window_task.is_none()
        {
            task.last_effect = Some(Instant::now());
            task.last_miss = None;
            task.last_missed_tool = None;
            task.missed = 0;
            task.push_verified(tool, message.to_owned());
            self.execution.window_task = Some(Progress::Ready {
                turn,
                task,
                until: Instant::now() + Duration::from_secs(30),
            });
        }
    }

    /// Park a bounded self-correction step ONLY when a control disappeared
    /// before any permit was armed (controller still Idle, no Stop or takeover,
    /// same approved window). Rejects repeating the identical dead tool and
    /// halts via a 3-strike circuit breaker across consecutive failures.
    pub(super) fn advance_recoverable(
        &mut self,
        turn: u64,
        mut task: Task,
        tool: &WindowTool,
        reason: &str,
    ) -> bool {
        if task.more_steps()
            && task.missed < 2
            && task.last_missed_tool.as_ref() != Some(tool)
            && self.current(turn)
            && self.scope() == Some(Scope::from(&task.window))
            && self.controller.state() == ControllerState::Idle
            && self.execution.window_task.is_none()
        {
            task.missed += 1;
            task.last_missed_tool = Some(tool.clone());
            task.last_effect = Some(Instant::now());
            task.last_miss = Some(format!(
                "Step {tool:?} did not run before dispatch ({reason}; strike {}/3). Inspect the fresh controls and pick a distinct current control or explain.",
                task.missed
            ));
            self.execution.window_task = Some(Progress::Ready {
                turn,
                task,
                until: Instant::now() + Duration::from_secs(30),
            });
            true
        } else {
            false
        }
    }

    pub(super) fn next_ready(&self) -> bool {
        let Some(Progress::Ready { turn, task, until }) = &self.execution.window_task else {
            return false;
        };
        self.current(*turn)
            && Instant::now() < *until
            && self.scope() == Some(Scope::from(&task.window))
            && !self.execution.issuing
            && self.execution.assist.is_none()
            && self.voice.handsfree.is_none()
            && self.target.capture.is_none()
            && self.execution.in_flight.is_none()
            && self.voice.live.is_none()
            && self.controller.state() == ControllerState::Idle
    }

    pub(super) fn take_next(&mut self, turn: u64, goal: &str) -> Answer<Task> {
        if !self.current(turn) || !self.next_ready() {
            return Err(STALE);
        }
        let Some(Progress::Ready { task, .. }) = self.execution.window_task.take() else {
            return Err(STALE);
        };
        if task.goal != goal {
            return Err(STALE);
        }
        Ok(task)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GOAL: &str = "Widen the window and then enable details";
    fn setup() -> (Session, u64, WindowInfo) {
        let mut s = Session::new();
        let w = assist::tests::target();
        let turn = s.begin_turn().unwrap();
        s.target.selected_window = Some(Scope::from(&w));
        s.execution.window_task = Some(Progress::Pending {
            turn,
            task: Task::new(GOAL, &w, None).unwrap(),
            tool: WindowTool::Wider { app: None },
        });
        (s, turn, w)
    }

    #[test]
    fn verified_controller_receipt_is_consumed_once_and_keeps_the_entire_goal() {
        let request = "Widen first. ".repeat(55) + "Then select the Blue Report.";
        let task = Task::new(&request, &assist::tests::target(), None).unwrap();
        let prompt = task.simulate_verified_resize();
        assert!(prompt.contains(&request));
        assert!(prompt.contains("Verified width"));
    }

    #[test]
    fn denied_readback_stays_locked_even_if_a_late_completion_arrives() {
        let (mut s, id, w) = setup();
        let task = s
            .take_step(id, &WindowTool::Wider { app: None }, &w)
            .unwrap();
        let turn = s.begin_assist_turn(id).unwrap();
        let action = s.alloc_id();
        let view = View {
            window: w.id,
            revision: 8,
            target: 12,
        };
        let ticket = s
            .controller
            .arm_action(action, Mode::Act, view, 1, SimulatedResize)
            .unwrap();
        let permit = s.controller.authorize(ticket, view).unwrap();
        s.stop_all();
        let unknown = s.controller.observe(
            permit.id(),
            View {
                revision: 9,
                ..view
            },
            None,
        );
        assert_eq!(unknown, Decision::Unknown);
        assert!(s.begin_turn().is_err());
        let late = s.controller.observe(
            permit.id(),
            View {
                revision: 10,
                ..view
            },
            Some(1),
        );
        assert_eq!(late, Decision::Verified);
        s.advance_verified(
            turn,
            task,
            WindowTool::Wider { app: None },
            late,
            "Late result",
        );
        assert!(!s.next_ready());
        assert!(s.take_next(turn, GOAL).is_err());
    }

    #[test]
    fn follow_up_stops_on_physical_input_or_unavailable_monitor() {
        let (mut s, id, w) = setup();
        let task = s
            .take_step(id, &WindowTool::Wider { app: None }, &w)
            .unwrap();
        let turn = s.begin_assist_turn(id).unwrap();
        s.advance_verified(
            turn,
            task,
            WindowTool::Wider { app: None },
            Decision::Verified,
            "Width verified",
        );
        let mut next = s.take_next(turn, GOAL).unwrap();
        next.last_effect = Some(Instant::now() - Duration::from_secs(3));
        assert!(next.check_takeover(Some(5000)).is_ok());
        assert!(next.check_takeover(Some(500)).is_err());
        assert!(next.check_takeover(None).is_err());
    }

    #[test]
    fn stop_denial_scope_loss_and_unknown_results_never_advance() {
        for mode in 0..9 {
            let (mut s, id, w) = setup();
            let task = s
                .take_step(id, &WindowTool::Wider { app: None }, &w)
                .unwrap();
            let turn = s.begin_assist_turn(id).unwrap();
            let decision = match mode {
                0 => Decision::Unknown,
                1 => Decision::Mismatch,
                2 => Decision::Cancelled,
                _ => Decision::Verified,
            };
            match mode {
                3 => s.stop_all(),
                4 => s.target.selected_window = None,
                5 => {
                    s.begin_turn().unwrap();
                }
                _ => {}
            }
            s.advance_verified(
                turn,
                task,
                WindowTool::Wider { app: None },
                decision,
                "Width verified",
            );
            match mode {
                6 => s.stop_all(),
                7 => assert!(s.take_next(turn, "Actually stop").is_err()),
                8 => {
                    if let Some(Progress::Ready { until, .. }) = &mut s.execution.window_task {
                        *until = Instant::now();
                    }
                }
                _ => {}
            }
            assert!(s.take_next(turn, GOAL).is_err());
        }
    }

    #[test]
    fn fresh_permission_and_one_verified_step_allow_only_a_distinct_next_tool() {
        let (mut s, id, w) = setup();
        assert!(s.take_next(id, GOAL).is_err());
        let task = s
            .take_step(id, &WindowTool::Wider { app: None }, &w)
            .unwrap();
        assert!(s
            .take_step(id, &WindowTool::Wider { app: None }, &w)
            .is_err());
        let turn = s.begin_assist_turn(id).unwrap();
        s.advance_verified(
            turn,
            task,
            WindowTool::Wider { app: None },
            Decision::Verified,
            "Changed width",
        );
        let mut next = s.take_next(turn, GOAL).unwrap();
        assert!(s.take_next(turn, GOAL).is_err());
        assert!(next.prompt().contains("Changed width"));
        let mut caps = CapabilityReport {
            platform: "macos",
            accessibility: true,
            window_listing: true,
            global_stop: true,
            overlay: true,
            screen_capture: false,
            input_post_allowed: false,
        };
        assert!(next.check_window(&w, &caps).is_ok());
        assert!(next
            .check_window(
                &WindowInfo {
                    is_focused: false,
                    ..w.clone()
                },
                &caps
            )
            .is_err());
        let bg_task = Task::new(GOAL, &w, None).unwrap().with_background(true);
        assert!(bg_task
            .check_window(
                &WindowInfo {
                    is_focused: false,
                    ..w.clone()
                },
                &caps
            )
            .is_ok());
        assert!(next
            .check_window(
                &WindowInfo {
                    title: "Other".into(),
                    ..w.clone()
                },
                &caps
            )
            .is_err());
        caps.accessibility = false;
        assert!(next.check_window(&w, &caps).is_err());
        assert!(next
            .allow(&Plan::OpenApp {
                app: "Other".into()
            })
            .is_err());
        assert!(next
            .allow(&Plan::WindowAction {
                tool: WindowTool::Wider { app: None }
            })
            .is_ok());
        assert!(next
            .allow(&Plan::WindowAction {
                tool: WindowTool::Undo
            })
            .is_err());
        assert!(next
            .allow(&Plan::WindowAction {
                tool: WindowTool::Narrower {
                    app: Some(w.app_name.clone())
                },
            })
            .is_err());
        let tool = WindowTool::Toggle {
            element_id: "details".into(),
        };
        assert!(next.allow(&Plan::WindowStep { tool: tool.clone() }).is_ok());
        next.push_verified(tool, "Details verified".into());
        // No artificial hard step cap: 25+ steps run cleanly while the prompt
        // keeps a rolling window of only the latest 20 verified steps.
        for i in 2..=26 {
            let step = WindowTool::SelectTab {
                element_id: format!("tab-{i}"),
            };
            assert!(next.allow(&Plan::WindowStep { tool: step.clone() }).is_ok());
            next.push_verified(step, format!("Tab {i} selected"));
        }
        assert_eq!(next.total_verified, 27);
        assert_eq!(next.verified.len(), ROLLING_WINDOW);
        let prompt = next.prompt();
        assert!(prompt.contains("latest 20 of 27 completed steps"));
        let (recent, earlier) = prompt
            .split_once("\nEARLIER_VERIFIED_STEPS_SUMMARY: ")
            .expect("compressed summary must appear past step 20");
        assert!(!recent.contains("Details verified"));
        assert!(earlier.contains("7 earlier verified steps"));
        assert!(earlier.contains("Details verified"));
        assert!(recent.contains("Tab 26 selected"));
        let last = WindowTool::SelectTab {
            element_id: "tab-27".into(),
        };
        assert!(next.allow(&Plan::WindowStep { tool: last.clone() }).is_ok());
        assert!(next.allow(&Plan::WindowAction { tool: last }).is_ok());

        // Navigation title evolution keeps the same window identity and rejects sensitive titles.
        caps.accessibility = true;
        let navigated = WindowInfo {
            title: "Red Bull Cliff Diving - YouTube".into(),
            ..w.clone()
        };
        next.update_window(navigated.clone());
        assert!(next.check_window(&navigated, &caps).is_ok());
        next.update_window(WindowInfo {
            title: "Sign in - Bank Password".into(),
            ..w.clone()
        });
        assert_eq!(next.window.title, navigated.title);

        // Clean pre-dispatch miss parks at most one self-correction retry.
        let mut s = Session::new();
        let turn = s.begin_turn().unwrap();
        s.target.selected_window = Some(Scope::from(&navigated));
        let retry_task = Task::new("Open the Red Bull video", &navigated, None).unwrap();
        let press = WindowTool::Press {
            element_id: "ax:stale".into(),
        };
        assert!(s.advance_recoverable(
            turn,
            retry_task,
            &press,
            "The observed control is no longer available."
        ));
        let resumed = s.take_next(turn, "Open the Red Bull video").unwrap();
        assert!(resumed.prompt().contains("Prior attempt notice:"));
        // Repeating the identical dead control is refused immediately.
        assert!(!s.advance_recoverable(
            turn,
            resumed,
            &press,
            "The observed control is no longer available."
        ));

        // Distinct fallback tools can recover twice before the 3-strike circuit breaker halts.
        let mut s_cb = Session::new();
        let turn_cb = s_cb.begin_turn().unwrap();
        s_cb.target.selected_window = Some(Scope::from(&navigated));
        let cb_task = Task::new("Open the Red Bull video", &navigated, None).unwrap();
        let alt1 = WindowTool::Press {
            element_id: "ax:stale-1".into(),
        };
        let alt2 = WindowTool::Press {
            element_id: "ax:stale-2".into(),
        };
        let alt3 = WindowTool::Press {
            element_id: "ax:stale-3".into(),
        };
        assert!(s_cb.advance_recoverable(turn_cb, cb_task, &alt1, "gone"));
        let cb_step2 = s_cb.take_next(turn_cb, "Open the Red Bull video").unwrap();
        assert!(s_cb.advance_recoverable(turn_cb, cb_step2, &alt2, "gone"));
        let cb_step3 = s_cb.take_next(turn_cb, "Open the Red Bull video").unwrap();
        assert!(!s_cb.advance_recoverable(turn_cb, cb_step3, &alt3, "gone"));

        // Arbitrary multi-window app document creation (`cmd+n` / `New Document`)
        // adopts a unique newly focused same-PID document window while rejecting
        // bystander PIDs, sensitive dialogs, and tiny floating palettes.
        let welcome = WindowInfo {
            id: 400,
            pid: 9100,
            app_name: "Sublime Text".into(),
            title: "Welcome".into(),
            bounds: Rect {
                x: 80.,
                y: 60.,
                width: 960.,
                height: 680.,
            },
            is_focused: false,
        };
        let spawned_doc = WindowInfo {
            id: 401,
            pid: 9100,
            app_name: "Sublime Text".into(),
            title: "untitled".into(),
            is_focused: true,
            ..welcome.clone()
        };
        assert_eq!(
            resolve_post_action_window(&welcome, &[400], &[welcome.clone(), spawned_doc.clone()]),
            Some(spawned_doc.clone())
        );
        // Bystander app stealing focus is never adopted.
        let bystander = WindowInfo {
            id: 500,
            pid: 9999,
            app_name: "Terminal".into(),
            title: "zsh".into(),
            is_focused: true,
            ..welcome.clone()
        };
        assert_eq!(
            resolve_post_action_window(&welcome, &[400], &[welcome.clone(), bystander]),
            None
        );
        // Sensitive/password sheet in the same PID is never adopted.
        let secret_sheet = WindowInfo {
            id: 402,
            title: "Enter Password".into(),
            ..spawned_doc.clone()
        };
        assert_eq!(
            resolve_post_action_window(&welcome, &[400], &[welcome.clone(), secret_sheet]),
            None
        );
    }
}
