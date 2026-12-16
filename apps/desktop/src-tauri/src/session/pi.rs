//! Single-use requests between a local Pi worker and the active native turn.
//! The worker cannot name a provider, change the prompt or submit an effect.
use super::*;
use tokio::sync::oneshot;
#[cfg(debug_assertions)]
mod comparison;
#[cfg(debug_assertions)]
pub(super) use comparison::once as compare_smoke;

const STALE: &str = "The planning request expired or changed. No action was issued.";
const LOST: &str = "The Pi worker did not complete the request. Check the build and try again.";

#[derive(Deserialize, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Call {
    Infer { checks: Vec<agent::Fact> },
    Inspect { element_id: String },
    Finish {},
    Abort {},
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reply {
    InspectControl { element_id: String },
    State { on: bool },
    Proposed,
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
    fn receive_pi(
        &mut self,
        turn: u64,
        ticket: u64,
        seq: u32,
        call: Call,
    ) -> Answer<oneshot::Receiver<Reply>> {
        if !self.current(turn)
            || !self
                .pi
                .as_ref()
                .is_some_and(|w| (w.turn, w.ticket, w.seq) == (turn, ticket, seq))
        {
            return Err(STALE);
        }
        let (respond, reply) = oneshot::channel();
        self.pi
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
    let reply = lock_session(&state).receive_pi(turn, ticket, seq, call)?;
    reply.await.map_err(|_| LOST)
}

// A fresh ticket also distinguishes a fresh observation in the same turn.
pub(super) struct Bridge<'a> {
    rt: &'a Runtime,
    app: &'a AppHandle,
    turn: u64,
    ticket: u64,
    seq: u32,
    reply: Option<oneshot::Sender<Reply>>,
}
impl<'a> Bridge<'a> {
    pub(super) fn new(rt: &'a Runtime, app: &'a AppHandle, turn: u64) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            rt,
            app,
            turn,
            ticket: NEXT.fetch_add(1, Ordering::Relaxed),
            seq: 0,
            reply: None,
        }
    }

    async fn exchange(
        &mut self,
        start: Option<(&str, bool)>,
        result: Option<Reply>,
    ) -> Answer<Call> {
        let (send, receive) = oneshot::channel();
        {
            let mut s = lock_session(self.rt);
            if !s.current(self.turn) || s.pi.is_some() {
                return Err(STALE);
            }
            s.pi = Some(Waiting {
                turn: self.turn,
                ticket: self.ticket,
                seq: self.seq,
                send,
            });
        }
        self.seq += 1;
        if let Some((task, can_inspect)) = start {
            let message = serde_json::json!({"turn":self.turn,"ticket":self.ticket,"task":task,"canInspect":can_inspect});
            self.app
                .emit_to("main", "pi:start", message)
                .map_err(|_| LOST)?;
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
impl Drop for Bridge<'_> {
    fn drop(&mut self) {
        // No session lock on cancellation. The turn owner retires Waiting.
        let _ = self.app.emit_to("main", "pi:retire", self.ticket);
    }
}

pub(super) async fn no_read(_: String) -> Answer<agent::Inspection> {
    Err("No approval to inspect this control.")
}

// This is an RPC handler. Inference and observation are never started
// speculatively. Each needs a separate call from Pi in the correct phase.
impl Bridge<'_> {
    pub(super) async fn run<P, R>(
        mut self,
        task: &str,
        can_inspect: bool,
        mut infer: impl FnMut(String) -> P,
        mut read: impl FnMut(String) -> R,
        mut progress: impl FnMut(&[String]),
    ) -> Answer<(Plan, agent::Evidence)>
    where
        P: std::future::Future<Output = Answer<Plan>>,
        R: std::future::Future<Output = Answer<agent::Inspection>>,
    {
        let mut gate = Gate::default();
        let mut call = self.exchange(Some((task, can_inspect)), None).await?;
        let (rt, turn) = (self.rt, self.turn);
        let current = || lock_session(rt).current(turn);
        loop {
            if !current() {
                return Err(STALE);
            }
            let reply = match call {
                Call::Infer { checks } => {
                    let query = gate.query(task, &checks)?;
                    let proposal = infer(query).await?;
                    if !current() {
                        return Err(STALE);
                    }
                    gate.facts.verify(&mut read, &current).await?;
                    gate.stage(proposal, can_inspect)?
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
                Call::Finish {} => {
                    let outcome = gate.finish()?;
                    self.reply
                        .take()
                        .ok_or(LOST)?
                        .send(Reply::Closed)
                        .map_err(|_| LOST)?;
                    return Ok(outcome);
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
                Reply::Proposed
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
            None | Some(Plan::InspectControl { .. }) => Err(STALE),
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
        s.pi = Some(Waiting {
            turn,
            ticket: 9,
            seq: 3,
            send,
        });
        for (id, key, seq) in [(turn + 1, 9, 3), (turn, 8, 3), (turn, 9, 2), (turn, 9, 4)] {
            assert!(s.receive_pi(id, key, seq, Call::Finish {}).is_err());
        }
        let response = s
            .receive_pi(turn, 9, 3, Call::Infer { checks: vec![] })
            .unwrap();
        assert!(s.receive_pi(turn, 9, 3, Call::Finish {}).is_err());
        let (_, respond) = receive.await.unwrap();
        respond.send(Reply::Proposed).unwrap();
        assert_eq!(response.await.unwrap(), Reply::Proposed);
        let (send, receive) = oneshot::channel();
        s.pi = Some(Waiting {
            turn,
            ticket: 9,
            seq: 4,
            send,
        });
        s.stop_all();
        assert!(receive.await.is_err());
        assert!(s.receive_pi(turn, 9, 4, Call::Finish {}).is_err());
        assert!(s.pending_tool.is_none() && s.pending_action.is_none());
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
