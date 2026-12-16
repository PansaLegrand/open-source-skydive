use serde_json::json;
use skydive_realtime_session::*;

fn frame(ms: u64, changed: bool) -> Frame {
    Frame {
        at_ms: ms,
        revision: ms,
        jpeg: vec![255, 216, 255, 217],
        changed,
    }
}

#[test]
fn adaptive_vad_settles_steady_fan_hum_and_still_detects_speech() {
    let mut vad = AdaptiveVad::default();
    // Feed ~2 seconds of steady moderate fan hum (RMS 700).
    for _ in 0..100 {
        vad.observe(&[700; SAMPLES_PER_CHUNK]);
    }
    assert!(!vad.observe(&[700; SAMPLES_PER_CHUNK]));
    // Speech clearly above the ambient floor still triggers immediately.
    assert!(vad.observe(&[2400; SAMPLES_PER_CHUNK]));
    // Extreme negative sample values never overflow or poison the floor.
    assert!(vad.observe(&[i16::MIN; SAMPLES_PER_CHUNK]));
    assert!(!vad.observe(&[700; SAMPLES_PER_CHUNK]));
}

fn tone(rms: f64) -> Pcm16 {
    std::array::from_fn(|n| {
        let phase = std::f64::consts::TAU * 250.0 * n as f64 / 16_000.0;
        (rms * std::f64::consts::SQRT_2 * phase.sin()).round() as i16
    })
}

#[test]
fn quieter_correction_revokes_the_previous_turn_after_loud_speech() {
    for loud in [900., 1800., 2400., 3000., 6000.] {
        let mut timeline = MediaTimeline::new(1);
        for i in 0..20 {
            timeline.push_audio(i * 20, tone(loud));
        }
        for i in 20..50 {
            timeline.push_audio(i * 20, [0; 320]);
        }
        let turn = timeline.gate.generation();
        assert!(timeline.gate.resume(turn));
        assert_eq!(
            timeline.push_audio(1000, tone(900.)),
            Some(VoiceEdge::Started)
        );
        assert!(!timeline.gate.can_dispatch(turn));
    }
}

#[test]
fn rejected_audio_does_not_change_the_next_valid_onset() {
    let mut timeline = MediaTimeline::new(1);
    timeline.push_audio(100, [0; 320]);
    for _ in 0..100 {
        for stamp in [100, 90] {
            assert_eq!(timeline.push_audio(stamp, tone(700.)), None);
        }
    }
    assert_eq!(timeline.pre_roll().count(), 1);
    assert_eq!(
        timeline.push_audio(120, tone(900.)),
        Some(VoiceEdge::Started)
    );
}

#[test]
fn onset_skips_cached_and_in_flight_pre_speech_frames_without_spending_budget() {
    let mut t = MediaTimeline::new(1);
    t.offer_frame(frame(0, true));
    assert!(t.sample(0, true).is_some());
    t.offer_frame(frame(500, false));
    assert_eq!(t.push_audio(1000, tone(900.)), Some(VoiceEdge::Started));
    t.request_keyframe();
    assert!(t.sample(1000, true).is_none());
    assert!(!t.offer_frame(frame(999, true)));
    assert!(t.offer_frame(frame(1001, false)));
    assert_eq!(t.sample(1001, true).unwrap().at_ms, 1001);
    t.push_cursor(1001, 4., 1.);
    t.clear_cursor();
    assert!(t.cursor_at(1002).is_none());
}

#[test]
fn luma_digest_ignores_minor_jitter_and_detects_ui_changes() {
    let base: FrameDigest = [120; 256];
    assert!(!frame_digest_changed(&base, &base));

    // Uniform ±2 dither and a subtle single-cell caret blink stay suppressed.
    let mut jitter = base;
    for (i, cell) in jitter.iter_mut().enumerate() {
        *cell = if i % 2 == 0 { 122 } else { 118 };
    }
    jitter[42] = 126;
    assert!(!frame_digest_changed(&base, &jitter));

    // A localized button highlight or toggle changes one cell decisively.
    let mut highlight = base;
    highlight[17] = 132;
    assert!(frame_digest_changed(&base, &highlight));

    // A broader scroll or layout shift changes multiple cells moderately.
    let mut scroll = base;
    scroll[0] = 125;
    scroll[1] = 115;
    scroll[2] = 125;
    assert!(frame_digest_changed(&base, &scroll));
}

#[test]
fn latest_frame_wins_and_idle_sends_nothing() {
    let mut t = MediaTimeline::new(1);
    t.offer_frame(frame(10, true));
    assert!(t.sample(10, false).is_none());
    assert_eq!(t.sample(10, true).unwrap().revision, 10);
    t.offer_frame(frame(120, true));
    t.request_keyframe();
    t.offer_frame(frame(300, false));
    assert!(!t.offer_frame(frame(200, true)));
    assert!(t.sample(1009, true).is_none());
    assert_eq!(t.sample(1010, true).unwrap().revision, 300);
    t.offer_frame(frame(2010, false));
    assert!(t.sample(2010, true).is_none());
    t.request_keyframe();
    assert!(t.sample(2010, true).is_some());
    t.offer_frame(frame(2100, true));
    assert!(t.sample(4500, true).is_none());
}

