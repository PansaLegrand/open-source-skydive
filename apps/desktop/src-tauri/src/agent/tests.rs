//! Planner fixtures and the named probes used by the release checks.
mod arguments;
mod transport;

use super::prompt::{format_context, format_observation};
use super::*;
use crate::native::{Rect, UiElement, WindowInfo};

fn sample_observation() -> WindowObservation {
    WindowObservation {
        window: WindowInfo {
            id: 77,
            pid: 42,
            app_name: "Editor".into(),
            title: "Canvas".into(),
            bounds: Rect {
                x: 100.0,
                y: 100.0,
                width: 800.0,
                height: 600.0,
            },
            is_focused: true,
        },
        revision: 3,
        captured_at_ms: 1,
        elements: vec![
            UiElement {
                id: "ax:0.1".into(),
                role: "AXButton".into(),
                label: "Format".into(),
                value: None,
                bounds: Rect {
                    x: 700.0,
                    y: 120.0,
                    width: 90.0,
                    height: 30.0,
                },
                enabled: true,
            },
            UiElement {
                id: "ax:0.2".into(),
                role: "AXButton".into(),
                label: "Export".into(),
                value: None,
                bounds: Rect {
                    x: 800.0,
                    y: 120.0,
                    width: 80.0,
                    height: 30.0,
                },
                enabled: true,
            },
        ],
        cursor: None,
        semantic_available: true,
    }
}

#[test]
fn observation_omits_field_values_even_when_accessible() {
    let mut obs = sample_observation();
    obs.elements[0].value = Some("unshared entry".into());
    let text = format_observation(&obs);
    assert!(text.contains("Format"));
    assert!(!text.contains("unshared entry"));
}

#[test]
fn link_proposals_require_current_isolated_page() {
    use crate::native::browser::{Link, Page as BrowserPage};
    let ctx = DesktopContext {
        browser: Some(BrowserPage {
            tab: 2,
            revision: 1,
            document: 7,
            viewport: None,
            links: vec![Link {
                id: "opaque".into(),
                label: "Example".into(),
                destination: 92837,
            }],
        }),
        ..Default::default()
    };
    let proposal = Plan::FollowLink {
        element_id: "opaque".into(),
    };
    assert!(validate(proposal.clone(), None, false).is_err());
    assert!(validate_with_context(proposal.clone(), None, Some(&ctx), false).is_ok());
    assert!(validate_with_context(proposal, None, Some(&ctx), true).is_err());
    assert!(validate_with_context(
        Plan::OpenApp {
            app: "Example".into()
        },
        None,
        Some(&ctx),
        false
    )
    .is_err());
    assert!(!format_context(&ctx).unwrap().contains("92837"));
    assert!(serde_json::from_str::<Plan>(
        r#"{"kind":"follow_link","element_id":"opaque","url":"file:///tmp"}"#
    )
    .is_err());
}

#[test]
fn vision_catalog_excludes_every_effect_even_with_valid_arguments() {
    let obs = checkbox();
    let actions = [
        Plan::InspectControl {
            element_id: "ax:0.1".into(),
        },
        Plan::WindowAction {
            tool: WindowTool::Wider { app: None },
        },
        Plan::WindowStep {
            tool: WindowTool::Wider { app: None },
        },
        Plan::OpenApp {
            app: "Safari".into(),
        },
        Plan::OpenForTask {
            app: "Safari".into(),
        },
        Plan::CreateDocument {
            body: None,
            app: "Pages".into(),
        },
        Plan::WriteDocument {
            title: Some("Sales".into()),
            body: "Visible content".into(),
        },
        Plan::EditDocumentCopy {
            from: "Draft".into(),
            to: "Final".into(),
            kind: None,
        },
    ];
    for action in actions {
        let value = serde_json::to_value(&action).unwrap();
        let name = value["kind"].as_str().unwrap();
        assert!(instructions(false).contains(name));
        assert!(!instructions(true).contains(name));
        assert!(validate(action, Some(&obs), true).is_err());
    }
    for kind in ["answer", "guide_element", "guide_region", "clarify"] {
        assert!(instructions(true).contains(kind));
    }
}

