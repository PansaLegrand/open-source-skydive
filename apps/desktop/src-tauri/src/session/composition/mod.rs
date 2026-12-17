//! Interruptible, session-local composition for desktop development trials.
//! One submitted turn can plan multiple pages. Each published page needs its
//! own permit, fresh target check and verified readback before the next.
mod draft;
mod layout;
mod store;
#[cfg(test)]
mod tests;

use crate::native::InputActuator;
use draft::Draft;
pub(crate) use draft::{Palette, Proposal};
use serde_json::{json, Value};
use skydive_controller::{ActionPermit, Armed, Controller, Decision, Mode};
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use store::{Change, Observation, Store};

type Result<T> = std::result::Result<T, &'static str>;
const STOPPED: &str = "That composition turn was stopped, superseded or already used.";
const CHANGED: &str = "The draft or selected object changed. Refresh before editing.";
const UNKNOWN: &str = "An edit is awaiting readback. Check its outcome before continuing.";
const UNDO: &str = "No verified edit can be undone in the current draft.";
const PAUSED: &str = "Page creation is paused. Request a fresh continuation.";
const LIFETIME: Duration = Duration::from_secs(90);

#[derive(Clone, Default)]
pub(crate) struct Signal(Arc<AtomicU64>);

impl Signal {
    // An audio/input callback can invalidate the turn without the session lock.
    pub(crate) fn interrupt(&self) {
        self.next();
    }
    fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }
    fn current(&self, turn: u64) -> bool {
        self.0.load(Ordering::SeqCst) == turn
    }
}

struct Input {
    turn: u64,
    request: String,
    before: Observation,
    expires: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Intent {
    Page,
    Edit,
    Undo,
}

struct Expected {
    turn: u64,
    id: u64,
    target: u64,
    intent: Intent,
    before: Observation,
    after: Draft,
    expires: Instant,
}

struct Preview {
    ticket: Armed<Change>,
    expected: Expected,
}

struct Inverse {
    before: Draft,
    verified: Observation,
    target: u64,
}

#[derive(Default)]
pub(crate) struct Engine {
    store: Store,
    controller: Controller,
    next_object: u64,
    planning: Option<Input>,
    preview: Option<Preview>,
    issued: Option<Expected>,
    continuation: Option<Input>,
    history: VecDeque<Inverse>,
}

impl Engine {
    pub(crate) fn signal(&self) -> Signal {
        self.store.signal.clone()
    }

    pub(crate) fn snapshot(&self) -> Value {
        let Ok(observed) = self.store.read() else {
            return Value::Null;
        };
        let running = self.continuation.as_ref().is_some_and(|input| {
            self.store.signal.current(input.turn)
                && input.before == observed
                && input.expires > Instant::now()
        });
        let draft = observed.draft;
        json!({
            "revision": observed.revision, "goal":draft.goal, "selected":draft.selected,
            "pages":draft.pages, "pending":draft.pending.len(), "palette":draft.palette,
            "paused":!draft.pending.is_empty() && !running, "unresolved":self.issued.is_some()
        })
    }

    fn retire(&mut self) {
        self.controller.cancel_through(self.controller.last_id());
        self.planning = None;
        self.preview = None;
        self.continuation = None;
        // Never discard an issued receipt on interruption.
    }

    pub(crate) fn interrupt(&mut self) {
        self.signal().interrupt();
        self.retire();
    }

    pub(crate) fn begin(&mut self, request: &str) -> Result<u64> {
        let turn = self.store.signal.next();
        self.retire();
        if self.issued.is_some() {
            return Err(UNKNOWN);
        }
        layout::validate_text(request, 4096)?;
        self.planning = Some(Input {
            turn,
            request: request.to_owned(),
            before: self.store.read()?,
            expires: Instant::now() + LIFETIME,
        });
        Ok(turn)
    }

    pub(crate) fn stage(&mut self, turn: u64, proposal: Proposal) -> Result<()> {
        let input = self.planning.take_if(|i| i.turn == turn).ok_or(STOPPED)?;
        if !self.store.signal.current(turn) || input.expires <= Instant::now() {
            return Err(STOPPED);
        }
        let mut after = input.before.draft.clone();
        let (target, intent) = if matches!(proposal, Proposal::Undo {}) {
            let undo = self
                .history
                .back()
                .filter(|entry| entry.verified == input.before)
                .ok_or(UNDO)?;
            after = undo.before.clone();
            (undo.target, Intent::Undo)
        } else {
            let intent = if matches!(proposal, Proposal::Create { .. } | Proposal::Resume {}) {
                Intent::Page
            } else {
                Intent::Edit
            };
            let target = after.prepare(proposal, &input.request, &mut self.next_object)?;
            (target, intent)
        };
        self.arm(input, after, target, intent)
    }

