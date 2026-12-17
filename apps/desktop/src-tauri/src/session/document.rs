//! B10. Pure transitions over local observations. An adapter must check the
//! exact permit again immediately before use. No UI, provider or disk calls.

pub(crate) mod transfer;
use super::{Answer, Session};
use crate::native::document::{
    verify_blank_document, DocumentAttempt, DocumentId, DocumentSnapshot,
};
use skydive_controller::{ActionPermit, Decision, Mode, View};
use std::ops::ControlFlow::{self, Break, Continue};

pub(super) fn arm_offer(s: &mut Session, id: u64, app: String) -> Answer<()> {
    // A smaller operation has its own permit. It never earns creation credit.
    if !s.current(id) || s.execution.issuing || s.reviews.pending_action.is_some() {
        return Err("The document request is no longer current.");
    }
    let mut task = Task::new(id, None);
    match task.advance(s, None, None) {
        Break(Status::Offer) => s.arm_launch(id, app),
        _ => Err("Document request changed. Please ask again."),
    }
}

// Recovery and launch are mutually exclusive choices. Neither a permission
// dialog nor the original review can issue a launch. The UI returns only
// the original wording and turn. The trusted plan supplies the app.
pub(super) fn accept_launch_only(s: &mut Session, id: u64, task: Option<&str>) -> Answer<()> {
    let pending = super::consent::take(s, id, task.ok_or(STALE)?)?;
    if !pending.launch_alternative || pending.kind != super::consent::Kind::Create {
        return Err(STALE);
    }
    let super::Plan::CreateDocument { app, .. } = pending.plan else {
        return Err(STALE);
    };
    arm_offer(s, id, app)
}

// Stable local handles. A menu label or key equivalent alone is insufficient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Launch,
    Focus,
    New,
    CreateBlank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Operation {
    application: u64,
    pid: Option<u32>,
    step: Step,
}

#[derive(Clone)]
struct Observation {
    docs: DocumentSnapshot,
    // Trusted observer correlates an intermediate app/chooser transition
    // to an issued operation. Never take this from a proposal or UI content.
    receipt_for: Option<u64>,
    window: u64,
    // Only an explicitly named app can be focused initially. A bystander
    // taking focus during an operation must never trigger focus recovery.
    foreground: bool,
    may_focus: bool,
    // True only after startup has settled and no unexpected dialog, template,
    // storage destination or incomplete control scan makes a write unsafe.
    safe: bool,
    new_item: Option<u64>,
    chooser: bool,
    blank_item: Option<u64>,
}

impl skydive_controller::ActionPolicy for Operation {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        match self.step {
            Step::Launch | Step::Focus | Step::New | Step::CreateBlank => {
                skydive_controller::RiskTier::Bounded
            }
        }
    }
}

