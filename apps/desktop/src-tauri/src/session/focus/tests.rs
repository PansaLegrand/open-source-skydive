use super::*;
use crate::native::Rect;

const OWN: u32 = 80;
fn window(id: u64, pid: u32, is_focused: bool) -> WindowInfo {
    WindowInfo {
        id,
        pid,
        app_name: "Editor".into(),
        title: "Untitled".into(),
        bounds: Rect {
            x: -800.,
            y: 45.,
            width: 600.,
            height: 420.,
        },
        is_focused,
    }
}

#[test]
fn only_a_recent_pre_onset_match_can_start_tracking() {
    let t = Instant::now();
    let onset = t + Duration::from_millis(100);
    let target = [window(2, 10, true)];
    let prior = Candidate::capture(&target, OWN, t).unwrap();
    let mut bound = prior.clone();
    bound.bind(&prior, onset, &target, Some(1000), onset);
    let check = |c: &Candidate| c.observe_direct(onset, &target, Some(1000), onset);
    assert_eq!(check(&bound), Ok(()));
    // An ordinary Use hint and a proof for a different utterance never work.
    assert_eq!(check(&prior), Err(CHANGED));
    let mut hidden = window(2, 10, true);
    hidden.title.clear();
    let hidden = [hidden];
    let redacted = Candidate::capture(&hidden, OWN, t).unwrap();
    let mut c = redacted.clone();
    c.bind(&redacted, onset, &hidden, Some(1000), onset);
    assert!(c.speech.is_none());
    assert_eq!(
        bound.observe_direct(t, &target, Some(1000), onset),
        Err(CHANGED)
    );
    for wrong in [
        Candidate::capture(&target, OWN, onset + Duration::from_millis(1)).unwrap(),
        Candidate::capture(&[window(3, 11, true)], OWN, t).unwrap(),
    ] {
        let mut c = prior.clone();
        c.bind(&wrong, onset, &target, Some(1000), onset);
        assert_eq!(check(&c), Err(CHANGED));
    }
    let mut delayed = prior.clone();
    delayed.bind(&prior, onset, &target, Some(1000), onset + MAX_GAP);
    assert!(check(&delayed).is_err());
}

#[test]
fn direct_tracking_latches_bystanders_title_motion_input_and_sample_loss() {
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    let w = window(2, 10, true);
    let target = std::slice::from_ref(&w);
    let mut moved = w.clone();
    moved.bounds.x += 1.;
    let mut help = w.clone();
    help.title = "Help".into();
    let prior = Candidate::capture(target, OWN, t).unwrap();
    for (windows, age, when) in [
        (
            vec![window(2, 10, false), window(3, 11, true)],
            Some(1000),
            200,
        ),
        (vec![window(2, 11, true)], Some(1000), 200),
        (vec![help], Some(1000), 200),
        (vec![moved], Some(1000), 200),
        (vec![w.clone(), w.clone()], Some(1000), 200),
        (vec![w.clone()], None, 200),
        (vec![w.clone()], Some(99), 200),
        (vec![w.clone()], Some(1000), 401),
    ] {
        let mut active = prior.clone();
        active.bind(&prior, at(100), target, Some(1000), at(100));
        let handoff = active.clone();
        assert!(active
            .observe_direct(at(100), &windows, age, at(when))
            .is_err());
        assert!(handoff
            .observe_direct(at(100), target, Some(1000), at(when + 1))
            .is_err());
    }
}

#[test]
fn approval_release_can_share_a_clock_tick_but_real_takeover_survives_settling() {
    let end = Duration::from_millis(115);
    let ms = Duration::from_millis;
    assert!(settled(end, ms(115), 0, 0., true));
    let same_tick = end + Duration::from_micros(890);
    assert!(settled(same_tick, ms(115), 0, 0., true));
    assert!(!settled(same_tick, ms(115), 0, 0., false));
    assert!(settled(end, ms(116), 0, 0., true));
    assert!(settled(end, ms(5), 1, 1., true));
    // A second or late movement, a cursor jump, or any discrete input fails.
    for (age, count, distance, motion) in [
        (110, 2, 0., true),
        (110, 1, 1.1, true),
        (4, 1, 0.5, true),
        (110, 1, 0.5, false),
        (115, 0, 0., false),
        (120, 0, 2., true),
        (112, 0, 0., true),
        (120, 0, f64::NAN, true),
    ] {
        assert!(!settled(end, ms(age), count, distance, motion));
    }
}

#[test]
fn only_one_small_confirming_motion_is_eligible_before_yield() {
    let at = Duration::from_millis(60);
    assert!(tiny_motion(1, 1., true, at));
    for (moves, delta, motion, when) in [
        (2, 1., true, at),
        (1, 1.01, true, at),
        (1, 0., false, at),
        (0, 0., true, at),
        (1, 1., true, Duration::from_millis(111)),
    ] {
        assert!(!tiny_motion(moves, delta, motion, when));
    }
}

