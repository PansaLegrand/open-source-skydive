//! Adapter for an approved, isolated browser. No sequencing or response composition.
use super::*;
use agent::toolbox::{Snapshot, Verb};
use native::browser::search::{Action, Operation};
use pi::tools::{self, Device, Planner};
use serde_json::json;
#[derive(Clone)]
pub(super) struct SessionRun<P> {
    pub rt: Runtime,
    pub turn: u64,
    pub goal: Goal,
    pub task: String,
    pub uninterrupted: P,
}
impl<P: Fn() -> bool + Clone + Send + 'static> SessionRun<P> {
    fn current(&self) -> bool {
        (self.uninterrupted)() && lock_session(&self.rt).current(self.turn)
    }
    fn issue(&self, driver: &mut impl Driver, op: Operation) -> Answer<Observation> {
        self.issue_scoped(driver, op, &|_| Ok(()))
    }

    fn issue_scoped(
        &self,
        driver: &mut impl Driver,
        op: Operation,
        step_scope: &dyn Fn(bool) -> Answer<()>,
    ) -> Answer<Observation> {
        let posts_input = matches!(
            op.action(),
            Action::FocusField | Action::FillField | Action::SubmitForm
        );
        if posts_input {
            step_scope(true)?;
        }
        let before = op.before();
        let current = || self.current();
        if !current() || driver.observe(&self.goal)? != *before || !current() {
            if posts_input {
                let _ = step_scope(false);
            }
            return Err(CHANGED);
        }
        let (permit, view, action) = {
            let mut s = lock_session(&self.rt);
            if !s.current(self.turn) || !(self.uninterrupted)() || !s.execution.issuing {
                drop(s);
                if posts_input {
                    let _ = step_scope(false);
                }
                return Err(CHANGED);
            }
            let action = s.alloc_id();
            s.execution.revision += 1;
            let view = View {
                window: before.tab,
                revision: s.execution.revision,
                target: before.field,
            };
            let ticket = s
                .controller
                .arm_action(action, Mode::Act, view, 1, op.clone())
                .ok_or(STALE)?;
            (
                s.controller
                    .authorize(ticket, view)
                    .map_err(|d| d.as_str())?,
                view,
                action,
            )
        };
        let sent = driver.perform(permit, &current);
        if posts_input {
            let _ = step_scope(false);
        }
        // Reconcile even if the IPC requester stopped or dispatch was uncertain.
        let observed = driver.readback(&op, &current);
        let mut s = lock_session(&self.rt);
        s.execution.revision += 1;
        let after = View {
            revision: s.execution.revision,
            ..view
        };
        let proof = match &observed {
            Ok(o) => Some(u64::from(op.verified(o))),
            Err(e) if *e == UNKNOWN => None,
            Err(_) => Some(0),
        };
        let decision = s.controller.observe(action, after, proof);
        if !s.current(self.turn) || !(self.uninterrupted)() {
            return Err(CHANGED);
        }
        if decision != Decision::Verified {
            return Err(sent.err().or_else(|| observed.err()).unwrap_or(UNKNOWN));
        }
        sent?;
        observed
    }

    #[cfg(test)]
    pub async fn run<D: Driver + Send + 'static>(
        &self,
        driver: Arc<Mutex<D>>,
        worker: &mut impl Channel,
        planner: &impl Planner,
    ) -> Answer<tools::Report> {
        let mut resource = Tab {
            run: self.clone(),
            driver,
            obs: Observation::start(),
        };
        let scope = json!({"host":self.goal.host(),"approved_query":self.goal.query(),"isolated_window":true});
        tools::drive(&self.task, scope, &mut resource, worker, planner).await
    }

    /// Execute the approved public search's deterministic native sub-steps
    /// (`OpenWindow → Navigate → FillField → SubmitForm`) with a separate
    /// single-use controller permit, takeover check, and independent readback
    /// for every step, then hand the verified `Results` state to Pi so it can
    /// resume the parent goal or answer without 4 redundant 1-option LLM turns.
    #[cfg(test)]
    pub async fn run_direct<D: Driver + Send + 'static>(
        &self,
        driver: Arc<Mutex<D>>,
        worker: &mut impl Channel,
        planner: &impl Planner,
    ) -> Answer<tools::Report> {
        self.run_direct_scoped(driver, worker, planner, |_| Ok(()))
            .await
    }

    pub async fn run_direct_scoped<D, S>(
        &self,
        driver: Arc<Mutex<D>>,
        worker: &mut impl Channel,
        planner: &impl Planner,
        step_scope: S,
    ) -> Answer<tools::Report>
    where
        D: Driver + Send + 'static,
        S: Fn(bool) -> Answer<()> + Send + 'static,
    {
        let native = self.clone();
        let device = driver.clone();
        let obs = tokio::task::spawn_blocking(move || {
            let mut obs = Observation::start();
            for action in [
                Action::OpenWindow,
                Action::Navigate,
                Action::FillField,
                Action::SubmitForm,
            ] {
                if !native.current() {
                    return Err(CHANGED);
                }
                let op = action.bind(&obs, &native.goal).ok_or(STALE)?;
                let mut d = device.lock().map_err(|_| UNKNOWN)?;
                obs = native.issue_scoped(&mut *d, op, &step_scope)?;
            }
            Ok(obs)
        })
        .await
        .map_err(|_| UNKNOWN)??;
        let mut resource = Tab {
            run: self.clone(),
            driver,
            obs,
        };
        let scope = json!({"host":self.goal.host(),"approved_query":self.goal.query(),"isolated_window":true});
        tools::drive(&self.task, scope, &mut resource, worker, planner).await
    }
}

