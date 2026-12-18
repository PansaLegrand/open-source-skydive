use skydive_controller::{Controller, ControllerState, Decision::*, Mode, View};
const BEFORE: View = View {
    window: 7,
    revision: 10,
    target: 42,
};
const AFTER: View = View {
    revision: 11,
    ..BEFORE
};

fn armed() -> Controller {
    let mut c = Controller::default();
    assert!(c.arm(1, Mode::Act, BEFORE, 99));
    c
}

#[test]
fn cancel_beats_late_arm() {
    let mut c = Controller::default();
    c.cancel_through(2);
    assert!(!c.arm(1, Mode::Act, BEFORE, 99));
    assert!(!c.arm(2, Mode::Act, BEFORE, 99));
    assert_eq!(c.dispatch(1, BEFORE), Cancelled);
}

#[test]
fn guide_has_no_write_privilege() {
    let mut c = Controller::default();
    assert!(c.arm(1, Mode::Guide, BEFORE, 99));
    assert_eq!(c.dispatch(1, BEFORE), ReadOnly);
    assert!(!c.arm(1, Mode::Act, BEFORE, 99));
}

#[test]
fn correction_rejects_old_action_and_old_cancellation() {
    let mut c = armed();
    c.cancel_through(1);
    assert!(c.arm(2, Mode::Act, AFTER, 100));
    c.cancel_through(1);
    assert_eq!(c.dispatch(1, BEFORE), Cancelled);
    assert_eq!(c.dispatch(2, AFTER), Permit);
}

#[test]
fn scope_or_target_changes_retire_the_proposal() {
    for view in [
        AFTER,
        View {
            window: 8,
            ..BEFORE
        },
        View {
            target: 4,
            ..BEFORE
        },
    ] {
        let mut c = armed();
        assert_eq!(c.dispatch(1, view), Refresh);
        assert_eq!(c.dispatch(1, BEFORE), Cancelled);
    }
}

#[test]
fn late_and_wrong_receipts_cannot_complete_a_step() {
    let mut c = armed();
    assert_eq!(c.observe(1, AFTER, Some(99)), Cancelled);
    assert_eq!(c.dispatch(1, BEFORE), Permit);
    assert_eq!(c.observe(2, AFTER, Some(99)), Cancelled);
    for view in [
        BEFORE,
        View {
            target: 50,
            ..AFTER
        },
        View {
            window: 10,
            ..AFTER
        },
    ] {
        assert_eq!(c.observe(1, view, Some(99)), Unknown);
    }
    assert_eq!(c.observe(1, AFTER, None), Unknown);
    assert_eq!(c.dispatch(1, BEFORE), Pending);
    assert_eq!(c.observe(1, AFTER, Some(99)), Verified);
    assert_eq!(c.dispatch(1, BEFORE), Cancelled);
    assert!(!c.arm(1, Mode::Act, BEFORE, 99));
}

#[test]
fn cancelling_an_issued_effect_requires_reconciliation() {
    let mut c = armed();
    assert_eq!(c.dispatch(1, BEFORE), Permit);
    c.cancel_through(1);
    assert!(!c.arm(2, Mode::Act, AFTER, 100));
    assert_eq!(c.observe(1, AFTER, Some(20)), Mismatch);
    assert!(c.arm(2, Mode::Act, AFTER, 100));
}

#[test]
fn state_and_explicit_reconciliation_unlock_unknown_effect() {
    let mut c = Controller::default();
    assert_eq!(c.state(), ControllerState::Idle);
    assert!(c.arm(3, Mode::Act, BEFORE, 7));
    assert_eq!(
        c.state(),
        ControllerState::Armed {
            id: 3,
            mode: Mode::Act,
            view: BEFORE,
        }
    );
    assert!(!c.acknowledge_reconciled(3));
    assert_eq!(c.dispatch(3, BEFORE), Permit);
    assert_eq!(
        c.state(),
        ControllerState::PendingReconciliation {
            id: 3,
            view: BEFORE,
        }
    );
    assert_eq!(c.observe(3, AFTER, None), Unknown);
    assert!(!c.acknowledge_reconciled(2));
    assert!(c.acknowledge_reconciled(3));
    assert_eq!(c.state(), ControllerState::Idle);
    assert_eq!(c.last_id(), 3);
    assert_eq!(Unknown.as_str(), "unknown");
    assert_eq!(Verified.as_str(), "verified");
}

