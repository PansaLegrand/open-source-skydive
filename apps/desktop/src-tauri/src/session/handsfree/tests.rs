use super::*;

#[test]
#[ignore = "Requires pinned Whisper weights and local synthetic PCM. Run npm run bench:offline-voice."]
fn offline_voice_benchmark() {
    super::voice_trial::run();
}

fn fixture() -> (Session, Arc<Signal>) {
    let mut s = Session::new();
    let signal = Signal::new();
    s.voice.handsfree = Some(Run::new(signal.clone()));
    (s, signal)
}

fn packet(signal: &Signal, event: CommandEvent) -> Packet {
    let (tx, rx) = mpsc::sync_channel(1);
    signal.receive(&tx, event);
    rx.try_recv().unwrap()
}

fn final_question() -> (Session, Arc<Signal>, Update) {
    let (mut s, signal) = fixture();
    signal.ready.store(true, Ordering::Release);
    s.settings = Arc::new(Settings {
        model: "local-test".into(),
        base: "http://localhost:9876/v1".into(),
        ..Settings::default()
    });
    apply(&mut s, &signal, packet(&signal, CommandEvent::Onset)).unwrap();
    let final_text = apply(
        &mut s,
        &signal,
        packet(
            &signal,
            CommandEvent::Final("Why is format not available?".into()),
        ),
    )
    .unwrap();
    (s, signal, final_text)
}

#[tokio::test]
async fn native_final_routes_without_a_webview_and_rejects_a_late_or_superseded_turn() {
    let (s, signal, question) = final_question();
    let rt = Arc::new(Mutex::new(s));
    let route = goal::speech_route(&question.text).unwrap();
    assert_eq!(route, goal::Route::Ask);
    assert!(!timely(Instant::now() - MAX_DELAY));
    let mut s = lock_session(&rt);
    assert!(s.record_voice(question.turn, question.text.clone(), route));
    assert!(
        s.reviews.pending_action.is_none()
            && s.execution.in_flight.is_none()
            && s.history.is_empty()
    );
    assert_eq!(s.voice.speech_card.as_ref().unwrap().text, question.text);
    // The onset is on the callback thread, the worker has not seen it yet.
    let _ = packet(&signal, CommandEvent::Onset);
    assert!(s
        .accept_spoken_question(question.turn, &question.text, false)
        .is_err());
    assert!(!s.record_voice(question.turn, question.text, goal::Route::Ask));
}

#[test]
fn spoken_window_requires_a_current_review_and_is_revoked_by_onset_or_blur() {
    let candidate =
        || focus::Candidate::capture(&[super::super::assist::tests::target()], 80, Instant::now());
    for mode in 0..4 {
        let (mut s, signal, question) = final_question();
        s.target.candidate = candidate();
        let turn = question.turn;
        assert!(s.window_hint().is_none());
        assert!(s.record_voice(turn, question.text.clone(), goal::Route::Ask));
        let token = s.window_hint().unwrap().token;
        assert!(s.spoken_candidate(turn, token + 1).is_err());
        assert!(s.spoken_candidate(turn + 1, token).is_err());
        assert!(s.spoken_candidate(turn, token).is_ok());
        assert!(s.scope().is_none() && s.target.last_observation.is_none());
        match mode {
            0 => {
                let _ = packet(&signal, CommandEvent::Onset);
            }
            1 => s.voice.speech_card.as_mut().unwrap().created -= Duration::from_secs(31),
            2 => s.target.candidate = candidate(),
            _ => {
                s.accept_spoken_question(turn, &question.text, false)
                    .unwrap();
                let hint = s.target.candidate.take();
                let id = s.begin_turn().unwrap();
                s.target.candidate = hint;
                assert!(s.check_spoken_target(id, token).is_ok());
                s.clear_suggestion();
                assert!(s.check_spoken_target(id, token).is_err());
            }
        }
        assert!(s.spoken_candidate(turn, token).is_err());
        assert!(s.scope().is_none() && s.reviews.pending_tool.is_none());
    }
}

