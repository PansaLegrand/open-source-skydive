//! Single-use requests between a local Pi worker and the active native turn.
//! The worker cannot name a provider, change the prompt or submit an effect.
use super::*;
use tokio::sync::oneshot;
#[cfg(debug_assertions)]
mod comparison;
mod gate;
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
    ZoomRegion {
        rect: [u16; 4],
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
    ZoomRegion {
        rect: [u16; 4],
    },
    Zoomed {
        detail: String,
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
    zoom: Option<&'a mut (dyn FnMut([u16; 4]) -> Answer<String> + Send)>,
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
            zoom: None,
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

    pub(in crate::session) fn with_zoom(
        mut self,
        f: &'a mut (dyn FnMut([u16; 4]) -> Answer<String> + Send),
    ) -> Self {
        self.zoom = Some(f);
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
        let mut gate = gate::Gate::default();
        let can_zoom = self.profile == agent::Profile::VisualTask && self.zoom.is_some();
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
                    if gate.zoom_count() >= 2
                        && menu.contains(&Plan::InspectControl {
                            element_id: "region:100,100,300,300".into(),
                        })
                    {
                        return Err(STALE);
                    }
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
                    let staged = gate.stage(proposal, can_inspect, can_zoom)?;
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
                Call::ZoomRegion { rect } => {
                    gate.allow_zoom(rect)?;
                    let handler = self.zoom.as_deref_mut().ok_or(STALE)?;
                    let detail = handler(rect)?;
                    if !current() {
                        return Err(STALE);
                    }
                    Reply::Zoomed { detail }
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