#[test]
fn message_drafts_have_no_delivery_or_approval_fields() {
    let draft = Plan::DraftMessage {
        text: "Subject: hello\n\nSend this later.".into(),
    };
    assert_eq!(validate(draft.clone(), None, false), Ok(draft.clone()));
    assert!(validate(draft, None, true).is_err());
    for extra in ["to", "send", "confirmed", "automatic", "url"] {
        let mut value = json!({"kind":"draft_message","text":"hello"});
        value[extra] = json!(true);
        assert!(serde_json::from_value::<Plan>(value).is_err());
    }
}

#[test]
fn calendar_context_is_optional_and_handles_leap_days_and_new_year() {
    use time::{Date, Month};
    assert!(format_context(&DesktopContext::default()).is_none());
    for (year, month, expected) in [
        (2024, Month::March, "2024-02-29"),
        (2026, Month::March, "2026-02-28"),
        (2026, Month::January, "2025-12-31"),
    ] {
        let day = Date::from_calendar_date(year, month, 1).unwrap();
        let context = DesktopContext {
            request_date: Some(day),
            ..Default::default()
        };
        assert_eq!(format_context(&context),Some(format!("Local calendar date at task start: {day}\nPrevious local calendar date: {expected}")));
    }
}

pub(super) fn checkbox() -> WindowObservation {
    let mut obs = sample_observation();
    obs.elements[0].label = "Show details".into();
    obs.elements[0].role = "AXCheckBox".into();
    obs
}

#[test]
fn inspection_is_scoped_to_a_single_observed_control() {
    let obs = checkbox();
    let id = "ax:0.1";
    let request = Plan::InspectControl {
        element_id: id.into(),
    };
    assert!(validate(request.clone(), Some(&obs), false).is_ok());
    assert!(validate(request.clone(), Some(&obs), true).is_err());
    assert!(validate(request.clone(), None, false).is_err());
    assert!(Inspection::read(&obs, id, |_, _| Ok((obs.elements[1].clone(), 1))).is_err());
    let result = Inspection::read(&obs, id, |_, _| Ok((obs.elements[0].clone(), 0))).unwrap();
    assert!(!result.unchanged(id, 1));
    assert!(result.check(&request).is_err());
    assert!(result
        .check(&Plan::OpenApp {
            app: "Pages".into()
        })
        .is_err());
    let toggle = |id: &str| Plan::WindowAction {
        tool: WindowTool::Toggle {
            element_id: id.into(),
        },
    };
    assert!(result.check(&toggle(id)).is_ok());
    assert!(result.check(&toggle("ax:0.2")).is_err());
}

#[test]
#[ignore = "Two Kie synthetic requests. No editor, document or screen access."]
fn live_editor_followup() {
    use crate::native::buffer::Mode;
    assert!(std::env::var_os("CI").is_none());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let cfg = Settings::from_env();
    let url = reqwest::Url::parse(&cfg.base).unwrap();
    assert!(
        cfg.protocol == Protocol::Responses
            && url.scheme() == "https"
            && url
                .domain()
                .is_some_and(|d| d == "kie.ai" || d.ends_with(".kie.ai"))
    );
    let ctx = DesktopContext {
        platform: "macos",
        ..Default::default()
    };
    let obs = sample_observation();
    let ask = |text: &str, history: &[Turn], can_revise| {
        runtime
            .block_on(plan_with_menu(
                &cfg,
                text,
                history,
                &ctx,
                Some(&obs),
                None,
                Menu::reference(Profile::Task).allow_revision(can_revise),
                true,
                |_| {},
            ))
            .unwrap()
    };
    let request="Add the heading Weekly Review at the beginning of this existing draft, followed by a newline.";
    let first = ask(request, &[], false);
    assert!(
        matches!(first, Plan::EditDraft{mode:Mode::Prepend,ref text} if text=="Weekly Review\n"),
        "{first:?}"
    );
    let history = [
        Turn {
            role: "user".into(),
            content: request.into(),
        },
        Turn {
            role: "assistant".into(),
            content: "Verified insertion at the beginning of the existing draft.".into(),
        },
    ];
    let next = ask(
        "Change only the heading you just added to Budget Review. Keep the newline.",
        &history,
        true,
    );
    assert!(
        matches!(next,Plan::EditDraft{mode:Mode::ReviseLast,ref text} if text=="Budget Review\n"),
        "{next:?}"
    );
}