fn completed_report() -> (Session, u64) {
    let mut s = Session::new();
    let turn = s.begin_turn().unwrap();
    let window = assist::tests::target();
    let bounds = Rect {
        x: -720.,
        y: 120.,
        width: 240.,
        height: 30.,
    };
    let frame = WindowObservation {
        window: window.clone(),
        revision: 1,
        captured_at_ms: 0,
        cursor: None,
        semantic_available: true,
        elements: vec![native::UiElement {
            id: "row-a".into(),
            role: "AXRow".into(),
            label: "Blue Report".into(),
            enabled: true,
            value: None,
            bounds,
        }],
    };
    let guide = Plan::GuideElement {
        element_id: "row-a".into(),
        label: "Blue".into(),
        instruction: "Here.".into(),
    };
    s.target.active_marks = build_marks(&guide, Some(&frame), 1, DEFAULT_INK).0;
    s.target.guided = Some(
        assist::Reference::capture(
            &frame,
            "row-a",
            &[("Blue Report".into(), bounds)],
            |_, _| Ok((bounds, 7)),
        )
        .unwrap(),
    );
    s.target.selected_window = Some(Scope::from(&window));
    s.target.last_observation = Some(frame);
    s.push_history("Wait, the blue one.", "Guided Blue Report".into());
    (s, turn)
}

#[test]
fn only_a_current_completed_guide_keeps_the_original_typed_window_return() {
    for case in 0..5 {
        let (mut s, turn) = completed_report();
        let mut w = s.target.last_observation.as_ref().unwrap().window.clone();
        w.is_focused = true;
        if case == 1 {
            w.title.push_str(" changed");
        }
        let captured = Instant::now() - Duration::from_secs(if case == 2 { 31 } else { 1 });
        s.target.candidate = focus::Candidate::capture(&[w], 99999, captured);
        assert!(s.target.candidate.is_some());
        if case == 3 {
            s.clear_suggestion();
        }
        s.interrupt_for_edit((case != 4).then_some(turn));
        assert_eq!(s.target.candidate.is_some(), case == 0);
        assert!(s.target.suggestion.is_none() && s.reviews.pending_tool.is_none());
        s.stop_all();
        assert!(s.target.candidate.is_none());
    }
}

#[test]
fn completed_guide_is_only_a_constraint_for_the_next_voice_or_typed_request() {
    let (mut s, turn) = completed_report();
    let signal = Signal::new();
    signal.ready.store(true, Ordering::Release);
    begin_listening(&mut s, turn, signal.clone()).unwrap();
    apply(&mut s, &signal, packet(&signal, CommandEvent::Onset)).unwrap();
    let request = apply(
        &mut s,
        &signal,
        packet(&signal, CommandEvent::Final("Select it.".into())),
    )
    .unwrap();
    assert_eq!(request.text, "Select it.");
    assert!(s.target.guided.is_some() && s.target.active_marks.is_empty());
    assert!(s.reviews.pending_tool.is_none() && s.reviews.pending_action.is_none());
    apply(&mut s, &signal, packet(&signal, CommandEvent::Onset)).unwrap();
    assert!(s.target.guided.is_none());

    let (mut s, turn) = completed_report();
    s.interrupt_for_edit(Some(turn));
    assert!(
        s.target.guided.is_some()
            && s.reviews.pending_tool.is_none()
            && s.target.active_marks.is_empty()
    );
    s.interrupt_for_edit(None);
    assert!(s.target.guided.is_none());

    for mode in 0..3 {
        let (mut s, turn) = completed_report();
        match mode {
            0 => s.interrupt_for_edit(Some(turn + 1)),
            1 => s.interrupt_for_edit(None),
            _ => {
                s.reviews.pending_tool = Some(assist::PendingTool {
                    activation: None,
                    tool: agent::WindowTool::SelectRow {
                        element_id: "row-a".into(),
                    },
                    expires: Instant::now() + Duration::from_secs(30),
                });
                s.interrupt_for_edit(Some(turn));
            }
        }
        assert!(s.target.guided.is_none() && s.reviews.pending_tool.is_none());
    }
}

#[test]
fn voice_window_consent_survives_onset_but_never_stop_or_retargeting() {
    for mode in 0..6 {
        let (mut s, turn) = completed_report();
        let w = s.target.last_observation.as_ref().unwrap().window.clone();
        s.voice.voice_scope = Some(VoiceScope {
            id: turn,
            planner: Arc::downgrade(&s.settings),
            window: SpeechWindow {
                id: w.id,
                pid: w.pid,
                title: w.title,
                app_name: w.app_name,
            },
        });
        let signal = Signal::new();
        signal.ready.store(true, Ordering::Release);
        begin_listening(&mut s, turn, signal.clone()).unwrap();
        apply(&mut s, &signal, packet(&signal, CommandEvent::Onset)).unwrap();
        assert_eq!(s.voice_grant(), Some(turn));
        match mode {
            0 => s.stop_all(),
            1 => s.target.selected_window = None,
            2 => s
                .target
                .last_observation
                .as_mut()
                .unwrap()
                .window
                .title
                .push('!'),
            3 => s.settings = Arc::new(Settings::default()),
            4 => s.target.last_observation.as_mut().unwrap().window.pid += 1,
            _ => {
                let rt = Arc::new(Mutex::new(s));
                mute(&rt);
                assert!(lock_session(&rt).voice_grant().is_none());
                continue;
            }
        }
        assert!(s.voice_grant().is_none());
    }
}

