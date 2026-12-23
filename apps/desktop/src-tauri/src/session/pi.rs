//! Single-use requests between a local Pi worker and the active native turn.
//! The worker cannot name a provider, change the prompt or submit an effect.
use super::*;
use tokio::sync::oneshot;
#[cfg(debug_assertions)]
mod comparison;
pub(super) mod goal;
#[cfg(debug_assertions)]
mod registry;
#[cfg(debug_assertions)]
mod report;
pub(super) mod tools;
#[cfg(test)]
mod tools_tests;
#[cfg(debug_assertions)]
pub(crate) mod trial;
pub(crate) mod walk;
#[cfg(debug_assertions)]
pub(super) use comparison::once as compare_smoke;

const STALE: &str = "Planning expired or changed. No further action.";
const LOST: &str = "The Pi worker did not complete the request. Check the build and try again.";

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    pub(super) id: String,
    pub(super) revision: u64,
    #[serde(default)]
    pub(super) failed: bool,
}

#[derive(Deserialize, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Call {
    Infer {
        checks: Vec<agent::Fact>,
        menu: agent::Menu,
        after: Option<u64>,
    },
    Model {
        results: Vec<Proof>,
    },
    Perform {
        id: String,
        name: String,
        args: serde_json::Value,
    },
    AwaitStep {},
    AwaitTools {},
    AwaitGoal {
        id: String,
    },
    Review {},
    Observe {},
    Inspect {
        element_id: String,
    },
    Finish {
        decision: String,
    },
    Abort {},
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reply {
    NextGuide,
    Reconsider,
    ReturnTask {
        id: String,
    },
    Reviewed,
    AwaitTools {
        decision: &'static str,
    },
    Granted {
        turn: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        window_actions: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        can_inspect: bool,
    },
    InspectControl {
        element_id: String,
    },
    State {
        on: bool,
    },
    WindowStep,
    Observed {
        stable: bool,
    },
    Verified {
        turn: u64,
        receipt: u64,
        window_actions: bool,
        can_inspect: bool,
    },
    Proposed {
        decision: &'static str,
    },
    Function {
        id: String,
        name: String,
        args: serde_json::Value,
    },
    ToolResult {
        id: String,
        revision: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        failed: bool,
    },
    Summary,
    Closed,
}

type Packet = (Call, oneshot::Sender<Reply>);
pub(super) struct Waiting {
    turn: u64,
    ticket: u64,
    seq: u32,
    send: oneshot::Sender<Packet>,
}

impl Session {
    pub(in crate::session) fn receive_pi(
        &mut self,
        turn: u64,
        ticket: u64,
        seq: u32,
        call: Call,
    ) -> Answer<oneshot::Receiver<Reply>> {
        if !self.current(turn)
            || !self
                .execution
                .pi
                .as_ref()
                .is_some_and(|w| (w.turn, w.ticket, w.seq) == (turn, ticket, seq))
        {
            return Err(STALE);
        }
        let (respond, reply) = oneshot::channel();
        self.execution
            .pi
            .take()
            .ok_or(STALE)?
            .send
            .send((call, respond))
            .map_err(|_| STALE)?;
        Ok(reply)
    }
}

#[tauri::command]
pub async fn pi_exchange(
    window: WebviewWindow,
    state: State<'_, Runtime>,
    turn: u64,
    ticket: u64,
    seq: u32,
    call: Call,
) -> Answer<Reply> {
    check_main(&window)?;
    let step = matches!(
        call,
        Call::AwaitStep {} | Call::AwaitTools {} | Call::AwaitGoal { .. }
    );
    let reply = lock_session(&state).receive_pi(turn, ticket, seq, call)?;
    // Bound the lifetime of a worker if the desktop never resumes a step.
    if step {
        tokio::time::timeout(Duration::from_secs(120), reply)
            .await
            .map_err(|_| LOST)?
            .map_err(|_| LOST)
    } else {
        reply.await.map_err(|_| LOST)
    }
}