struct Tab<D, P> {
    run: SessionRun<P>,
    driver: Arc<Mutex<D>>,
    obs: Observation,
}
const ACTIONS: &[(Verb, Action)] = &[
    (Verb::OpenWindow, Action::OpenWindow),
    (Verb::Navigate, Action::Navigate),
    (Verb::FocusField, Action::FocusField),
    (Verb::FillField, Action::FillField),
    (Verb::SubmitForm, Action::SubmitForm),
];
impl<D: Driver + Send + 'static, P: Fn() -> bool + Clone + Send + 'static> Device for Tab<D, P> {
    fn current(&self) -> bool {
        self.run.current()
    }
    fn snapshot(&self) -> Snapshot {
        let facts = match self.obs.state {
            Phase::Start => json!({"window":"absent"}),
            Phase::Blank => json!({"window":"blank private tab"}),
            Phase::Home | Phase::Focus => {
                json!({"reviewed_site":true,"search_field":"empty","focused":self.obs.state==Phase::Focus})
            }
            Phase::Fill => json!({"reviewed_site":true,"search_field":"matches approved query"}),
            Phase::Results => {
                return Snapshot::verified(
                    json!({"new_results_page":true,"query_matches":true,"visible_result_links":true}),
                )
            }
        };
        let mut tools = vec![Verb::Observe];
        tools.extend(
            ACTIONS
                .iter()
                .filter(|(_, action)| action.bind(&self.obs, &self.run.goal).is_some())
                .map(|(verb, _)| *verb),
        );
        Snapshot::working(facts, tools)
    }
    async fn perform(&mut self, verb: Verb) -> Answer<()> {
        let native = self.run.clone();
        let device = self.driver.clone();
        let before = self.obs.clone();
        self.obs = tokio::task::spawn_blocking(move || {
            let mut d = device.lock().map_err(|_| UNKNOWN)?;
            if verb == Verb::Observe {
                let next = d.observe(&native.goal)?;
                if next != before {
                    return Err(CHANGED);
                }
                return Ok(next);
            }
            let op = ACTIONS
                .iter()
                .find(|(v, _)| *v == verb)
                .and_then(|(_, a)| a.bind(&before, &native.goal))
                .ok_or(STALE)?;
            native.issue(&mut *d, op)
        })
        .await
        .map_err(|_| UNKNOWN)??;
        Ok(())
    }
}