#[test]
fn handoff_waits_only_for_our_own_window_and_refuses_secondary_input() {
    let since = Instant::now();
    let at = |ms| since + Duration::from_millis(ms);
    let target = [window(2, 10, true)];
    let background = [window(2, 10, false)];
    let c = Candidate::capture(&target, OWN, since).unwrap();
    let mut check = ReturnCheck::default();
    assert_eq!(
        check.observe(&c, &background, true, Some(200), since, at(40)),
        Ok(None)
    );
    assert_eq!(
        check.observe(&c, &target, false, Some(220), since, at(130)),
        Ok(None)
    );
    assert!(check
        .observe(&c, &target, false, Some(370), since, at(300))
        .unwrap()
        .is_some());
    assert_eq!(
        check.observe(&c, &background, true, Some(450), since, at(380)),
        Err(CHANGED)
    );
    for age in [Some(390), None] {
        assert_eq!(
            ReturnCheck::default().observe(&c, &target, false, age, since, at(400)),
            Err(PAUSED)
        );
    }
    assert_eq!(
        ReturnCheck::default().observe(&c, &background, true, Some(2000), since, at(1200)),
        Err(CHANGED)
    );
    let other = [window(2, 10, false), window(3, 11, true)];
    assert_eq!(
        ReturnCheck::default().observe(&c, &other, false, Some(500), since, at(50)),
        Err(CHANGED)
    );
}

#[test]
fn foreground_hint_is_local_until_chosen_and_retains_the_handoff() {
    let mut s = Session::new();
    let w = window(2, 10, true);
    let turn = s.begin_turn().unwrap();
    s.target.candidate = Candidate::capture(std::slice::from_ref(&w), OWN, Instant::now());
    let hint = s.window_hint().unwrap();
    assert!(s.scope().is_none() && s.history.is_empty() && s.execution.in_flight.is_none());
    let obs = native::WindowObservation {
        window: w.clone(),
        revision: 3,
        captured_at_ms: 0,
        elements: vec![],
        semantic_available: true,
        cursor: None,
    };
    assert!(s.adopt_hint(turn, hint.token + 1, obs.clone()).is_err());
    s.adopt_hint(turn, hint.token, obs.clone()).unwrap();
    assert_eq!(s.scope(), Some(Scope::from(&w)));
    assert!(s.window_hint().is_none() && s.history.is_empty());
    assert!(s.target.candidate.is_some());
    assert!(s.adopt_hint(turn, hint.token, obs).is_err());
}

#[test]
fn stale_selection_never_attaches_a_bystander() {
    let w = window(2, 10, true);
    let candidate = || Candidate::capture(std::slice::from_ref(&w), OWN, Instant::now());
    for mode in 0..9 {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        s.target.candidate = candidate();
        let token = s.window_hint().unwrap().token;
        let mut result = w.clone();
        match mode {
            0 => s.stop_all(),
            1 => s.clear_suggestion(),
            2 => s.target.candidate = candidate(),
            3 => result.title.push('!'),
            4 => result.bounds.x += 1.,
            5 => result.pid += 1,
            6 => s.target.candidate.as_mut().unwrap().captured -= LIFETIME,
            7 => s.execution.issuing = true,
            _ => result.id += 1,
        }
        let obs = native::WindowObservation {
            window: result,
            revision: 3,
            captured_at_ms: 0,
            elements: vec![],
            semantic_available: true,
            cursor: None,
        };
        assert!(s.adopt_hint(id, token, obs).is_err());
        assert!(s.target.last_observation.is_none() && s.scope().is_none());
    }
}

#[test]
fn selected_return_needs_the_exact_invocation_and_current_review() {
    use crate::agent::WindowTool;
    let original = window(2, 10, true);
    let candidate =
        || Candidate::capture(std::slice::from_ref(&original), OWN, Instant::now()).unwrap();
    let mut s = Session::new();
    let id = s.begin_turn().unwrap();
    s.target.selected_window = Some(Scope::from(&original));
    let mut fresh = original.clone();
    fresh.is_focused = false;
    let observe = |window| native::WindowObservation {
        window,
        revision: 1,
        captured_at_ms: 0,
        elements: vec![],
        semantic_available: true,
        cursor: None,
    };
    s.target.last_observation = Some(observe(fresh.clone()));
    assert!(s
        .suggest_with_candidate(candidate(), WindowTool::Wider { app: None })
        .is_some());
    assert!(s
        .accept_suggestion(id, &WindowTool::Wider { app: None })
        .is_ok());
    assert!(s
        .accept_suggestion(id, &WindowTool::Wider { app: None })
        .is_err());
    for field in 0..5 {
        let mut changed = fresh.clone();
        match field {
            0 => changed.pid += 1,
            1 => changed.id += 1,
            2 => changed.app_name.push('X'),
            3 => changed.title.push('X'),
            _ => changed.bounds.x += 5.,
        }
        assert_eq!(check_identity(&original, &changed).is_ok(), field == 4);
        s.target.last_observation = Some(observe(changed));
        assert!(s
            .suggest_with_candidate(candidate(), WindowTool::Wider { app: None })
            .is_none());
    }
    s.target.last_observation = Some(observe(fresh));
    s.suggest_with_candidate(candidate(), WindowTool::Wider { app: None })
        .unwrap();
    s.reviews.pending_tool = Some(super::super::assist::PendingTool {
        activation: None,
        tool: WindowTool::Wider { app: None },
        expires: Instant::now() + LIFETIME,
    });
    s.clear_suggestion();
    assert!(s.reviews.pending_tool.is_none());
    assert!(s
        .accept_suggestion(id, &WindowTool::Wider { app: None })
        .is_err());
}

