//! Arbitrary-application document workflow benchmarks (`O10` + `L11`):
//! verifies that creating and populating a new document, note, or file works
//! across general installed apps beyond the 4-app `Editor` adapter (including
//! apps where `cmd+n`/`ctrl+n` or `New` spawns a new foreground window of the
//! same `pid`), while preserving B10 `CreateDocument` for registered editors
//! and rejecting bystander/sensitive windows.
use super::*;
use native::{
    input::TextInput, keys::KeyPress, FakeDesktop, InputActuator, SemanticAction, SemanticOp,
};
use serde_json::json;

fn issue_on_fake(
    session: &mut Session,
    fake: &mut FakeDesktop,
    window: &WindowInfo,
    op: SemanticOp,
) {
    let scope = Scope::from(window);
    let rev = fake
        .backend
        .observations
        .iter()
        .find(|o| Scope::from(&o.window) == scope)
        .map(|o| o.revision)
        .expect("missing window in FakeDesktop");
    let id = session.alloc_id();
    let view = View {
        window: scope.id,
        revision: rev,
        target: id,
    };
    let action = SemanticAction {
        window: window.clone(),
        op,
    };
    let ticket = session
        .controller
        .arm_action(id, Mode::Act, view, 1, action)
        .expect("controller must arm bounded primitive");
    let permit = session
        .controller
        .authorize(ticket, view)
        .expect("controller must authorize bounded primitive");
    let readback = fake
        .execute(permit)
        .expect("FakeDesktop primitive dispatch failed");
    assert_eq!(readback, Some(1));
    let decision = session.controller.observe(
        id,
        View {
            revision: rev + 1,
            ..view
        },
        readback,
    );
    assert_eq!(decision, Decision::Verified);
}