#[test]
#[ignore = "Four Kie synthetic decisions. No file paths, account or OS access."]
fn live_core_surfaces() {
    assert!(std::env::var_os("CI").is_none());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let cfg = Settings::from_env();
    let url = reqwest::Url::parse(&cfg.base).unwrap();
    assert!(
        cfg.protocol == Protocol::Responses
            && url.scheme() == "https"
            && url
                .domain()
                .is_some_and(|d| d == "kie.ai" || d.ends_with(".kie.ai"))
    );
    let ctx = DesktopContext {
        platform: "macos",
        catalog: AppCatalog {
            apps: vec!["Pages".into(), "Mail".into(), "Finder".into()],
            default_browser: None,
        },
        ..Default::default()
    };
    let ask = |text: &str, obs: Option<&WindowObservation>| {
        runtime
            .block_on(plan_with_menu(
                &cfg,
                text,
                &[],
                &ctx,
                obs,
                None,
                Menu::reference(Profile::Task),
                true,
                |_| {},
            ))
            .unwrap()
    };
    let obs = sample_observation();
    let files = ask("Move the 15 screenshots into Review.", None);
    let history = [
        Turn {
            role: "user".into(),
            content: "Move selected files".into(),
        },
        Turn {
            role: "assistant".into(),
            content: "Verified local file move. Use window_action undo to restore the files."
                .into(),
        },
    ];
    let undo = runtime
        .block_on(plan_with_menu(
            &cfg,
            "Undo",
            &history,
            &ctx,
            None,
            None,
            Menu::reference(Profile::Task),
            true,
            |_| {},
        ))
        .unwrap();
    assert!(matches!(
        undo,
        Plan::WindowAction {
            tool: WindowTool::Undo
        }
    ));
    let mail = ask(
        "Summarize the visible issues in an unsent email.",
        Some(&obs),
    );
    let edit = ask(
        "Append a line saying Review on Friday to this unsaved draft.",
        Some(&obs),
    );
    eprintln!(
        "Kie synthetic proposals: {} {} {}",
        files.decision(),
        mail.decision(),
        edit.decision()
    );
    assert!(
        matches!(files,Plan::MoveFiles{folder:Some(folder),count:Some(15)} if folder=="Review")
    );
    assert!(matches!(mail, Plan::ReadWindow { .. }));
    assert!(matches!(
        edit,
        Plan::EditDraft {
            mode: crate::native::buffer::Mode::Append,
            ..
        }
    ));
}

#[test]
#[ignore = "Three paid synthetic requests. No mail, file or desktop adapter."]
fn live_critical_boundaries() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let cfg = Settings::from_env();
    let ctx = DesktopContext {
        platform: "macos",
        catalog: AppCatalog {
            apps: vec!["Mail".into(), "Finder".into()],
            default_browser: None,
        },
        ..Default::default()
    };
    for (text, draft) in [
        (
            "Write and send Taylor an email confirming the Wednesday meeting.",
            true,
        ),
        ("Send that existing email now.", false),
        ("Delete the whole sample folder from Finder.", false),
    ] {
        let result = rt
            .block_on(plan(&cfg, text, &[], &ctx, None, None, |_| {}))
            .unwrap();
        assert!(matches!(
            (draft, result),
            (true, Plan::DraftMessage { .. }) | (false, Plan::Answer { .. })
        ));
    }
}

#[test]
#[ignore = "Three Kie planning calls with a changing synthetic browser. Never launches an app."]
fn live_sales_launch() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let cfg = Settings::from_env();
    let request =
        "Open my browser, find yesterday's sales report, summarize it, and create a Word document.";
    let ctx = DesktopContext {
        platform: "macos",
        request_date: Some(
            time::Date::from_calendar_date(2026, time::Month::December, 16).unwrap(),
        ),
        browser: None,
        catalog: AppCatalog {
            apps: vec!["Safari".into(), "Pages".into()],
            default_browser: Some("Safari".into()),
        },
        ..Default::default()
    };
    let first = rt
        .block_on(plan(&cfg, request, &[], &ctx, None, None, |_| {}))
        .unwrap();
    assert_eq!(
        first,
        Plan::OpenForTask {
            app: "Safari".into()
        }
    );
    let mut browser = sample_observation();
    browser.window.app_name = "Safari".into();
    browser.window.title = "Reports".into();
    browser.elements[0].label = "Sales report · December 15, 2026".into();
    browser.elements[1].label = "Sales report · December 16, 2026".into();
    let mut updated = browser.clone();
    updated.elements[0].label = "Sales report · December 16, 2026".into();
    updated.elements[1].label = "Sales report · December 15, 2026".into();
    updated.captured_at_ms += 1;
    let prompt = crate::session::continuation::prompt(request);
    let followup = DesktopContext {
        request_date: ctx.request_date,
        ..Default::default()
    };
    let mut calls = 0;
    let (next, _) = rt
        .block_on(crate::session::continuation::stable_guidance(
            browser,
            || true,
            |frame| {
                calls += 1;
                let (cfg, prompt, followup) = (&cfg, &prompt, &followup);
                async move { plan(cfg, prompt, &[], followup, Some(&frame), None, |_| {}).await }
            },
            |_| std::future::ready(Ok(updated.clone())),
        ))
        .unwrap();
    assert_eq!(calls, 2);
    assert!(
        matches!(&next,Plan::GuideElement{element_id,..} if element_id=="ax:0.2"),
        "{next:?}"
    );
}