// A pending Pi tool owns only a reply channel. The native task carries it
// through the existing preview, controller, readback and continuation gates.
// Cancelling the task drops the sender and terminates the queued tool.
pub(super) struct Paused {
    pub(super) task: String,
    pub(super) note: Option<String>,
    ticket: u64,
    seq: u32,
    reply: oneshot::Sender<Reply>,
}

#[cfg(test)]
pub(super) fn test_pause() -> (Paused, oneshot::Receiver<Reply>) {
    let (reply, rx) = oneshot::channel();
    (
        Paused {
            task: String::new(),
            note: None,
            ticket: 1,
            seq: 2,
            reply,
        },
        rx,
    )
}

#[cfg(test)]
type TestEmit = dyn Fn(&'static str, serde_json::Value) -> Answer<()> + Send + Sync;

enum Transport<'a> {
    App(&'a AppHandle),
    #[cfg(test)]
    Test(&'a TestEmit),
}

impl Transport<'_> {
    fn start(&self, payload: serde_json::Value) -> Answer<()> {
        match self {
            Self::App(app) => app.emit_to("main", "pi:start", payload).map_err(|_| LOST),
            #[cfg(test)]
            Self::Test(cb) => cb("pi:start", payload),
        }
    }

    fn retire(&self, ticket: u64) {
        match self {
            Self::App(app) => {
                let _ = app.emit_to("main", "pi:retire", ticket);
            }
            #[cfg(test)]
            Self::Test(cb) => {
                let _ = cb("pi:retire", serde_json::json!(ticket));
            }
        }
    }
}

// A fresh ticket also distinguishes a fresh observation in the same turn.
pub(in crate::session) struct Bridge<'a> {
    rt: &'a Runtime,
    transport: Transport<'a>,
    turn: u64,
    ticket: u64,
    seq: u32,
    reply: Option<oneshot::Sender<Reply>>,
    after: Option<u64>,
    can_step: bool,
    profile: agent::Profile,
    launched: Option<&'a mut WindowObservation>,
    parked: bool,
    functions: Option<&'static str>,
    desktop: bool,
    nested: bool,
    labels_only: bool,
    room: bool,
}
impl<'a> Bridge<'a> {
    fn with_transport(rt: &'a Runtime, transport: Transport<'a>, turn: u64) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            rt,
            transport,
            turn,
            ticket: NEXT.fetch_add(1, Ordering::Relaxed),
            seq: 0,
            reply: None,
            after: None,
            can_step: false,
            profile: agent::Profile::Task,
            launched: None,
            parked: false,
            functions: None,
            desktop: false,
            nested: false,
            labels_only: false,
            room: true,
        }
    }

    pub(super) fn new(rt: &'a Runtime, app: &'a AppHandle, turn: u64) -> Self {
        Self::with_transport(rt, Transport::App(app), turn)
    }

    #[cfg(test)]
    pub(in crate::session) fn with_test_transport(
        rt: &'a Runtime,
        emit: &'a TestEmit,
        turn: u64,
    ) -> Self {
        Self::with_transport(rt, Transport::Test(emit), turn)
    }

    pub(in crate::session) fn for_task(
        rt: &'a Runtime,
        app: &'a AppHandle,
        turn: u64,
    ) -> Answer<Self> {
        Self::for_task_transport(rt, Transport::App(app), turn)
    }

    #[cfg(test)]
    pub(in crate::session) fn for_task_with_test_transport(
        rt: &'a Runtime,
        emit: &'a TestEmit,
        turn: u64,
    ) -> Answer<Self> {
        Self::for_task_transport(rt, Transport::Test(emit), turn)
    }

    fn for_task_transport(rt: &'a Runtime, transport: Transport<'a>, turn: u64) -> Answer<Self> {
        let mut bridge = Self::with_transport(rt, transport, turn);
        let mut s = lock_session(rt);
        if !s.current(turn) {
            return Err(STALE);
        }
        if let Some(paused) = s.execution.agent.take() {
            bridge.nested = true;
            bridge.ticket = paused.ticket;
            bridge.seq = paused.seq;
            bridge.reply = Some(paused.reply);
        }
        Ok(bridge)
    }

    pub(in crate::session) fn restart(mut self, paused: Paused) -> Self {
        self.ticket = paused.ticket;
        self.seq = paused.seq;
        self.reply = Some(paused.reply);
        self
    }
    pub(in crate::session) fn desktop_feedback(mut self, labels_only: bool, room: bool) -> Self {
        self.desktop = !smoke_requested();
        self.labels_only = labels_only;
        self.room = room;
        self
    }

    pub(in crate::session) fn scoped(mut self, profile: agent::Profile) -> Self {
        self.profile = profile;
        self
    }

    pub(super) fn launched(mut self, frame: &'a mut WindowObservation) -> Self {
        self.profile = agent::Profile::Launch;
        self.launched = Some(frame);
        self
    }

    pub(in crate::session) fn with_steps(mut self, allowed: bool) -> Self {
        self.can_step = allowed;
        self
    }

    pub(in crate::session) fn resume(mut self, paused: Paused, receipt: u64) -> Self {
        self.seq = paused.seq;
        self.ticket = paused.ticket;
        self.reply = Some(paused.reply);
        self.after = Some(receipt);
        self
    }

    async fn exchange(
        &mut self,
        start: Option<(&str, bool)>,
        result: Option<Reply>,
    ) -> Answer<Call> {
        let (send, receive) = oneshot::channel();
        {
            let mut s = lock_session(self.rt);
            if !s.current(self.turn) || s.execution.pi.is_some() {
                return Err(STALE);
            }
            s.execution.pi = Some(Waiting {
                turn: self.turn,
                ticket: self.ticket,
                seq: self.seq,
                send,
            });
        }
        self.seq += 1;
        if let Some((task, can_inspect)) = start {
            let message = serde_json::json!({"turn":self.turn,"ticket":self.ticket,"task":task,"canInspect":can_inspect,"canStep":self.can_step,"scope":self.profile,"functions":self.functions});
            self.transport.start(message)?;
        } else {
            self.reply
                .take()
                .ok_or(LOST)?
                .send(result.ok_or(LOST)?)
                .map_err(|_| LOST)?;
        }
        // Only local worker scheduling is timed here. Provider requests use
        // their own timeout, and never hold a session lock.
        let (call, respond) = tokio::time::timeout(Duration::from_secs(8), receive)
            .await
            .map_err(|_| LOST)?
            .map_err(|_| STALE)?;
        self.reply = Some(respond);
        Ok(call)
    }
}
impl tools::Channel for Bridge<'_> {
    fn completed(&self) -> Vec<serde_json::Value> {
        self.prior()
    }
    fn may_continue(&self) -> bool {
        self.can_return()
    }
    async fn resume_goal(
        &mut self,
        task: &str,
        scope: serde_json::Value,
        evidence: serde_json::Value,
        id: String,
    ) -> Answer<()> {
        self.suspend(task, scope, evidence, id).await
    }

    async fn request(&mut self, reply: Option<Reply>) -> Answer<Call> {
        if reply.is_none() && self.reply.is_some() {
            return self
                .exchange(
                    None,
                    Some(Reply::Granted {
                        turn: self.turn,
                        window_actions: false,
                        can_inspect: false,
                    }),
                )
                .await;
        }
        self.functions = Some("tools");
        let start = reply
            .is_none()
            .then_some(("Continue the approved goal", false));
        self.exchange(start, reply).await
    }
    fn close(&mut self) -> Answer<()> {
        self.reply
            .take()
            .ok_or(LOST)?
            .send(Reply::Closed)
            .map_err(|_| LOST)
    }
}