#[test]
fn expired_speech_review_cannot_reappear_in_a_new_snapshot() {
    let (mut s, _signal, question) = final_question();
    let id = question.turn;
    assert!(s.record_voice(id, question.text, goal::Route::Ask));
    assert!(s.visible_voice().is_some());
    s.voice.speech_card.as_mut().unwrap().created -= Duration::from_secs(31);
    assert!(s.visible_voice().is_none());
}

#[test]
fn one_shot_question_requires_the_exact_reviewed_transcript_and_no_attachments() {
    let (mut s, signal, question) = final_question();
    let turn = question.turn;
    let text = question.text;
    assert!(s.accept_spoken_question(turn, &text, false).is_err());
    s.record_voice(turn, text.clone(), goal::Route::Ask);
    assert!(s
        .accept_spoken_question(turn, "another question", false)
        .is_err());
    assert!(s.accept_spoken_question(turn, &text, true).is_err());
    assert!(s.accept_spoken_question(turn + 1, &text, false).is_err());
    assert!(signal.active());
    s.accept_spoken_question(turn, &text, false).unwrap();
    assert!(!signal.active());
    assert!(s.voice.handsfree.is_none() && s.voice.speech_card.is_none());
    assert!(s.accept_spoken_question(turn, &text, false).is_err());
}

#[test]
fn partial_never_dispatches_and_final_is_consumed_once() {
    let (mut s, voice) = fixture();
    let onset = apply(&mut s, &voice, packet(&voice, CommandEvent::Onset)).unwrap();
    let phrase = "open a new doc in pages";
    let partial = apply(
        &mut s,
        &voice,
        packet(&voice, CommandEvent::Partial("open".into())),
    )
    .unwrap();
    assert_eq!(partial.phase, "partial");
    let receipt = apply(
        &mut s,
        &voice,
        packet(&voice, CommandEvent::Final(phrase.into())),
    )
    .unwrap();
    assert_eq!(receipt.turn, onset.turn);
    assert_eq!(receipt.text, phrase);
    assert_eq!(receipt.phase, "final");
    assert!(apply(
        &mut s,
        &voice,
        packet(&voice, CommandEvent::Final(phrase.into()))
    )
    .is_none());
    assert!(s.reviews.pending_action.is_none());
    assert!(s.history.is_empty());
}

#[test]
fn onset_interrupts_before_receiving_worker_is_scheduled() {
    let (mut s, voice) = fixture();
    let turn = s.begin_turn().unwrap();
    s.arm_launch(turn, "Example".into()).unwrap();
    let lease = s.voice.handsfree.as_ref().unwrap().lease();
    let onset = packet(&voice, CommandEvent::Onset);
    assert!(!lease.current());
    assert!(!s.current(turn));
    assert!(s.reviews.pending_action.is_some());
    let update = apply(&mut s, &voice, onset).unwrap();
    assert!(s.reviews.pending_action.is_none());
    assert!(s.current(update.turn));
    assert!(!lease.current());
    let stale = packet(&voice, CommandEvent::Final("open Pages".into()));
    let newer = packet(&voice, CommandEvent::Onset);
    assert!(apply(&mut s, &voice, stale).is_none());
    assert_eq!(apply(&mut s, &voice, newer).unwrap().phase, "onset");
}

#[test]
fn stop_or_queue_loss_cannot_be_rearmed_by_another_phrase() {
    for text in ["Stop!", "cancel", "open Pages"] {
        let (s, voice) = fixture();
        let (tx, rx) = mpsc::sync_channel(1);
        voice.receive(&tx, CommandEvent::Onset);
        voice.receive(&tx, CommandEvent::Final(text.into()));
        voice.receive(&tx, CommandEvent::Onset);
        assert!(!voice.active());
        assert!(!s.voice.handsfree.as_ref().unwrap().current());
        assert_eq!(rx.try_iter().count(), 1);
        assert_eq!(
            matches!(voice.end.get(), Some(End::Stop)),
            text != "open Pages"
        );
    }
}