#[test]
fn deterministic_mixed_replay() {
    let mut c = Controller::default();
    let mut verified = 0;
    for n in 1..=10000 {
        assert!(c.arm(n, Mode::Act, BEFORE, n));
        match n % 4 {
            0 => {
                c.cancel_through(n);
                assert_eq!(c.dispatch(n, BEFORE), Cancelled);
            }
            1 => assert_eq!(c.dispatch(n, AFTER), Refresh),
            _ => {
                assert_eq!(c.dispatch(n, BEFORE), Permit);
                assert_eq!(c.dispatch(n, BEFORE), Pending);
                assert_eq!(c.observe(n, AFTER, None), Unknown);
                let expected = if n % 4 == 2 {
                    verified += 1;
                    Verified
                } else {
                    Mismatch
                };
                assert_eq!(c.observe(n, AFTER, Some(n / 2 * 2)), expected);
            }
        }
    }
    assert_eq!(verified, 2500);
}

#[derive(Debug)]
struct Example(&'static str);
impl skydive_controller::ActionPolicy for Example {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        skydive_controller::RiskTier::Bounded
    }
}

#[test]
fn permit_binds_operation_and_controller_and_is_consumed_once() {
    let mut a = Controller::default();
    let mut b = Controller::default();
    let wrong = a
        .arm_action(1, Mode::Act, BEFORE, 1, Example("left"))
        .unwrap();
    let right = b
        .arm_action(1, Mode::Act, BEFORE, 1, Example("right"))
        .unwrap();
    assert_eq!(b.authorize(wrong, BEFORE).unwrap_err(), Cancelled);
    let permit = b.authorize(right, BEFORE).unwrap();
    assert_eq!(permit.id(), 1);
    assert_eq!(permit.into_operation().0, "right");
    assert_eq!(b.dispatch(1, BEFORE), Pending);
    a.cancel_through(1);
    let stale = a
        .arm_action(2, Mode::Act, BEFORE, 1, Example("old"))
        .unwrap();
    assert_eq!(a.authorize(stale, AFTER).unwrap_err(), Refresh);
    let stopped = a
        .arm_action(3, Mode::Act, BEFORE, 1, Example("old"))
        .unwrap();
    a.cancel_through(3);
    assert_eq!(a.authorize(stopped, BEFORE).unwrap_err(), Cancelled);
}

#[test]
fn only_bounded_operations_can_receive_a_permit_and_risk_is_rechecked() {
    use skydive_controller::{ActionPolicy, RiskTier};
    use std::cell::Cell;
    #[derive(Debug)]
    struct Change<'a>(&'a Cell<RiskTier>);
    impl ActionPolicy for Change<'_> {
        fn risk_tier(&self) -> RiskTier {
            self.0.get()
        }
    }

    let mut c = Controller::default();
    for tier in [
        RiskTier::ReadOnly,
        RiskTier::Bounded,
        RiskTier::Consequential,
    ] {
        let risk = Cell::new(tier);
        assert!(c
            .arm_action(1, Mode::Guide, BEFORE, 1, Change(&risk))
            .is_none());
        if tier != RiskTier::Bounded {
            assert!(c
                .arm_action(1, Mode::Act, BEFORE, 1, Change(&risk))
                .is_none());
        }
        assert_eq!(c.state(), ControllerState::Idle);
        assert_eq!(c.last_id(), 0);
    }
    let risk = Cell::new(RiskTier::Bounded);
    let ticket = c
        .arm_action(1, Mode::Act, BEFORE, 1, Change(&risk))
        .unwrap();
    risk.set(RiskTier::Consequential);
    assert_eq!(c.authorize(ticket, BEFORE).unwrap_err(), Cancelled);
    assert_eq!(c.state(), ControllerState::Idle);
    risk.set(RiskTier::Bounded);
    let ticket = c
        .arm_action(2, Mode::Act, BEFORE, 1, Change(&risk))
        .unwrap();
    let permit = c.authorize(ticket, BEFORE).unwrap();
    assert_eq!(c.observe(permit.id(), AFTER, None), Unknown);
    assert!(c
        .arm_action(3, Mode::Act, BEFORE, 1, Change(&risk))
        .is_none());
}

