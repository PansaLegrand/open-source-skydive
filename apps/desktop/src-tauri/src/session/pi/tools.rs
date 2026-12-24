//! One Pi exchange for any set of native resources. Only the host binds
//! targets and creates observations. The worker carries ordered receipts.
use super::*;
use agent::{
    functions::Function,
    toolbox::{Choice, Snapshot, State as Status, Verb, View as ModelView},
};
use serde_json::{json, Value};

// Verbatim tail of recent tool receipts sent alongside compressed earlier receipts.
const ROLLING_WINDOW: usize = 20;
const MAX_RECOVERABLE_ERRORS: u8 = 2;
const INVALID: &str = "Invalid or expired tool receipt. Execution stopped.";
pub(in crate::session) trait Channel {
    async fn request(&mut self, reply: Option<Reply>) -> Answer<Call>;
    fn close(&mut self) -> Answer<()>;
    fn completed(&self) -> Vec<Value> {
        vec![]
    }
    fn may_continue(&self) -> bool {
        false
    }
    async fn resume_goal(
        &mut self,
        _task: &str,
        _scope: Value,
        _evidence: Value,
        _id: String,
    ) -> Answer<()> {
        Err(INVALID)
    }
}
pub(in crate::session) trait Planner {
    async fn decide(&self, view: ModelView<'_>) -> Answer<Function<Choice>>;
}
impl Planner for Settings {
    async fn decide(&self, view: ModelView<'_>) -> Answer<Function<Choice>> {
        view.decide(self).await
    }
}
pub(in crate::session) trait Device {
    fn current(&self) -> bool;
    fn snapshot(&self) -> Snapshot;
    async fn perform(&mut self, verb: Verb) -> Answer<()>;
    /// Called only when `perform` fails cleanly while the turn is still current.
    /// Return `true` only if no unverified side effect occurred and `snapshot()`
    /// now reflects a fresh, safe state for the model to adapt from.
    fn recover(&mut self, _reason: &'static str) -> bool {
        false
    }
}
#[derive(Serialize, Debug)]
pub(crate) struct Report {
    pub verified: bool,
    pub more: bool,
    pub text: String,
}

async fn decide(
    device: &impl Device,
    planner: &impl Planner,
    view: ModelView<'_>,
) -> Answer<Function<Choice>> {
    let inference = planner.decide(view);
    tokio::pin!(inference);
    loop {
        tokio::select! {
            result=&mut inference=>return result,
            _=tokio::time::sleep(Duration::from_millis(40))=>if !device.current(){return Err(STALE);},
        }
    }
}
pub(in crate::session) async fn drive(
    task: &str,
    scope: Value,
    device: &mut impl Device,
    worker: &mut impl Channel,
    planner: &impl Planner,
) -> Answer<Report> {
    let mut proofs = Vec::<Proof>::new();
    let mut receipts = Vec::new();
    let mut reply = None;
    let mut failures: u8 = 0;
    let prior = worker.completed();
    loop {
        if !device.current() {
            return Err(STALE);
        }
        let call = worker.request(reply.take()).await?;
        if !matches!(call, Call::Model { results } if results == proofs) || !device.current() {
            return Err(INVALID);
        }
        let snapshot = device.snapshot();
        // A verified result restores the parent tool menu. The next model
        // turn sees eligible capabilities, never a blind yes/no continuation.
        if worker.may_continue() && snapshot.state == Status::Verified {
            let id = format!("scope-result-{}", prior.len() + 1);
            worker.resume_goal(task, scope, snapshot.facts, id).await?;
            return Ok(Report {
                verified: true,
                more: true,
                text: String::new(),
            });
        }
        let recent_start = receipts.len().saturating_sub(ROLLING_WINDOW);
        let earlier_digest =
            crate::session::compression::summarize_json_receipts(&receipts[..recent_start]);
        let view = ModelView {
            task,
            scope: &scope,
            snapshot: &snapshot,
            receipts: &receipts[recent_start..],
            prior: &prior,
            earlier_summary: earlier_digest.as_ref(),
        };
        let f = match decide(device, planner, view).await {
            Ok(chosen) => chosen,
            // Preserve the independently verified receipt even if the final
            // answer fails. Never manufacture assistant prose or replay it.
            Err(_) if snapshot.state == Status::Verified && device.current() => {
                return Ok(Report {
                    verified: true,
                    more: false,
                    text: String::new(),
                });
            }
            Err(reason) => return Err(reason),
        };
        if !device.current() || proofs.iter().any(|p| p.id == f.id) {
            return Err(INVALID);
        }
        let verb = match f.operation {
            Choice::Answer(text) => {
                let end = worker.request(Some(Reply::Summary)).await?;
                if !matches!(end,Call::Finish{decision} if decision=="answer") || !device.current()
                {
                    return Err(INVALID);
                }
                worker.close()?;
                return Ok(Report {
                    verified: snapshot.state == Status::Verified,
                    more: false,
                    text,
                });
            }
            Choice::Use(v) if snapshot.state == Status::Working && snapshot.tools.contains(&v) => v,
            _ => return Err(INVALID),
        };
        let proposed = Reply::Function {
            id: f.id.clone(),
            name: f.name.clone(),
            args: f.args.clone(),
        };
        let invocation = worker.request(Some(proposed)).await?;
        if !matches!(invocation,Call::Perform{id,name,args} if id==f.id && name==f.name && args==f.args)
            || !device.current()
        {
            return Err(INVALID);
        }
        let failed_reason = match device.perform(verb).await {
            Ok(()) => None,
            Err(reason)
                if device.current()
                    && failures < MAX_RECOVERABLE_ERRORS
                    && device.recover(reason) =>
            {
                failures += 1;
                Some(reason)
            }
            Err(reason) => return Err(reason),
        };
        if !device.current() {
            return Err(STALE);
        }
        let revision = proofs.len() as u64 + 1;
        let after = device.snapshot();
        if let Some(reason) = failed_reason {
            receipts.push(json!({
                "action": verb,
                "failed": reason,
                "observed": after.facts,
                "state": after.state,
                "revision": revision
            }));
            proofs.push(Proof {
                id: f.id.clone(),
                revision,
                failed: true,
            });
            reply = Some(Reply::ToolResult {
                id: f.id,
                revision,
                failed: true,
            });
        } else {
            failures = 0;
            receipts.push(
                json!({"action":verb,"observed":after.facts,"state":after.state,"revision":revision}),
            );
            proofs.push(Proof {
                id: f.id.clone(),
                revision,
                failed: false,
            });
            reply = Some(Reply::ToolResult {
                id: f.id,
                revision,
                failed: false,
            });
        }
    }
}

pub(super) fn accepts(plan: &Plan) -> bool {
    match plan {
        Plan::OpenApp { .. }
        | Plan::WindowAction {
            tool:
                agent::WindowTool::RequestSearchScope { .. }
                | agent::WindowTool::ReadFolder { .. }
                | agent::WindowTool::ExportExcel { .. },
        } => true,
        Plan::CreateDocument { app, .. } => native::editor::Open::supports(app),
        _ => false,
    }
}

// The application resolver and the user's sharing choice can veto a proposal.
// Expose the resulting constraint to Pi without fabricating an assistant reply.
pub(super) async fn assess(
    plan: &mut Plan,
    labels_only: bool,
    first: bool,
) -> Answer<Option<agent::feedback::Feedback>> {
    use agent::feedback::Feedback;
    if labels_only
        && matches!(
            plan,
            Plan::ReadWindow {
                source: agent::SourceKind::Frame
            }
        )
    {
        return Ok(Some(Feedback::unavailable(
            plan,
            "Only labels were approved. No screenshot can be taken.",
        )));
    }
    if let Plan::OpenApp { app } | Plan::OpenForTask { app } | Plan::CreateDocument { app, .. } =
        plan
    {
        let name = app.clone();
        let resolved =
            tokio::task::spawn_blocking(move || launcher::resolve_installed(&name, false))
                .await
                .map_err(|_| INVALID)?;
        match resolved {
            Ok(canonical) => *app = canonical,
            Err(_) => {
                return Ok(Some(Feedback::unavailable(
                    plan,
                    "No matching installed application could be verified.",
                )))
            }
        }
    }
    Ok(if first { Feedback::partial(plan) } else { None })
}

// Return verified state to the planner after every eligible change. The
// planner need not predict whether its action will finish the request.
pub(super) fn return_result(plan: Plan) -> Plan {
    use agent::WindowTool::*;
    match plan {
        Plan::WindowAction {
            tool:
                tool @ (Wider { app: None }
                | Narrower { app: None }
                | Press { .. }
                | FocusField { .. }
                | PressKey { .. }
                | TypeText { .. }
                | ClickPoint { .. }
                | Toggle { .. }
                | SelectRow { .. }
                | SelectTab { .. }
                | ScrollDown { .. }
                | ScrollUp { .. }
                | Batch { .. }),
        } => Plan::WindowStep { tool },
        other => other,
    }
}

// Results that already have a controller receipt expose no further mutation.
pub(in crate::session) struct Receipt<'a> {
    rt: &'a Runtime,
    turn: u64,
    state: Snapshot,
}
impl<'a> Receipt<'a> {
    pub(in crate::session) fn new(rt: &'a Runtime, turn: u64, outcome: &Answer<String>) -> Self {
        let state = match outcome {
            Ok(receipt) => Snapshot::verified(json!({"application":receipt,"window_open":true})),
            Err(_) => {
                Snapshot::blocked(json!({"verified":false,"effect":"not confirmed","retry":false}))
            }
        };
        Self { rt, turn, state }
    }
    pub(in crate::session) fn from_snapshot(rt: &'a Runtime, turn: u64, state: Snapshot) -> Self {
        Self { rt, turn, state }
    }
}
impl Device for Receipt<'_> {
    fn current(&self) -> bool {
        lock_session(self.rt).current(self.turn)
    }
    fn snapshot(&self) -> Snapshot {
        self.state.clone()
    }
    async fn perform(&mut self, _: Verb) -> Answer<()> {
        Err(INVALID)
    }
}

pub(in crate::session) async fn explain(
    cfg: &Settings,
    task: &str,
    action: &str,
    facts: Value,
) -> Answer<String> {
    let scope = json!({"proposed":action,"allowed":"explain the observed blocker and the available review"});
    let observation = Snapshot::blocked(facts);
    let view = ModelView {
        task,
        scope: &scope,
        snapshot: &observation,
        receipts: &[],
        prior: &[],
        earlier_summary: None,
    };
    match view.decide(cfg).await?.operation {
        Choice::Answer(text) => Ok(text),
        _ => Err(INVALID),
    }
}