    fn arm(&mut self, input: Input, after: Draft, target: u64, intent: Intent) -> Result<()> {
        if self.issued.is_some() {
            return Err(UNKNOWN);
        }
        if !self.store.signal.current(input.turn) || input.expires <= Instant::now() {
            return Err(STOPPED);
        }
        if input.before != self.store.read()? {
            return Err(CHANGED);
        }
        if input.before.draft == after {
            return Err("The draft already matches that change.");
        }
        let id = self.controller.last_id().checked_add(1).ok_or(STOPPED)?;
        let op = Change {
            original: input.before.clone(),
            target,
            next: after.clone(),
            turn: input.turn,
            expires: input.expires,
        };
        let ticket = self
            .controller
            .arm_action(id, Mode::Act, input.before.view(target), 1, op)
            .ok_or(STOPPED)?;
        self.preview = Some(Preview {
            ticket,
            expected: Expected {
                turn: input.turn,
                id,
                target,
                intent,
                before: input.before,
                after,
                expires: input.expires,
            },
        });
        Ok(())
    }

    fn issue(&mut self, turn: u64) -> Result<ActionPermit<Change>> {
        let Preview { ticket, expected } = self
            .preview
            .take_if(|entry| entry.expected.turn == turn)
            .ok_or(STOPPED)?;
        if expected.expires <= Instant::now() || !self.store.signal.current(turn) {
            self.controller.cancel_through(expected.id);
            return Err(STOPPED);
        }
        let fresh = self.store.read();
        if fresh.as_ref() != Ok(&expected.before) {
            self.controller.cancel_through(expected.id);
            return Err(CHANGED);
        }
        let permit = self
            .controller
            .authorize(ticket, fresh?.view(expected.target))
            .map_err(|d| d.as_str())?;
        self.issued = Some(expected);
        Ok(permit)
    }

    pub(crate) fn apply(&mut self, turn: u64) -> Result<()> {
        let permit = self.issue(turn)?;
        self.store.execute(permit);
        self.reconcile()
    }

    pub(crate) fn advance(&mut self, turn: u64) -> Result<()> {
        let input = self
            .continuation
            .take_if(|i| i.turn == turn)
            .ok_or(PAUSED)?;
        let mut after = input.before.draft.clone();
        let target = after.append()?;
        self.arm(input, after, target, Intent::Page)?;
        self.apply(turn)
    }

    // A fresh read can settle a delayed write. Never issue the action again.
    pub(crate) fn reconcile(&mut self) -> Result<()> {
        let expected = self
            .issued
            .as_ref()
            .ok_or("No composition receipt is pending.")?;
        let actual = self.store.read().map_err(|_| UNKNOWN)?;
        let unchanged = actual.draft == expected.before.draft;
        let fresh = Some(actual.revision) == expected.before.revision.checked_add(1)
            && self.store.receipt == Some((expected.id, expected.target))
            && (unchanged || actual.draft.same_identity(&expected.after));
        let verdict = self.controller.observe(
            expected.id,
            actual.view(expected.target),
            fresh.then_some(u64::from(actual.draft == expected.after)),
        );
        if verdict == Decision::Unknown {
            return Err(UNKNOWN);
        }
        let expected = self.issued.take().ok_or(UNKNOWN)?;
        // Do not reconnect an inverse chain across an outside edit, even
        // if a later edit in the new document was successfully undone.
        if self
            .history
            .back()
            .is_some_and(|undo| undo.verified != expected.before)
        {
            self.history.clear();
        }
        if verdict != Decision::Verified {
            if unchanged {
                if let Some(prior) = self.history.back_mut() {
                    prior.verified = actual;
                }
            } else {
                self.history.clear();
            }
            return Err(if self.store.signal.current(expected.turn) {
                CHANGED
            } else {
                STOPPED
            });
        }
        if expected.intent == Intent::Undo {
            self.history.pop_back();
            if let Some(previous) = self.history.back_mut() {
                previous.verified = actual.clone();
            }
        } else {
            if self.history.len() == 32 {
                self.history.pop_front();
            }
            self.history.push_back(Inverse {
                before: expected.before.draft,
                verified: actual.clone(),
                target: expected.target,
            });
        }
        if expected.intent == Intent::Page
            && !actual.draft.pending.is_empty()
            && self.store.signal.current(expected.turn)
            && expected.expires > Instant::now()
        {
            self.continuation = Some(Input {
                turn: expected.turn,
                request: actual.draft.goal.clone(),
                before: actual,
                expires: expected.expires,
            });
        }
        Ok(())
    }
}
