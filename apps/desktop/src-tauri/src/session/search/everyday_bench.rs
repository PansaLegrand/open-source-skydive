//! Everyday first-try scenarios & negative safety/outcome controls adapted from
//! Freefall's `everyday_cases.py`, `FixtureApp` background search flow, and
//! `bench_speed.py --busy-screen` modal vs. animation replan filter.
use super::*;
use native::{
    input::TextInput, FakeDesktop, InputActuator, Rect, Scope, SemanticAction, SemanticOp,
    UiElement, WindowInfo, WindowObservation,
};
use skydive_controller::{Controller, Decision, Mode, View};

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

#[test]
fn everyday_first_try_still_page_cross_app_and_busy_screen_resilience() {
    // 1. `STILL_PAGE` ("scroll down" when the page cannot scroll / scrollbar is
    //    already at 100% bottom, or when dispatch loses movement readback):
    //    Skydive must NEVER claim verified movement (`Decision::Verified`).
    let safari_bounds = rect(40.0, 40.0, 960.0, 640.0);
    let safari = WindowInfo {
        id: 101,
        pid: 5101,
        app_name: "Safari".into(),
        title: "Short Article".into(),
        bounds: safari_bounds,
        is_focused: true,
    };
    let bar = UiElement {
        id: "ax:vscroll".into(),
        role: "AXScrollBar".into(),
        label: "Vertical Scroll Bar".into(),
        value: None,
        bounds: rect(984.0, 60.0, 12.0, 580.0),
        enabled: true,
    };
    let safari_scope = Scope::from(&safari);
    let mut still_mac = FakeDesktop::default();
    still_mac.backend.observations = vec![WindowObservation {
        window: safari.clone(),
        revision: 1,
        captured_at_ms: 1,
        elements: vec![bar.clone()],
        cursor: None,
        semantic_available: true,
    }];
    still_mac
        .state
        .entry(safari_scope)
        .or_default()
        .values
        .insert(bar.id.clone(), 100.0);
    assert!(
        still_mac.read_scroll(&safari, &bar.id, true).is_err(),
        "a page already at 100% bottom must refuse downward scroll before minting a permit"
    );

    // Even if mid-page (50%), if the page fails to produce independent readback
    // (`lose_readback = true`), `Controller::observe` settles as `Unknown`, never `Verified`.
    still_mac
        .state
        .get_mut(&safari_scope)
        .unwrap()
        .values
        .insert(bar.id.clone(), 50.0);
    let scroll_op = still_mac.read_scroll(&safari, &bar.id, true).unwrap();
    still_mac.lose_readback = true;
    let mut still_ctrl = Controller::default();
    let s_view = View {
        window: safari.id,
        revision: 1,
        target: u64::from(safari.pid),
    };
    let s_ticket = still_ctrl
        .arm_action(
            1,
            Mode::Act,
            s_view,
            1,
            SemanticAction {
                window: safari.clone(),
                op: SemanticOp::Scroll(scroll_op),
            },
        )
        .unwrap();
    let s_permit = still_ctrl.authorize(s_ticket, s_view).unwrap();
    let unconfirmed = still_mac.execute(s_permit).unwrap();
    assert_eq!(unconfirmed, None);
    assert_eq!(
        still_ctrl.observe(
            1,
            View {
                revision: 2,
                ..s_view
            },
            unconfirmed
        ),
        Decision::Unknown,
        "unmoved/unconfirmed scroll must NEVER report Decision::Verified"
    );

    // 2. Cross-app isolation ("open calculator and add 2 and 2" starting in Finder):
    //    attaching Calculator directs all typed characters exclusively to Calculator's
    //    window scope while leaving Finder completely untouched.
    let finder = WindowInfo {
        id: 201,
        pid: 5201,
        app_name: "Finder".into(),
        title: "Downloads".into(),
        bounds: rect(20.0, 40.0, 800.0, 520.0),
        is_focused: false,
    };
    let calculator = WindowInfo {
        id: 202,
        pid: 5202,
        app_name: "Calculator".into(),
        title: "Calculator".into(),
        bounds: rect(400.0, 120.0, 320.0, 420.0),
        is_focused: true,
    };
    let calc_display = UiElement {
        id: "ax:calc-input".into(),
        role: "AXTextField".into(),
        label: "Display".into(),
        value: Some("0".into()),
        bounds: rect(416.0, 148.0, 288.0, 48.0),
        enabled: true,
    };
    let finder_scope = Scope::from(&finder);
    let calc_scope = Scope::from(&calculator);
    let mut mac = FakeDesktop::default();
    mac.backend.observations = vec![
        WindowObservation {
            window: finder,
            revision: 1,
            captured_at_ms: 1,
            elements: vec![],
            cursor: None,
            semantic_available: true,
        },
        WindowObservation {
            window: calculator.clone(),
            revision: 1,
            captured_at_ms: 1,
            elements: vec![calc_display.clone()],
            cursor: None,
            semantic_available: true,
        },
    ];
    let mut controller = Controller::default();
    let calc_view = View {
        window: calculator.id,
        revision: 1,
        target: u64::from(calculator.pid),
    };
    let focus_act = SemanticAction {
        window: calculator.clone(),
        op: SemanticOp::FocusField(calc_display),
    };
    let t1 = controller
        .arm_action(1, Mode::Act, calc_view, 1, focus_act)
        .unwrap();
    let p1 = controller.authorize(t1, calc_view).unwrap();
    let r1 = mac.execute(p1).unwrap();
    assert_eq!(
        controller.observe(
            1,
            View {
                revision: 2,
                ..calc_view
            },
            r1
        ),
        Decision::Verified
    );

    let calc_view2 = View {
        revision: 2,
        ..calc_view
    };
    let type_act = SemanticAction {
        window: calculator,
        op: SemanticOp::TypeText(TextInput::parse("2+2=", true).unwrap()),
    };
    let t2 = controller
        .arm_action(2, Mode::Act, calc_view2, 1, type_act)
        .unwrap();
    let p2 = controller.authorize(t2, calc_view2).unwrap();
    let r2 = mac.execute(p2).unwrap();
    assert_eq!(
        controller.observe(
            2,
            View {
                revision: 3,
                ..calc_view2
            },
            r2
        ),
        Decision::Verified
    );
    assert!(
        !mac.state.contains_key(&finder_scope),
        "Finder must receive zero focus or keystroke side effects"
    );
    let calc_state = mac
        .state
        .get(&calc_scope)
        .expect("Calculator state updated");
    assert_eq!(calc_state.values.get("focus:ax:calc-input"), Some(&1.0));
    assert_eq!(calc_state.values.get("typed:2+2=:1"), Some(&1.0));

    // 3. Non-activating Background Mode `window_task` continuity (`background = true`,
    //    `window.is_focused = false`): "Search for Jev -> Open Jev result 2".
    let bg_fixture = WindowInfo {
        id: 303,
        pid: 5303,
        app_name: "FixtureApp".into(),
        title: "FixtureApp".into(),
        bounds: rect(800.0, 420.0, 420.0, 340.0),
        is_focused: false,
    };
    let caps = native::CapabilityReport {
        platform: "macos",
        window_listing: true,
        accessibility: true,
        screen_capture: true,
        overlay: true,
        global_stop: true,
        input_post_allowed: true,
    };
    let strict_task =
        window_task::Task::new("Search Jev and open result 2", &bg_fixture, None).unwrap();
    assert!(
        strict_task.check_window(&bg_fixture, &caps).is_err(),
        "foreground-only task must reject an unfocused target window"
    );
    let mut bg_task = window_task::Task::new("Search Jev and open result 2", &bg_fixture, None)
        .unwrap()
        .with_background(true);
    assert!(
        bg_task.check_window(&bg_fixture, &caps).is_ok(),
        "Background Mode task must allow an unfocused target window of the same scope"
    );
    assert_eq!(
        window_task::resolve_post_action_window_mode(
            &bg_fixture,
            &[303],
            std::slice::from_ref(&bg_fixture),
            true
        ),
        Some(bg_fixture.clone())
    );
    bg_task.push_verified(
        agent::WindowTool::Batch {
            steps: vec![
                agent::WindowTool::FocusField {
                    element_id: "ax:search-field".into(),
                },
                agent::WindowTool::TypeText {
                    text: "Jev".into(),
                    submit: true,
                },
            ],
        },
        "Searched Jev in background".into(),
    );
    bg_task.push_verified(
        agent::WindowTool::Press {
            element_id: "ax:result-2".into(),
        },
        "Opened Jev result 2".into(),
    );
    assert!(bg_task.prompt().contains("Opened Jev result 2"));

    // 4. `--busy-screen` animation filter (`top_layer_signature`): animated
    //    banners or live ticker text in the main page do NOT trigger a mid-stream
    //    LLM replan abort, whereas a newly opened modal/popover/menu DOES.
    let base_obs = WindowObservation {
        window: safari,
        revision: 1,
        captured_at_ms: 100,
        elements: vec![UiElement {
            id: "ax:banner-1".into(),
            role: "AXLink".into(),
            label: "Promo Frame 1".into(),
            value: None,
            bounds: rect(60.0, 560.0, 800.0, 60.0),
            enabled: true,
        }],
        cursor: None,
        semantic_available: true,
    };
    let animated_banner_obs = WindowObservation {
        revision: 2,
        elements: vec![UiElement {
            id: "ax:banner-1".into(),
            role: "AXLink".into(),
            label: "Promo Frame 2 (250ms tick)".into(),
            value: None,
            bounds: rect(60.0, 560.0, 800.0, 60.0),
            enabled: true,
        }],
        ..base_obs.clone()
    };
    assert_eq!(
        proposal::top_layer_signature(&base_obs),
        proposal::top_layer_signature(&animated_banner_obs),
        "animated non-modal content must NOT trip mid-inference replan_watch"
    );

    let modal_obs = WindowObservation {
        revision: 3,
        elements: vec![
            UiElement {
                id: "ax:dialog_9a1f".into(),
                role: "AXButton".into(),
                label: "Cancel".into(),
                value: None,
                bounds: rect(400.0, 300.0, 90.0, 32.0),
                enabled: true,
            },
            animated_banner_obs.elements[0].clone(),
        ],
        ..base_obs
    };
    assert_ne!(
        proposal::top_layer_signature(&animated_banner_obs),
        proposal::top_layer_signature(&modal_obs),
        "a newly opened top-layer dialog/popover/menu MUST trigger replan_watch"
    );
}
