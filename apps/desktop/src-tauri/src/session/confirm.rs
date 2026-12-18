//! Trusted native Tier 2 (consequential) confirmation ledger.
//!
//! Tier 2 actuators remain disabled by default in this preview build. This
//! module enforces the payload-binding, invalidation, one-use consumption, and
//! reconciliation contract required before any consequential effect can dispatch.
use super::*;
use skydive_controller::{ActionPolicy, ArmedConsequential, PayloadBinding, RiskTier};

#[allow(dead_code)]
const EXPIRED: &str = "This confirmation changed or expired. No consequential action ran.";
#[allow(dead_code)]
const LIFETIME: Duration = Duration::from_secs(30);

#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ConsequentialOp {
    pub kind: &'static str,
    pub destination: String,
    pub payload: String,
}

impl ActionPolicy for ConsequentialOp {
    fn risk_tier(&self) -> RiskTier {
        RiskTier::Consequential
    }
}

#[allow(dead_code)]
pub(super) fn bind_payload(destination: &str, payload: &str) -> PayloadBinding {
    // Ensure non-zero FNV-1a hashes so valid bindings always pass kernel checks.
    PayloadBinding {
        destination_hash: hash_str(destination).max(1),
        payload_hash: hash_str(payload).max(1),
    }
}

#[allow(dead_code)]
pub(super) struct PendingConfirmation {
    turn: u64,
    scope: Scope,
    window: WindowInfo,
    view: View,
    until: Instant,
    planner: std::sync::Weak<Settings>,
    destination: String,
    payload: String,
    ticket: ArmedConsequential<ConsequentialOp>,
}

#[allow(dead_code)]
impl Session {
    /// Stage one consequential action bound to the exact live window, turn,
    /// destination, and final payload. Never arms automatically or on a timer.
    pub(super) fn stage_consequential(
        &mut self,
        turn: u64,
        kind: &'static str,
        destination: String,
        payload: String,
    ) -> Answer<()> {
        if !self.current(turn)
            || self.execution.issuing
            || self.reviews.consequential.is_some()
            || self.controller.state() != ControllerState::Idle
            || destination.trim().is_empty()
            || payload.trim().is_empty()
        {
            return Err(EXPIRED);
        }
        let window = self
            .target
            .last_observation
            .as_ref()
            .ok_or(EXPIRED)?
            .window
            .clone();
        let scope = self.scope().ok_or(EXPIRED)?;
        if Scope::from(&window) != scope {
            return Err(EXPIRED);
        }
        let binding = bind_payload(&destination, &payload);
        let id = self.alloc_id();
        self.execution.revision += 1;
        let view = View {
            window: scope.id,
            revision: self.execution.revision,
            target: binding.destination_hash ^ binding.payload_hash,
        };
        let op = ConsequentialOp {
            kind,
            destination: destination.clone(),
            payload: payload.clone(),
        };
        let ticket = self
            .controller
            .arm_consequential(id, view, 1, binding, op)
            .ok_or(EXPIRED)?;
        self.reviews.consequential = Some(PendingConfirmation {
            turn,
            scope,
            window,
            view,
            until: Instant::now() + LIFETIME,
            planner: Arc::downgrade(&self.settings),
            destination,
            payload,
            ticket,
        });
        Ok(())
    }

    /// Consume the staged Tier 2 confirmation ONLY when the user explicitly
    /// confirms the exact destination and payload on the unchanged window and turn.
    pub(super) fn confirm_and_authorize_consequential(
        &mut self,
        turn: u64,
        destination: &str,
        payload: &str,
        live_window: &WindowInfo,
    ) -> Answer<ActionPermit<ConsequentialOp>> {
        let pending = self.reviews.consequential.take().ok_or(EXPIRED)?;
        if !self.current(turn)
            || pending.turn != turn
            || Instant::now() >= pending.until
            || !pending.planner.ptr_eq(&Arc::downgrade(&self.settings))
            || self.scope() != Some(pending.scope)
            || focus::check_identity(&pending.window, live_window).is_err()
            || pending.window.bounds != live_window.bounds
            || pending.destination != destination
            || pending.payload != payload
        {
            self.controller.cancel_through(self.execution.next_id);
            return Err(EXPIRED);
        }
        let binding = bind_payload(destination, payload);
        let confirmation = self
            .controller
            .confirm_consequential(&pending.ticket, pending.view, binding)
            .ok_or(EXPIRED)?;
        self.controller
            .authorize_consequential(pending.ticket, confirmation, pending.view)
            .map_err(|_| EXPIRED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session_with_window() -> (Session, u64, WindowInfo) {
        let mut s = Session::new();
        let w = assist::tests::target();
        s.target.selected_window = Some(Scope::from(&w));
        s.target.last_observation = Some(WindowObservation {
            window: w.clone(),
            revision: 1,
            captured_at_ms: 1,
            elements: vec![],
            cursor: None,
            semantic_available: true,
        });
        let turn = s.begin_turn().unwrap();
        (s, turn, w)
    }

    #[test]
    fn consequential_confirmation_enforces_payload_invalidation_and_reconciliation() {
        for mode in 0..7 {
            let (mut s, turn, mut w) = session_with_window();
            s.stage_consequential(
                turn,
                "send_mail",
                "alice@example.com".into(),
                "Hello".into(),
            )
            .unwrap();
            match mode {
                0 => s.stop_all(),
                1 => s.reviews.consequential.as_mut().unwrap().until = Instant::now(),
                2 => s.settings = Arc::new(Settings::default()),
                3 => w.title.push_str(" (edited)"),
                4 => {
                    assert!(s
                        .confirm_and_authorize_consequential(
                            turn,
                            "mallory@example.com",
                            "Hello",
                            &w
                        )
                        .is_err());
                    assert_eq!(s.controller.state(), ControllerState::Idle);
                    continue;
                }
                5 => {
                    assert!(s
                        .confirm_and_authorize_consequential(
                            turn,
                            "alice@example.com",
                            "Wire $5000",
                            &w
                        )
                        .is_err());
                    assert_eq!(s.controller.state(), ControllerState::Idle);
                    continue;
                }
                _ => {
                    // Valid explicit confirmation consumes once and locks on Unknown readback.
                    let permit = s
                        .confirm_and_authorize_consequential(turn, "alice@example.com", "Hello", &w)
                        .unwrap();
                    let action_id = permit.id();
                    let view = permit.view();
                    assert_eq!(permit.into_operation().destination, "alice@example.com");
                    // Replay is impossible.
                    assert!(
                        s.confirm_and_authorize_consequential(
                            turn,
                            "alice@example.com",
                            "Hello",
                            &w,
                        )
                        .is_err()
                    );
                    // Unknown outcome locks controller until explicit human reconciliation.
                    let after = View {
                        revision: view.revision + 1,
                        ..view
                    };
                    assert_eq!(
                        s.controller.observe(action_id, after, None),
                        Decision::Unknown
                    );
                    assert!(s
                        .stage_consequential(
                            turn,
                            "send_mail",
                            "alice@example.com".into(),
                            "Second".into(),
                        )
                        .is_err());
                    s.reconcile(action_id).unwrap();
                    assert_eq!(s.controller.state(), ControllerState::Idle);
                    continue;
                }
            }
            assert!(s
                .confirm_and_authorize_consequential(turn, "alice@example.com", "Hello", &w)
                .is_err());
        }
    }
}
