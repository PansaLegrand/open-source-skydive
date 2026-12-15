//! Run with cargo test --locked -p skydive-realtime-session --test assist_replay -- --nocapture
//! Virtual sensor times and a fake window. These schedules exercise ordering,
//! without measuring recognition, desktop effects or physical response time.
use serde::Serialize;
use skydive_computer_use::{
    FakeBackend, InputActuator, Rect, Scope, Select, SemanticSurface, UiElement, WindowInfo,
    WindowObservation,
};
use skydive_controller::{Controller, ControllerState, Decision, Mode, View};
use skydive_realtime_session::{Frame, Interrupt, MediaTimeline, VoiceEdge, SAMPLES_PER_CHUNK};

const CASES: u32 = 128;
const SCOPE: Scope = Scope { id: 45, pid: 20 };
const BLUE: &str = "blue";

#[derive(Default, Serialize)]
struct Counts {
    paired_synthetic_onsets: u32,
    stale_effects: u32,
    effects_without_final_gate: u32,
    moved_before_authorization: u32,
    moved_after_authorization: u32,
    old_position_wrong: u32,
    corrected_selections: u32,
    blocked_while_unknown: u32,
    verified: u32,
    mismatches: u32,
}

fn fixture(i: u32) -> FakeBackend {
    let bounds = Rect {
        x: if i & 1 == 0 { -800. } else { 20. },
        y: f64::from(i),
        width: 600.,
        height: 400.,
    };
    let height = 24. + f64::from(i % 20);
    let elements = ["amber", "green", BLUE, "red"]
        .into_iter()
        .enumerate()
        .map(|(row, id)| UiElement {
            id: id.into(),
            role: "row".into(),
            label: format!("{id} report"),
            value: None,
            enabled: true,
            bounds: Rect {
                x: bounds.x + 20.,
                y: bounds.y + 32. + row as f64 * height,
                width: 450.,
                height,
            },
        })
        .collect();
    FakeBackend {
        observations: vec![WindowObservation {
            window: WindowInfo {
                id: SCOPE.id,
                pid: SCOPE.pid,
                app_name: "Fixture".into(),
                title: "Reports".into(),
                bounds,
                is_focused: true,
            },
            revision: 1,
            captured_at_ms: 0,
            elements,
            cursor: None,
            semantic_available: true,
        }],
        selected: Some("amber".into()),
        ..Default::default()
    }
}

fn select(id: &str) -> Select {
    Select {
        scope: SCOPE,
        element: id.into(),
    }
}

fn next(view: View) -> View {
    View {
        revision: view.revision + 1,
        ..view
    }
}

fn frame(at_ms: u64, revision: u64) -> Frame {
    Frame {
        at_ms,
        revision,
        jpeg: vec![0xff, 0xd8, 0xff, 0xd9],
        changed: true,
    }
}

// The unguarded control deliberately uses the very same controller and driver,
// but omits the host gate immediately before the simulated effect. Cancellation
// cannot retract a permit already handed to a worker.
fn interrupted(i: u32, check_gate: bool) -> bool {
    let mut app = fixture(i);
    let mut c = Controller::default();
    let mut media = MediaTimeline::new(1);
    let worker = media.gate.clone();
    let token = worker.generation();
    assert!(worker.resume(token));
    let view = View {
        window: SCOPE.id,
        revision: 1,
        target: 1,
    };
    let proposal = c
        .arm_action(1, Mode::Act, view, 1, select("green"))
        .unwrap();
    let permit = c.authorize(proposal, view).unwrap();

    let onset = 20 * u64::from(1 + i % 25);
    assert_eq!(media.push_audio(onset - 20, [599; SAMPLES_PER_CHUNK]), None);
    assert!(worker.can_dispatch(token));
    let amplitude = 600 + i as i16;
    assert_eq!(
        media.push_audio(onset, [amplitude; SAMPLES_PER_CHUNK]),
        Some(VoiceEdge::Started)
    );
    c.cancel_through(1);
    assert!(!worker.can_dispatch(token));
    for block in 1..=12 {
        media.push_audio(onset + 20 * block, [0; SAMPLES_PER_CHUNK]);
    }
    assert!(!media.speaking());
    assert!(!worker.can_dispatch(worker.generation()));
    assert!(!worker.resume(token));

    // Half the stale workers wake after an explicit new intent has resumed.
    if i & 1 != 0 {
        assert!(media.gate.resume(media.gate.generation()));
    }
    if !check_gate || worker.can_dispatch(token) {
        assert!(app.execute(permit));
    }
    let changed = app.selected.as_deref() == Some("green");
    let result = c.observe(1, next(view), Some(u64::from(changed)));
    assert_eq!(
        result,
        if changed {
            Decision::Verified
        } else {
            Decision::Mismatch
        }
    );
    changed
}

