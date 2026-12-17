//! Isolated test process. Pi sees an opaque turn and one-operation receipts.
//! The immutable draft, proposal, permits and writer live on this side.
use super::{
    composition::{Engine, Proposal},
    *,
};
use agent::composition::{propose, Choice};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use tokio::sync::{mpsc, watch};

mod export;
#[cfg(target_os = "macos")]
mod keynote;
mod publish;
const BAD: &str = "The composition turn is stale or out of sequence.";

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Model {
        task: Option<String>,
        results: Vec<Value>,
    },
    Perform {
        id: String,
        name: String,
        args: Value,
    },
    Finish {
        decision: String,
    },
    Stop {},
    Snapshot {},
    #[cfg(target_os = "macos")]
    Mirror {
        phase: String,
        revision: u64,
    },
    Publish {
        revision: u64,
    },
}

#[derive(Default)]
struct SessionTrial {
    engine: Engine,
    run: Option<Turn>,
    recent: Vec<Value>,
    files: publish::Writer,
    #[cfg(target_os = "macos")]
    mirror: Option<keynote::Mirror>,
    #[cfg(target_os = "macos")]
    launched: bool,
}
struct Turn {
    id: u64,
    receipts: Vec<Value>,
    awaiting: Option<Change>,
    done: bool,
    clarification: Option<String>,
}
struct Change {
    ticket: String,
    first: bool,
    edit: Value,
}
impl Turn {
    fn offer(&mut self, edit: Value, first: bool) -> Answer<Value> {
        if self.awaiting.is_some() || self.done || self.receipts.len() >= 32 {
            return Err(BAD);
        }
        let ticket = format!("{}-{}", self.id, self.receipts.len() + 1);
        let reply = json!({"kind":"function","id":ticket,"name":"apply_reviewed_change","args":{}});
        self.awaiting = Some(Change {
            ticket,
            first,
            edit,
        });
        Ok(reply)
    }
}

impl SessionTrial {
    fn stop(&mut self) {
        self.run = None;
        self.engine.interrupt();
    }
    fn perform(&mut self, id: String, name: &str, args: Value) -> Answer<Value> {
        let run = self.run.as_mut().ok_or(BAD)?;
        let Change {
            ticket,
            first,
            edit,
        } = run.awaiting.take().ok_or(BAD)?;
        if id != ticket || name != "apply_reviewed_change" || args != json!({}) || run.done {
            return Err(BAD);
        }
        if first {
            self.engine.apply(run.id)?;
        } else {
            self.engine.advance(run.id)?;
        }
        let current = self.engine.snapshot();
        let revision = current["revision"].as_u64().ok_or(BAD)?;
        if current["unresolved"] != false {
            return Err(BAD);
        }
        run.receipts.push(json!({"id":ticket,"revision":revision}));
        if self.recent.len() >= 8 {
            self.recent.remove(0);
        }
        self.recent.push(edit.clone());
        Ok(
            json!({"kind":"tool_result","id":ticket,"revision":revision,"state":current,"edit":edit}),
        )
    }
    async fn model(
        &mut self,
        cfg: &Settings,
        task: Option<String>,
        results: Vec<Value>,
    ) -> Answer<Value> {
        if let Some(request) = task {
            if !results.is_empty() || self.run.is_some() {
                return Err(BAD);
            }
            let id = self.engine.begin(&request)?;
            let state = self.engine.snapshot();
            let choice = propose(cfg, &request, &state, &self.recent).await?;
            let mut run = Turn {
                id,
                receipts: vec![],
                awaiting: None,
                done: false,
                clarification: None,
            };
            let reply = match choice {
                Choice::Act(op) => {
                    let edit = if matches!(op, Proposal::Create { .. }) {
                        json!({"op":"create"})
                    } else {
                        serde_json::to_value(&op).map_err(|_| BAD)?
                    };
                    self.engine.stage(id, op)?;
                    run.offer(edit, true)?
                }
                Choice::Ask(text) => {
                    self.engine.interrupt();
                    run.done = true;
                    run.clarification = Some(text);
                    json!({"kind":"summary"})
                }
            };
            self.run = Some(run);
            return Ok(reply);
        }
        let run = self.run.as_mut().ok_or(BAD)?;
        if results.is_empty() || run.receipts != results || run.awaiting.is_some() || run.done {
            return Err(BAD);
        }
        let state = self.engine.snapshot();
        if state["unresolved"] != false {
            return Err(BAD);
        }
        if state["paused"] == false && state["pending"].as_u64().is_some_and(|n| n > 0) {
            return run.offer(json!({"op":"advance"}), false);
        }
        run.done = true;
        Ok(json!({"kind":"summary"}))
    }

