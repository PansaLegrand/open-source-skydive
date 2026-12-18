use super::*;
pub(in crate::session) fn target() -> WindowInfo {
    WindowInfo {
        id: 5,
        pid: 9,
        title: "Trial".into(),
        app_name: "Reports".into(),
        bounds: Rect {
            x: -760.,
            y: 50.,
            width: 580.,
            height: 440.,
        },
        is_focused: true,
    }
}
#[test]
fn only_the_pending_tool_can_be_accepted_once() {
    let mut s = Session::new();
    let id = s.begin_turn().unwrap();
    let proposal = || PendingTool {
        activation: None,
        tool: WindowTool::Wider { app: None },
        expires: Instant::now() + Duration::from_secs(2),
    };
    s.reviews.pending_tool = Some(proposal());
    assert!(s.take_tool(id + 1, None).is_err());
    assert_eq!(s.take_tool(id, None), Ok(WindowTool::Wider { app: None }));
    assert!(s.take_tool(id, None).is_err());
    s.reviews.pending_tool = Some(proposal());
    assert!(s.take_tool(id, Some(Shortcut::Narrower)).is_err());
    s.reviews.pending_tool = Some(PendingTool {
        activation: None,
        expires: Instant::now(),
        ..proposal()
    });
    assert!(s.take_tool(id, None).is_err());
    s.reviews.pending_tool = Some(proposal());
    s.stop_all();
    assert!(s.reviews.pending_tool.is_none());
    assert!(s.take_tool(id, None).is_err());
}
#[test]
fn windows_rows_require_accessibility_and_global_stop() {
    let mut caps = native::CapabilityReport {
        platform: "windows",
        window_listing: true,
        accessibility: false,
        screen_capture: false,
        overlay: true,
        global_stop: true,
        input_post_allowed: false,
    };
    for intent in [
        WindowTool::Wider { app: None },
        WindowTool::Narrower { app: None },
        WindowTool::UndoResize,
    ] {
        assert_eq!(check_platform(&caps, Some(&intent)), Ok(()));
    }
    for intent in [
        WindowTool::SelectRow {
            element_id: "ax:1".into(),
        },
        WindowTool::Toggle {
            element_id: "ax:2".into(),
        },
        WindowTool::SelectTab {
            element_id: "ax:3".into(),
        },
    ] {
        assert!(check_platform(&caps, Some(&intent)).is_err());
    }
    assert!(check_platform(&caps, None).is_err());
    let row = WindowTool::SelectRow {
        element_id: "file:opaque".into(),
    };
    caps.accessibility = true;
    assert!(check_platform(&caps, Some(&row)).is_ok());
    for intent in [
        WindowTool::PressKey {
            key: "l".into(),
            modifiers: vec!["ctrl".into()],
        },
        WindowTool::TypeText {
            text: "hello".into(),
            submit: true,
        },
        WindowTool::ClickPoint {
            x: 500,
            y: 400,
            double_click: false,
        },
        WindowTool::RightClickPoint { x: 500, y: 400 },
        WindowTool::DragPoint {
            from_x: 200,
            from_y: 400,
            to_x: 700,
            to_y: 400,
        },
    ] {
        assert_eq!(check_platform(&caps, Some(&intent)), Ok(()));
    }
    caps.global_stop = false;
    assert!(check_platform(&caps, Some(&row)).is_err());
    caps.accessibility = false;
    assert!(check_platform(&caps, Some(&WindowTool::Wider { app: None })).is_err());
    caps.platform = "macos";
    caps.global_stop = true;
    assert!(check_platform(&caps, Some(&WindowTool::Wider { app: None })).is_err());
    caps.accessibility = true;
    assert_eq!(check_platform(&caps, None), Ok(()));
}
#[test]
fn undo_requires_verified_size_and_matching_scope() {
    let mut w = target();
    assert_eq!(
        resize_target(&w, &WindowTool::Wider { app: None }, None),
        Ok(660)
    );
    let receipt = Inverse::Resize {
        before: w.clone(),
        width: 660,
    };
    assert!(resize_target(&w, &WindowTool::Undo, None).is_err());
    w.bounds.width = 660.;
    assert_eq!(
        resize_target(&w, &WindowTool::Undo, Some(&receipt)),
        Ok(580)
    );
    assert_eq!(
        resize_target(&w, &WindowTool::UndoResize, Some(&receipt)),
        Ok(580)
    );
    let toggle_receipt = Inverse::Toggle {
        before: w.clone(),
        element_id: "ax:1".into(),
        role: "AXCheckBox".into(),
        label: "Wrap".into(),
        bounds: w.bounds,
        after_state: 1,
    };
    assert!(resize_target(&w, &WindowTool::UndoResize, Some(&toggle_receipt)).is_err());
    for bad in [
        WindowInfo {
            pid: 29,
            ..w.clone()
        },
        WindowInfo {
            id: 24,
            ..w.clone()
        },
        WindowInfo {
            title: "Other".into(),
            ..w.clone()
        },
        WindowInfo {
            bounds: Rect { x: 80., ..w.bounds },
            ..w.clone()
        },
    ] {
        assert!(resize_target(&bad, &WindowTool::Undo, Some(&receipt)).is_err())
    }
    w.bounds.width = 4096.;
    assert!(resize_target(&w, &WindowTool::Wider { app: None }, None).is_err())
}
#[test]
fn reversible_control_resolution_and_guide_hints_stay_strict() {
    let w = target();
    let make = |id: &str, role: &str, label: &str, enabled: bool| UiElement {
        id: id.into(),
        role: role.into(),
        label: label.into(),
        value: None,
        bounds: Rect {
            x: w.bounds.x + 10.,
            y: w.bounds.y + 10.,
            width: 90.,
            height: 24.,
        },
        enabled,
    };
    let checkbox = make("ax:1", "AXCheckBox", "Wrap to Page", true);
    let tab = make("ax:2", "AXTabButton", "General", true);
    let button = make("ax:3", "AXButton", "Delete", true);
    let controls = vec![(checkbox.clone(), 0), (tab.clone(), 0), (button.clone(), 0)];
    assert_eq!(
        resolve_control(ControlKind::Toggle, "ax:1", &w, &controls),
        Ok((checkbox.clone(), 0))
    );
    assert_eq!(
        resolve_control(ControlKind::Select, "ax:2", &w, &controls),
        Ok((tab.clone(), 0))
    );
    assert_eq!(
        resolve_control(ControlKind::Toggle, "ax:2", &w, &controls),
        Err(CONTROL_MISSING)
    );
    assert_eq!(
        resolve_control(ControlKind::Toggle, "ax:3", &w, &controls),
        Err(CONTROL_MISSING)
    );
    let duplicate = vec![
        (make("ax:1", "AXCheckBox", "Show", true), 0),
        (make("ax:1", "AXCheckBox", "show", true), 1),
    ];
    assert_eq!(
        resolve_control(ControlKind::Toggle, "ax:1", &w, &duplicate),
        Err(CONTROL_AMBIGUOUS)
    );
    assert!(resolve_control(ControlKind::Toggle, "Wrap to Page", &w, &controls).is_err());
}
#[test]
fn new_speech_revokes_an_already_resumed_generation() {
    let g = Guard::new(None);
    let first = g.gate.interrupt(Interrupt::Speech);
    assert!(g.gate.resume(first));
    let next = g.gate.interrupt(Interrupt::Speech);
    assert!(!g.valid(first));
    assert!(!g.gate.can_dispatch(next));
    assert!(!g.gate.resume(first));
    g.cancel();
    assert!(!g.valid(next));
}
#[test]
fn focusing_once_cannot_be_rearmed_by_an_idle_pause() {
    let mut w = target();
    let bounds = w.bounds;
    let first = Instant::now() - Duration::from_millis(200);
    assert!(still_focused(first, bounds, &w, 1000));
    assert!(!still_focused(first, bounds, &w, 10));
    w.is_focused = false;
    assert!(!still_focused(first, bounds, &w, 1000));
    w.is_focused = true;
    w.bounds.x += 1.;
    assert!(!still_focused(first, bounds, &w, 1000));
}
#[test]
fn input_and_missing_monitor_block_the_effect() {
    let t = Instant::now() - Duration::from_millis(150);
    assert!(!untouched(t, None));
    assert!(!untouched(t, Some(140)));
    assert!(untouched(t, Some(60_000)));
}
#[test]
fn cancellation_precedes_a_delayed_worker_for_100_trials() {
    let mut controller = Controller::default();
    for id in 1..=100 {
        let g = Guard::new(None);
        let gate = g.gate.generation();
        let view = View {
            window: 5,
            target: 1,
            revision: id,
        };
        let ticket = controller
            .arm_action(id, Mode::Act, view, 1, window_task::SimulatedResize)
            .unwrap();
        let session = Run {
            guard: g.clone(),
            token: id,
        };
        let paused = std::sync::Barrier::new(2);
        std::thread::scope(|s| {
            s.spawn(|| {
                drop(session);
                paused.wait();
            });
            paused.wait();
            assert!(!g.valid(gate));
        });
        controller.cancel_through(id);
        assert_eq!(
            controller.authorize(ticket, view).unwrap_err(),
            Decision::Cancelled
        );
    }
}