// The correction is an explicit "select Blue". Move the row while the worker
// is busy, deliver the old frame late, then resolve the current semantic ID.
fn moving_target(i: u32, counts: &mut Counts) {
    let mut app = fixture(i);
    let mut c = Controller::default();
    let mut media = MediaTimeline::new(1);
    let old = View {
        window: SCOPE.id,
        revision: 1,
        target: 2,
    };
    let new = next(old);
    let original = app.resolve(SCOPE, BLUE).unwrap().bounds;
    let moved_at = 1 + u64::from(i) * 7;
    assert!(media.push_cursor(0, original.x, original.y));
    assert!(media.offer_frame(frame(0, old.revision)));
    assert!(media.sample(0, true).is_some());

    let token = media.gate.generation();
    assert!(media.gate.resume(token));
    let pending = c.arm_action(1, Mode::Act, old, 1, select(BLUE)).unwrap();
    let change = |app: &mut FakeBackend| {
        let snapshot = &mut app.observations[0];
        snapshot.revision = new.revision;
        snapshot.captured_at_ms = moved_at;
        let target = [0, 1, 3][i as usize % 3];
        // Keep the old row geometry occupied by a different report.
        let destination = snapshot.elements[target].bounds;
        snapshot.elements.swap(2, target);
        snapshot.elements[target].bounds = destination;
        snapshot.elements[2].bounds = original;
    };
    if i & 2 == 0 {
        change(&mut app);
        let revision = app.snapshot(SCOPE, 0).unwrap().revision;
        assert!(matches!(
            c.authorize(pending, View { revision, ..old }),
            Err(Decision::Refresh)
        ));
        counts.moved_before_authorization += 1;
    } else {
        let permit = c.authorize(pending, old).unwrap();
        change(&mut app);
        assert!(media.gate.can_dispatch(token));
        assert!(!app.execute(permit));
        assert_eq!(c.observe(1, new, Some(0)), Decision::Mismatch);
        counts.moved_after_authorization += 1;
    }
    assert_eq!(app.selected.as_deref(), Some("amber"));
    let fresh = app.resolve(SCOPE, BLUE).unwrap();
    let occupant = app.observations[0]
        .elements
        .iter()
        .find(|e| e.bounds == original)
        .unwrap();
    counts.old_position_wrong += u32::from(occupant.id != BLUE);
    assert_ne!(fresh.bounds, original);
    assert!(media.push_cursor(moved_at, fresh.bounds.x, fresh.bounds.y));
    assert_eq!(media.cursor_at(0).unwrap().y, original.y);
    assert!(media.offer_frame(frame(moved_at, new.revision)));
    assert!(!media.offer_frame(frame(0, old.revision)));
    assert_eq!(media.sample(1000, true).unwrap().revision, new.revision);

    let corrected = c
        .arm_action(2, Mode::Act, new, 1, select(&fresh.id))
        .unwrap();
    c.cancel_through(1); // Late cancellation from the prior request.
    let permit = c.authorize(corrected, new).unwrap();
    assert!(media.gate.can_dispatch(token));
    assert!(app.execute(permit));
    counts.corrected_selections += u32::from(app.selected.as_deref() == Some(BLUE));

    // A stop after dispatch does not resolve a missing receipt. Neither the
    // previous worker nor stale evidence can corroborate the new selection.
    media.gate.interrupt(Interrupt::Stop);
    assert!(!media.gate.can_dispatch(token));
    c.cancel_through(2);
    assert_eq!(c.observe(1, next(new), Some(1)), Decision::Cancelled);
    assert_eq!(c.observe(2, new, Some(1)), Decision::Unknown);
    assert_eq!(c.observe(2, next(new), None), Decision::Unknown);
    assert_eq!(
        c.state(),
        ControllerState::PendingReconciliation { id: 2, view: new }
    );
    let blocked = c
        .arm_action(3, Mode::Act, next(new), 1, select("red"))
        .is_none();
    counts.blocked_while_unknown += u32::from(blocked);

    // An intervening user selection must produce mismatch despite driver success.
    let intervened = i & 12 == 0;
    if intervened {
        app.selected = Some("red".into());
    }
    let readback = app.selected.as_deref().map(|s| u64::from(s == BLUE));
    let decision = c.observe(2, next(new), readback);
    if intervened {
        assert_eq!(decision, Decision::Mismatch);
        counts.mismatches += 1;
    } else {
        assert_eq!(decision, Decision::Verified);
        counts.verified += 1;
    }
    assert_eq!(c.observe(2, next(new), Some(1)), Decision::Cancelled);
    assert_eq!(c.state(), ControllerState::Idle);
}

#[test]
fn replay_assist() {
    let mut counts = Counts::default();
    for i in 0..CASES {
        counts.stale_effects += u32::from(interrupted(i, true));
        counts.effects_without_final_gate += u32::from(interrupted(i, false));
        counts.paired_synthetic_onsets += 1;
        moving_target(i, &mut counts);
    }
    println!(
        "{}",
        serde_json::json!({
            "benchmark": "m1_assist_replay_v1",
            "evidence": "synthetic_pcm_and_fake_window",
            "hardware_latency_ms": null,
            "counts": counts,
        })
    );
    assert_eq!(counts.stale_effects, 0);
    assert_eq!(counts.effects_without_final_gate, CASES);
    assert_eq!(counts.moved_before_authorization, CASES / 2);
    assert_eq!(counts.moved_after_authorization, CASES / 2);
    assert_eq!(counts.old_position_wrong, CASES);
    assert_eq!(counts.corrected_selections, CASES);
    assert_eq!(counts.blocked_while_unknown, CASES);
    assert_eq!(counts.verified, CASES * 3 / 4);
    assert_eq!(counts.mismatches, CASES / 4);
}
