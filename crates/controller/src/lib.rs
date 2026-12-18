#![no_std]
#![forbid(unsafe_code)]

//! Single-owner policy for a scoped, reversible operation. No OS input or model access.
//! The adapter must read the view again at dispatch and report independent evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub window: u64,
    pub revision: u64,
    pub target: u64,
}

/// Classification belongs to the trusted operation type. No classification
/// is inferred from a tool name, model response or renderer flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiskTier {
    ReadOnly,
    Bounded,
    Consequential,
}

impl RiskTier {
    /// Tier 2 has no approval mechanism in this release. A future confirmed
    /// operation must bind both the destination and the final payload.
    pub const fn permits_action(self) -> bool {
        matches!(self, Self::Bounded)
    }
}

/// Every actuator operation must explicitly classify all supported effects.
/// An unclassified payload cannot be armed.
///
/// ```compile_fail
/// use skydive_controller::{Controller, Mode, View};
/// let view = View {window: 1, revision: 1, target: 1};
/// Controller::default().arm_action(1, Mode::Act, view, 1, "arbitrary command");
/// ```
pub trait ActionPolicy {
    fn risk_tier(&self) -> RiskTier;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Guide,
    Act,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Permit,
    Cancelled,
    ReadOnly,
    Refresh,
    Pending,
    Verified,
    Unknown,
    Mismatch,
}

impl Decision {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Permit => "permit",
            Self::Cancelled => "cancelled",
            Self::ReadOnly => "read_only",
            Self::Refresh => "refresh",
            Self::Pending => "pending",
            Self::Verified => "verified",
            Self::Unknown => "unknown",
            Self::Mismatch => "mismatch",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControllerState {
    Idle,
    Armed { id: u64, mode: Mode, view: View },
    PendingReconciliation { id: u64, view: View },
}

/// Binds a consequential (Tier 2) operation to the exact destination and final
/// payload shown to the user at confirmation time. Zero hashes are rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PayloadBinding {
    pub destination_hash: u64,
    pub payload_hash: u64,
}

impl PayloadBinding {
    pub const fn is_valid(self) -> bool {
        self.destination_hash != 0 && self.payload_hash != 0
    }
}

/// Operation intent stays in Rust. There is deliberately no public constructor,
/// clone, serialization or payload substitution API on any ticket or approval.
#[derive(Debug)]
pub struct Armed<T> {
    id: u64,
    nonce: u64,
    operation: T,
}

/// A staged Tier 2 operation awaiting explicit human confirmation of its exact
/// destination, payload and live view.
#[derive(Debug)]
pub struct ArmedConsequential<T> {
    id: u64,
    nonce: u64,
    binding: PayloadBinding,
    operation: T,
}

/// Single-use linear proof that a human explicitly confirmed the exact
/// destination and payload for one armed Tier 2 operation.
#[must_use]
#[derive(Debug)]
pub struct HumanConfirmation {
    id: u64,
    nonce: u64,
    view: View,
    binding: PayloadBinding,
}

#[must_use]
#[derive(Debug)]
pub struct ActionPermit<T> {
    id: u64,
    view: View,
    operation: T,
}

impl<T> ActionPermit<T> {
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn view(&self) -> View {
        self.view
    }
    pub fn operation(&self) -> &T {
        &self.operation
    }
    pub fn into_operation(self) -> T {
        self.operation
    }
}

#[derive(Clone, Copy, Debug)]
struct Proposal {
    id: u64,
    mode: Mode,
    view: View,
    expected: u64,
    nonce: u64,
    issued: bool,
}

#[derive(Default, Debug)]
pub struct Controller {
    last_id: u64,
    active: Option<Proposal>,
}

impl Controller {
    pub fn last_id(&self) -> u64 {
        self.last_id
    }

    pub fn state(&self) -> ControllerState {
        match self.active {
            None => ControllerState::Idle,
            Some(p) if p.issued => ControllerState::PendingReconciliation {
                id: p.id,
                view: p.view,
            },
            Some(p) => ControllerState::Armed {
                id: p.id,
                mode: p.mode,
                view: p.view,
            },
        }
    }

