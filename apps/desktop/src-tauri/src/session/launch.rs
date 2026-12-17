//! Arm direct and reviewed launches on their original turn. Finish the
//! controller receipt even if a request is interrupted or its caller leaves.
use super::*;

impl Session {
    pub(super) fn arm_launch(&mut self, id: u64, name: String) -> Answer<()> {
        let view = View {
            window: 0,
            revision: self.execution.revision,
            target: hash_str(&name),
        };
        let ticket = self
            .controller
            .arm_action(id, Mode::Act, view, 1, launcher::Launch(name))
            .ok_or("Controller busy. Reconcile before launching.")?;
        self.reviews.pending_action =
            Some((id, ticket, view, Instant::now() + Duration::from_secs(30)));
        Ok(())
    }
}

struct Launcher<'a> {
    session: &'a Runtime,
    id: u64,
}
impl InputActuator for Launcher<'_> {
    type Op = launcher::Launch;
    type Receipt = Answer<launcher::Receipt>;
    fn execute(&mut self, permit: ActionPermit<launcher::Launch>) -> Self::Receipt {
        launcher::execute(permit, || lock_session(self.session).current(self.id))
    }
}

pub(super) async fn execute_launch(
    app: &AppHandle,
    state: &Runtime,
    id: u64,
    reviewed_task: Option<String>,
) -> Answer<String> {
    overlay::hide(app);
    let rt = Arc::clone(state);
    // The worker owns the guard and the receipt. Losing the IPC caller must not
    // lose reconciliation or release authority while the action is in progress.
    tauri::async_runtime::spawn_blocking(move || dispatch_launch(&rt, id, reviewed_task.as_deref()))
        .await
        .map_err(|_| "Launch interrupted. Check its outcome before retrying.")?
}

fn dispatch_launch(rt: &Runtime, id: u64, reviewed_task: Option<&str>) -> Answer<String> {
    let before = Desktop.windows();
    let (permit, view) = {
        let mut s = lock_session(rt);
        if s.reviews
            .consent
            .as_ref()
            .is_some_and(|p| p.launch_alternative)
        {
            document::accept_launch_only(&mut s, id, reviewed_task)?;
        } else {
            s.check_launch_review(id, reviewed_task)?;
        }
        let (issued, ticket, view, expires) =
            s.reviews.pending_action.take().ok_or("Proposal expired.")?;
        if issued != id || Instant::now() >= expires {
            s.controller.cancel_through(id);
            return Err("Proposal expired. Ask again.");
        }
        let current = View {
            revision: s.execution.revision,
            ..view
        };
        let permit = s
            .controller
            .authorize(ticket, current)
            .map_err(|d| d.as_str())?;
        s.execution.issuing = true;
        (permit, view)
    };
    let _guard = IssuingGuard { rt: rt.clone() };
    let name = permit.operation().0.clone();
    let requested = Launcher { session: rt, id }.execute(permit);
    let (evidence, observed_target) = match &requested {
        Ok(receipt) => receipt.observe(&before, || lock_session(rt).current(id)),
        // Rejection before the platform launcher attempted any action.
        Err(_) => (Some(0), None),
    };
    let mut s = lock_session(rt);
    s.execution.revision += 1;
    let after = View {
        revision: s.execution.revision,
        ..view
    };
    let outcome = s.controller.observe(id, after, evidence);
    s.settle_launch_task(id, outcome, observed_target);
    if !s.current(id) {
        return Err("Launch interrupted. Check whether the application opened.");
    }
    let result=match requested {
            Err(reason)=>Err(reason),
            Ok(_) if outcome==Decision::Verified=> Ok(format!("{} is open.",goal::display_name(&name))),
            Ok(_)=>Err("I couldn’t verify the app window. Check whether it opened before continuing. I won’t launch it again."),
        };
    s.record_tool_result(id, &result);
    result
}