#[test]
fn consuming_the_review_cannot_extend_its_lifetime() {
    let mut pending = PendingTool {
        tool: WindowTool::Wider { app: None },
        activation: None,
        expires: Instant::now() + Duration::from_secs(2),
    };
    assert_eq!(Guard::new(Some(&pending)).expires, pending.expires);
    let w = WindowInfo {
        pid: std::process::id() + 1,
        ..target()
    };
    let dest = native::focus::Focus::bind(&w, std::slice::from_ref(&w)).unwrap();
    let reviewed = dest.expires_at();
    pending.activation = Some((dest, Priority::Synthetic(true)));
    pending.expires = reviewed + Duration::from_secs(2);
    assert_eq!(Guard::new(Some(&pending)).expires, reviewed);
    pending.expires = Instant::now();
    assert!(!Guard::new(Some(&pending)).active());
}

#[test]
fn an_invocation_without_observation_needs_its_exact_original_candidate() {
    let mut s = Session::new();
    let w = target();
    let candidate =
        focus::Candidate::capture(std::slice::from_ref(&w), 77, Instant::now()).unwrap();
    assert!(dispatch::Target::bind(&s, w.clone(), None).is_err());
    assert!(dispatch::Target::bind(
        &s,
        WindowInfo {
            id: 34,
            ..w.clone()
        },
        Some(&candidate)
    )
    .is_err());
    s.target.candidate = Some(candidate);
    let intent = WindowTool::Wider { app: None };
    let turn = s.suggest(intent.clone()).unwrap().0;
    let approved = s.accept_suggestion(turn, &intent).unwrap();
    assert!(dispatch::Target::bind(&s, w, Some(&approved)).is_ok());
    assert!(s.accept_suggestion(turn, &intent).is_err());
    assert!(s.scope().is_none());
}
