use super::*;
use crate::{Rect, WindowObservation};
use skydive_controller::{Controller, Decision, Mode, View};
use std::sync::atomic::{AtomicUsize, Ordering};

fn target() -> WindowInfo {
    WindowInfo {
        id: 17,
        pid: std::process::id() % 10_000 + 11_000,
        app_name: "Editor".into(),
        title: "Workshop notes".into(),
        bounds: Rect {
            x: -890.,
            y: 20.,
            width: 620.,
            height: 400.,
        },
        is_focused: false,
    }
}

fn fixture() -> FakeDesktop {
    let mut desktop = FakeDesktop::default();
    for window in [
        target(),
        WindowInfo {
            id: 18,
            pid: target().pid + 1,
            app_name: "Other".into(),
            ..target()
        },
    ] {
        desktop.backend.observations.push(WindowObservation {
            window,
            revision: 9,
            captured_at_ms: 8,
            cursor: None,
            semantic_available: true,
            elements: vec![],
        });
    }
    desktop
}

fn authorize(desktop: &FakeDesktop) -> (Controller, ActionPermit<Focus>) {
    let op = Focus::bind(&target(), &desktop.windows()).unwrap();
    let mut controller = Controller::default();
    let view = View {
        window: target().id,
        revision: 9,
        target: u64::from(target().pid),
    };
    assert!(controller
        .arm_action(1, Mode::Guide, view, 1, op.clone())
        .is_none());
    let ticket = controller.arm_action(1, Mode::Act, view, 1, op).unwrap();
    let permit = controller.authorize(ticket, view).unwrap();
    (controller, permit)
}

#[test]
fn identity_requires_one_visible_owner_and_no_private_or_confusing_names() {
    let mut original = target();
    original.is_focused = true;
    let review = Focus::bind(&original, std::slice::from_ref(&original)).unwrap();
    assert_eq!(review.window(), &original);
    assert!(review.recheck(&[target()]).is_ok());
    assert!(review.recheck(&[]).is_err());
    for w in [
        WindowInfo { id: 0, ..target() },
        WindowInfo { pid: 0, ..target() },
        WindowInfo {
            pid: std::process::id(),
            ..target()
        },
        WindowInfo {
            title: "  ".into(),
            ..target()
        },
        WindowInfo {
            app_name: "Unknown application".into(),
            ..target()
        },
        WindowInfo {
            app_name: "".into(),
            ..target()
        },
        WindowInfo {
            title: "OTP password".into(),
            ..target()
        },
        WindowInfo {
            title: "Workshop\u{202e} notes".into(),
            ..target()
        },
        WindowInfo {
            bounds: Rect {
                height: 0.,
                ..target().bounds
            },
            ..target()
        },
    ] {
        assert!(Focus::bind(&w, std::slice::from_ref(&w)).is_err());
    }
    for sibling in [
        WindowInfo {
            id: 40,
            title: "Other".into(),
            ..target()
        },
        WindowInfo {
            id: 41,
            pid: 99,
            app_name: "EDITOR".into(),
            ..target()
        },
        WindowInfo {
            pid: 99,
            app_name: "Browser".into(),
            ..target()
        },
    ] {
        assert!(Focus::bind(&original, &[original.clone(), sibling]).is_err());
    }
}

#[test]
fn expired_focus_cannot_acquire_a_permit_or_survive_recheck() {
    let mut op = Focus::bind(&target(), &[target()]).unwrap();
    op.until = Instant::now();
    assert!(op.recheck(&[target()]).is_err());
    assert!(!op.risk_tier().permits_action());
}

#[test]
fn cancellation_stale_scope_and_takeover_never_reach_activation() {
    for change in 0..11 {
        let mut desktop = fixture();
        let (_, permit) = authorize(&desktop);
        let obs = &mut desktop.backend.observations[0];
        match change {
            0 => obs.window.pid += 30,
            1 => obs.window.title.push('!'),
            2 => obs.window.bounds.x += 1.,
            3 => obs.window.is_focused = true,
            4 => obs.revision += 1,
            5 => obs.semantic_available = false,
            6 => obs.elements.push(privacy::marker(&obs.window)),
            7 => desktop.backend.observations[1].window.is_focused = true,
            8 => desktop.backend.escape = true,
            9 => obs.window.app_name.push('!'),
            _ => {}
        }
        let before = desktop.backend.observations.clone();
        let polls = AtomicUsize::new(0);
        let current = || change != 10 || polls.fetch_add(1, Ordering::SeqCst) == 0;
        assert!(activate_fake(&mut desktop, permit, &current).is_err());
        assert!(desktop.issued.is_empty());
        assert_eq!(desktop.backend.observations, before);
    }
    // Cancellation is checked before even enumerating real windows.
    let (_, permit) = authorize(&fixture());
    assert_eq!(activate(permit, &|| false), Err(STOPPED));
}