impl Drop for Bridge<'_> {
    fn drop(&mut self) {
        // No session lock on cancellation. The turn owner retires Waiting.
        if !self.parked {
            self.transport.retire(self.ticket);
        }
    }
}

pub(in crate::session) async fn no_read(_: String) -> Answer<agent::Inspection> {
    Err("No approval to inspect this control.")
}

// This is an RPC handler. Inference and observation are never started
// speculatively. Each needs a separate call from Pi in the correct phase.
impl Bridge<'_> {
    pub(in crate::session) async fn run<P, R>(
        mut self,
        task: &str,
        can_inspect: bool,
        mut infer: impl FnMut(String, agent::Menu, Option<WindowObservation>) -> P,
        mut read: impl FnMut(String) -> R,
        mut progress: impl FnMut(&[String]),
    ) -> Answer<(Plan, agent::Evidence, Option<Paused>)>
    where
        P: std::future::Future<Output = Answer<Plan>>,
        R: std::future::Future<Output = Answer<agent::Inspection>>,
    {
        let mut gate = Gate::default();
        let mut refreshed = false;
        let mut stable = false;
        let mut awaiting_tools = false;
        let mut feedback: Option<agent::feedback::Feedback> = None;
        let mut reviewing = false;
        let mut reconsidered = false;
        let prior = self.prior();
        let mut call = match self.after {
            None if self.reply.is_some() => {
                self.exchange(
                    None,
                    Some(Reply::Granted {
                        turn: self.turn,
                        window_actions: self.profile == agent::Profile::Task && self.can_step,
                        can_inspect,
                    }),
                )
                .await?
            }
            None => self.exchange(Some((task, can_inspect)), None).await?,
            Some(receipt) => {
                self.exchange(
                    None,
                    Some(Reply::Verified {
                        turn: self.turn,
                        receipt,
                        window_actions: self.profile == agent::Profile::Task && self.can_step,
                        can_inspect,
                    }),
                )
                .await?
            }
        };
        let (rt, turn) = (self.rt, self.turn);
        let current = || lock_session(rt).current(turn);
        loop {
            if !current() {
                return Err(STALE);
            }
            let reply = match call {
                Call::Infer {
                    checks,
                    after,
                    menu,
                } => {
                    if after != self.after {
                        return Err(STALE);
                    }
                    let query = gate.query(task, &checks)?;
                    menu.verify(
                        self.profile,
                        checks.len(),
                        after.is_some(),
                        can_inspect,
                        self.can_step,
                    )?;
                    if reviewing {
                        return Err(STALE);
                    }
                    let mut offered = menu.clone().with_checks(&checks);
                    let query = if !prior.is_empty() && self.after.is_none() {
                        let s = lock_session(rt);
                        offered = s
                            .execution
                            .goal
                            .narrow_with_window(offered, s.target.resource_window);
                        goal::prompt(task, &prior)
                    } else {
                        query
                    };
                    if self.desktop || !self.room {
                        offered = offered.restrict_to(|n| n != "window_step");
                    }
                    let query = if let Some(f) = &feedback {
                        offered = f.menu(&offered);
                        f.query(&query)
                    } else {
                        query
                    };
                    let mut proposal =
                        infer(query, offered.clone(), self.launched.as_deref().cloned()).await?;
                    if !current() || !offered.contains(&proposal) {
                        return Err(STALE);
                    }
                    if let Some(f) = feedback.take() {
                        proposal = f.accept(task, proposal)?;
                    }
                    if self.desktop
                        && self.profile == agent::Profile::Task
                        && self.after.is_none()
                        && checks.is_empty()
                    {
                        if let Some(check) =
                            tools::assess(&mut proposal, self.labels_only, !reconsidered).await?
                        {
                            if reconsidered || !current() {
                                return Err(STALE);
                            }
                            feedback = Some(check);
                            reviewing = true;
                            call = self.exchange(None, Some(Reply::Reconsider)).await?;
                            continue;
                        }
                    }
                    if self.desktop && self.can_step && self.room && menu.local_steps() {
                        proposal = tools::return_result(proposal);
                    }
                    if !menu.contains(&proposal)
                        || !lock_session(rt).execution.goal.accepts(&proposal)
                    {
                        return Err(STALE);
                    }
                    if !current() {
                        return Err(STALE);
                    }
                    gate.facts.verify(&mut read, &current).await?;
                    if matches!(proposal, Plan::WindowStep { .. }) && !self.can_step {
                        return Err(STALE);
                    }
                    awaiting_tools = self.profile == agent::Profile::Task
                        && self.after.is_none()
                        && checks.is_empty()
                        && self.desktop
                        && tools::accepts(&proposal);
                    let staged = gate.stage(proposal, can_inspect)?;
                    if awaiting_tools {
                        Reply::AwaitTools {
                            decision: gate.pending.as_ref().ok_or(STALE)?.decision(),
                        }
                    } else {
                        staged
                    }
                }
                Call::Review {} => {
                    if !reviewing || feedback.is_none() || reconsidered {
                        return Err(STALE);
                    }
                    reviewing = false;
                    reconsidered = true;
                    Reply::Reviewed
                }
                Call::Inspect { element_id } => {
                    gate.allow_read(&element_id)?;
                    let observation = read(element_id.clone()).await?;
                    if !current() {
                        return Err(STALE);
                    }
                    let on = gate.facts.record(&element_id, observation)?;
                    progress(&gate.facts.labels());
                    Reply::State { on }
                }
                Call::Observe {} => {
                    let before = self.launched.as_deref_mut().ok_or(STALE)?;
                    let proposal = gate.pending.as_ref().filter(|_| !stable).ok_or(STALE)?;
                    continuation::check(proposal)?;
                    let scope = Scope::from(&before.window);
                    let revision = before.revision;
                    let after = tauri::async_runtime::spawn_blocking(move || {
                        Desktop.snapshot(scope, revision)
                    })
                    .await
                    .map_err(|_| "Window inspection interrupted.")??;
                    if !current() {
                        return Err(STALE);
                    }
                    stable = continuation::unchanged(before, &after, proposal)?;
                    if !stable {
                        if refreshed {
                            return Err(continuation::CHANGED);
                        }
                        refreshed = true;
                        gate.pending = None;
                    }
                    *before = after;
                    Reply::Observed { stable }
                }
                Call::AwaitTools {} if !awaiting_tools => return Err(STALE),
                Call::AwaitTools {} | Call::AwaitStep {} => {
                    if awaiting_tools != matches!(call, Call::AwaitTools {}) {
                        return Err(STALE);
                    }
                    let plan = gate
                        .pending
                        .take()
                        .filter(|p| {
                            if awaiting_tools {
                                tools::accepts(p)
                            } else {
                                matches!(p, Plan::WindowStep { .. } | Plan::OpenForTask { .. })
                            }
                        })
                        .ok_or(STALE)?;
                    let paused = Paused {
                        task: task.to_owned(),
                        note: None,
                        ticket: self.ticket,
                        seq: self.seq,
                        reply: self.reply.take().ok_or(LOST)?,
                    };
                    self.parked = true;
                    return Ok((plan, gate.facts, Some(paused)));
                }
                Call::Finish { decision } => {
                    if awaiting_tools || (self.profile == agent::Profile::Launch && !stable) {
                        return Err(STALE);
                    }
                    let outcome = gate.finish()?;
                    if outcome.0.decision() != decision {
                        return Err(STALE);
                    }
                    self.reply
                        .take()
                        .ok_or(LOST)?
                        .send(Reply::Closed)
                        .map_err(|_| LOST)?;
                    return Ok((outcome.0, outcome.1, None));
                }
                Call::AwaitGoal { .. } | Call::Model { .. } | Call::Perform { .. } => {
                    return Err(STALE)
                }
                Call::Abort {} => return Err(LOST),
            };
            call = self.exchange(None, Some(reply)).await?;
        }
    }
}