    async fn handle(
        &mut self,
        cfg: &Settings,
        input: Input,
        _valid: &dyn Fn() -> bool,
    ) -> Answer<Value> {
        match input {
            Input::Model { task, results } => self.model(cfg, task, results).await,
            Input::Perform { id, name, args } => self.perform(id, &name, args),
            Input::Finish { decision } => {
                let turn = self
                    .run
                    .take()
                    .filter(|t| t.done && t.awaiting.is_none())
                    .ok_or(BAD)?;
                if decision != "answer" {
                    return Err(BAD);
                }
                Ok(json!({"state":self.engine.snapshot(),"clarification":turn.clarification}))
            }
            Input::Stop {} => {
                self.stop();
                Ok(json!({"state":self.engine.snapshot()}))
            }
            Input::Snapshot {} => Ok(json!({"state":self.engine.snapshot()})),
            #[cfg(target_os = "macos")]
            Input::Mirror { phase, revision } if self.run.is_none() && _valid() => {
                let state = self.engine.snapshot();
                if state["revision"] != revision {
                    return Err(BAD);
                }
                let mirror = match phase.as_str() {
                    "open" if !self.launched => {
                        self.launched = true;
                        keynote::Mirror::open(state, _valid)?
                    }
                    "sync" => {
                        let mut editor = self.mirror.take().ok_or(BAD)?;
                        editor.sync(state, _valid)?;
                        editor
                    }
                    "complete" => return self.mirror.take().ok_or(BAD)?.complete(&state, _valid),
                    _ => return Err(BAD),
                };
                let receipt = mirror.receipt();
                self.mirror = Some(mirror);
                Ok(receipt)
            }
            Input::Publish { revision } if self.run.is_none() => {
                self.files.save(&self.engine, revision)
            }
            _ => Err(BAD),
        }
    }
}

#[tokio::test]
#[ignore = "Only through npm run bench:present with disposable data"]
async fn conversation() {
    let settings = agent::typed::test_profile();
    let mut host = SessionTrial::default();
    let signal = host.engine.signal();
    let (tx, mut rx) = mpsc::channel(8);
    let (cancel, mut changes) = watch::channel(0u64);
    std::thread::spawn(move || {
        let mut stamp = 0;
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if line.len() > 32768 {
                break;
            }
            let Ok(input) = serde_json::from_str::<Input>(&line) else {
                break;
            };
            if matches!(input, Input::Stop {}) {
                signal.interrupt();
                stamp += 1;
                cancel.send_replace(stamp);
            }
            if tx.blocking_send((stamp, input)).is_err() {
                return;
            }
        }
        signal.interrupt();
    });
    while let Some((stamp, input)) = rx.recv().await {
        let result = if stamp != *changes.borrow_and_update() {
            Err(BAD)
        } else {
            let watch = changes.clone();
            let valid = || *watch.borrow() == stamp && watch.has_changed().is_ok();
            tokio::select! {
                biased;
                _=changes.changed()=>Err(BAD),
                value=host.handle(&settings,input,&valid)=>value
            }
        };
        if result.is_err() {
            host.stop();
        }
        let mut status = pi::trial::typed_receipt();
        match result {
            Ok(data) => status["result"] = data,
            Err(reason) => status["failure"] = json!(reason),
        }
        println!("STUDIO {status}");
        io::stdout().flush().unwrap();
    }
}

#[test]
fn pi_cannot_forge_receipts_or_replay_a_change() {
    let mut host = SessionTrial::default();
    let id = host.engine.begin("Disposable request").unwrap();
    let mut run = Turn {
        id,
        receipts: vec![],
        awaiting: None,
        done: false,
        clarification: None,
    };
    let ticket = run.offer(json!({}), true).unwrap();
    host.run = Some(run);
    assert!(host
        .perform("other".into(), "apply_reviewed_change", json!({}))
        .is_err());
    assert!(host
        .perform(
            ticket["id"].as_str().unwrap().into(),
            "apply_reviewed_change",
            json!({})
        )
        .is_err());
    assert_eq!(host.engine.snapshot()["revision"], 0);
}