#[test]
fn a_suggestion_is_one_use_local_and_bound_to_the_request() {
    let mut s = Session::new();
    for mode in 0..5 {
        s.target.candidate = Candidate::capture(&[window(2, 10, true)], OWN, Instant::now());
        let (id, label) = s
            .suggest(crate::agent::WindowTool::Wider { app: None })
            .unwrap();
        assert_eq!(label, "Editor");
        assert!(s.scope().is_none() && s.target.last_observation.is_none());
        match mode {
            0 => s.stop_all(),
            1 => s.clear_suggestion(),
            2 => {
                s.begin_turn().unwrap();
            }
            3 => assert!(s
                .accept_suggestion(id, &crate::agent::WindowTool::Narrower { app: None })
                .is_err()),
            _ => {
                assert!(s
                    .accept_suggestion(id - 1, &crate::agent::WindowTool::Wider { app: None })
                    .is_err());
                assert_eq!(
                    s.accept_suggestion(id, &crate::agent::WindowTool::Wider { app: None })
                        .unwrap()
                        .window()
                        .id,
                    2
                );
            }
        }
        assert!(s
            .accept_suggestion(id, &crate::agent::WindowTool::Wider { app: None })
            .is_err());
        assert!(s.scope().is_none() && s.target.last_observation.is_none());
    }
}

#[test]
fn invocation_requires_one_real_foreground_and_unique_window_identity() {
    let now = Instant::now();
    let target = window(2, 10, true);
    for bad in [
        vec![],
        vec![window(2, OWN, true)],
        vec![window(2, 10, false)],
        vec![target.clone(), window(3, 11, true)],
        vec![target.clone(), window(2, 11, false)],
    ] {
        assert!(Candidate::capture(&bad, OWN, now).is_none());
    }
    // A different same-title window in front of the list is not preferred.
    let candidate = Candidate::capture(&[window(1, 10, false), target.clone()], OWN, now).unwrap();
    assert_eq!(candidate.scope(), Scope::from(&target));
}

#[test]
fn composer_is_transient_and_never_authorizes_an_effect() {
    let now = Instant::now();
    let candidate = Candidate::capture(&[window(2, 10, true)], OWN, now).unwrap();
    let background = window(2, 10, false);
    assert_eq!(
        candidate.revalidate(std::slice::from_ref(&background), true, false, now),
        Ok(Focus::Composer)
    );
    assert_eq!(
        candidate.revalidate(
            &[background.clone(), window(4, OWN, true)],
            true,
            false,
            now
        ),
        Ok(Focus::Composer)
    );
    assert_eq!(
        candidate.revalidate(&[background], false, false, now),
        Err(CHANGED)
    );
    assert_eq!(
        candidate.revalidate(
            &[window(2, 10, true)],
            false,
            false,
            now + Duration::from_secs(1)
        ),
        Ok(Focus::Target)
    );
}

#[test]
fn bystander_ambiguous_focus_recycled_ids_and_changed_targets_are_refused() {
    let now = Instant::now();
    let candidate = Candidate::capture(&[window(2, 10, true)], OWN, now).unwrap();
    let mut moved = window(2, 10, true);
    moved.bounds.x += 1.;
    for windows in [
        vec![window(2, 10, false), window(3, 10, true)],
        vec![window(2, 10, false), window(3, 20, true)],
        vec![window(2, 10, true), window(3, 20, true)],
        vec![window(2, 10, true), window(2, 10, false)],
        vec![window(2, 20, true)],
        vec![window(3, 10, true)],
        vec![WindowInfo {
            title: "Different".into(),
            ..window(2, 10, true)
        }],
        vec![WindowInfo {
            app_name: "Different".into(),
            ..window(2, 10, true)
        }],
        vec![moved],
        vec![],
    ] {
        for composer in [false, true] {
            assert_eq!(
                candidate.revalidate(&windows, composer, false, now),
                Err(CHANGED)
            );
        }
    }
}

#[test]
fn returning_to_the_right_window_cannot_clear_takeover_or_extend_expiry() {
    let now = Instant::now();
    let matched = [window(2, 10, true)];
    let candidate = Candidate::capture(&matched, OWN, now).unwrap();
    assert_eq!(
        candidate.revalidate(&matched, false, true, now),
        Err(PAUSED)
    );
    assert_eq!(
        candidate.revalidate(&[window(2, 10, false)], true, true, now),
        Err(PAUSED)
    );
    assert_eq!(
        candidate.revalidate(&matched, false, false, now + LIFETIME),
        Err(EXPIRED)
    );
    assert_eq!(
        candidate.revalidate(&matched, false, false, now - Duration::from_millis(1)),
        Err(EXPIRED)
    );
}