#[derive(Default)]
struct Gate {
    facts: agent::Evidence,
    pending: Option<Plan>,
}

impl Gate {
    fn query(&self, task: &str, checks: &[agent::Fact]) -> Answer<String> {
        if self.pending.is_some() || !self.facts.matches(checks) {
            return Err(STALE);
        }
        Ok(if checks.is_empty() {
            task.to_owned()
        } else {
            self.facts.follow_up(task)
        })
    }
    fn stage(&mut self, proposal: Plan, can_inspect: bool) -> Answer<Reply> {
        let reply = match &proposal {
            Plan::InspectControl { element_id } => {
                if !can_inspect {
                    return Err("No approval to inspect this control.");
                }
                self.facts.allow(element_id)?;
                Reply::InspectControl {
                    element_id: element_id.clone(),
                }
            }
            _ => {
                self.facts.check(&proposal)?;
                if matches!(proposal, Plan::WindowStep { .. }) {
                    Reply::WindowStep
                } else {
                    Reply::Proposed {
                        decision: proposal.decision(),
                    }
                }
            }
        };
        self.pending = Some(proposal);
        Ok(reply)
    }
    fn allow_read(&mut self, id: &str) -> Answer<()> {
        match self.pending.take() {
            Some(Plan::InspectControl { element_id }) if element_id == id => Ok(()),
            _ => Err(STALE),
        }
    }
    fn finish(self) -> Answer<(Plan, agent::Evidence)> {
        match self.pending {
            None
            | Some(
                Plan::InspectControl { .. } | Plan::WindowStep { .. } | Plan::OpenForTask { .. },
            ) => Err(STALE),
            Some(plan) => Ok((plan, self.facts)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn pi_requests_are_one_shot_and_stop_retires_the_waiter() {
        let mut s = Session::new();
        let turn = s.begin_turn().unwrap();
        let (send, receive) = oneshot::channel();
        s.execution.pi = Some(Waiting {
            turn,
            ticket: 9,
            seq: 3,
            send,
        });
        for (id, key, seq) in [(turn + 1, 9, 3), (turn, 8, 3), (turn, 9, 2), (turn, 9, 4)] {
            assert!(s
                .receive_pi(
                    id,
                    key,
                    seq,
                    Call::Finish {
                        decision: "answer".into()
                    }
                )
                .is_err());
        }
        let response = s
            .receive_pi(
                turn,
                9,
                3,
                Call::Infer {
                    checks: vec![],
                    after: None,
                    menu: serde_json::from_value(json!({"profile":"text","decisions":["answer"]}))
                        .unwrap(),
                },
            )
            .unwrap();
        assert!(s
            .receive_pi(
                turn,
                9,
                3,
                Call::Finish {
                    decision: "answer".into()
                }
            )
            .is_err());
        let (_, respond) = receive.await.unwrap();
        respond
            .send(Reply::Proposed { decision: "answer" })
            .unwrap();
        assert_eq!(
            response.await.unwrap(),
            Reply::Proposed { decision: "answer" }
        );
        let (send, receive) = oneshot::channel();
        s.execution.pi = Some(Waiting {
            turn,
            ticket: 9,
            seq: 4,
            send,
        });
        s.stop_all();
        assert!(receive.await.is_err());
        assert!(s
            .receive_pi(
                turn,
                9,
                4,
                Call::Finish {
                    decision: "answer".into()
                }
            )
            .is_err());
        assert!(s.reviews.pending_tool.is_none() && s.reviews.pending_action.is_none());
    }

    #[tokio::test]
    async fn paused_step_needs_verification_and_cannot_survive_stop() {
        let mut gate = Gate::default();
        let wider = agent::WindowTool::Wider { app: None };
        let plan = Plan::WindowStep {
            tool: wider.clone(),
        };
        assert_eq!(gate.stage(plan, true).unwrap(), Reply::WindowStep);
        assert!(gate.finish().is_err());

        for mode in 0..3 {
            let mut s = Session::new();
            let w = assist::tests::target();
            s.target.selected_window = Some(Scope::from(&w));
            let turn = s.begin_turn().unwrap();
            let mut task = window_task::Task::new("resize then check", &w, None).unwrap();
            let (reply, receiver) = oneshot::channel();
            task.paused = Some(Paused {
                task: String::new(),
                note: None,
                ticket: 17,
                seq: 2,
                reply,
            });
            s.execution.window_task = Some(window_task::Progress::Pending {
                turn,
                task,
                tool: wider.clone(),
            });
            assert!(!s.next_ready());
            if mode == 0 {
                s.stop_all();
            } else {
                let task = s.take_step(turn, &wider, &w).unwrap();
                let token = s.begin_assist_turn(turn).unwrap();
                let decision = if mode == 1 {
                    Decision::Unknown
                } else {
                    Decision::Verified
                };
                s.advance_verified(token, task, wider.clone(), decision, "width");
                assert_eq!(s.next_ready(), mode == 2);
                if mode == 2 {
                    s.stop_all();
                }
                assert!(s.take_next(token, "resize then check").is_err());
            }
            assert!(receiver.await.is_err());
        }
    }

    #[test]
    fn pi_cannot_replace_a_model_proposal_or_invent_tool_results() {
        for invalid in [
            json!({"op":"execute","tool":"toggle"}),
            json!({"op":"finish","plan":{"kind":"open_app","app":"Pages"}}),
            json!({"op":"infer","checks":[],"task":"different"}),
            json!({"op":"inspect","element_id":"x","on":true}),
            json!({"op":"infer","checks":[{"element_id":"x","on":true,"extra":true}]}),
        ] {
            assert!(serde_json::from_value::<Call>(invalid).is_err());
        }
        let inspect = || Plan::InspectControl {
            element_id: "x".into(),
        };
        assert!(Gate::default().finish().is_err());
        let mut gate = Gate::default();
        assert!(gate.stage(inspect(), false).is_err());
        assert!(gate.allow_read("x").is_err());
        gate.stage(inspect(), true).unwrap();
        assert!(gate.query("task", &[]).is_err());
        assert!(gate.allow_read("y").is_err());
        assert!(gate.finish().is_err());

        let mut gate = Gate::default();
        let fact = |on| agent::Fact {
            element_id: "x".into(),
            on,
        };
        assert!(gate.query("task", &[fact(true)]).is_err());
        gate.stage(inspect(), true).unwrap();
        gate.allow_read("x").unwrap();
        let element = native::UiElement {
            id: "x".into(),
            role: "AXCheckBox".into(),
            label: "Checked".into(),
            enabled: true,
            value: None,
            bounds: assist::tests::target().bounds,
        };
        let obs = WindowObservation {
            window: assist::tests::target(),
            elements: vec![element.clone()],
            revision: 1,
            captured_at_ms: 0,
            cursor: None,
            semantic_available: true,
        };
        let result = agent::Inspection::read(&obs, "x", |_, _| Ok((element, 1))).unwrap();
        gate.facts.record("x", result).unwrap();
        assert!(gate.query("task", &[]).is_err());
        assert!(gate.query("task", &[fact(false)]).is_err());
        assert!(gate.query("task", &[fact(true), fact(true)]).is_err());
        assert!(gate
            .query("task", &[fact(true)])
            .unwrap()
            .contains("CONTROL_RESULTS"));
        assert!(gate.stage(inspect(), true).is_err());
        assert!(gate
            .stage(
                Plan::OpenApp {
                    app: "Pages".into()
                },
                true
            )
            .is_err());
        let answer = Plan::Answer {
            text: "Unchanged".into(),
        };
        gate.stage(answer.clone(), true).unwrap();
        assert_eq!(gate.finish().unwrap().0, answer);
    }
}
