use super::*;

#[tokio::test]
async fn only_a_reviewed_launch_binds_the_new_target_to_a_window_step() {
    for mode in [
        "approved",
        "takeover",
        "stopped",
        "renamed",
        "no_task",
        "unavailable",
    ] {
        let rt = build_runtime();
        let mut scope = {
            let mut s = lock_session(&rt);
            let id = s.begin_turn().unwrap();
            s.execution.in_flight = Some((id, tokio::spawn(async {}).abort_handle()));
            request(id)
        };
        scope.continuing = true;
        scope.priority = Some(assist::Priority::Synthetic(mode != "takeover"));
        let w = assist::tests::target();
        let tool = agent::WindowTool::Wider { app: None };
        let mut obs = WindowObservation {
            revision: 1,
            captured_at_ms: 1,
            window: w.clone(),
            elements: vec![],
            cursor: None,
            semantic_available: true,
        };
        if mode == "renamed" {
            obs.window.title.push('!');
        }
        let plan = Plan::WindowAction { tool: tool.clone() };
        let goal = "Open the app, widen its window and then scroll";
        let outcome = Outcome {
            fresh_obs: Some(obs),
            destination: (mode != "unavailable")
                .then(|| native::focus::Focus::bind(&w, std::slice::from_ref(&w)).unwrap()),
            remaining: (mode != "no_task").then(|| window_task::Task::new(goal, &w, None).unwrap()),
            ..completed(plan)
        };
        if mode == "stopped" {
            lock_session(&rt).stop_all();
        }
        let result = finish(&rt, scope, goal.into(), Ok(outcome));
        let mut session = lock_session(&rt);
        if mode == "approved" {
            let reply = result.unwrap();
            assert!(reply.more_steps);
            assert_eq!(reply.automatic, Some(routine::Automatic::Window));
            assert!(session
                .reviews
                .pending_tool
                .as_ref()
                .unwrap()
                .activation
                .is_some());
            assert!(session.take_step(scope.id, &tool, &w).is_ok());
            assert!(session.take_step(scope.id, &tool, &w).is_err());
        } else {
            assert!(result.is_err());
            assert!(session.reviews.pending_tool.is_none());
        }
    }
}

#[tokio::test]
async fn only_direct_search_is_automatic_and_never_an_image_effect() {
    for mode in [
        "typed",
        "voice",
        "image",
        "late",
        "continuation",
        "voice_question",
        "progress",
    ] {
        let rt = build_runtime();
        let mut scope = {
            let mut s = lock_session(&rt);
            let id = s.begin_turn().unwrap();
            s.execution.in_flight = Some((id, tokio::spawn(async {}).abort_handle()));
            request(id)
        };
        scope.has_image = mode == "image";
        scope.continuing = mode == "continuation";
        scope.advancing = mode == "progress";
        scope.voice_only = mode == "voice" || mode == "voice_question";
        scope.voice_task = mode == "voice";
        scope.contextual = !scope.voice_only;
        if mode == "late" {
            lock_session(&rt).stop_all();
        }
        let plan = Plan::WindowAction {
            tool: agent::WindowTool::RequestSearchScope {
                host: "www.youtube.com".into(),
                query: "sport".into(),
            },
        };
        let result = finish(
            &rt,
            scope,
            "search sport in youtube".into(),
            Ok(completed(plan)),
        );
        let s = lock_session(&rt);
        let supported = matches!(mode, "typed" | "voice");
        assert_eq!(result.is_ok(), supported);
        assert_eq!(s.reviews.search.is_some(), supported);
        assert!(s.reviews.pending_tool.is_none() && s.reviews.pending_action.is_none());
        assert!(result.is_err() || result.unwrap().automatic == Some(routine::Automatic::Search));
    }
}