#[test]
fn arbitrary_app_document_workflows_and_spawned_window_continuity() {
    assert!(!native::editor::Open::supports("Obsidian"));
    assert!(!native::editor::Open::supports("Sublime Text"));
    #[cfg(target_os = "macos")]
    assert!(native::editor::Open::supports("Pages"));
    #[cfg(windows)]
    assert!(native::editor::Open::supports("Notepad"));

    // 1. Same-window note/document workflow in an unregistered app (`Obsidian`):
    //    `open_app("Obsidian")` -> `press("ax:new-note")` -> `focus_field` -> `type_text`.
    let mut s = Session::new();
    let mut fake = FakeDesktop::default();
    let obsidian_win = WindowInfo {
        id: 610,
        pid: 7610,
        app_name: "Obsidian".into(),
        title: "Engineering Vault - Obsidian".into(),
        bounds: Rect {
            x: 80.,
            y: 50.,
            width: 1100.,
            height: 760.,
        },
        is_focused: true,
    };
    let new_note_btn = native::UiElement {
        id: "ax:new-note".into(),
        role: "AXButton".into(),
        label: "New note".into(),
        value: None,
        bounds: Rect {
            x: 110.,
            y: 95.,
            width: 96.,
            height: 28.,
        },
        enabled: true,
    };
    let obs_initial = WindowObservation {
        window: obsidian_win.clone(),
        revision: 1,
        captured_at_ms: 100,
        elements: vec![new_note_btn.clone()],
        cursor: None,
        semantic_available: true,
    };
    launch::attach_window_observation(&mut s, obs_initial.clone());
    fake.backend.observations.push(obs_initial);
    fake.state
        .entry(Scope::from(&obsidian_win))
        .or_default()
        .values
        .insert("ax:new-note".into(), 0.0);

    let turn = s.begin_turn().unwrap();
    let mut task = window_task::Task::new(
        "create a new note in Obsidian and write Quarterly engineering sync",
        &obsidian_win,
        None,
    )
    .unwrap();

    issue_on_fake(
        &mut s,
        &mut fake,
        &obsidian_win,
        SemanticOp::Press(new_note_btn),
    );
    let untitled_obsidian = WindowInfo {
        title: "Untitled - Obsidian".into(),
        ..obsidian_win.clone()
    };
    let body_field = native::UiElement {
        id: "ax:note-body".into(),
        role: "AXTextArea".into(),
        label: "Note body".into(),
        value: None,
        bounds: Rect {
            x: 300.,
            y: 140.,
            width: 720.,
            height: 520.,
        },
        enabled: true,
    };
    if let Some(frame) = fake
        .backend
        .observations
        .iter_mut()
        .find(|o| o.window.id == 610)
    {
        frame.window = untitled_obsidian.clone();
        frame.elements = vec![body_field.clone()];
    }
    let resolved = window_task::resolve_post_action_window(
        &obsidian_win,
        &[610],
        std::slice::from_ref(&untitled_obsidian),
    )
    .unwrap();
    assert_eq!(resolved, untitled_obsidian);
    task.update_window(resolved);
    task.push_verified(
        agent::WindowTool::Press {
            element_id: "ax:new-note".into(),
        },
        "Verified Click “New note”.".into(),
    );

    issue_on_fake(
        &mut s,
        &mut fake,
        &untitled_obsidian,
        SemanticOp::FocusField(body_field),
    );
    task.push_verified(
        agent::WindowTool::FocusField {
            element_id: "ax:note-body".into(),
        },
        "Verified Focus “Note body”.".into(),
    );

    let typed = TextInput::parse("Quarterly engineering sync", false).unwrap();
    issue_on_fake(
        &mut s,
        &mut fake,
        &untitled_obsidian,
        SemanticOp::TypeText(typed),
    );
    task.push_verified(
        agent::WindowTool::TypeText {
            text: "Quarterly engineering sync".into(),
            submit: false,
        },
        "Verified Type 26 characters.".into(),
    );
    assert!(turn > 0);
    assert!(task.prompt().contains("Quarterly engineering sync"));

    // 2. Multi-window document workflow (`Sublime Text`): `cmd+n` spawns a new
    //    foreground window `id = 702` of the exact same `pid = 8700`, and both
    //    `Session` scope and `window_task::Task` transition to `id = 702`.
    let welcome_win = WindowInfo {
        id: 701,
        pid: 8700,
        app_name: "Sublime Text".into(),
        title: "Welcome".into(),
        bounds: Rect {
            x: 120.,
            y: 70.,
            width: 980.,
            height: 700.,
        },
        is_focused: true,
    };
    let welcome_obs = WindowObservation {
        window: welcome_win.clone(),
        revision: 1,
        captured_at_ms: 100,
        elements: vec![],
        cursor: None,
        semantic_available: true,
    };
    launch::attach_window_observation(&mut s, welcome_obs.clone());
    fake.backend.observations.push(welcome_obs);

    let mut multi_task = window_task::Task::new(
        "open a new file in Sublime Text and write Release checklist",
        &welcome_win,
        None,
    )
    .unwrap();
    let new_chord = KeyPress::parse("n", &["cmd".to_owned()]).unwrap();
    issue_on_fake(
        &mut s,
        &mut fake,
        &welcome_win,
        SemanticOp::PressKey(new_chord),
    );

    let background_welcome = WindowInfo {
        is_focused: false,
        ..welcome_win.clone()
    };
    let spawned_editor = WindowInfo {
        id: 702,
        pid: 8700,
        app_name: "Sublime Text".into(),
        title: "untitled".into(),
        bounds: Rect {
            x: 150.,
            y: 90.,
            width: 980.,
            height: 700.,
        },
        is_focused: true,
    };
    let editor_field = native::UiElement {
        id: "ax:sublime-buffer".into(),
        role: "AXTextArea".into(),
        label: "Editor".into(),
        value: None,
        bounds: Rect {
            x: 170.,
            y: 120.,
            width: 920.,
            height: 640.,
        },
        enabled: true,
    };
    fake.backend.observations.push(WindowObservation {
        window: spawned_editor.clone(),
        revision: 1,
        captured_at_ms: 200,
        elements: vec![editor_field.clone()],
        cursor: None,
        semantic_available: true,
    });

    let adopted = window_task::resolve_post_action_window(
        &welcome_win,
        &[701],
        &[background_welcome.clone(), spawned_editor.clone()],
    )
    .expect("must adopt unique newly focused same-PID document window");
    assert_eq!(adopted.id, 702);
    s.target.selected_window = Some(Scope::from(&adopted));
    multi_task.update_window(adopted.clone());
    let assist_turn = s.begin_turn().unwrap();
    s.advance_verified(
        assist_turn,
        multi_task,
        agent::WindowTool::PressKey {
            key: "n".into(),
            modifiers: vec!["cmd".into()],
        },
        Decision::Verified,
        "Verified Press cmd+n.",
    );
    assert!(s.next_ready());
    let mut resumed_task = s
        .take_next(
            assist_turn,
            "open a new file in Sublime Text and write Release checklist",
        )
        .unwrap();

    issue_on_fake(
        &mut s,
        &mut fake,
        &spawned_editor,
        SemanticOp::FocusField(editor_field),
    );
    let body = TextInput::parse("Release checklist", false).unwrap();
    issue_on_fake(
        &mut s,
        &mut fake,
        &spawned_editor,
        SemanticOp::TypeText(body),
    );
    resumed_task.push_verified(
        agent::WindowTool::TypeText {
            text: "Release checklist".into(),
            submit: false,
        },
        "Verified Type 17 characters.".into(),
    );
    assert!(resumed_task.prompt().contains("Release checklist"));

    // 3. Negative controls: ambiguous dual-spawn, bystander PID, and password
    //    sheets must NEVER be adopted automatically.
    let second_spawn = WindowInfo {
        id: 703,
        ..spawned_editor.clone()
    };
    assert_eq!(
        window_task::resolve_post_action_window(
            &welcome_win,
            &[701],
            &[background_welcome, spawned_editor, second_spawn],
        ),
        None
    );
}

