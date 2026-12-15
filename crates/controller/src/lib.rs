//! Single-owner policy for a scoped, reversible operation. No OS input or model access.
//! The adapter must read the view again at dispatch and report independent evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub window: u64,
    pub revision: u64,
    pub target: u64,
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

#[derive(Clone, Copy, Debug)]
struct Proposal {
    id: u64,
    mode: Mode,
    view: View,
    expected: u64,
    issued: bool,
}

#[derive(Default, Debug)]
pub struct Controller {
    last_id: u64,
    active: Option<Proposal>,
}

impl Controller {
    /// IDs come from the local input layer, never the planner. They cannot be reused.
    pub fn arm(&mut self, id: u64, mode: Mode, view: View, expected: u64) -> bool {
        if id <= self.last_id || self.active.is_some() {
            return false;
        }
        self.last_id = id;
        self.active = Some(Proposal {
            id,
            mode,
            view,
            expected,
            issued: false,
        });
        true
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
}
