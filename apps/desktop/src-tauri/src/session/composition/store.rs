//! A local canvas store. Serialize the actual committed document and read
//! it back independently. Nothing in this adapter can reach a file or OS app.
use super::{draft::Draft, Result, Signal, CHANGED};
use crate::native::InputActuator;
use skydive_controller::{ActionPermit, ActionPolicy, RiskTier, View};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Observation {
    pub owner: u64,
    pub revision: u64,
    pub draft: Draft,
}

impl Observation {
    pub fn view(&self, target: u64) -> View {
        View {
            window: self.owner,
            revision: self.revision,
            target,
        }
    }
}

// A single private, validated draft replacement. External callers can
// propose edits but cannot supply a document, a receipt or a target view.
pub(super) struct Change {
    pub original: Observation,
    pub target: u64,
    pub next: Draft,
    pub turn: u64,
    pub expires: Instant,
}

impl ActionPolicy for Change {
    fn risk_tier(&self) -> RiskTier {
        if self.target != 0 && self.next != self.original.draft && Instant::now() < self.expires {
            RiskTier::Bounded
        } else {
            RiskTier::Consequential
        }
    }
}

pub(super) struct Store {
    pub signal: Signal,
    pub owner: u64,
    pub revision: u64,
    pub bytes: Vec<u8>,
    pub receipt: Option<(u64, u64)>,
}

impl Default for Store {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            signal: Signal::default(),
            owner: NEXT.fetch_add(1, Ordering::Relaxed),
            revision: 0,
            bytes: serde_json::to_vec(&Draft::default()).expect("static empty draft"),
            receipt: None,
        }
    }
}

impl Store {
    pub fn read(&self) -> Result<Observation> {
        Ok(Observation {
            owner: self.owner,
            revision: self.revision,
            draft: serde_json::from_slice(&self.bytes).map_err(|_| CHANGED)?,
        })
    }
}

impl InputActuator for Store {
    type Op = Change;
    type Receipt = ();

    fn execute(&mut self, permit: ActionPermit<Change>) {
        let id = permit.id();
        let view = permit.view();
        let op = permit.into_operation();
        if view != op.original.view(op.target) || self.read().as_ref() != Ok(&op.original) {
            return;
        }
        let Some(revision) = self.revision.checked_add(1) else {
            return;
        };
        let Ok(bytes) = serde_json::to_vec(&op.next) else {
            return;
        };
        // Check cancellation after every potentially slow preparation. A
        // refusal at this gate records a fresh observation of unchanged state.
        if Instant::now() < op.expires && self.signal.current(op.turn) {
            self.bytes = bytes;
        }
        self.revision = revision;
        self.receipt = Some((id, view.target));
    }
}