#[tokio::test]
async fn a_final_field_edit_needs_separate_review_and_cannot_be_substituted() {
    let rt = build_runtime();
    let w = assist::tests::target();
    let mut scope = {
        let mut s = lock_session(&rt);
        s.target.selected_window = Some(Scope::from(&w));
        let id = s.begin_turn().unwrap();
        s.execution.in_flight = Some((id, tokio::spawn(async {}).abort_handle()));
        request(id)
    };
    scope.advancing = true;
    let goal = "Make the window wider and type a short title";
    let task = window_task::Task::new(goal, &w, None).unwrap();
    let mode = native::buffer::Mode::Insert;
    let text = "Title".to_owned();
    let plan = Plan::EditDraft {
        mode,
        text: text.clone(),
    };
    task.allow(&plan).unwrap();
    assert!(task
        .allow(&Plan::WindowAction {
            tool: agent::WindowTool::EditText {
                mode,
                text,
                element_id: "draft:1".into()
            }
        })
        .is_err());
    let reply = finish(
        &rt,
        scope,
        goal.into(),
        Ok(Outcome {
            binding: Some(native::UiElement {
                id: "draft:1".into(),
                role: "DraftBuffer".into(),
                label: "Focused".into(),
                bounds: w.bounds,
                enabled: true,
                value: None,
            }),
            fresh_obs: Some(WindowObservation {
                revision: 1,
                captured_at_ms: 1,
                window: w,
                elements: vec![],
                cursor: None,
                semantic_available: true,
            }),
            ..completed(plan)
        }),
    )
    .unwrap();
    assert!(reply.automatic.is_none());
    assert_eq!(reply.review.unwrap().kind, Kind::Edit);
    let mut s = lock_session(&rt);
    assert!(s.reviews.pending_tool.is_none());
    assert!(consent::take(&mut s, reply.id, "a different request").is_err());
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "Paid text decisions with Pi and a visible signed-out Chrome search. Simulated review."]
async fn public_search_from_text() {
    hosted_search(false).await;
}

#[cfg(all(target_os = "macos", debug_assertions))]
#[tokio::test]
#[ignore = "Paid text decisions with Pi and a disposable headless Chrome window. No physical input test."]
async fn public_search_headless() {
    hosted_search(true).await;
}

#[cfg(target_os = "macos")]
async fn hosted_search(headless: bool) {
    #[cfg(debug_assertions)]
    pi::trial::typed_start(None).unwrap();

    let rt = build_runtime();
    let scope = {
        let mut s = lock_session(&rt);
        let id = s.begin_turn().unwrap();
        s.execution.in_flight = Some((id, tokio::spawn(async {}).abort_handle()));
        TurnScope {
            voice_only: headless,
            voice_task: headless,
            contextual: !headless,
            ..request(id)
        }
    };
    let ctx = agent::DesktopContext {
        platform: "macos",
        catalog: launcher::AppCatalog {
            apps: vec!["Google Chrome".into()],
            default_browser: Some("Google Chrome".into()),
        },
        ..Default::default()
    };
    let task = "search sport in youtube";
    let start = Instant::now();
    let settings = Settings::from_env();
    #[cfg(debug_assertions)]
    let menu = agent::Menu::unscoped_task();
    #[cfg(not(debug_assertions))]
    let menu = agent::Menu::reference(agent::Profile::Task);
    let plan = agent::plan_with_menu(
        &settings,
        task,
        &[],
        &ctx,
        None,
        None,
        menu.clone(),
        true,
        |_| {},
    )
    .await
    .unwrap();
    let plan = agent::feedback::replay(&settings, task, &ctx, &menu, plan)
        .await
        .unwrap();
    let Plan::WindowAction {
        tool: agent::WindowTool::RequestSearchScope { host, query },
    } = &plan
    else {
        panic!("Expected a direct public search")
    };
    assert_eq!(query, "sport");
    assert!(
        native::browser::search::Goal::for_request(host, query, task)
            .unwrap()
            .permits_home("www.youtube.com")
    );
    let reply = finish(&rt, scope, task.into(), Ok(completed(plan))).unwrap();
    assert_eq!(reply.automatic, Some(routine::Automatic::Search));
    eprintln!("search proposal {}ms", start.elapsed().as_millis());
    #[cfg(debug_assertions)]
    eprintln!("meter {}", pi::trial::typed_receipt());
    let mut worker = search::tests::Worker::new();
    let result = if headless {
        #[cfg(debug_assertions)]
        {
            search::tests::headless(&rt, reply.id, task, &mut worker).await
        }
        #[cfg(not(debug_assertions))]
        {
            unreachable!()
        }
    } else {
        search::execute(&rt, reply.id, None, &mut worker).await
    };
    eprintln!(
        "search result {result:?} total {}ms",
        start.elapsed().as_millis()
    );
    assert!(result.as_ref().is_ok_and(|r| r.verified));
    assert!(search::execute(&rt, reply.id, None, &mut worker)
        .await
        .is_err());
    let s = lock_session(&rt);
    assert!(!s.execution.issuing);
    assert_eq!(s.controller.state(), ControllerState::Idle);
}