impl Observation {
    fn next(&self, first: bool) -> Option<(Step, View)> {
        if !self.safe || !self.docs.complete {
            return None;
        }
        let (step, target) = match self.docs.pid {
            None if first
                && self.window == 0
                && self.docs.editors.is_empty()
                && self.docs.focused_editor.is_none()
                && !self.chooser =>
            {
                (Step::Launch, self.docs.application)
            }
            None | Some(0) => return None,
            _ if self.window == 0 => return None,
            _ if !self.foreground && first && self.may_focus => (Step::Focus, self.window),
            _ if !self.foreground => return None,
            _ if self.chooser => (Step::CreateBlank, self.blank_item?),
            _ => (Step::New, self.new_item?),
        };
        (target != 0).then_some((
            step,
            View {
                window: self.window,
                revision: self.docs.revision,
                target,
            },
        ))
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Status {
    Offer,
    Blocked,
    Stopped,
    Unknown,
    Verified(DocumentId),
}

struct Task {
    turn: u64,
    application: Option<u64>,
    baseline: Option<DocumentSnapshot>,
    pending: Option<(u64, Step, View)>,
    finished: bool,
    interrupted: bool,
}

impl Task {
    fn new(turn: u64, application: Option<u64>) -> Self {
        Self {
            turn,
            application,
            baseline: None,
            pending: None,
            finished: false,
            interrupted: false,
        }
    }

    // Only one permit leaves this function at a time. The next invocation
    // settles that receipt before considering a dependent operation.
    fn advance(
        &mut self,
        s: &mut Session,
        observed: Option<&Observation>,
        fresh: Option<&Observation>,
    ) -> ControlFlow<Status, ActionPermit<Operation>> {
        if self.finished {
            return Break(Status::Stopped);
        }
        let current = s.current(self.turn) && !self.interrupted;
        if self.pending.is_none() && !current {
            return Break(Status::Stopped);
        }
        let Some(application) = self.application else {
            self.finished = true;
            return Break(Status::Offer);
        };
        let valid = observed.filter(|o| {
            let mut seen = std::collections::BTreeSet::new();
            application != 0
                && o.docs.application == application
                && o.docs.complete
                && o.docs.revision != 0
                && !(o.chooser && o.docs.focused_editor.is_some())
                && o.docs.focused_editor.is_none_or(|id| id.window == o.window)
                && o.docs
                    .focused_editor
                    .is_none_or(|id| o.docs.editors.iter().any(|e| e.id == id))
                && o.docs
                    .editors
                    .iter()
                    .all(|e| e.id.document != 0 && e.id.window != 0 && seen.insert(e.id.document))
        });
        let first = self.baseline.is_none();
        if let Some((id, step, source)) = self.pending {
            // Uncertainty or takeover retires the continuation. A later
            // readback can settle the old receipt, but cannot restart work.
            self.interrupted = true;
            let Some(before) = self.baseline.as_ref() else {
                return Break(Status::Unknown);
            };
            let Some(now) = valid.filter(|o| {
                o.safe && o.foreground && o.window != 0 && o.docs.revision > source.revision
            }) else {
                return Break(Status::Unknown);
            };
            let Some(pid) = now
                .docs
                .pid
                .filter(|p| *p != 0 && before.pid.is_none_or(|old| old == *p))
            else {
                return Break(Status::Unknown);
            };
            let attempt = DocumentAttempt {
                operation: id,
                application,
                pid,
                baseline_revision: before.revision,
            };
            let verified = verify_blank_document(&attempt, before, &now.docs)
                .ok()
                .filter(|doc| doc.window == now.window && !now.chooser)
                .filter(|_| now.receipt_for.is_none_or(|receipt| receipt == id));
            // Only advance across an independently observed intermediate state.
            // In particular an unchanged editor after New is never permission
            // to send New again.
            let intermediate = match step {
                Step::Launch => true,
                Step::Focus => now.window == source.window,
                Step::New => now.chooser,
                Step::CreateBlank => false,
            } && now.receipt_for == Some(id)
                && now.docs.editors == before.editors;
            let readback = (verified.is_some() || intermediate).then_some(1);
            let receipt = View {
                revision: now.docs.revision,
                ..source
            };
            if s.controller.observe(id, receipt, readback) != Decision::Verified {
                return Break(Status::Unknown);
            }
            self.pending = None;
            if let Some(doc) = verified {
                self.finished = true;
                return Break(Status::Verified(doc));
            }
            self.interrupted = false;
        }
        // Stop can settle an already issued receipt, never begin another step.
        self.finished = true;
        if !current {
            return Break(Status::Stopped);
        }
        let Some(observed) = valid else {
            return Break(Status::Blocked);
        };
        let Some((step, source)) = observed.next(first) else {
            return Break(Status::Blocked);
        };
        let Some(check) = fresh else {
            return Break(Status::Blocked);
        };
        if check.docs.application != application
            || check.docs.pid != observed.docs.pid
            || check.chooser != observed.chooser
            || check.foreground != observed.foreground
            || check.receipt_for != observed.receipt_for
            || check.docs.editors != observed.docs.editors
            || check.docs.focused_editor != observed.docs.focused_editor
            || check.next(first) != Some((step, source))
        {
            return Break(Status::Blocked);
        }
        let id = s.alloc_id();
        let op = Operation {
            application,
            pid: observed.docs.pid,
            step,
        };
        let Some(ticket) = s.controller.arm_action(id, Mode::Act, source, 1, op) else {
            return Break(Status::Blocked);
        };
        let Ok(permit) = s.controller.authorize(ticket, source) else {
            return Break(Status::Blocked);
        };
        self.baseline = Some(observed.docs.clone());
        self.pending = Some((id, step, source));
        self.finished = false;
        Continue(permit)
    }
}

// A trial uses separate one-shot operations for launch, New and text entry.
// No later action can outlive a lost receipt, Stop or the creation deadline.
#[derive(serde::Serialize)]
#[serde(untagged)]
pub enum Applied {
    Done(String),
    #[cfg(target_os = "macos")]
    Access {
        id: u64,
        plan: Box<super::Plan>,
        review: Box<super::consent::Card>,
    },
}

pub(super) struct Job {
    #[cfg(target_os = "macos")]
    pub request: String,
    #[cfg(target_os = "macos")]
    pub app: String,
    pub turn: u64,
    pub until: super::Instant,
    pub open: crate::native::editor::Open,
    pub body: Option<String>,
}
struct Owner {
    rt: super::Runtime,
    turn: u64,
    start: super::Instant,
    until: super::Instant,
}
const STALE: &str = "Document request interrupted. Check the editor before continuing.";
const UNKNOWN: &str =
    "Editor result is uncertain. Inspect the window and reconcile. No step will be repeated.";
impl Owner {
    fn active(&self) -> bool {
        super::Instant::now() < self.until
            && super::lock_session(&self.rt).current(self.turn)
            && crate::native::physical_input_age_ms()
                .is_some_and(|age| u128::from(age) > self.start.elapsed().as_millis())
    }

    fn issue<Op: skydive_controller::ActionPolicy, T>(
        &self,
        op: Op,
        view: View,
        dispatch: impl FnOnce(ActionPermit<Op>, &dyn Fn() -> bool) -> Answer<Option<T>>,
    ) -> Answer<T> {
        if !self.active() {
            return Err(STALE);
        }
        let permit = {
            let mut s = super::lock_session(&self.rt);
            if !s.current(self.turn)
                || !s.execution.issuing
                || view.revision != s.execution.revision
            {
                return Err(STALE);
            }
            let id = s.alloc_id();
            let ticket = s
                .controller
                .arm_action(id, Mode::Act, view, 1, op)
                .ok_or(STALE)?;
            s.controller.authorize(ticket, view).map_err(|_| STALE)?
        };
        let id = permit.id();
        let result = dispatch(permit, &|| self.active());
        let evidence = match &result {
            Ok(Some(_)) => Some(1),
            Ok(None) => None,
            Err(_) => Some(0),
        };
        let mut s = super::lock_session(&self.rt);
        s.execution.revision += 1;
        let after = View {
            revision: s.execution.revision,
            ..view
        };
        let decision = s.controller.observe(id, after, evidence);
        match result {
            Err(reason) => Err(reason),
            Ok(Some(value)) if decision == Decision::Verified && s.current(self.turn) => Ok(value),
            _ => Err(UNKNOWN),
        }
    }
    fn revision(&self) -> u64 {
        super::lock_session(&self.rt).execution.revision
    }
    fn open(&self, open: crate::native::editor::Open) -> Answer<crate::native::editor::Ready> {
        let view = open.view(self.revision());
        self.issue(open, view, crate::native::editor::Open::execute)
    }
    fn finish(&self, ready: crate::native::editor::Ready, body: Option<String>) -> Answer<String> {
        use crate::native::editor::{Empty, Insert, Ready, Shortcut};
        #[cfg(target_os = "macos")]
        let ready = match ready {
            Ready::Startup(panel) => {
                let view = panel.view(self.revision());
                self.issue(panel, view, crate::native::editor::Startup::proceed)?
            }
            other => other,
        };
        let empty = match ready {
            #[cfg(target_os="macos")]
            Ready::NeedsAccess=>return Err("Pages is open. I need permission to control it. In Skydive Settings choose Review Pages Automation access, then retry. No document was created."),
            #[cfg(target_os="macos")]
            Ready::Startup(_)=>return Err(UNKNOWN),
            Ready::Document(op) => {
                let view = op.view();
                self.issue(op, view, Empty::create_document)?
            }
            Ready::New(op) => {
                let view = op.view(self.revision());
                self.issue(op, view, Shortcut::press_shortcut)?
            }
            Ready::Blank(empty) => empty,
        };
        let draft = empty.draft();
        let message = if let Some(body) = body {
            let op = empty.bind(body)?;
            let view = op.view(self.revision());
            self.issue(op, view, Insert::type_text)?;
            "The new unsaved draft matches the requested text."
        } else {
            "Your new blank editor is ready."
        };
        // A new editor supersedes any source-window grant, including a
        // browser shared for a summary. Only offer local selection. The
        // next task still requires a fresh user submission and edit review.
        let candidate = super::focus::Candidate::created(draft);
        let active = self.active();
        let mut s = super::lock_session(&self.rt);
        if s.current(self.turn) {
            s.target = Default::default();
            s.voice.voice_scope = None;
            s.history.clear();
            s.history_turn = None;
            s.reviews.undo = None;
            s.reviews.file_undo = None;
            if active {
                s.target.candidate = candidate;
            }
        }
        Ok(message.to_owned())
    }
}

// Only a verified launch that has not issued New can reach this review.
// Discard every prior window and permit. A fresh approval checks the
// running editor again. A missing creation receipt can never enter here.
#[cfg(target_os = "macos")]
fn automation_review(
    s: &mut Session,
    id: u64,
    request: &str,
    app: String,
    body: Option<String>,
) -> Answer<Applied> {
    if !s.current(id)
        || s.execution.issuing
        || s.controller.state() != skydive_controller::ControllerState::Idle
    {
        return Err(STALE);
    }
    let plan = super::Plan::CreateDocument { app, body };
    let mut review =
        super::consent::stage(s, id, request, &plan, super::consent::Kind::Create, None)?;
    review.blocker = Some(crate::native::editor::Blocker::PagesAutomation);
    Ok(Applied::Access {
        id,
        plan: Box::new(plan),
        review: Box::new(review),
    })
}

pub(super) async fn create_blank(rt: super::Runtime, turn: u64) -> Answer<Applied> {
    tauri::async_runtime::spawn_blocking(move || {
        let job = {
            let mut s = super::lock_session(&rt);
            if !s.current(turn) || s.execution.issuing {
                return Err(STALE);
            }
            let job = s.reviews.blank.take().ok_or(STALE)?;
            if job.turn != turn || super::Instant::now() >= job.until {
                return Err(STALE);
            }
            s.execution.issuing = true;
            job
        };
        let _guard = super::IssuingGuard { rt: rt.clone() };
        let owner = Owner {
            rt: rt.clone(),
            turn,
            start: super::Instant::now(),
            until: job.until,
        };
        std::thread::sleep(super::Duration::from_millis(750));
        let ready = owner.open(job.open);
        #[cfg(target_os = "macos")]
        if matches!(&ready, Ok(crate::native::editor::Ready::NeedsAccess)) {
            if !owner.active() {
                return Err(STALE);
            }
            drop(_guard);
            return automation_review(
                &mut super::lock_session(&rt),
                turn,
                &job.request,
                job.app,
                job.body,
            );
        }
        let outcome = ready.and_then(|r| owner.finish(r, job.body));
        super::lock_session(&rt).record_tool_result(turn, &outcome);
        outcome.map(Applied::Done)
    })
    .await
    .map_err(|_| UNKNOWN)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::document::{Editor, Origin};

    struct Fake {
        session: Session,
        task: Task,
        scene: Observation,
        log: Vec<Step>,
    }

    impl Fake {
        fn new(pid: Option<u32>) -> Self {
            let mut session = Session::new();
            let id = session.begin_turn().unwrap();
            let task = Task::new(id, Some(10));
            let scene = Observation {
                docs: DocumentSnapshot {
                    application: 10,
                    pid,
                    revision: 1,
                    complete: true,
                    focused_editor: None,
                    editors: vec![],
                },
                receipt_for: None,
                window: if pid.is_some() { 30 } else { 0 },
                foreground: pid.is_some(),
                may_focus: false,
                safe: true,
                new_item: Some(44),
                chooser: false,
                blank_item: None,
            };
            Self {
                session,
                task,
                scene,
                log: vec![],
            }
        }

        fn poll(&mut self) -> ControlFlow<Status, u64> {
            let permit =
                self.task
                    .advance(&mut self.session, Some(&self.scene), Some(&self.scene))?;
            let id = permit.id();
            let op = permit.into_operation();
            assert_eq!(op.application, self.scene.docs.application);
            assert_eq!(op.pid, self.scene.docs.pid);
            self.log.push(op.step);
            Continue(id)
        }

        fn blank(&mut self, id: u64) -> DocumentId {
            let doc = DocumentId {
                window: 99,
                document: 8,
            };
            self.scene.docs.revision += 1;
            self.scene.receipt_for = Some(id);
            self.scene.docs.pid = Some(22);
            self.scene.docs.editors.push(Editor {
                id: doc,
                version: 1,
                origin: Origin::CreatedBy(id),
                blank: true,
                editable: true,
                unsaved: true,
            });
            self.scene.docs.focused_editor = Some(doc);
            self.scene.window = doc.window;
            self.scene.foreground = true;
            self.scene.chooser = false;
            doc
        }
    }

    #[test]
    fn cold_launch_can_finish_without_new() {
        let mut app = Fake::new(None);
        let launch = app.poll().continue_value().unwrap();
        let id = app.blank(launch);
        assert_eq!(app.poll(), Break(Status::Verified(id)));
        assert_eq!(app.poll(), Break(Status::Stopped));
        assert_eq!(app.log, [Step::Launch]);
    }

    #[test]
    fn focus_new_and_blank_choice_each_take_one_permit() {
        let mut app = Fake::new(Some(22));
        app.scene.foreground = false;
        app.scene.may_focus = true;
        let focus = app.poll().continue_value().unwrap();
        app.scene.docs.revision += 1;
        app.scene.foreground = true;
        app.scene.receipt_for = Some(focus);
        let new = app.poll().continue_value().unwrap();
        app.scene.docs.revision += 1;
        app.scene.chooser = true;
        app.scene.blank_item = Some(72);
        app.scene.receipt_for = Some(new);
        let create = app.poll().continue_value().unwrap();
        assert!(focus < new && new < create);
        let id = app.blank(create);
        assert_eq!(app.poll(), Break(Status::Verified(id)));
        assert_eq!(app.log, [Step::Focus, Step::New, Step::CreateBlank]);
    }

    #[test]
    fn unsafe_defaults_unknown_templates_and_lost_focus_do_not_write() {
        for case in 0..5 {
            let mut app = Fake::new(Some(22));
            match case {
                0 => app.scene.safe = false,
                1 => app.scene.chooser = true,
                2 => app.scene.foreground = false,
                3 => app.scene.docs.complete = false,
                _ => app.scene.new_item = None,
            }
            assert_eq!(app.poll(), Break(Status::Blocked));
            assert!(app.log.is_empty());
        }
        let mut app = Fake::new(Some(22));
        let mut stolen = app.scene.clone();
        stolen.docs.pid = Some(27);
        assert!(matches!(
            app.task
                .advance(&mut app.session, Some(&app.scene), Some(&stolen)),
            Break(Status::Blocked)
        ));
        assert!(app.log.is_empty());
    }

    #[test]
    fn stop_blocks_dispatch_and_pending_receipts_do_not_replay() {
        let mut app = Fake::new(Some(22));
        app.session.stop_all();
        assert_eq!(app.poll(), Break(Status::Stopped));
        assert!(app.log.is_empty());

        let mut app = Fake::new(Some(22));
        let new = app.poll().continue_value().unwrap();
        app.session.stop_all();
        app.scene.docs.revision += 1;
        assert_eq!(app.poll(), Break(Status::Unknown));
        assert!(app.session.begin_turn().is_err());
        let id = app.blank(new);
        assert_eq!(app.poll(), Break(Status::Verified(id)));
        assert_eq!(app.poll(), Break(Status::Stopped));
        assert_eq!(app.log, [Step::New]);
    }

    #[test]
    fn unrelated_or_late_intermediate_receipt_never_continues_after_stop() {
        let mut app = Fake::new(None);
        let launch = app.poll().continue_value().unwrap();
        app.scene.docs.pid = Some(22);
        app.scene.docs.revision += 1;
        app.scene.window = 30;
        app.scene.foreground = true;
        app.scene.receipt_for = Some(launch + 1);
        assert_eq!(app.poll(), Break(Status::Unknown));
        app.session.stop_all();
        app.scene.docs.revision += 1;
        app.scene.receipt_for = Some(launch);
        assert_eq!(app.poll(), Break(Status::Stopped));
        assert_eq!(app.log, [Step::Launch]);
    }

    #[test]
    fn a_bystander_temporarily_taking_focus_retires_follow_up_actions() {
        let mut app = Fake::new(Some(22));
        let id = app.poll().continue_value().unwrap();
        app.scene.docs.revision += 1;
        app.scene.chooser = true;
        app.scene.blank_item = Some(92);
        app.scene.receipt_for = Some(id);
        app.scene.foreground = false;
        assert_eq!(app.poll(), Break(Status::Unknown));
        app.scene.docs.revision += 1;
        app.scene.foreground = true;
        assert_eq!(app.poll(), Break(Status::Stopped));
        assert_eq!(app.log, [Step::New]);
    }

    #[test]
    fn a_chooser_or_conflicting_receipt_cannot_look_like_a_blank_document() {
        for conflicting in [true, false] {
            let mut app = Fake::new(Some(22));
            let request = app.poll().continue_value().unwrap();
            app.blank(request);
            if conflicting {
                app.scene.receipt_for = Some(request + 1);
            } else {
                app.scene.chooser = true;
            }
            assert_eq!(app.poll(), Break(Status::Unknown));
            assert_eq!(app.log, [Step::New]);
            assert!(app.session.begin_turn().is_err());
        }
    }

    #[test]
    fn warm_tab_preserves_unsaved_work_and_never_counts_a_restored_editor() {
        for restored in [true, false] {
            let mut app = Fake::new(Some(22));
            app.blank(75);
            app.scene.docs.editors[0].id.document = 7;
            app.scene.docs.editors[0].blank = false;
            app.scene.docs.focused_editor = Some(app.scene.docs.editors[0].id);
            let new = app.poll().continue_value().unwrap();
            let doc = app.blank(new);
            if restored {
                app.scene.docs.editors[1].origin = Origin::Restored;
            }
            let outcome = if restored {
                Status::Unknown
            } else {
                Status::Verified(doc)
            };
            assert_eq!(app.poll(), Break(outcome));
            assert_eq!(app.log, [Step::New]);
        }
    }

    #[test]
    fn existing_chooser_and_duplicate_editors_never_send_new() {
        let mut app = Fake::new(Some(22));
        app.scene.chooser = true;
        app.scene.blank_item = Some(92);
        let create = app.poll().continue_value().unwrap();
        app.blank(create);
        app.blank(create);
        app.scene.docs.editors[1].id.document += 1;
        assert_eq!(app.poll(), Break(Status::Unknown));
        assert!(app.session.begin_turn().is_err());
        assert_eq!(app.log, [Step::CreateBlank]);
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn after_launch_only_a_current_pre_new_receipt_can_request_automation() {
    let mut s = Session::new();
    let id = s.begin_turn().unwrap();
    let text = "open a new document on pages";
    let reply = automation_review(&mut s, id, text, "Pages".into(), None).unwrap();
    let json = serde_json::to_value(reply).unwrap();
    assert_eq!(json["review"]["blocker"]["kind"], "pages_automation");
    assert_eq!(json["plan"]["kind"], "create_document");
    assert!(s.reviews.blank.is_none() && s.reviews.pending_action.is_none());
    assert!(!s.reviews.consent.as_ref().unwrap().launch_alternative);
    s.stop_all();
    assert!(automation_review(&mut s, id, text, "Pages".into(), None).is_err());
    let id = s.begin_turn().unwrap();
    let view = View {
        revision: 1,
        window: 1,
        target: 1,
    };
    assert!(s.controller.arm(id, Mode::Act, view, 1));
    assert_eq!(s.controller.dispatch(id, view), Decision::Permit);
    assert!(automation_review(&mut s, id, text, "Pages".into(), None).is_err());
    assert!(s.reviews.consent.is_none());
}