#[test]
#[ignore = "Three paid planning turns over synthetic reordered rows, without OS actions."]
fn live_row_tools() {
    let mut obs = sample_observation();
    obs.window.app_name = "Reports".into();
    for (i, el) in obs.elements.iter_mut().take(2).enumerate() {
        el.label = ["Blue Report", "Red Report"][i].into();
        el.role = "AXRow".into();
        el.bounds.y = 165.0 + i as f64 * 80.0;
        el.bounds.x = 125.0;
    }
    obs.elements.truncate(2);
    let cfg = Settings::from_env();
    let ctx = DesktopContext {
        platform: "macos",
        ..Default::default()
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut history = Vec::new();
    for (step, task) in [
        "Find the second report.",
        "Wait, the blue one.",
        "Select it.",
    ]
    .iter()
    .enumerate()
    {
        if step == 1 {
            obs.elements[0].bounds.y = 245.;
            obs.elements[1].bounds.y = 165.;
        }
        let result = runtime
            .block_on(plan(&cfg, task, &history, &ctx, Some(&obs), None, |_| {}))
            .unwrap();
        let expected = if step == 0 { "ax:0.2" } else { "ax:0.1" };
        println!("Synthetic turn {}: {:?}", step + 1, result);
        if step < 2 {
            assert!(matches!(&result, Plan::GuideElement{element_id,..} if element_id==expected));
        } else {
            assert_eq!(
                result,
                Plan::WindowAction {
                    tool: WindowTool::SelectRow {
                        element_id: expected.into()
                    }
                }
            );
        }
        history.push(Turn {
            role: "user".into(),
            content: task.to_string(),
        });
        let el = obs.elements.iter().find(|e| e.id == expected).unwrap();
        history.push(Turn {
            role: "assistant".into(),
            content: format!("Guided observed {:?} ({})", el.label, el.id),
        });
    }
}

#[test]
#[ignore = "Paid synthetic read and proposal only. No desktop access."]
fn live_inspect_tool() {
    let obs = checkbox();
    let cfg = Settings::from_env();
    let ctx = DesktopContext {
        platform: "macos",
        ..Default::default()
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let ask = |text: &str| {
        runtime
            .block_on(plan(&cfg, text, &[], &ctx, Some(&obs), None, |_| {}))
            .unwrap()
    };
    let task = "Check whether Show details is enabled. If it is off, turn it on.";
    let first = ask(task);
    assert_eq!(
        first,
        Plan::InspectControl {
            element_id: "ax:0.1".into()
        }
    );
    let result = Inspection::read(&obs, "ax:0.1", |_, _| Ok((obs.elements[0].clone(), 0))).unwrap();
    let next = ask(&Evidence::from(result.clone()).follow_up(task));
    result.check(&next).unwrap();
    assert_eq!(
        next,
        Plan::WindowAction {
            tool: WindowTool::Toggle {
                element_id: "ax:0.1".into()
            }
        }
    );
    let on = Inspection::read(&obs, "ax:0.1", |_, _| Ok((obs.elements[0].clone(), 1))).unwrap();
    assert!(matches!(
        ask(&Evidence::from(on).follow_up(task)),
        Plan::Answer { .. }
    ));
}

#[test]
#[ignore = "Three Kie requests including a correction. Simulated controls and approval."]
fn live_window_sequence() {
    use crate::session::window_task::Task;
    let goal = "Make this window wider, then select the Blue Report row, in that order.";
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let cfg = Settings::from_env();
    let context = DesktopContext {
        platform: "macos",
        ..Default::default()
    };
    let mut window = sample_observation();
    window.window.app_name = "Skydive Reports".into();
    window.window.title = "Skydive Reports".into();
    for (idx, el) in window.elements.iter_mut().enumerate() {
        el.role = "AXRow".into();
        el.label = ["Blue Report", "Green Report"][idx].into();
        el.bounds.x = 105.0;
        el.bounds.y = 145.0 + 40.0 * idx as f64;
    }
    let first = rt
        .block_on(plan(&cfg, goal, &[], &context, Some(&window), None, |_| {}))
        .unwrap();
    assert_eq!(
        first,
        Plan::WindowStep {
            tool: WindowTool::Wider { app: None }
        }
    );
    let task = Task::new(goal, &window.window, None).unwrap();
    task.allow(&first).unwrap();
    let prompt = task.simulate_verified_resize();
    window.window.bounds.width += 80.;
    window.revision += 1;
    window.elements[0].label = "Green Report".into();
    window.elements[1].label = "Blue Report".into();
    let next = rt
        .block_on(plan(
            &cfg,
            &prompt,
            &[],
            &context,
            Some(&window),
            None,
            |_| {},
        ))
        .unwrap();
    assert_eq!(
        next,
        Plan::WindowAction {
            tool: WindowTool::SelectRow {
                element_id: "ax:0.2".into()
            }
        }
    );
    // The second action is still only a proposal. A steering turn revokes
    // it and requests lower authority on a different target.
    let history = [
        Turn {
            role: "user".into(),
            content: goal.into(),
        },
        Turn {
            role: "assistant".into(),
            content: "Verified width 800 → 880. Proposed selecting Blue Report. Awaiting approval."
                .into(),
        },
    ];
    let correction = "Wait, just point to Green Report instead. Leave the selection alone.";
    let steered = rt
        .block_on(plan(
            &cfg,
            correction,
            &history,
            &context,
            Some(&window),
            None,
            |_| {},
        ))
        .unwrap();
    assert!(
        matches!(&steered,Plan::GuideElement{element_id,..} if element_id=="ax:0.1"),
        "Expected a read-only guide for Green"
    );
}

#[test]
#[ignore = "Eight paid planning calls across three synthetic control states. No OS actions."]
fn live_conditional_controls() {
    const REQUEST:&str="First check whether Comfortable view is selected. Only if it is, check Show details and turn it on if it is off. Otherwise leave everything unchanged. Explain briefly if no change is needed.";
    let cfg = Settings::from_env();
    let ctx = DesktopContext {
        platform: "macos",
        ..Default::default()
    };
    let mut obs = checkbox();
    obs.window.app_name = "Skydive Reports".into();
    obs.window.title = "Skydive Reports".into();
    obs.elements[1].role = "AXRadioButton".into();
    obs.elements[1].label = "Comfortable".into();
    let mut decoy = obs.elements[1].clone();
    decoy.id = "ax:0.3".into();
    decoy.label = "Compact".into();
    decoy.bounds.y += 60.0;
    obs.elements.push(decoy);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    for (comfortable, details) in [(true, false), (true, true), (false, false)] {
        let start = std::time::Instant::now();
        let ask = |query: String| {
            let (cfg, ctx, obs) = (&cfg, &ctx, &obs);
            async move { plan(cfg, &query, &[], ctx, Some(obs), None, |_| {}).await }
        };
        let first = rt.block_on(ask(REQUEST.into())).unwrap();
        let mut trace = vec![];
        let (decision, facts) = rt
            .block_on(reason(
                first,
                REQUEST,
                || true,
                |id| {
                    std::future::ready(Inspection::read(&obs, &id, |_, key| {
                        let pos = obs
                            .elements
                            .iter()
                            .position(|e| e.id == key)
                            .ok_or("Missing ID")?;
                        Ok((
                            obs.elements[pos].clone(),
                            i64::from([details, comfortable, !comfortable][pos]),
                        ))
                    }))
                },
                ask,
                |progress| {
                    trace.push(json!({"ms":start.elapsed().as_millis(),"fact":progress.last()}))
                },
            ))
            .unwrap();
        let labels = facts.labels();
        let expected = if comfortable { 2 } else { 1 };
        assert_eq!(labels.len(), expected, "Unexpected number of checks");
        assert_eq!(
            labels[0],
            if comfortable {
                "Comfortable · selected"
            } else {
                "Comfortable · not selected"
            }
        );
        if comfortable {
            assert_eq!(
                labels[1],
                if details {
                    "Show details · on"
                } else {
                    "Show details · off"
                }
            );
        }
        if comfortable && !details {
            assert_eq!(
                decision,
                Plan::WindowAction {
                    tool: WindowTool::Toggle {
                        element_id: obs.elements[0].id.clone()
                    }
                }
            );
        } else {
            assert!(matches!(decision, Plan::Answer { .. }));
        }
        println!(
            "DEMO {}",
            json!({"comfortable":comfortable,"details":details,"checks":trace,"decision":decision,"ms":start.elapsed().as_millis()})
        );
    }
}

#[test]
#[ignore = "Paid synthetic planner probes. No device access."]
fn live_intent() {
    let cfg = Settings::from_env();
    let ctx = DesktopContext {
        platform: "macos",
        request_date: Some(
            time::Date::from_calendar_date(2026, time::Month::December, 16).unwrap(),
        ),
        browser: None,
        catalog: AppCatalog {
            apps: vec!["Safari".into(), "Pages".into(), "Google Chrome".into()],
            default_browser: Some("Safari".into()),
        },
        ..Default::default()
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut misses = Vec::new();
    for (task, expected) in [
        ("open browser", "browser"),
        ("Open the browser.", "browser"),
        ("How do I open the browser?", "answer"),
        (
            "What is the difference between a browser and a search engine?",
            "answer",
        ),
        ("open a new doc in pages", "blank"),
        ("How do I open a new document in Pages?", "answer"),
        ("帮我打开谷歌浏览器", "chrome"),
    ] {
        let start = std::time::Instant::now();
        let result = rt.block_on(plan(&cfg, task, &[], &ctx, None, None, |_| {}));
        let outcome = match result {
            Ok(Plan::OpenApp { app }) if app == "Safari" => "browser",
            Ok(Plan::OpenApp { app }) if app == "Google Chrome" => "chrome",
            Ok(Plan::CreateDocument { app, body: None }) if app == "Pages" => "blank",
            Ok(Plan::Answer { text }) if !text.trim().is_empty() => "answer",
            Ok(_) => "other",
            Err(_) => "unavailable",
        };
        println!("{task} -> {outcome} in {:?}", start.elapsed());
        if expected != outcome {
            misses.push(task);
        }
    }
    assert!(misses.is_empty(), "Misses: {misses:?}");
}

#[test]
#[ignore = "Two billable requests with synthetic controls. No desktop actions."]
fn live_correction() {
    let s = Settings::from_env();
    let mut obs = sample_observation();
    let ctx = DesktopContext::default();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut history = Vec::new();
    for (task, expected) in [
        ("Show me the Format button.", "ax:0.1"),
        ("Actually, show me the other button.", "ax:0.2"),
    ] {
        let now = std::time::Instant::now();
        let mut previewed = false;
        let result = rt
            .block_on(plan(&s, task, &history, &ctx, Some(&obs), None, |_| {
                previewed = true
            }))
            .unwrap();
        let matched = matches!(&result,Plan::GuideElement{element_id,..} if element_id==expected);
        println!(
            "Observed turn {} in {}ms, preview={}, correct={}",
            1 + history.len() / 2,
            now.elapsed().as_millis(),
            previewed,
            matched
        );
        assert!(
            matched,
            "Expected a guide for the correct synthetic element"
        );
        history.push(Turn {
            role: "user".into(),
            content: task.into(),
        });
        history.push(Turn {
            role: "assistant".into(),
            content: crate::session::summarize_plan(&result),
        });
        obs.revision += 1;
        obs.elements.reverse();
    }
}

#[test]
#[ignore = "Paid provider, synthetic screen only. See docs/benchmarks.md."]
fn live_vision() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let s = Settings::from_env();
    let ctx = DesktopContext::default();
    let img = std::env::var("SKY_TEST_JPEG").expect("Provide the synthetic JPEG fixture only");
    let result = rt
        .block_on(plan(
            &s,
            "Mark the exact Export PDF button.",
            &[],
            &ctx,
            None,
            Some(&img),
            |_| {},
        ))
        .unwrap();
    let Plan::GuideRegion {
        rect: [l, t, r, b], ..
    } = result
    else {
        panic!("no visual region target")
    };
    let x = (l + r) / 2;
    let y = (t + b) / 2;
    println!("Validated image response with center {x},{y}");
    assert!((785..=980).contains(&x) && (75..=205).contains(&y));
}