#[test]
fn consequential_actions_require_exact_payload_binding_fresh_confirmation_and_reconciliation() {
    use skydive_controller::{ActionPolicy, PayloadBinding, RiskTier};
    #[derive(Debug)]
    struct SendOp(&'static str);
    impl ActionPolicy for SendOp {
        fn risk_tier(&self) -> RiskTier {
            RiskTier::Consequential
        }
    }
    let valid = PayloadBinding {
        destination_hash: 0xAA11,
        payload_hash: 0xBB22,
    };
    let wrong_dest = PayloadBinding {
        destination_hash: 0xAA99,
        payload_hash: 0xBB22,
    };
    let wrong_payload = PayloadBinding {
        destination_hash: 0xAA11,
        payload_hash: 0xBB99,
    };

    // Zero hashes and non-consequential ops cannot arm via arm_consequential.
    let mut c = Controller::default();
    assert!(c
        .arm_consequential(
            1,
            BEFORE,
            1,
            PayloadBinding {
                destination_hash: 0,
                payload_hash: 1,
            },
            SendOp("mail"),
        )
        .is_none());
    assert!(c
        .arm_consequential(1, BEFORE, 1, valid, Example("bounded"))
        .is_none());

    // Wrong destination, wrong payload, or stale view cannot mint confirmation.
    let ticket = c
        .arm_consequential(1, BEFORE, 1, valid, SendOp("mail"))
        .unwrap();
    assert!(c
        .confirm_consequential(&ticket, BEFORE, wrong_dest)
        .is_none());
    assert!(c
        .confirm_consequential(&ticket, BEFORE, wrong_payload)
        .is_none());
    assert!(c.confirm_consequential(&ticket, AFTER, valid).is_none());

    // Cancellation before authorize revokes even a previously minted confirmation.
    let confirm = c.confirm_consequential(&ticket, BEFORE, valid).unwrap();
    c.cancel_through(1);
    assert_eq!(
        c.authorize_consequential(ticket, confirm, BEFORE)
            .unwrap_err(),
        Cancelled
    );

    // View shift between confirmation and dispatch rejects with Refresh.
    let ticket = c
        .arm_consequential(2, BEFORE, 1, valid, SendOp("mail"))
        .unwrap();
    let confirm = c.confirm_consequential(&ticket, BEFORE, valid).unwrap();
    assert_eq!(
        c.authorize_consequential(ticket, confirm, AFTER)
            .unwrap_err(),
        Refresh
    );

    // Confirmation from another controller/ticket cannot authorize this ticket.
    let mut other = Controller::default();
    let other_ticket = other
        .arm_consequential(1, BEFORE, 1, valid, SendOp("other"))
        .unwrap();
    let foreign_confirm = other
        .confirm_consequential(&other_ticket, BEFORE, valid)
        .unwrap();
    let ticket = c
        .arm_consequential(3, BEFORE, 1, valid, SendOp("mail"))
        .unwrap();
    assert_eq!(
        c.authorize_consequential(ticket, foreign_confirm, BEFORE)
            .unwrap_err(),
        Cancelled
    );

    // Happy path + Unknown outcome locks controller until explicit reconciliation.
    let ticket = c
        .arm_consequential(4, BEFORE, 1, valid, SendOp("mail"))
        .unwrap();
    let confirm = c.confirm_consequential(&ticket, BEFORE, valid).unwrap();
    let permit = c.authorize_consequential(ticket, confirm, BEFORE).unwrap();
    assert_eq!(permit.id(), 4);
    assert_eq!(permit.into_operation().0, "mail");
    assert_eq!(c.observe(4, AFTER, None), Unknown);
    assert!(c
        .arm_consequential(5, AFTER, 1, valid, SendOp("mail2"))
        .is_none());
    assert!(c.acknowledge_reconciled(4));
    assert_eq!(c.state(), ControllerState::Idle);
}
