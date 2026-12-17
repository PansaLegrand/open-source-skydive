use super::*;

#[test]
fn spoken_window_scope_is_explicit_and_cannot_authorize_an_action() {
    let w = assist::tests::target();
    let mut approval = SpeechWindow {
        id: w.id,
        pid: w.pid,
        title: w.title.clone(),
        app_name: w.app_name.clone(),
    };
    let obs = WindowObservation {
        window: w.clone(),
        revision: 1,
        captured_at_ms: 0,
        elements: vec![],
        semantic_available: true,
        cursor: None,
    };
    assert_eq!(approval.check(Some(&obs)), Ok(Scope::from(&w)));
    assert!(approval.check(None).is_err());
    let guide = Plan::GuideElement {
        element_id: "control".into(),
        instruction: "Here".into(),
        label: "Save".into(),
    };
    assert!(!voice_response_allowed(&guide, None));
    assert!(voice_response_allowed(&guide, Some(&approval)));
    for plan in [
        Plan::OpenApp {
            app: "Pages".into(),
        },
        Plan::CreateDocument {
            app: "Pages".into(),
            body: None,
        },
    ] {
        assert!(!voice_response_allowed(&plan, Some(&approval)));
    }
    approval.pid += 1;
    assert!(approval.check(Some(&obs)).is_err());
    approval.pid -= 1;
    approval.title.clear();
    assert!(approval.check(Some(&obs)).is_err());
    approval.title = "another".into();
    assert!(approval.check(Some(&obs)).is_err());
}

#[test]
fn native_receipts_only_update_the_originating_turn_once() {
    let mut s = Session::new();
    let id = s.begin_turn().unwrap();
    s.push_history("open browser", "proposed launch".into());
    s.record_tool_result(id + 1, &Ok("wrong turn".into()));
    assert_eq!(s.history.last().unwrap().content, "proposed launch");
    s.record_tool_result(id, &Err("unverified"));
    s.record_tool_result(id, &Ok("late duplicate".into()));
    assert_eq!(
        s.history.last().unwrap().content,
        "proposed launch · Native result: unverified"
    );
}
#[test]
fn assist_cannot_restart_from_an_ipc_request_superseded_by_stop_or_a_new_turn() {
    let mut s = Session::new();
    let previous = s.begin_turn().unwrap();
    s.stop_all();
    let stopped = s.execution.active_id;
    assert!(s.begin_assist_turn(previous).is_err());
    assert!(s.current(stopped));
    let fresh = s.begin_assist_turn(stopped).unwrap();
    assert!(s.begin_assist_turn(stopped).is_err());
    assert!(s.current(fresh));
}

#[test]
fn stop_cannot_discard_a_receipt_while_the_worker_is_observing() {
    for (evidence, decision) in [
        (Some(1), Decision::Verified),
        (Some(0), Decision::Mismatch),
        (None, Decision::Unknown),
    ] {
        let rt = build_runtime();
        let view = View {
            window: 8,
            target: 4,
            revision: 1,
        };
        let id = {
            let mut s = lock_session(&rt);
            let id = s.begin_turn().unwrap();
            assert!(s.controller.arm(id, Mode::Act, view, 1));
            assert_eq!(s.controller.dispatch(id, view), Decision::Permit);
            s.execution.issuing = true;
            id
        };
        let guard = IssuingGuard {
            rt: Arc::clone(&rt),
        };
        {
            let mut s = lock_session(&rt);
            s.stop_all();
            assert_eq!(s.controller_status(), ("issuing", None));
            assert!(s.reconcile(id).is_err());
            assert!(s.begin_turn().is_err());
            let after = View {
                revision: 2,
                ..view
            };
            assert_eq!(s.controller.observe(id, after, evidence), decision);
            assert!(s.reconcile(id).is_err());
        }
        drop(guard);
        let mut s = lock_session(&rt);
        if decision == Decision::Unknown {
            assert_eq!(s.controller_status(), ("pending_reconciliation", Some(id)));
            assert!(s.begin_turn().is_err());
            assert!(s.reconcile(id).is_ok());
        }
        assert_eq!(s.controller_status(), ("idle", None));
        assert!(s.reconcile(id).is_err());
        assert!(s.begin_turn().is_ok());
    }
}

#[test]
fn session_uses_controller_and_enforces_single_use_and_reconciliation() {
    let mut s = Session::new();
    let id1 = s.begin_turn().unwrap();
    let view = View {
        window: 0,
        revision: 1,
        target: hash_str("Notion"),
    };
    assert!(s.controller.arm(id1, Mode::Act, view, 1));
    assert_eq!(s.controller.dispatch(id1, view), Decision::Permit);
    // Simulate unknown outcome -> blocks new turns until human explicitly reconciles.
    assert_eq!(
        s.controller.observe(
            id1,
            View {
                revision: 2,
                ..view
            },
            None
        ),
        Decision::Unknown
    );
    assert!(s.begin_turn().is_err());
    assert!(s.controller.acknowledge_reconciled(id1));
    assert!(s.begin_turn().is_ok());
}

#[test]
fn issuing_guard_clears_lock_on_drop() {
    let rt = build_runtime();
    lock_session(&rt).execution.issuing = true;
    {
        let _guard = IssuingGuard {
            rt: Arc::clone(&rt),
        };
        assert!(lock_session(&rt).execution.issuing);
    }
    assert!(!lock_session(&rt).execution.issuing);
}

#[test]
fn sample_requires_both_grants_but_no_screen_capture() {
    for accessibility in [true, false] {
        for global_stop in [true, false] {
            let mut caps = CapabilityReport {
                platform: "macos",
                window_listing: true,
                accessibility,
                screen_capture: false,
                overlay: true,
                global_stop,
                input_post_allowed: false,
            };
            assert_eq!(sample_ready(&caps), accessibility && global_stop);
            caps.platform = "windows";
            assert!(!sample_ready(&caps));
        }
    }
}

#[test]
fn stop_all_aborts_in_flight_task_and_clears_marks() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        let handle = tokio::spawn(async {
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        s.execution.in_flight = Some((id, handle.abort_handle()));
        s.target.active_marks.push(OverlayMark {
            revision: 1,
            window_id: 9,
            element_id: Some("ax:0.1".into()),
            label: "Format".into(),
            instruction: "Open Format".into(),
            bounds: Rect {
                x: 10.0,
                y: 10.0,
                width: 80.0,
                height: 30.0,
            },
            color: DEFAULT_INK.into(),
            badge: None,
        });
        s.stop_all();
        assert!(s.execution.in_flight.is_none());
        assert!(s.target.active_marks.is_empty());
        assert!(s.reviews.pending_action.is_none());
        let err = handle.await.unwrap_err();
        assert!(err.is_cancelled());
    });
}