#[test]
fn pause_continues_listening_but_stale_or_late_finals_do_nothing() {
    let (mut s, voice) = fixture();
    for value in ["Wait.", "pause", "hold on", "please wait"] {
        apply(&mut s, &voice, packet(&voice, CommandEvent::Onset));
        let update = apply(
            &mut s,
            &voice,
            packet(&voice, CommandEvent::Final(value.into())),
        )
        .unwrap();
        assert_eq!(update.phase, "listening");
        assert!(voice.active());
    }
    apply(&mut s, &voice, packet(&voice, CommandEvent::Onset));
    let mut late = packet(&voice, CommandEvent::Final("open Pages".into()));
    late.arrived = Instant::now() - Duration::from_secs(3);
    assert_eq!(apply(&mut s, &voice, late).unwrap().phase, "listening");
    let retired = packet(&voice, CommandEvent::Onset);
    s.stop_all();
    let replacement = Signal::new();
    s.voice.handsfree = Some(Run::new(replacement.clone()));
    let current = s.execution.active_id;
    assert!(apply(&mut s, &voice, retired).is_none());
    assert!(s.current(current));
    assert!(owns(&s, &replacement));
}

#[test]
fn mute_rejects_in_flight_transcript_without_ending_a_new_turn() {
    for next in [false, true] {
        let (mut s, voice) = fixture();
        let onset = apply(&mut s, &voice, packet(&voice, CommandEvent::Onset)).unwrap();
        apply(
            &mut s,
            &voice,
            packet(&voice, CommandEvent::Final("open Pages".into())),
        );
        let accepted = if next {
            Some(s.begin_turn().unwrap())
        } else {
            None
        };
        let rt = Arc::new(Mutex::new(s));
        let turn = mute(&rt);
        assert_ne!(turn, onset.turn);
        if let Some(id) = accepted {
            assert_eq!(turn, id);
        }
        assert!(!voice.active());
        assert!(lock_session(&rt).voice.handsfree.is_none());
    }
}

#[test]
fn speech_error_is_visible_after_open_and_cleared_by_a_new_turn_or_stop() {
    let rt = build_runtime();
    let mut s = lock_session(&rt);
    let turn = s.begin_turn().unwrap();
    assert!(s.record_voice_failure(turn, LOST));
    drop(s);
    assert_eq!(
        panel_status(&rt),
        (4, "Listening ended", "Click for details")
    );
    let mut s = lock_session(&rt);
    s.execution.feedback = None;
    assert_eq!(s.voice_failure(), Some(LOST));
    let next = s.begin_turn().unwrap();
    assert_eq!(s.voice_failure(), None);
    assert!(!s.record_voice_failure(turn, LOST));
    assert!(s.record_voice_failure(next, LOST));
    s.stop_all();
    assert_eq!(s.voice_failure(), None);
    assert!(s.history.is_empty());
}

#[test]
fn revoked_listener_cannot_claim_to_be_starting_or_listening() {
    let rt = build_runtime();
    let mut s = lock_session(&rt);
    let signal = Signal::new();
    let id = s.begin_turn().unwrap();
    let current = begin_listening(&mut s, id, signal.clone()).unwrap();
    assert!(!s.record_voice_failure(current, LOST));
    drop(s);
    assert_eq!(panel_status(&rt).1, "Starting microphone");
    signal.ready.store(true, Ordering::Release);
    assert_eq!(panel_status(&rt).1, "Listening");
    signal.finish(End::Error(LOST));
    assert_eq!(panel_status(&rt).1, "Stopping microphone");
}