#[test]
fn only_stable_foreground_evidence_settles_and_focus_never_resizes() {
    for (lose, stop) in [(false, false), (true, false), (false, true)] {
        let mut desktop = fixture();
        let (mut controller, permit) = authorize(&desktop);
        let view = permit.view();
        let mut expected = desktop.windows();
        expected[0].is_focused = true;
        desktop.lose_readback = lose;
        let polls = AtomicUsize::new(0);
        let result = activate_fake(&mut desktop, permit, &|| {
            !stop || polls.fetch_add(1, Ordering::SeqCst) < 2
        })
        .unwrap();
        assert_eq!(desktop.windows(), expected);
        assert_eq!(desktop.issued, [1]);
        let decision = controller.observe(
            1,
            View {
                revision: 10,
                ..view
            },
            result,
        );
        if lose || stop {
            assert_eq!(decision, Decision::Unknown);
            assert!(!controller.arm(2, Mode::Act, view, 1));
        } else {
            assert_eq!(decision, Decision::Verified);
        }
    }
}

#[test]
fn newly_focused_bystander_or_replaced_window_cannot_verify() {
    let op = Focus::bind(&target(), &[target()]).unwrap();
    let mut windows = fixture().windows();
    assert_eq!(op.foreground(&windows), Some(false));
    windows[1].is_focused = true;
    assert_eq!(op.foreground(&windows), None);
    windows[0].is_focused = true;
    assert_eq!(op.foreground(&windows), None);
    windows[1].is_focused = false;
    assert_eq!(op.foreground(&windows), Some(true));
    windows[0].title.push('!');
    assert_eq!(op.foreground(&windows), None);
}

#[test]
fn transient_or_no_longer_focused_target_is_unknown_even_if_it_returns() {
    let op = Focus::bind(&target(), &[target()]).unwrap();
    let idle = fixture().windows();
    let mut active = idle.clone();
    active[0].is_focused = true;
    assert_eq!(op.readback([active.clone()].into_iter()), None);
    assert_eq!(
        op.readback([active.clone(), idle.clone(), active.clone(), active.clone()].into_iter()),
        None
    );
    assert_eq!(
        op.readback([idle, active.clone(), active].into_iter()),
        Some(1)
    );
}

#[test]
fn a_receipt_for_a_different_window_cannot_authorize_focus() {
    let mut desktop = fixture();
    let op = Focus::bind(&target(), &desktop.windows()).unwrap();
    let mut c = Controller::default();
    let wrong = View {
        window: 18,
        revision: 9,
        target: 7,
    };
    let ticket = c.arm_action(1, Mode::Act, wrong, 1, op).unwrap();
    let permit = c.authorize(ticket, wrong).unwrap();
    assert_eq!(activate_fake(&mut desktop, permit, &|| true), Err(STOPPED));
    assert!(desktop.issued.is_empty());
    assert!(desktop.windows().iter().all(|w| !w.is_focused));
}

#[test]
fn input_during_lookup_cannot_be_waited_out() {
    let lookup = Duration::from_millis(500);
    assert!(quiet_since(Some(501), lookup));
    for age in [None, Some(0), Some(480), Some(500)] {
        assert!(!quiet_since(age, lookup));
    }
    // One event twenty milliseconds into the lookup remains a takeover
    // when the preview finishes a further 750 milliseconds later.
    assert!(!quiet_since(
        Some(1230),
        lookup + Duration::from_millis(750)
    ));
}

#[test]
fn windows_approval_primes_the_stamp_without_a_grace_period() {
    let at = Instant::now();
    let original = (u32::MAX, at);
    assert!(same_input(at, original, Some(original)));
    let next = at + Duration::from_millis(1);
    assert!(!same_input(at, original, None));
    assert!(!same_input(at, original, Some((0, at))));
    assert!(!same_input(at, original, Some((u32::MAX, next))));
    assert!(!same_input(at, (17, next), Some((17, next))));
}