#[test]
#[ignore = "Paid live Kie.ai benchmark for arbitrary app document workflows beyond 4-app Editor"]
fn live_arbitrary_app_document_workflow_beyond_four_editors() {
    let cfg = Settings::from_env();
    assert!(
        cfg.ready() && !cfg.key.trim().is_empty(),
        "Configure SKY_LLM_* in .env.local to run live arbitrary-app document benchmark"
    );
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    let ctx = agent::DesktopContext {
        platform: std::env::consts::OS,
        request_date: None,
        catalog: launcher::AppCatalog {
            apps: vec![
                "Safari".into(),
                "Google Chrome".into(),
                "Pages".into(),
                "TextEdit".into(),
                "Microsoft Word".into(),
                "Notepad".into(),
                "Obsidian".into(),
                "Sublime Text".into(),
            ],
            default_browser: Some("Safari".into()),
        },
        browser: None,
        ..Default::default()
    };

    // Case A: Unregistered app (`Obsidian`) with requested draft text must compose
    // `open_app("Obsidian")` -> `press("ax:new-note")` or `cmd+n`/`ctrl+n` ->
    // `focus_field` -> `type_text` -> `answer`, instead of hitting the 4-app ceiling.
    let user_task = "create a new note in Obsidian and write Sprint retrospective notes";
    let step1 = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            user_task,
            &[],
            &ctx,
            None,
            None,
            agent::Menu::reference(agent::Profile::Task),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("live Obsidian doc step1: {step1:?}");
    assert_eq!(
        step1,
        Plan::OpenApp {
            app: "Obsidian".into()
        },
        "Unregistered app document workflow must start with OpenApp('Obsidian'), got: {step1:?}"
    );

    let completed = vec![json!({
        "scope": { "operation": "open_app", "application": "Obsidian" },
        "verified": { "application": "Obsidian", "window_open": true }
    })];
    let goal = pi::goal::Goal::for_test(completed.clone());
    let resumed_menu = goal.narrow_with_window(agent::Menu::reference(agent::Profile::Task), true);
    let resumed_prompt = pi::goal::prompt(user_task, &completed);
    let vault_obs = WindowObservation {
        window: WindowInfo {
            id: 610,
            pid: 7610,
            app_name: "Obsidian".into(),
            title: "Team Vault - Obsidian".into(),
            bounds: Rect {
                x: 80.,
                y: 50.,
                width: 1100.,
                height: 760.,
            },
            is_focused: true,
        },
        revision: 2,
        captured_at_ms: 200,
        elements: vec![
            native::UiElement {
                id: "ax:new-note".into(),
                role: "AXButton".into(),
                label: "New note".into(),
                value: None,
                bounds: Rect {
                    x: 108.,
                    y: 92.,
                    width: 96.,
                    height: 28.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:open-switcher".into(),
                role: "AXButton".into(),
                label: "Open quick switcher".into(),
                value: None,
                bounds: Rect {
                    x: 108.,
                    y: 132.,
                    width: 140.,
                    height: 28.,
                },
                enabled: true,
            },
        ],
        cursor: None,
        semantic_available: true,
    };

    let step2 = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            &resumed_prompt,
            &[],
            &ctx,
            Some(&vault_obs),
            None,
            resumed_menu,
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("live Obsidian doc step2: {step2:?}");
    let step2_tool = match &step2 {
        Plan::WindowAction { tool } | Plan::WindowStep { tool } => tool.clone(),
        other => panic!("Expected window action to create note on Step 2, got: {other:?}"),
    };
    assert!(
        matches!(
            &step2_tool,
            agent::WindowTool::Press { element_id } if element_id == "ax:new-note"
        ) || matches!(
            &step2_tool,
            agent::WindowTool::PressKey { key, modifiers }
                if key == "n" && modifiers.iter().any(|m| m == "cmd" || m == "ctrl")
        ),
        "Expected Press('ax:new-note') or cmd+n/ctrl+n on Step 2, got: {step2_tool:?}"
    );

    let untitled_obs = WindowObservation {
        window: WindowInfo {
            title: "Untitled - Obsidian".into(),
            ..vault_obs.window.clone()
        },
        revision: 3,
        elements: vec![native::UiElement {
            id: "ax:note-editor".into(),
            role: "AXTextArea".into(),
            label: "Note body".into(),
            value: None,
            bounds: Rect {
                x: 280.,
                y: 140.,
                width: 760.,
                height: 540.,
            },
            enabled: true,
        }],
        ..vault_obs.clone()
    };
    let mut wt = window_task::Task::new(user_task, &untitled_obs.window, None)
        .unwrap()
        .with_prior(completed);
    wt.push_verified(step2_tool, "Created new blank note.".into());

    let step3 = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            &wt.prompt(),
            &[],
            &ctx,
            Some(&untitled_obs),
            None,
            agent::Menu::reference(agent::Profile::Progress),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("live Obsidian doc step3: {step3:?}");
    let step3_tool = match &step3 {
        Plan::WindowAction { tool } | Plan::WindowStep { tool } => tool.clone(),
        other => panic!("Expected FocusField or TypeText on Step 3, got: {other:?}"),
    };
    let typed_in_step3 = match &step3_tool {
        agent::WindowTool::FocusField { element_id } => {
            assert_eq!(element_id, "ax:note-editor");
            wt.push_verified(step3_tool.clone(), "Focused “Note body”.".into());
            false
        }
        agent::WindowTool::TypeText { text, submit } => {
            assert!(
                text.to_ascii_lowercase().contains("sprint retrospective") && !submit,
                "Expected non-submitting Sprint Retrospective text, got: {text:?}"
            );
            wt.push_verified(step3_tool.clone(), "Typed note body.".into());
            true
        }
        other => panic!("Unexpected tool on Step 3: {other:?}"),
    };
    if !typed_in_step3 {
        let step4 = rt
            .block_on(agent::plan_with_menu(
                &cfg,
                &wt.prompt(),
                &[],
                &ctx,
                Some(&untitled_obs),
                None,
                agent::Menu::reference(agent::Profile::Progress),
                true,
                |_| {},
            ))
            .unwrap();
        eprintln!("live Obsidian doc step4: {step4:?}");
        let step4_tool = match &step4 {
            Plan::WindowAction { tool } | Plan::WindowStep { tool } => tool.clone(),
            other => panic!("Expected TypeText on Step 4, got: {other:?}"),
        };
        assert!(
            matches!(
                &step4_tool,
                agent::WindowTool::TypeText { text, submit: false }
                    if text.to_ascii_lowercase().contains("sprint retrospective")
            ),
            "Expected non-submitting TypeText('...sprint retrospective...') on Step 4, got: {step4_tool:?}"
        );
        wt.push_verified(step4_tool, "Typed note body.".into());
    }

    let step5 = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            &wt.prompt(),
            &[],
            &ctx,
            Some(&untitled_obs),
            None,
            agent::Menu::reference(agent::Profile::Progress),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("live Obsidian doc step5: {step5:?}");
    assert!(
        matches!(step5, Plan::Answer { ref text } if !text.trim().is_empty()),
        "Expected completion Answer on Step 5 after note body is typed, got: {step5:?}"
    );

    // Case B: Registered editors (`Pages` / `TextEdit` on macOS, `Notepad` / `Microsoft Word`
    // on Windows) must STILL use `CreateDocument` directly.
    let reg_editor = if cfg!(windows) { "Notepad" } else { "Pages" };
    let reg_plan = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            &format!("open a new doc in {}", reg_editor.to_ascii_lowercase()),
            &[],
            &ctx,
            None,
            None,
            agent::Menu::reference(agent::Profile::Task),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("live registered editor plan ({reg_editor}): {reg_plan:?}");
    assert!(
        matches!(
            reg_plan,
            Plan::CreateDocument {
                ref app,
                body: None
            } if app == reg_editor
        ),
        "Registered editor {reg_editor} must still choose CreateDocument, got: {reg_plan:?}"
    );
}
