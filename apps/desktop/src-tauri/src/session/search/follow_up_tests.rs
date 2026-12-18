use super::*;

#[test]
#[cfg(target_os = "macos")]
#[ignore = "Paid synthetic text on configured development account. No window access."]
fn live_compound_search_resumes_into_red_bull_link_press() {
    let mut ctx = agent::DesktopContext {
        platform: "macos",
        ..Default::default()
    };
    ctx.catalog.apps = vec!["Google Chrome".into()];
    ctx.catalog.default_browser = Some("Google Chrome".into());
    let obs = WindowObservation {
        window: WindowInfo {
            id: 77,
            pid: 999,
            app_name: "Google Chrome".into(),
            title: "sport - YouTube".into(),
            bounds: Rect {
                x: 0.,
                y: 0.,
                width: 1280.,
                height: 800.,
            },
            is_focused: true,
        },
        revision: 4,
        captured_at_ms: 0,
        elements: vec![
            native::UiElement {
                id: "ax:espn01".into(),
                role: "AXLink".into(),
                label: "Top 10 Sports Highlights Today".into(),
                value: None,
                bounds: Rect {
                    x: 120.,
                    y: 220.,
                    width: 520.,
                    height: 36.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:redbull02".into(),
                role: "AXLink".into(),
                label: "Red Bull Cliff Diving World Series 2026 Highlights".into(),
                value: None,
                bounds: Rect {
                    x: 120.,
                    y: 320.,
                    width: 520.,
                    height: 36.,
                },
                enabled: true,
            },
        ],
        cursor: None,
        semantic_available: true,
    };
    let completed = vec![serde_json::json!({
        "scope": {"host": "youtube.com", "approved_query": "sport", "private_window": true},
        "verified": {"new_results_page": true, "query_matches": true, "visible_result_links": true}
    })];
    let goal = pi::goal::Goal::for_test(completed.clone());
    let menu = goal.narrow_with_window(agent::Menu::reference(agent::Profile::Task), true);
    let query = pi::goal::prompt(
        "search sport on youtube and open the red bull one",
        &completed,
    );
    let cfg = Settings::from_env();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let plan = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            &query,
            &[],
            &ctx,
            Some(&obs),
            None,
            menu,
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("live compound resume plan: {plan:?}");
    assert!(
        matches!(
            plan,
            Plan::WindowAction {
                tool: agent::WindowTool::Press { ref element_id }
            } | Plan::WindowStep {
                tool: agent::WindowTool::Press { ref element_id }
            } if element_id == "ax:redbull02"
        ),
        "Expected resumed compound goal to press Red Bull link, got: {plan:?}"
    );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "Paid synthetic multi-turn agentic sequence on configured account. No window access."]
fn live_multi_turn_youtube_agentic_sequence() {
    let mut ctx = agent::DesktopContext {
        platform: "macos",
        ..Default::default()
    };
    ctx.catalog.apps = vec!["Google Chrome".into(), "Pages".into()];
    ctx.catalog.default_browser = Some("Google Chrome".into());
    let cfg = Settings::from_env();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let menu = agent::Menu::reference(agent::Profile::Task);

    // Turn 1: Search sport on YouTube
    let turn1 = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            "search sport on youtube",
            &[],
            &ctx,
            None,
            None,
            menu.clone(),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("multi-turn 1: {turn1:?}");
    assert!(matches!(
        turn1,
        Plan::WindowAction {
            tool: agent::WindowTool::RequestSearchScope { ref query, .. }
        } if query == "sport"
    ));

    // Turn 2: Attached YouTube results page (with realistic duplicate action menus!)
    let mut results_obs = WindowObservation {
        window: WindowInfo {
            id: 77,
            pid: 999,
            app_name: "Google Chrome".into(),
            title: "sport - YouTube".into(),
            bounds: Rect {
                x: 0.,
                y: 0.,
                width: 1280.,
                height: 800.,
            },
            is_focused: true,
        },
        revision: 2,
        captured_at_ms: 0,
        elements: vec![
            native::UiElement {
                id: "ax:search01".into(),
                role: "AXTextField".into(),
                label: "Search".into(),
                value: Some("sport".into()),
                bounds: Rect {
                    x: 340.,
                    y: 70.,
                    width: 480.,
                    height: 36.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:espn01".into(),
                role: "AXLink".into(),
                label: "Top 10 Sports Highlights Today".into(),
                value: None,
                bounds: Rect {
                    x: 120.,
                    y: 220.,
                    width: 520.,
                    height: 36.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:redbull02".into(),
                role: "AXLink".into(),
                label: "Red Bull Cliff Diving World Series 2026 Highlights".into(),
                value: None,
                bounds: Rect {
                    x: 120.,
                    y: 300.,
                    width: 520.,
                    height: 36.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:nba03".into(),
                role: "AXLink".into(),
                label: "NBA Best Plays of the Night".into(),
                value: None,
                bounds: Rect {
                    x: 120.,
                    y: 380.,
                    width: 520.,
                    height: 36.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:f104".into(),
                role: "AXLink".into(),
                label: "Formula 1 Race Highlights".into(),
                value: None,
                bounds: Rect {
                    x: 120.,
                    y: 460.,
                    width: 520.,
                    height: 36.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:tennis05".into(),
                role: "AXLink".into(),
                label: "Grand Slam Tennis Match Point".into(),
                value: None,
                bounds: Rect {
                    x: 120.,
                    y: 540.,
                    width: 520.,
                    height: 36.,
                },
                enabled: true,
            },
        ],
        cursor: None,
        semantic_available: true,
    };
    for i in 0..2 {
        results_obs.elements.push(native::UiElement {
            id: format!("ax:menu-{i}"),
            role: "AXButton".into(),
            label: "Action menu".into(),
            value: None,
            bounds: Rect {
                x: 680.,
                y: 220. + (i as f64) * 80.,
                width: 24.,
                height: 24.,
            },
            enabled: true,
        });
    }
    assert!(!vision::local_offer(&results_obs, agent::Profile::Task));
    let mut history = vec![
        agent::Turn {
            role: "user".into(),
            content: "search sport on youtube".into(),
        },
        agent::Turn {
            role: "assistant".into(),
            content: "Searched www.youtube.com for “sport” · Native result: YouTube results open in Google Chrome.".into(),
        },
    ];
    let turn2 = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            "open the one of red bull",
            &history,
            &ctx,
            Some(&results_obs),
            None,
            menu.clone(),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("multi-turn 2: {turn2:?}");
    assert!(matches!(
        turn2,
        Plan::WindowAction {
            tool: agent::WindowTool::Press { ref element_id }
        } | Plan::WindowStep {
            tool: agent::WindowTool::Press { ref element_id }
        } if element_id == "ax:redbull02"
    ));

    // Turn 3: Navigated to the Red Bull video page; user says "make it fullscreen"
    history.push(agent::Turn {
        role: "user".into(),
        content: "open the one of red bull".into(),
    });
    history.push(agent::Turn {
        role: "assistant".into(),
        content: "Proposed Click “Red Bull Cliff Diving World Series 2026 Highlights” · Native result: Verified Click Red Bull Cliff Diving World Series 2026 Highlights.".into(),
    });
    let video_obs = WindowObservation {
        window: WindowInfo {
            title: "Red Bull Cliff Diving World Series 2026 Highlights - YouTube".into(),
            ..results_obs.window.clone()
        },
        revision: 3,
        captured_at_ms: 0,
        elements: vec![
            native::UiElement {
                id: "ax:play01".into(),
                role: "AXButton".into(),
                label: "Pause (k)".into(),
                value: None,
                bounds: Rect {
                    x: 40.,
                    y: 620.,
                    width: 44.,
                    height: 36.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:mute02".into(),
                role: "AXButton".into(),
                label: "Mute (m)".into(),
                value: None,
                bounds: Rect {
                    x: 92.,
                    y: 620.,
                    width: 44.,
                    height: 36.,
                },
                enabled: true,
            },
        ],
        cursor: None,
        semantic_available: true,
    };
    let turn3 = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            "make it fullscreen",
            &history,
            &ctx,
            Some(&video_obs),
            None,
            menu,
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("multi-turn 3: {turn3:?}");
    assert!(
        matches!(
            turn3,
            Plan::WindowAction {
                tool: agent::WindowTool::PressKey { ref key, ref modifiers }
            } | Plan::WindowStep {
                tool: agent::WindowTool::PressKey { ref key, ref modifiers }
            } if key == "f" && modifiers.is_empty()
        ),
        "Expected PressKey 'f' for fullscreen, got: {turn3:?}"
    );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "Paid synthetic follow-up test for 'open the first video' on attached Chrome YouTube results."]
fn live_follow_up_open_first_video_clicks_top_result_link() {
    let mut ctx = agent::DesktopContext {
        platform: "macos",
        ..Default::default()
    };
    ctx.catalog.apps = vec![
        "Google Chrome".into(),
        "QuickTime Player".into(),
        "Pages".into(),
    ];
    ctx.catalog.default_browser = Some("Google Chrome".into());
    let obs = WindowObservation {
        window: WindowInfo {
            id: 77,
            pid: 999,
            app_name: "Google Chrome".into(),
            title: "sport - YouTube - Google Chrome".into(),
            bounds: Rect {
                x: 0.,
                y: 0.,
                width: 1280.,
                height: 800.,
            },
            is_focused: false,
        },
        revision: 2,
        captured_at_ms: 0,
        elements: vec![
            native::UiElement {
                id: "ax:home00".into(),
                role: "AXLink".into(),
                label: "Home".into(),
                value: None,
                bounds: Rect {
                    x: 16.,
                    y: 120.,
                    width: 80.,
                    height: 36.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:vid01".into(),
                role: "AXLink".into(),
                label: "Top 10 Sports Highlights Today - 12:34 - ESPN".into(),
                value: None,
                bounds: Rect {
                    x: 260.,
                    y: 220.,
                    width: 560.,
                    height: 44.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:vid02".into(),
                role: "AXLink".into(),
                label: "Red Bull Cliff Diving World Series 2026 Highlights - 8:15".into(),
                value: None,
                bounds: Rect {
                    x: 260.,
                    y: 340.,
                    width: 560.,
                    height: 44.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:vid03".into(),
                role: "AXLink".into(),
                label: "NBA Best Plays of the Night - 10:02".into(),
                value: None,
                bounds: Rect {
                    x: 260.,
                    y: 460.,
                    width: 560.,
                    height: 44.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:vid04".into(),
                role: "AXLink".into(),
                label: "Formula 1 Race Highlights - 9:40".into(),
                value: None,
                bounds: Rect {
                    x: 260.,
                    y: 580.,
                    width: 560.,
                    height: 44.,
                },
                enabled: true,
            },
        ],
        cursor: None,
        semantic_available: true,
    };
    let history = vec![
        agent::Turn {
            role: "user".into(),
            content: "search sport in youtube".into(),
        },
        agent::Turn {
            role: "assistant".into(),
            content: "Searched YouTube for “sport”. The results page is open in Google Chrome."
                .into(),
        },
    ];
    let cfg = Settings::from_env();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let plan = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            "open the first video",
            &history,
            &ctx,
            Some(&obs),
            None,
            agent::Menu::reference(agent::Profile::Task),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("live open-first-video plan: {plan:?}");
    assert!(
        matches!(
            plan,
            Plan::WindowAction {
                tool: agent::WindowTool::Press { ref element_id }
            } | Plan::WindowStep {
                tool: agent::WindowTool::Press { ref element_id }
            } if element_id == "ax:vid01"
        ),
        "Expected Press on first video ax:vid01, got: {plan:?}"
    );
}

#[test]
#[ignore = "Live paid Kie.ai API test for universal TypeText, ClickPoint, and app switching"]
fn live_universal_primitives_type_click_and_switch_app() {
    let ctx = agent::DesktopContext {
        platform: "macos",
        catalog: launcher::AppCatalog {
            apps: vec!["Safari".into(), "Notes".into(), "Google Chrome".into()],
            default_browser: Some("Safari".into()),
        },
        ..Default::default()
    };
    let notes_obs = WindowObservation {
        window: WindowInfo {
            id: 501,
            pid: 9001,
            app_name: "Notes".into(),
            title: "Quick Note".into(),
            bounds: Rect {
                x: 100.,
                y: 80.,
                width: 900.,
                height: 600.,
            },
            is_focused: true,
        },
        revision: 1,
        captured_at_ms: 100,
        elements: vec![native::UiElement {
            id: "ax:body".into(),
            role: "AXTextArea".into(),
            label: "Note Body".into(),
            value: None,
            bounds: Rect {
                x: 120.,
                y: 140.,
                width: 860.,
                height: 500.,
            },
            enabled: true,
        }],
        cursor: None,
        semantic_available: true,
    };
    let canvas_obs = WindowObservation {
        window: WindowInfo {
            id: 502,
            pid: 9002,
            app_name: "Safari".into(),
            title: "Interactive Canvas".into(),
            bounds: Rect {
                x: 100.,
                y: 80.,
                width: 1000.,
                height: 700.,
            },
            is_focused: true,
        },
        revision: 1,
        captured_at_ms: 100,
        elements: vec![],
        cursor: None,
        semantic_available: true,
    };

    let cfg = Settings::from_env();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    // 1. Typing text into a control via TypeText (optionally preceded by FocusField("ax:body")).
    let mut type_plan = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            "type meeting agenda and press enter",
            &[],
            &ctx,
            Some(&notes_obs),
            None,
            agent::Menu::reference(agent::Profile::Task),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("live type_text step 1 plan: {type_plan:?}");
    if matches!(
        type_plan,
        Plan::WindowAction {
            tool: agent::WindowTool::FocusField { ref element_id }
        } | Plan::WindowStep {
            tool: agent::WindowTool::FocusField { ref element_id }
        } if element_id == "ax:body"
    ) {
        let mut wt = window_task::Task::new(
            "type meeting agenda and press enter",
            &notes_obs.window,
            None,
        )
        .unwrap();
        wt.push_verified(
            agent::WindowTool::FocusField {
                element_id: "ax:body".into(),
            },
            "Focused “Note Body”.".into(),
        );
        type_plan = rt
            .block_on(agent::plan_with_menu(
                &cfg,
                &wt.prompt(),
                &[],
                &ctx,
                Some(&notes_obs),
                None,
                agent::Menu::reference(agent::Profile::Progress),
                true,
                |_| {},
            ))
            .unwrap();
        eprintln!("live type_text step 2 plan: {type_plan:?}");
    }
    assert!(
        matches!(
            type_plan,
            Plan::WindowAction {
                tool: agent::WindowTool::TypeText { ref text, submit: true }
            } | Plan::WindowStep {
                tool: agent::WindowTool::TypeText { ref text, submit: true }
            } if text.to_ascii_lowercase().contains("meeting agenda")
        ),
        "Expected TypeText('meeting agenda', submit: true), got: {type_plan:?}"
    );

    // 2. Clicking a coordinate on a sparse canvas without semantic IDs.
    let click_plan = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            "click right in the center of the window",
            &[],
            &ctx,
            Some(&canvas_obs),
            None,
            agent::Menu::reference(agent::Profile::Task),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("live click_point plan: {click_plan:?}");
    assert!(
        matches!(
            click_plan,
            Plan::WindowAction {
                tool: agent::WindowTool::ClickPoint {
                    x,
                    y,
                    double_click: false
                }
            } | Plan::WindowStep {
                tool: agent::WindowTool::ClickPoint {
                    x,
                    y,
                    double_click: false
                }
            } if (400..=600).contains(&x) && (400..=600).contains(&y)
        ),
        "Expected ClickPoint near center (400..=600), got: {click_plan:?}"
    );

    // 3. Switching from an attached browser window to another installed app.
    let switch_plan = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            "switch to Notes",
            &[],
            &ctx,
            Some(&canvas_obs),
            None,
            agent::Menu::reference(agent::Profile::Task),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("live switch_app plan: {switch_plan:?}");
    assert!(
        matches!(switch_plan, Plan::OpenApp { ref app } if app == "Notes"),
        "Expected OpenApp('Notes'), got: {switch_plan:?}"
    );
}

#[test]
#[ignore = "Live paid Kie.ai API test for VisualTask ClickPoint and 2-step browser navigation"]
fn live_visual_task_and_multi_step_browser_navigation() {
    let cfg = Settings::from_env();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    // 1. Live Vision-to-Action on export.jpg (Export button in top-right region ~[780..990, 80..188]).
    let jpeg = include_bytes!("../../../../../../benchmarks/fixtures/export.jpg");
    let data_url = native::encode_jpeg_data_url(jpeg);
    let sparse_obs = WindowObservation {
        window: WindowInfo {
            id: 601,
            pid: 9101,
            app_name: "Preview".into(),
            title: "Design Canvas".into(),
            bounds: Rect {
                x: 80.,
                y: 60.,
                width: 1000.,
                height: 700.,
            },
            is_focused: true,
        },
        revision: 1,
        captured_at_ms: 100,
        elements: vec![],
        cursor: None,
        semantic_available: true,
    };
    let t0 = std::time::Instant::now();
    let visual_plan = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            "click the Export button",
            &[],
            &agent::DesktopContext::default(),
            Some(&sparse_obs),
            Some(agent::Image::Scoped(&data_url, &[])),
            agent::Menu::reference(agent::Profile::VisualTask),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!(
        "live VisualTask plan ({}ms): {visual_plan:?}",
        t0.elapsed().as_millis()
    );
    assert!(
        matches!(
            visual_plan,
            Plan::WindowAction {
                tool: agent::WindowTool::ClickPoint { x, y, .. }
            } | Plan::WindowStep {
                tool: agent::WindowTool::ClickPoint { x, y, .. }
            } if (720..=999).contains(&x) && (40..=260).contains(&y)
        ),
        "Expected ClickPoint on top-right Export button, got: {visual_plan:?}"
    );

    // 2. Multi-step browser navigation on attached Safari: focus address bar -> type github.com.
    let ctx = agent::DesktopContext {
        platform: "macos",
        catalog: launcher::AppCatalog {
            apps: vec!["Safari".into(), "Notes".into()],
            default_browser: Some("Safari".into()),
        },
        ..Default::default()
    };
    let safari_obs = WindowObservation {
        window: WindowInfo {
            id: 602,
            pid: 9102,
            app_name: "Safari".into(),
            title: "Start Page".into(),
            bounds: Rect {
                x: 100.,
                y: 60.,
                width: 1200.,
                height: 800.,
            },
            is_focused: true,
        },
        revision: 1,
        captured_at_ms: 100,
        elements: vec![native::UiElement {
            id: "ax:addr".into(),
            role: "AXTextField".into(),
            label: "Address and Search".into(),
            value: None,
            bounds: Rect {
                x: 340.,
                y: 72.,
                width: 600.,
                height: 30.,
            },
            enabled: true,
        }],
        cursor: None,
        semantic_available: true,
    };
    let t1 = std::time::Instant::now();
    let step1 = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            "go to github.com",
            &[],
            &ctx,
            Some(&safari_obs),
            None,
            agent::Menu::reference(agent::Profile::Task),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!(
        "live browser nav step1 ({}ms): {step1:?}",
        t1.elapsed().as_millis()
    );
    let step1_tool = match &step1 {
        Plan::WindowStep { tool } | Plan::WindowAction { tool } => tool.clone(),
        other => panic!("Expected window focus action for step 1, got: {other:?}"),
    };
    assert!(
        matches!(
            &step1_tool,
            agent::WindowTool::FocusField { element_id } if element_id == "ax:addr"
        ) || matches!(
            &step1_tool,
            agent::WindowTool::PressKey { key, .. } if key == "l"
        ) || matches!(&step1_tool, agent::WindowTool::ClickPoint { .. }),
        "Expected FocusField('ax:addr'), PressKey cmd+l, or ClickPoint on address bar for step 1, got: {step1:?}"
    );

    let mut wt = window_task::Task::new("go to github.com", &safari_obs.window, None).unwrap();
    wt.push_verified(step1_tool, "Focused “Address and Search”.".into());
    let step2_prompt = wt.prompt();
    let t2 = std::time::Instant::now();
    let step2 = rt
        .block_on(agent::plan_with_menu(
            &cfg,
            &step2_prompt,
            &[],
            &ctx,
            Some(&safari_obs),
            None,
            agent::Menu::reference(agent::Profile::Progress),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!(
        "live browser nav step2 ({}ms): {step2:?}",
        t2.elapsed().as_millis()
    );
    assert!(
        matches!(
            step2,
            Plan::WindowAction {
                tool: agent::WindowTool::TypeText { ref text, submit: true }
            } | Plan::WindowStep {
                tool: agent::WindowTool::TypeText { ref text, submit: true }
            } if text.to_ascii_lowercase().contains("github.com")
        ),
        "Expected TypeText('github.com', submit: true) for step 2, got: {step2:?}"
    );
}
