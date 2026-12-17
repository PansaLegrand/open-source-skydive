//! Pi owns iteration. The host matches a completed model call, a Pi tool
//! invocation, and a fresh view before issuing one permit. There is no local
//! default action on inference failure or a missing worker result.
use super::*;
use agent::{
    browser::{Choice, View as ModelView},
    functions::Function,
};
use native::browser::search::Operation;
use pi::{Call, Proof, Reply};

const LIMIT: usize = 8;
const BLOCKED: &str = "I stopped before completing the search. Check the site and the request.";
pub(in crate::session) trait Channel {
    async fn request(&mut self, reply: Option<Reply>) -> Answer<Call>;
    fn close(&mut self) -> Answer<()>;
}

pub(super) trait Planner {
    async fn decide(&self, view: ModelView<'_>) -> Answer<Function<Choice>>;
}
impl Planner for Settings {
    async fn decide(&self, view: ModelView<'_>) -> Answer<Function<Choice>> {
        view.decide(self).await
    }
}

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
        let before = op.before();
        let current = || self.current();
        if !current() || driver.observe(&self.goal)? != *before || !current() {
            return Err(CHANGED);
        }
        let (permit, view, action) = {
            let mut s = lock_session(&self.rt);
            if !s.current(self.turn) || !(self.uninterrupted)() || !s.execution.issuing {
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
        // Reconcile even if the IPC requester stopped or dispatch was uncertain.
        let observed = driver.readback(&op, &current);
        let mut s = lock_session(&self.rt);
        s.execution.revision += 1;
        let after = View {
            revision: s.execution.revision,
            ..view
        };
        let proof = observed.as_ref().ok().map(|o| u64::from(op.verified(o)));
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

    // Keep provider work cancellable without holding the session or driver lock.
    async fn decide(
        &self,
        planner: &impl Planner,
        obs: &Observation,
        verified: &[String],
    ) -> Answer<Function<Choice>> {
        let view = ModelView {
            task: &self.task,
            goal: &self.goal,
            obs,
            verified,
        };
        let inference = planner.decide(view);
        tokio::pin!(inference);
        loop {
            tokio::select! {
                result=&mut inference=>return result,
                _=tokio::time::sleep(Duration::from_millis(40))=>if !self.current(){return Err(CHANGED);},
            }
        }
    }

    pub async fn run<D: Driver + Send + 'static>(
        &self,
        driver: Arc<Mutex<D>>,
        worker: &mut impl Channel,
        planner: &impl Planner,
    ) -> Answer<String> {
        let mut obs = Observation::start();
        let mut proofs = Vec::<Proof>::new();
        let mut verified = vec![];
        let mut reply = None;
        loop {
            if !self.current() {
                return Err(CHANGED);
            }
            let call = worker.request(reply.take()).await?;
            if !matches!(call,Call::Model{results} if results==proofs) || !self.current() {
                return Err(STALE);
            }
            if obs.state == Phase::Results {
                if !matches!(worker.request(Some(Reply::Summary)).await?,Call::Finish{decision} if decision=="answer")
                    || !self.current()
                {
                    return Err(STALE);
                }
                worker.close()?;
                return Ok(format!(
                    "Search results for “{}” are open on {}.",
                    self.goal.query(),
                    self.goal.host()
                ));
            }
            if proofs.len() >= LIMIT {
                return Err(BLOCKED);
            }
            let f = self.decide(planner, &obs, &verified).await?;
            if !self.current() || proofs.iter().any(|p| p.id == f.id) {
                return Err(STALE);
            }
            let request = Reply::Function {
                id: f.id.clone(),
                name: f.name.clone(),
                args: f.args.clone(),
            };
            let call = worker.request(Some(request)).await?;
            if !matches!(call,Call::Perform{id,name,args} if id==f.id && name==f.name && args==f.args)
                || !self.current()
            {
                return Err(STALE);
            }
            let native = self.clone();
            let device = driver.clone();
            obs = tokio::task::spawn_blocking(move || {
                let mut d = device.lock().map_err(|_| UNKNOWN)?;
                match f.operation {
                    Choice::Stop => Err(BLOCKED),
                    Choice::Observe => {
                        let next = d.observe(&native.goal)?;
                        if next != obs {
                            return Err(CHANGED);
                        }
                        Ok(next)
                    }
                    Choice::Change(op) => native.issue(&mut *d, op),
                }
            })
            .await
            .map_err(|_| UNKNOWN)??;
            if !self.current() {
                return Err(CHANGED);
            }
            verified.push(f.name);
            let revision = verified.len() as u64;
            proofs.push(Proof {
                id: f.id.clone(),
                revision,
            });
            reply = Some(Reply::ToolResult { id: f.id, revision });
        }
    }
}
