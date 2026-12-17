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
) -> Answer<document::Applied> {
    overlay::hide(app);
    let rt = Arc::clone(state);
    let handle = app.clone();
    let task = {
        let mut s = lock_session(state);
        if !s.current(id) {
            return Err("Launch expired.");
        }
        if reviewed_task.is_none() {
            s.execution.agent.as_ref().map(|w| w.task.clone())
        } else {
            s.execution.agent = None;
            None
        }
    };
    tokio::spawn(async move {
        let dispatch = rt.clone();
        let receipt = tokio::task::spawn_blocking(move || {
            dispatch_launch(&dispatch, id, reviewed_task.as_deref())
        })
        .await
        .map_err(|_| "Launch interrupted. Check its outcome before retrying.")?;
        let Some(task) = task else {
            return receipt.map(|app| {
                document::Applied::Done(format!("{} · window verified", goal::display_name(&app)))
            });
        };
        let cfg = {
            let s = lock_session(&rt);
            if !s.current(id) || s.controller.state() != ControllerState::Idle {
                return receipt.map(|app| {
                    document::Applied::Done(format!(
                        "{} · window verified",
                        goal::display_name(&app)
                    ))
                });
            }
            s.settings.clone()
        };
        let mut bridge = pi::Bridge::for_task(&rt, &handle, id)?;
        let mut observation = pi::tools::Receipt::new(&rt, id, &receipt);
        let result = pi::tools::drive(
            &task,
            serde_json::json!({"operation":"open_app","application":receipt.as_ref().ok()}),
            &mut observation,
            &mut bridge,
            &*cfg,
        )
        .await;
        let mut s = lock_session(&rt);
        if !s.current(id) {
            return Err("Task stopped.");
        }
        s.execution.pi = None;
        result.map(document::Applied::Agent)
    })
    .await
    .map_err(|_| "Launch interrupted. Inspect the application.")?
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
    let has_continuation = s.execution.launch_task.is_some();
    let attach_target = if outcome == Decision::Verified
        && !has_continuation
        && name != launcher::REPORTS_REQUEST
        && !smoke_requested()
    {
        observed_target.clone()
    } else {
        None
    };
    s.settle_launch_task(id, outcome, observed_target);
    let attach_rev = s.execution.revision + 1;
    if !s.current(id) {
        return Err("Launch interrupted. Check whether the application opened.");
    }
    let result = match requested {
        Err(reason) => Err(reason),
        Ok(_) if outcome == Decision::Verified => Ok(name),
        Ok(_) => Err("Launch outcome unknown. Check the app before continuing."),
    };
    s.record_tool_result(
        id,
        &result
            .as_ref()
            .map(|name| format!("Window verified · {name}"))
            .map_err(|e| *e),
    );
    drop(s);
    // For a direct launch (without an explicit launch-continuation review),
    // attach the newly verified foreground window so follow-up commands carry context.
    if result.is_ok() {
        if let Some(win) = attach_target {
            if let Ok(obs) = Desktop.snapshot(Scope::from(&win), attach_rev) {
                if obs.check_disclosure().is_ok() {
                    let mut s = lock_session(rt);
                    if s.current(id) && s.target.selected_window.is_none() {
                        s.execution.revision = s.execution.revision.max(obs.revision);
                        s.target.selected_window = Some(Scope::from(&obs.window));
                        s.target.last_window_bounds = Some(obs.window.bounds);
                        s.target.last_observation = Some(obs);
                        s.target.resource_window = true;
                    }
                }
            }
        }
    }
    result
}
