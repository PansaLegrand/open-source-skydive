use super::*;

#[test]
fn file_proposals_never_accept_paths_or_an_image_grant() {
    let pair = |folder: &str| Plan::MoveFiles {
        folder: Some(folder.into()),
        count: Some(3),
    };
    for bad in [
        "",
        "..",
        "/tmp",
        "a/b",
        "a\\b",
        "C:review",
        "Review\n",
        "Review\u{202e}",
    ] {
        assert!(validate(pair(bad), None, false).is_err());
    }
    assert!(validate(pair("Review"), None, true).is_err());
    assert!(validate(pair("Review"), None, false).is_ok());
    for count in [0, 33] {
        assert!(validate(
            Plan::MoveFiles {
                folder: None,
                count: Some(count)
            },
            None,
            false
        )
        .is_err());
    }
    assert!(serde_json::from_str::<Plan>(
        r#"{"kind":"move_files","folder":"Review","count":3,"undo":true}"#
    )
    .is_err());
}

#[test]
fn image_cannot_authorize_app_launch_and_unknown_elements_rejected() {
    let obs = sample_observation();
    assert!(validate(
        Plan::OpenApp {
            app: "Notion".into()
        },
        Some(&obs),
        true
    )
    .is_err());

    assert!(validate(
        Plan::GuideElement {
            element_id: "ax:9.9".into(),
            label: "Fake".into(),
            instruction: "Click it".into(),
        },
        Some(&obs),
        false
    )
    .is_err());

    assert!(validate(
        Plan::GuideElement {
            element_id: "ax:0.1".into(),
            label: " Format ".into(),
            instruction: "Open Format".into(),
        },
        Some(&obs),
        false
    )
    .is_ok());

    assert!(validate(
        Plan::Clarify {
            question: "Which button?".into(),
            candidates: vec!["ax:0.1".into(), "ax:0.2".into()],
        },
        Some(&obs),
        false
    )
    .is_ok());

    assert!(validate(
        Plan::Clarify {
            question: "Duplicate?".into(),
            candidates: vec!["ax:0.1".into(), "ax:0.1".into()],
        },
        Some(&obs),
        false
    )
    .is_err());
}