#[test]
fn no_resume_on_silence_or_stale_intent() {
    let mut t = MediaTimeline::new(4);
    let gate = t.gate.clone();
    let generation = gate.generation();
    assert!(!gate.can_dispatch(generation));
    assert!(gate.resume(generation));
    for n in 0..50 {
        assert_eq!(t.push_audio(n * 20, [0; 320]), None)
    }
    assert_eq!(t.pre_roll().count(), 25);
    assert_eq!(t.push_audio(1000, [1200; 320]), Some(VoiceEdge::Started));
    assert!(!gate.can_dispatch(generation));
    assert!(!gate.resume(generation));
    for n in 1..12 {
        assert_eq!(t.push_audio(1000 + n * 20, [0; 320]), None)
    }
    assert_eq!(t.push_audio(1240, [0; 320]), Some(VoiceEdge::Ended));
    assert!(!gate.can_dispatch(gate.generation()));
    assert!(!t.speaking());
    assert_eq!(t.push_audio(10, [1200; 320]), None);
}

#[test]
fn all_takeover_paths_revoke_before_next_step() {
    let gate = InterruptGate::default();
    for reason in [
        Interrupt::Speech,
        Interrupt::Mouse,
        Interrupt::Keyboard,
        Interrupt::Escape,
        Interrupt::Stop,
        Interrupt::ScopeChanged,
    ] {
        let token = gate.generation();
        assert!(gate.resume(token));
        assert!(gate.can_dispatch(token));
        let monitor = gate.clone();
        let latest = std::thread::spawn(move || monitor.interrupt(reason))
            .join()
            .unwrap();
        assert!(!gate.can_dispatch(token));
        assert!(!gate.resume(token));
        assert!(!gate.can_dispatch(latest));
    }
}

#[test]
fn cursor_and_media_are_scoped_to_the_original_utterance() {
    let mut t = MediaTimeline::new(4);
    assert!(t.push_cursor(20, -123., 1.5));
    assert!(t.push_cursor(100, 9., 2.5));
    assert!(!t.push_cursor(90, 1., 2.));
    assert_eq!(t.cursor_at(80).unwrap().x, -123.);
    assert!(t.cursor_at(19).is_none());
    assert!(t.cursor_at(2200).is_none());
    t.push_audio(100, [20; 320]);
    t.offer_frame(frame(100, true));
    t.clear_scope();
    assert!(t.cursor_at(100).is_none());
    assert_eq!(t.pre_roll().count(), 0);
    assert!(t.sample(100, true).is_none());
}

#[test]
fn live_replay_preserves_ids_and_allows_only_typed_guide_marks() {
    let live = gemini::GeminiLive {
        model: "models/test".into(),
    };
    assert_eq!(live.setup()["setup"]["model"], "models/test");
    assert_eq!(live.video_fps_limit(), 1);
    assert_eq!(
        live.decode(&json!({"setupComplete":{}})),
        Ok(vec![LiveEvent::Ready])
    );
    let packet = live.encode(LiveInput::Audio(&[32; 320])).unwrap();
    assert_eq!(
        packet["realtimeInput"]["audio"]["mimeType"],
        "audio/pcm;rate=16000"
    );
    assert!(gemini::audio(&[1, 2, 3]).is_err());
    assert!(gemini::jpeg("data:image/png;base64,AAAA").is_err());
    let packet = live.encode(LiveInput::Frame(&frame(3, true))).unwrap();
    assert_eq!(packet["realtimeInput"]["video"]["mimeType"], "image/jpeg");
    let mut turn = json!({"toolCall":{"functionCalls":[{"id":"A","name":"guide_rect","args":{"label":"Save","instruction":"Look here","rect":[1,2,300,400]}}]}});
    assert!(matches!(live.decode(&turn).unwrap().as_slice(),[LiveEvent::Guide{id,..}] if id=="A"));
    let response = live
        .encode(LiveInput::GuideResult {
            id: "A",
            accepted: true,
        })
        .unwrap();
    assert_eq!(response["toolResponse"]["functionResponses"][0]["id"], "A");
    assert_eq!(
        response["toolResponse"]["functionResponses"][0]["response"]["accepted"],
        true
    );
    turn["toolCall"]["functionCalls"][0]["args"]["rect"] = json!([1, 2, 3, 1001]);
    assert!(live.decode(&turn).is_err());
    turn["toolCall"]["functionCalls"][0]["name"] = json!("click");
    assert!(live.decode(&turn).is_err());
    turn["serverContent"] = json!({"interrupted":true});
    assert_eq!(live.decode(&turn), Ok(vec![LiveEvent::Interrupted]));
}

#[test]
fn concurrent_takeovers_never_lose_an_interrupt() {
    let gate = InterruptGate::default();
    assert!(gate.resume(0));
    std::thread::scope(|workers| {
        for reason in [
            Interrupt::Speech,
            Interrupt::Escape,
            Interrupt::Mouse,
            Interrupt::Stop,
        ] {
            let gate = gate.clone();
            workers.spawn(move || {
                for _ in 0..250 {
                    gate.interrupt(reason);
                }
            });
        }
    });
    assert_eq!(gate.generation(), 1000);
    assert!(!gate.resume(999));
    assert!(!gate.can_dispatch(1000));
    assert!(gate.resume(1000));
}
