//! Native editor authorities. Tool selection belongs to the shared Pi loop.
mod device;

pub(crate) mod transfer;
use super::{pi, Answer, Session};
use skydive_controller::{ActionPermit, Decision, Mode, View};
pub(super) fn arm_offer(s: &mut Session, id: u64, app: String) -> Answer<()> {
    // A smaller operation has its own permit. It never earns creation credit.
    if !s.current(id) || s.execution.issuing || s.reviews.pending_action.is_some() {
        return Err("The document request is no longer current.");
    }
    s.arm_launch(id, app)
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

// A trial uses separate one-shot operations for launch, New and text entry.
// No later action can outlive a lost receipt, Stop or the creation deadline.
#[derive(serde::Serialize)]
#[serde(untagged)]
pub enum Applied {
    Agent(pi::tools::Report),
    Done(String),
    #[cfg(target_os = "macos")]
    Access {
        id: u64,
        plan: Box<super::Plan>,
        review: Box<super::consent::Card>,
    },
}

pub(super) struct Job {
    pub request: String,
    pub app: String,
    pub turn: u64,
    pub until: super::Instant,
    pub open: crate::native::editor::Open,
    pub body: Option<String>,
}
#[derive(Clone)]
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
    fn remember(&self, draft: crate::native::editor::Draft) {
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

pub(super) async fn create_blank(
    app: super::AppHandle,
    rt: super::Runtime,
    turn: u64,
) -> Answer<Applied> {
    // Preserve the receipt owner even if the caller closes the composer.
    tokio::spawn(async move {
        let (job, guard) = {
            let mut s = super::lock_session(&rt);
            if !s.current(turn) || s.execution.issuing {
                return Err(STALE);
            }
            let job = s.reviews.blank.take().ok_or(STALE)?;
            if job.turn != turn || super::Instant::now() >= job.until {
                return Err(STALE);
            }
            s.execution.issuing = true;
            (job, super::IssuingGuard { rt: rt.clone() })
        };
        device::execute(&app, &rt, job, guard).await
    })
    .await
    .map_err(|_| UNKNOWN)?
}

#[cfg(test)]
mod tests;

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