#[test]
fn proposal_cannot_add_authority_or_bad_bounds() {
    assert!(
        serde_json::from_str::<Plan>(r#"{"kind":"open_app","app":"Notion","auto":true}"#).is_err()
    );
    assert!(validate(
        Plan::GuideRegion {
            label: "Export".into(),
            instruction: "Click Export".into(),
            rect: [20, 20, 1010, 90],
        },
        None,
        true
    )
    .is_err());
    assert!(validate(
        Plan::GuideRegion {
            label: "Export".into(),
            instruction: "Click Export".into(),
            rect: [20, 20, 100, 90],
        },
        None,
        false
    )
    .is_err());
    assert!(validate(
        Plan::Answer {
            text: "Line 1\nLine 2".into(),
        },
        None,
        false
    )
    .is_ok());
    assert!(validate(
        Plan::Answer {
            text: "bad\x07bell".into(),
        },
        None,
        false
    )
    .is_err());
}

#[test]
fn selection_needs_one_observed_enabled_row_and_no_pixels() {
    let mut obs = sample_observation();
    let proposal: Plan = serde_json::from_str(
        r#"{"kind":"window_action","tool":{"operation":"select_row","element_id":"ax:0.1"}}"#,
    )
    .unwrap();
    let valid = |o: &WindowObservation, image| validate(proposal.clone(), Some(o), image).is_ok();
    assert!(!valid(&obs, false));
    obs.elements[0].role = "AXRow".into();
    obs.elements[0].label = "Save and Send".into();
    assert!(valid(&obs, false));
    assert!(!valid(&obs, true));
    obs.elements[0].enabled = false;
    assert!(!valid(&obs, false));
    obs.elements[0].enabled = true;
    obs.elements.push(obs.elements[0].clone());
    assert!(!valid(&obs, false));
    obs.elements.clear();
    assert!(!valid(&obs, false));
}

#[test]
fn context_validation_resolves_browser_and_guards_new_action_shapes() {
    let ctx = DesktopContext {
        platform: "windows",
        request_date: None,
        browser: None,
        catalog: AppCatalog {
            apps: vec![
                "Calculator".into(),
                "Google Chrome".into(),
                "Microsoft Edge".into(),
            ],
            default_browser: Some("Google Chrome".into()),
        },
        ..Default::default()
    };

    assert_eq!(
        validate_with_context(
            Plan::OpenApp {
                app: "Google Chrome".into()
            },
            None,
            Some(&ctx),
            false,
        ),
        Ok(Plan::OpenApp {
            app: "Google Chrome".into()
        })
    );
    let resize = Plan::WindowAction {
        tool: WindowTool::Wider { app: None },
    };
    assert_eq!(
        validate_with_context(resize.clone(), None, Some(&ctx), false),
        Ok(resize.clone())
    );
    assert!(validate_with_context(resize, None, Some(&ctx), true).is_err());
    for bad in [
        r#"{"kind":"window_action","command":"wider","summary":"x"}"#,
        r#"{"kind":"window_action","tool":{"operation":"delete"}} "#,
        r#"{"kind":"window_action","tool":{"operation":"toggle","element_id":"ax:2","label":"Save"}}"#,
    ] {
        assert!(serde_json::from_str::<Plan>(bad).is_err());
    }

    assert_eq!(
        validate_with_context(
            Plan::WriteDocument {
                title: Some("Q3 Launch Plan.docx".into()),
                body: "First paragraph.\n\nSecond paragraph.".into(),
            },
            None,
            Some(&ctx),
            false,
        ),
        Ok(Plan::WriteDocument {
            title: Some("Q3 Launch Plan".into()),
            body: "First paragraph.\n\nSecond paragraph.".into(),
        })
    );
    assert!(validate_with_context(
        Plan::WriteDocument {
            title: Some("../evil".into()),
            body: "Hello".into(),
        },
        None,
        Some(&ctx),
        false,
    )
    .is_err());
    assert!(validate_with_context(
        Plan::WriteDocument {
            title: Some("Notes".into()),
            body: "Hello".into(),
        },
        None,
        Some(&ctx),
        true,
    )
    .is_err());

    assert_eq!(
        validate_with_context(
            Plan::EditDocumentCopy {
                from: "2025".into(),
                to: "2026".into(),
                kind: Some("presentation".into()),
            },
            None,
            Some(&ctx),
            false,
        ),
        Ok(Plan::EditDocumentCopy {
            from: "2025".into(),
            to: "2026".into(),
            kind: Some("pptx".into()),
        })
    );
    assert!(validate_with_context(
        Plan::EditDocumentCopy {
            from: "same".into(),
            to: "same".into(),
            kind: None,
        },
        None,
        Some(&ctx),
        false,
    )
    .is_err());
}

#[test]
fn an_ambiguous_observed_id_cannot_anchor_a_guide_or_a_choice() {
    let mut obs = sample_observation();
    let first = obs.elements[0].id.clone();
    let plans = [
        Plan::GuideElement {
            element_id: first.clone(),
            label: "Format".into(),
            instruction: "Here".into(),
        },
        Plan::Clarify {
            question: "Which one?".into(),
            candidates: vec![first.clone(), obs.elements[1].id.clone()],
        },
    ];
    for plan in &plans {
        assert!(validate(plan.clone(), Some(&obs), false).is_ok());
    }
    let mut shadow = obs.elements[1].clone();
    shadow.id = first;
    obs.elements.push(shadow);
    for plan in plans {
        assert!(validate(plan, Some(&obs), false).is_err());
    }
}

#[test]
fn prompts_only_share_the_reviewed_observation_and_matching_image_scope() {
    let mut obs = sample_observation();
    let ctx = DesktopContext::default();
    let menu = Menu::reference(Profile::Vision);
    let marks = [crate::native::grounding::Badge {
        number: 1,
        element: Some(0),
        rect: [10, 20, 100, 120],
    }];
    let data = "data:image/jpeg;base64,AAAA";
    let image = Some(Image::Scoped(data, &marks));
    let build = |observation: Option<&WindowObservation>| {
        prompt::build("Where?", &[], &ctx, observation, image, &menu)
    };
    let text = build(Some(&obs)).unwrap();
    assert!(text.contains("Image reference badges") && text.contains("ax:0.1"));
    assert!(!text.contains(data));
    assert!(build(None).is_err());
    obs.elements[0].role = "AXSecureTextField".into();
    assert_eq!(
        build(Some(&obs)).unwrap_err(),
        crate::native::privacy::PRIVATE
    );
    obs.elements.clear();
    assert!(build(Some(&obs)).is_err());
}

#[test]
fn a_named_resize_preserves_the_canonical_target_even_with_a_different_selection() {
    let obs = sample_observation();
    let mut ctx = DesktopContext::default();
    ctx.catalog.apps = vec!["Editor".into(), "Photo Viewer".into()];
    for operation in ["wider", "narrower"] {
        let captured = |app: &str| {
            let (_, proposal) = desktop_tools::bind(
                "window_action",
                &json!({
                    "tool": {"operation":operation,"app":app}
                })
                .to_string(),
            )
            .unwrap();
            proposal
        };
        let plan = captured("PHOTO viewer");
        let checked = validate_with_context(plan.clone(), Some(&obs), Some(&ctx), false).unwrap();
        let Plan::WindowAction { tool } = &checked else {
            panic!("Expected a width proposal")
        };
        assert_eq!(tool.width_app(), Some("Photo Viewer"));
        assert!(tool.describe(Some(&obs)).unwrap().contains("Photo Viewer"));
        assert_eq!(
            serde_json::to_value(&checked).unwrap()["tool"]["app"],
            "Photo Viewer"
        );
        assert!(Menu::reference(Profile::Task).contains(&checked));
        for denied in [
            Profile::Progress,
            Profile::Checked,
            Profile::Launch,
            Profile::Guide,
        ] {
            assert!(!Menu::reference(denied).contains(&checked));
        }
        let step = Plan::WindowStep { tool: tool.clone() };
        assert!(!Menu::reference(Profile::Task).contains(&step));
        assert!(validate_with_context(step, Some(&obs), Some(&ctx), false).is_err());
        assert!(validate_with_context(plan.clone(), Some(&obs), Some(&ctx), true).is_err());
        assert!(validate_with_context(plan.clone(), Some(&obs), None, false).is_err());
        for name in [
            "",
            "Missing",
            "Photo",
            "../Photo Viewer",
            "Photo Viewer --open",
            "Viewer\nEditor",
            "Photo\u{202e} Viewer",
            "Open Source Skydive",
        ] {
            assert!(validate_with_context(captured(name), Some(&obs), Some(&ctx), false).is_err());
        }
        let mut ambiguous = ctx.clone();
        ambiguous.catalog.apps.push("photo viewer".into());
        assert!(validate_with_context(plan, Some(&obs), Some(&ambiguous), false).is_err());
    }
}

#[test]
fn offscreen_or_disabled_guides_never_seed_a_followup() {
    let mut obs = sample_observation();
    let id = obs.elements[0].id.clone();
    let plans = [
        Plan::GuideElement {
            element_id: id.clone(),
            label: "Format".into(),
            instruction: "Here".into(),
        },
        Plan::Clarify {
            question: "Which one?".into(),
            candidates: vec![id, obs.elements[1].id.clone()],
        },
    ];
    for plan in plans {
        let original = obs.clone();
        assert!(validate(plan.clone(), Some(&obs), false).is_ok());
        obs.elements[0].enabled = false;
        assert!(validate(plan.clone(), Some(&obs), false).is_err());
        obs = original.clone();
        obs.elements[0].bounds.x = 5000.;
        assert!(validate(plan.clone(), Some(&obs), false).is_err());
        obs = original.clone();
        obs.semantic_available = false;
        assert!(validate(plan, Some(&obs), false).is_err());
        obs = original;
    }
}