#[test]
fn compact_panel_holds_the_verified_final_until_review_and_retires_it_on_onset() {
    let rt = build_runtime();
    let mut session = lock_session(&rt);
    let signal = Signal::new();
    let turn = session.begin_turn().unwrap();
    begin_listening(&mut session, turn, signal.clone()).unwrap();
    signal.ready.store(true, Ordering::Release);
    assert_eq!(session.voice_activity(), Some(Activity::Quiet));
    let mut feed = |event| apply(&mut session, &signal, packet(&signal, event)).unwrap();
    feed(CommandEvent::Onset);
    feed(CommandEvent::Partial("open".into()));
    drop(session);
    assert_eq!(panel_target(&rt).unwrap().2, "open");
    let mut s = lock_session(&rt);
    assert_eq!(s.voice_activity(), Some(Activity::Speech));
    apply(&mut s, &signal, packet(&signal, CommandEvent::Transcribing)).unwrap();
    assert_eq!(s.voice_activity(), Some(Activity::Transcribing));
    let u = apply(
        &mut s,
        &signal,
        packet(&signal, CommandEvent::Final("open browser".into())),
    )
    .unwrap();
    assert!(s.record_voice(u.turn, u.text, goal::Route::Ask));
    assert_eq!(s.voice_activity(), Some(Activity::Review));
    assert!(s.reviews.pending_action.is_none() && s.execution.in_flight.is_none());
    drop(s);
    assert_eq!(
        panel_target(&rt),
        Some((0, "Heard · Click to review".into(), "open browser".into()))
    );
    let next = packet(&signal, CommandEvent::Onset);
    assert!(panel_target(&rt).is_none());
    let mut s = lock_session(&rt);
    apply(&mut s, &signal, next).unwrap();
    apply(&mut s, &signal, packet(&signal, CommandEvent::Discarded)).unwrap();
    assert_eq!(s.voice_activity(), Some(Activity::Unclear));
    assert!(s.visible_voice().is_none());
    s.stop_all();
    assert!(s.voice_activity().is_none());
}

#[test]
fn voice_tasks_share_universal_primitive_parity_and_onset_retires_pending_actions() {
    let target = assist::tests::target();
    let tools = [
        agent::WindowTool::Press {
            element_id: "ax:link1".into(),
        },
        agent::WindowTool::PressKey {
            key: "space".into(),
            modifiers: vec![],
        },
        agent::WindowTool::TypeText {
            text: "hello world".into(),
            submit: true,
        },
        agent::WindowTool::ClickPoint {
            x: 500,
            y: 350,
            double_click: false,
        },
        agent::WindowTool::ScrollDown {
            element_id: "ax:scroll1".into(),
        },
    ];
    for tool in tools {
        let mut s = Session::new();
        let turn = s.begin_turn().unwrap();
        s.target.selected_window = Some(Scope::from(&target));
        s.reviews.pending_tool = Some(assist::PendingTool {
            activation: None,
            tool: tool.clone(),
            expires: Instant::now() + Duration::from_secs(30),
        });
        let plan = Plan::WindowAction { tool };
        // Accepted spoken task (handsfree consumed) runs identically to typed task.
        assert_eq!(
            s.automatic(turn, &plan, false),
            Some(routine::Automatic::Window)
        );
        // Read-only voice guidance never runs automatically.
        assert_eq!(s.automatic(turn, &plan, true), None);

        // New speech onset immediately retires any pending universal tool while
        // keeping explicit voice window consent available for a spoken correction.
        s.target.last_observation = Some(WindowObservation {
            window: target.clone(),
            revision: 1,
            captured_at_ms: 1,
            elements: vec![],
            cursor: None,
            semantic_available: true,
        });
        s.voice.voice_scope = Some(VoiceScope {
            id: turn,
            planner: Arc::downgrade(&s.settings),
            window: SpeechWindow {
                id: target.id,
                pid: target.pid,
                title: target.title.clone(),
                app_name: target.app_name.clone(),
            },
        });
        let signal = Signal::new();
        signal.ready.store(true, Ordering::Release);
        let listen_turn = begin_listening(&mut s, turn, signal.clone()).unwrap();
        // While listening, no mutation may run automatically.
        assert_eq!(s.automatic(listen_turn, &plan, false), None);
        apply(&mut s, &signal, packet(&signal, CommandEvent::Onset)).unwrap();
        assert!(s.reviews.pending_tool.is_none());
        assert_eq!(s.voice_grant(), Some(turn));
        let paused = apply(
            &mut s,
            &signal,
            packet(&signal, CommandEvent::Final("Wait.".into())),
        )
        .unwrap();
        assert_eq!(paused.phase, "listening");
        assert_eq!(s.voice_grant(), Some(turn));
    }

    // Dynamic non-sensitive title ticks keep listening alive; private/app/scope changes end it.
    let mut updated = target.clone();
    updated.title = "(1) Reports - Active".into();
    assert!(window_safe_for_listening(&target, &updated));
    for private_title in ["Password Manager", "Online Banking", "Credit Card Checkout"] {
        updated.title = private_title.into();
        assert!(!window_safe_for_listening(&target, &updated));
    }
    updated.title = target.title.clone();
    updated.app_name = "Other App".into();
    assert!(!window_safe_for_listening(&target, &updated));
    updated.app_name = target.app_name.clone();
    updated.id += 1;
    assert!(!window_safe_for_listening(&target, &updated));
}