    /// IDs come from the local input layer, never the planner. They cannot be reused.
    pub fn arm(&mut self, id: u64, mode: Mode, view: View, expected: u64) -> bool {
        if id <= self.last_id || self.active.is_some() {
            return false;
        }
        self.last_id = id;
        static NEXT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);
        self.active = Some(Proposal {
            nonce: NEXT.fetch_add(1, core::sync::atomic::Ordering::Relaxed),
            id,
            mode,
            view,
            expected,
            issued: false,
        });
        true
    }

    pub fn arm_action<T: ActionPolicy>(
        &mut self,
        id: u64,
        mode: Mode,
        view: View,
        expected: u64,
        operation: T,
    ) -> Option<Armed<T>> {
        if mode != Mode::Act
            || !operation.risk_tier().permits_action()
            || !self.arm(id, mode, view, expected)
        {
            return None;
        }
        Some(Armed {
            id,
            nonce: self.active?.nonce,
            operation,
        })
    }
    /// Resolve the target first, then call immediately before the native effect.
    pub fn authorize<T: ActionPolicy>(
        &mut self,
        ticket: Armed<T>,
        current: View,
    ) -> Result<ActionPermit<T>, Decision> {
        if self.active.is_none_or(|p| p.nonce != ticket.nonce) {
            return Err(Decision::Cancelled);
        }
        if !ticket.operation.risk_tier().permits_action() {
            self.cancel_through(ticket.id);
            return Err(Decision::Cancelled);
        }
        match self.dispatch(ticket.id, current) {
            Decision::Permit => Ok(ActionPermit {
                id: ticket.id,
                view: current,
                operation: ticket.operation,
            }),
            other => Err(other),
        }
    }

    /// Stage a Tier 2 consequential operation bound to exact non-zero
    /// destination and payload hashes. Cannot be authorized without a matching
    /// one-use `HumanConfirmation`.
    pub fn arm_consequential<T: ActionPolicy>(
        &mut self,
        id: u64,
        view: View,
        expected: u64,
        binding: PayloadBinding,
        operation: T,
    ) -> Option<ArmedConsequential<T>> {
        if operation.risk_tier() != RiskTier::Consequential
            || !binding.is_valid()
            || !self.arm(id, Mode::Act, view, expected)
        {
            return None;
        }
        Some(ArmedConsequential {
            id,
            nonce: self.active?.nonce,
            binding,
            operation,
        })
    }

    /// Mint a one-use confirmation token only when the trusted host confirms
    /// the exact live view, destination hash, and payload hash of an active
    /// armed Tier 2 ticket. Never call from silence, a timer, or model prose.
    pub fn confirm_consequential<T: ActionPolicy>(
        &self,
        ticket: &ArmedConsequential<T>,
        current: View,
        confirmed_binding: PayloadBinding,
    ) -> Option<HumanConfirmation> {
        let active = self.active?;
        if active.issued
            || active.mode != Mode::Act
            || active.id != ticket.id
            || active.nonce != ticket.nonce
            || active.view != current
            || !confirmed_binding.is_valid()
            || confirmed_binding != ticket.binding
            || ticket.operation.risk_tier() != RiskTier::Consequential
        {
            return None;
        }
        Some(HumanConfirmation {
            id: ticket.id,
            nonce: ticket.nonce,
            view: current,
            binding: confirmed_binding,
        })
    }

    /// Consume both the armed Tier 2 ticket and its matching one-use human
    /// confirmation immediately before dispatch. Any edit, cancellation, or
    /// view change cancels the ticket and refuses dispatch.
    pub fn authorize_consequential<T: ActionPolicy>(
        &mut self,
        ticket: ArmedConsequential<T>,
        confirmation: HumanConfirmation,
        current: View,
    ) -> Result<ActionPermit<T>, Decision> {
        if self.active.is_none_or(|p| p.nonce != ticket.nonce)
            || confirmation.id != ticket.id
            || confirmation.nonce != ticket.nonce
            || confirmation.binding != ticket.binding
            || !ticket.binding.is_valid()
            || ticket.operation.risk_tier() != RiskTier::Consequential
        {
            self.cancel_through(ticket.id);
            return Err(Decision::Cancelled);
        }
        if confirmation.view != current {
            self.cancel_through(ticket.id);
            return Err(Decision::Refresh);
        }
        match self.dispatch(ticket.id, current) {
            Decision::Permit => Ok(ActionPermit {
                id: ticket.id,
                view: current,
                operation: ticket.operation,
            }),
            other => Err(other),
        }
    }

    /// Retire every outstanding proposal up to a local high-water mark. A late cancel
    /// for an earlier turn must not suppress a newer user request.
    pub fn cancel_through(&mut self, id: u64) {
        self.last_id = self.last_id.max(id);
        if self.active.is_some_and(|p| p.id <= id && !p.issued) {
            self.active = None;
        }
        // An already issued effect must be reconciled, never replayed on interrupt.
    }

    pub fn dispatch(&mut self, id: u64, current: View) -> Decision {
        let Some(p) = self.active.as_mut().filter(|p| p.id == id) else {
            return Decision::Cancelled;
        };
        if p.issued {
            return Decision::Pending;
        }
        if p.mode == Mode::Guide {
            return Decision::ReadOnly;
        }
        if p.view != current {
            self.active = None;
            return Decision::Refresh;
        }
        p.issued = true;
        Decision::Permit
    }

    /// A receipt describes the same logical object even if its control was dismissed.
    /// A missing result freezes new work. Only a fresh observation can settle it.
    pub fn observe(&mut self, id: u64, after: View, result: Option<u64>) -> Decision {
        let Some(p) = self.active.filter(|p| p.issued && p.id == id) else {
            return Decision::Cancelled;
        };
        if after.window != p.view.window
            || after.target != p.view.target
            || after.revision <= p.view.revision
            || result.is_none()
        {
            return Decision::Unknown;
        }
        self.active = None;
        if result == Some(p.expected) {
            Decision::Verified
        } else {
            Decision::Mismatch
        }
    }

    /// Explicitly release a reconciliation lock after a human has inspected an Unknown
    /// outcome. Never call this automatically from a planner or background worker.
    pub fn acknowledge_reconciled(&mut self, id: u64) -> bool {
        if self.active.is_some_and(|p| p.issued && p.id == id) {
            self.active = None;
            true
        } else {
            false
        }
    }
}
