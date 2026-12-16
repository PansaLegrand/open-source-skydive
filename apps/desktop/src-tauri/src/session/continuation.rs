//! Carry an original request across one verified app launch. Only an
//! explicit review may disclose the new scope. No effect can be chained.
use super::*;

const EXPIRED: &str = "This launch review expired or changed. Choose the window again.";
const LIMIT: Duration = Duration::from_secs(60);

pub(super) struct LaunchTask {
    turn: u64,
    request: String,
    request_date: Option<time::Date>,
    target: Option<(WindowInfo, Instant)>,
}

impl LaunchTask {
    pub(super) fn new(turn: u64, request: &str, request_date: Option<time::Date>) -> Self {
        Self {
            turn,
            request: request.into(),
            request_date,
            target: None,
        }
    }
}

impl Session {
    pub(super) fn settle_launch_task(
        &mut self,
        id: u64,
        outcome: Decision,
        window: Option<WindowInfo>,
    ) {
        if !self.current(id) {
            return;
        }
        if let Some(task) = self.launch_task.as_mut().filter(|t| t.turn == id) {
            if outcome == Decision::Verified {
                if let Some(window) = window {
                    task.target = Some((window, Instant::now() + LIMIT));
                    return;
                }
            }
            self.launch_task = None;
        }
    }
    pub(super) fn continuation_window(&self) -> Option<&WindowInfo> {
        let task = self.launch_task.as_ref()?;
        let (w, expires) = task.target.as_ref()?;
        (self.current(task.turn)
            && Instant::now() < *expires
            && !self.issuing
            && self.controller.state() == ControllerState::Idle)
            .then_some(w)
    }
    pub(super) fn accept_continuation(
        &mut self,
        turn: u64,
        request: &str,
    ) -> Answer<(WindowInfo, Option<time::Date>)> {
        if !self.current(turn)
            || self.capture.is_some()
            || self.handsfree.is_some()
            || self.in_flight.is_some()
        {
            return Err(EXPIRED);
        }
        let w = self.continuation_window().ok_or(EXPIRED)?.clone();
        let task = self.launch_task.take().ok_or(EXPIRED)?;
        if task.request != request {
            return Err(EXPIRED);
        }
        Ok((w, task.request_date))
    }
}

pub(crate) fn prompt(request: &str) -> String {
    format!("VERIFIED_LAUNCH. The app is open. This is a read-only follow-up to the original request. Use only current observed IDs. Return guide_element or clarify for the next visible step, or answer with a precise blocker. No new launch, inspection, change or claim of reading an unseen report. Original request: {request}")
}

pub(crate) fn check(plan: &Plan) -> Answer<()> {
    match plan {
        Plan::Answer { .. } | Plan::GuideElement { .. } | Plan::Clarify { .. } => Ok(()),
        _ => Err("The app opened, but the next step needs a separate request. Nothing else ran."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TASK: &str = "Open my browser, find yesterday’s sales report and summarize it in Word.";
    fn launch() -> (Session, u64) {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        s.launch_task = Some(LaunchTask::new(
            id,
            TASK,
            Some(time::Date::from_calendar_date(2025, time::Month::December, 31).unwrap()),
        ));
        (s, id)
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
        let (w, date) = s.accept_continuation(id, TASK).unwrap();
        assert_eq!(date.unwrap().to_string(), "2025-12-31");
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
                3 => s.launch_task.as_mut().unwrap().target.as_mut().unwrap().1 = Instant::now(),
                4 => assert!(s.accept_continuation(id, "other").is_err()),
                _ => {}
            }
            assert!(s.accept_continuation(id, TASK).is_err());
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
                tool: agent::WindowTool::Wider,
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
