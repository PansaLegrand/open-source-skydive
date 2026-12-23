//! Stateful 20+ step live Kie.ai typed workflow test exercising unlimited step
//! execution, the 20-entry rolling history window, multi-primitive chaining
//! (`Press`, `ScrollDown`, `ClickPoint`, `TypeText`, `PressKey`), and mid-task
//! self-correction when an unexpected popup dialog appears.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Checklist,
    Notes,
    Approvals,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusedField {
    None,
    Title,
    Summary,
    Owner,
}

struct WorkspaceApp {
    tab: Tab,
    /// Scroll offset in checklist: 0 (items 0..3), 1 (items 3..6), 2 (items 6..9).
    scroll_pos: usize,
    checked: [bool; 9],
    focused: FocusedField,
    title_text: String,
    summary_text: String,
    owner_text: String,
    preview_generated: bool,
    modal_open: bool,
    ready_for_review: bool,
    revision: u64,
}

const ITEMS: [&str; 9] = [
    "Docs",
    "Metrics",
    "Security",
    "Staging",
    "Rollback",
    "Accessibility",
    "Performance",
    "Backup",
    "Monitoring",
];

impl WorkspaceApp {
    fn new() -> Self {
        Self {
            tab: Tab::Overview,
            scroll_pos: 0,
            checked: [false; 9],
            focused: FocusedField::None,
            title_text: String::new(),
            summary_text: String::new(),
            owner_text: String::new(),
            preview_generated: false,
            modal_open: false,
            ready_for_review: false,
            revision: 1,
        }
    }

    fn window_bounds() -> Rect {
        Rect {
            x: 100.,
            y: 60.,
            width: 1000.,
            height: 700.,
        }
    }

    fn observe(&self) -> WindowObservation {
        let wb = Self::window_bounds();
        let tab_name = match self.tab {
            Tab::Overview => "Overview",
            Tab::Checklist => "Checklist",
            Tab::Notes => "Release Notes",
            Tab::Approvals => "Approvals",
        };
        let mut elements = vec![
            native::UiElement {
                id: "ax:tab-overview".into(),
                role: "AXButton".into(),
                label: "Overview".into(),
                value: None,
                bounds: Rect {
                    x: 120.,
                    y: 90.,
                    width: 140.,
                    height: 32.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:tab-checklist".into(),
                role: "AXButton".into(),
                label: "Checklist".into(),
                value: None,
                bounds: Rect {
                    x: 280.,
                    y: 90.,
                    width: 140.,
                    height: 32.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:tab-notes".into(),
                role: "AXButton".into(),
                label: "Release Notes".into(),
                value: None,
                bounds: Rect {
                    x: 440.,
                    y: 90.,
                    width: 160.,
                    height: 32.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:tab-approvals".into(),
                role: "AXButton".into(),
                label: "Approvals".into(),
                value: None,
                bounds: Rect {
                    x: 620.,
                    y: 90.,
                    width: 150.,
                    height: 32.,
                },
                enabled: true,
            },
        ];

        if self.modal_open {
            elements.push(native::UiElement {
                id: "ax:modal-msg".into(),
                role: "AXStaticText".into(),
                label: "Notice: Cache refreshed successfully. Dismiss to continue.".into(),
                value: None,
                bounds: Rect {
                    x: 300.,
                    y: 260.,
                    width: 520.,
                    height: 40.,
                },
                enabled: true,
            });
            elements.push(native::UiElement {
                id: "ax:modal-dismiss".into(),
                role: "AXButton".into(),
                label: "Dismiss Notice".into(),
                value: None,
                bounds: Rect {
                    x: 480.,
                    y: 340.,
                    width: 180.,
                    height: 36.,
                },
                enabled: true,
            });
        } else {
            match self.tab {
                Tab::Overview => {
                    elements.push(native::UiElement {
                        id: "ax:overview-info".into(),
                        role: "AXStaticText".into(),
                        label: "Q4 Launch Dashboard — use Checklist, Release Notes, and Approvals tabs."
                            .into(),
                        value: None,
                        bounds: Rect {
                            x: 140.,
                            y: 180.,
                            width: 720.,
                            height: 32.,
                        },
                        enabled: true,
                    });
                }
                Tab::Checklist => {
                    let start = self.scroll_pos * 3;
                    for offset in 0..3 {
                        let idx = start + offset;
                        let name = ITEMS[idx];
                        let status = if self.checked[idx] {
                            "Checked"
                        } else {
                            "Unchecked"
                        };
                        elements.push(native::UiElement {
                            id: format!("ax:item-{idx}"),
                            role: "AXButton".into(),
                            label: format!("{name} ({status})"),
                            value: None,
                            bounds: Rect {
                                x: 160.,
                                y: 180. + (offset as f64) * 70.,
                                width: 320.,
                                height: 40.,
                            },
                            enabled: true,
                        });
                    }
                    let done_count = self.checked.iter().filter(|&&c| c).count();
                    elements.push(native::UiElement {
                        id: "ax:checklist-progress".into(),
                        role: "AXStaticText".into(),
                        label: format!(
                            "Checklist view {}/3 · {done_count}/9 items checked",
                            self.scroll_pos + 1
                        ),
                        value: None,
                        bounds: Rect {
                            x: 160.,
                            y: 430.,
                            width: 420.,
                            height: 28.,
                        },
                        enabled: true,
                    });
                    elements.push(native::UiElement {
                        id: "ax:checklist-scroll".into(),
                        role: "AXScrollBar".into(),
                        label: "Checklist Scrollbar".into(),
                        value: None,
                        bounds: Rect {
                            x: 1050.,
                            y: 160.,
                            width: 20.,
                            height: 420.,
                        },
                        enabled: true,
                    });
                }
                Tab::Notes => {
                    let title_state = if self.title_text.is_empty() {
                        "(empty)".to_owned()
                    } else {
                        format!("= {}", self.title_text)
                    };
                    let summary_state = if self.summary_text.is_empty() {
                        "(empty)".to_owned()
                    } else {
                        format!("= {}", self.summary_text)
                    };
                    let title_focus = if self.focused == FocusedField::Title {
                        " [focused]"
                    } else {
                        ""
                    };
                    let summary_focus = if self.focused == FocusedField::Summary {
                        " [focused]"
                    } else {
                        ""
                    };
                    let owner_state = if self.owner_text.is_empty() {
                        "(empty)".to_owned()
                    } else {
                        format!("= {}", self.owner_text)
                    };
                    let owner_focus = if self.focused == FocusedField::Owner {
                        " [focused]"
                    } else {
                        ""
                    };
                    elements.push(native::UiElement {
                        id: "ax:field-title".into(),
                        role: "AXTextField".into(),
                        label: format!("Title field {title_state}{title_focus}"),
                        value: None,
                        bounds: Rect {
                            x: 160.,
                            y: 200.,
                            width: 500.,
                            height: 40.,
                        },
                        enabled: true,
                    });
                    elements.push(native::UiElement {
                        id: "ax:field-summary".into(),
                        role: "AXTextField".into(),
                        label: format!("Summary field {summary_state}{summary_focus}"),
                        value: None,
                        bounds: Rect {
                            x: 160.,
                            y: 320.,
                            width: 600.,
                            height: 40.,
                        },
                        enabled: true,
                    });
                    elements.push(native::UiElement {
                        id: "ax:field-owner".into(),
                        role: "AXTextField".into(),
                        label: format!("Owner field {owner_state}{owner_focus}"),
                        value: None,
                        bounds: Rect {
                            x: 160.,
                            y: 440.,
                            width: 400.,
                            height: 40.,
                        },
                        enabled: true,
                    });
                }
                Tab::Approvals => {
                    let done_count = self.checked.iter().filter(|&&c| c).count();
                    if done_count < 9 {
                        elements.push(native::UiElement {
                            id: "ax:checklist-warning".into(),
                            role: "AXStaticText".into(),
                            label: format!(
                                "Prerequisite pending: {done_count}/9 Checklist items checked (open Checklist tab and scroll_up/home to check remaining items)."
                            ),
                            value: None,
                            bounds: Rect {
                                x: 160.,
                                y: 140.,
                                width: 620.,
                                height: 28.,
                            },
                            enabled: true,
                        });
                    }
                    if !self.preview_generated {
                        elements.push(native::UiElement {
                            id: "ax:btn-preview".into(),
                            role: "AXButton".into(),
                            label: "Generate Preview".into(),
                            value: None,
                            bounds: Rect {
                                x: 160.,
                                y: 200.,
                                width: 220.,
                                height: 40.,
                            },
                            enabled: true,
                        });
                    } else if !self.ready_for_review {
                        elements.push(native::UiElement {
                            id: "ax:preview-ok".into(),
                            role: "AXStaticText".into(),
                            label: "Preview generated and verified.".into(),
                            value: None,
                            bounds: Rect {
                                x: 160.,
                                y: 170.,
                                width: 400.,
                                height: 28.,
                            },
                            enabled: true,
                        });
                        elements.push(native::UiElement {
                            id: "ax:btn-ready".into(),
                            role: "AXButton".into(),
                            label: "Mark Ready for Review".into(),
                            value: None,
                            bounds: Rect {
                                x: 160.,
                                y: 240.,
                                width: 260.,
                                height: 40.,
                            },
                            enabled: true,
                        });
                    } else {
                        elements.push(native::UiElement {
                            id: "ax:status-done".into(),
                            role: "AXStaticText".into(),
                            label: "Status: Ready for Review — all steps complete.".into(),
                            value: None,
                            bounds: Rect {
                                x: 160.,
                                y: 200.,
                                width: 520.,
                                height: 32.,
                            },
                            enabled: true,
                        });
                    }
                }
            }
        }

        WindowObservation {
            window: WindowInfo {
                id: 777,
                pid: 9777,
                app_name: "Workspace".into(),
                title: format!("Q4 Launch · {tab_name}"),
                bounds: wb,
                is_focused: true,
            },
            revision: self.revision,
            captured_at_ms: self.revision * 100,
            elements,
            cursor: None,
            semantic_available: true,
        }
    }

    fn apply(&mut self, tool: &agent::WindowTool) -> Answer<String> {
        self.revision += 1;
        let wb = Self::window_bounds();
        match tool {
            agent::WindowTool::Press { element_id } => {
                if self.modal_open {
                    if element_id == "ax:modal-dismiss" {
                        self.modal_open = false;
                        return Ok("Verified Click Dismiss Notice.".into());
                    }
                    return Err("Dismiss the modal notice first.");
                }
                match element_id.as_str() {
                    "ax:tab-overview" => {
                        self.tab = Tab::Overview;
                        self.focused = FocusedField::None;
                        Ok("Verified Click Overview.".into())
                    }
                    "ax:tab-checklist" => {
                        self.tab = Tab::Checklist;
                        self.focused = FocusedField::None;
                        Ok("Verified Click Checklist.".into())
                    }
                    "ax:tab-notes" => {
                        self.tab = Tab::Notes;
                        self.focused = FocusedField::None;
                        Ok("Verified Click Release Notes.".into())
                    }
                    "ax:tab-approvals" => {
                        self.tab = Tab::Approvals;
                        self.focused = FocusedField::None;
                        Ok("Verified Click Approvals.".into())
                    }
                    "ax:btn-preview" if self.tab == Tab::Approvals => {
                        self.preview_generated = true;
                        self.modal_open = true; // Unexpected popup to test self-correction!
                        Ok("Verified Click Generate Preview.".into())
                    }
                    "ax:btn-ready"
                        if self.tab == Tab::Approvals
                            && self.preview_generated
                            && self.checked.iter().all(|&c| c) =>
                    {
                        self.ready_for_review = true;
                        Ok("Verified Click Mark Ready for Review.".into())
                    }
                    "ax:btn-ready" if self.tab == Tab::Approvals && self.preview_generated => {
                        Ok("Mark Ready blocked: not all 9 Checklist items are checked yet.".into())
                    }
                    other => {
                        if let Some(idx_str) = other.strip_prefix("ax:item-") {
                            if let Ok(idx) = idx_str.parse::<usize>() {
                                if self.tab == Tab::Checklist && idx < 9 {
                                    self.checked[idx] = true;
                                    return Ok(format!("Verified Click {} (Checked).", ITEMS[idx]));
                                }
                            }
                        }
                        Err("Unknown or unavailable element.")
                    }
                }
            }
            agent::WindowTool::ScrollDown { element_id }
                if !self.modal_open
                    && self.tab == Tab::Checklist
                    && element_id == "ax:checklist-scroll" =>
            {
                if self.scroll_pos < 2 {
                    self.scroll_pos += 1;
                    Ok("Verified downward movement.".into())
                } else {
                    Err("Already at bottom of checklist (view 3/3). Click visible unchecked items or press home / page_up to jump to earlier views.")
                }
            }
            agent::WindowTool::ScrollUp { element_id }
                if !self.modal_open
                    && self.tab == Tab::Checklist
                    && element_id == "ax:checklist-scroll" =>
            {
                if self.scroll_pos > 0 {
                    self.scroll_pos -= 1;
                    Ok("Verified upward movement.".into())
                } else {
                    Err("Already at top of checklist.")
                }
            }
            agent::WindowTool::FocusField { element_id }
                if !self.modal_open && self.tab == Tab::Notes =>
            {
                match element_id.as_str() {
                    "ax:field-title" => {
                        self.focused = FocusedField::Title;
                        Ok("Verified Focus Title field.".into())
                    }
                    "ax:field-summary" => {
                        self.focused = FocusedField::Summary;
                        Ok("Verified Focus Summary field.".into())
                    }
                    "ax:field-owner" => {
                        self.focused = FocusedField::Owner;
                        Ok("Verified Focus Owner field.".into())
                    }
                    _ => Err("Unknown editable field on Notes tab."),
                }
            }
            agent::WindowTool::ClickPoint { x, y, .. } => {
                let click = native::input::PointClick::parse(*x, *y, false)?;
                let pt = click.screen_point(wb).ok_or("Point outside window.")?;
                if self.modal_open {
                    if (480.0..=660.0).contains(&pt.x) && (340.0..=376.0).contains(&pt.y) {
                        self.modal_open = false;
                        return Ok(format!("Verified {}.", click.summary()));
                    }
                    return Err("Click landed outside the modal Dismiss button.");
                }
                if self.tab == Tab::Notes {
                    if (160.0..=660.0).contains(&pt.x) && (200.0..=240.0).contains(&pt.y) {
                        self.focused = FocusedField::Title;
                        return Ok("Verified Click on Title field.".into());
                    }
                    if (160.0..=760.0).contains(&pt.x) && (320.0..=360.0).contains(&pt.y) {
                        self.focused = FocusedField::Summary;
                        return Ok("Verified Click on Summary field.".into());
                    }
                    if (160.0..=560.0).contains(&pt.x) && (440.0..=480.0).contains(&pt.y) {
                        self.focused = FocusedField::Owner;
                        return Ok("Verified Click on Owner field.".into());
                    }
                }
                Ok(format!("Verified {}.", click.summary()))
            }
            agent::WindowTool::TypeText { text, .. } => {
                let parsed = native::input::TextInput::parse(text, false)?;
                match self.focused {
                    FocusedField::Title => {
                        self.title_text = parsed.text.clone();
                        Ok(format!("Verified {}.", parsed.summary()))
                    }
                    FocusedField::Summary => {
                        self.summary_text = parsed.text.clone();
                        Ok(format!("Verified {}.", parsed.summary()))
                    }
                    FocusedField::Owner => {
                        self.owner_text = parsed.text.clone();
                        Ok(format!("Verified {}.", parsed.summary()))
                    }
                    FocusedField::None => Err("No text field is focused. Click a field first."),
                }
            }
            agent::WindowTool::PressKey { key, modifiers } => {
                let parsed = native::keys::KeyPress::parse(key, modifiers)?;
                if self.modal_open && parsed.key == "escape" && parsed.modifiers.is_empty() {
                    self.modal_open = false;
                    return Ok("Verified Press escape (modal dismissed).".into());
                }
                if self.tab == Tab::Notes && parsed.key == "tab" && parsed.modifiers.is_empty() {
                    self.focused = match self.focused {
                        FocusedField::None | FocusedField::Owner => FocusedField::Title,
                        FocusedField::Title => FocusedField::Summary,
                        FocusedField::Summary => FocusedField::Owner,
                    };
                    return Ok("Verified Press tab.".into());
                }
                if !self.modal_open && self.tab == Tab::Checklist && parsed.modifiers.is_empty() {
                    match parsed.key.as_str() {
                        "page_down" => self.scroll_pos = (self.scroll_pos + 1).min(2),
                        "page_up" => self.scroll_pos = self.scroll_pos.saturating_sub(1),
                        "home" => self.scroll_pos = 0,
                        "end" => self.scroll_pos = 2,
                        _ => {}
                    }
                }
                Ok(format!("Verified Press {}.", parsed.display_chord()))
            }
            _ => Err("Unsupported tool for this view."),
        }
    }
}

#[test]
#[ignore = "Live paid Kie.ai API test running a 20+ step stateful typed computer-use workflow"]
fn live_twenty_plus_step_typed_workflow_with_rolling_window_and_modal_recovery() {
    let goal = "Complete the Q4 Launch workflow in Workspace: \
        1) Open the Checklist tab and check ALL 9 items (Docs, Metrics, Security, Staging, Rollback, Accessibility, Performance, Backup, Monitoring), scrolling down as needed to reveal hidden items. \
        2) Open the Release Notes tab, click the Title field and type 'Q4 Launch v2', click the Summary field and type 'All nine checks verified', and click the Owner field and type 'Alex'. \
        3) Open the Approvals tab, click Generate Preview, dismiss any popup notice that appears, and click Mark Ready for Review. \
        Only answer when Status shows Ready for Review.";

    let ctx = agent::DesktopContext {
        platform: "macos",
        catalog: launcher::AppCatalog {
            apps: vec!["Workspace".into()],
            default_browser: None,
        },
        ..Default::default()
    };
    let mut app = WorkspaceApp::new();
    let initial_obs = app.observe();
    let mut task = window_task::Task::new(goal, &initial_obs.window, None).unwrap();
    let cfg = Settings::from_env();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    let mut steps = 0usize;
    let mut saw_rolling_window = false;
    let mut final_answer = None;
    let mut recoverable_notice: Option<String> = None;

    // Safety ceiling for the test harness itself (well above 20+ steps).
    for iter in 1..=45 {
        let obs = app.observe();
        task.update_window(obs.window.clone());
        let (mut prompt, menu) = if steps == 0 {
            (
                goal.to_owned(),
                agent::Menu::reference(agent::Profile::Task),
            )
        } else {
            let p = task.prompt();
            if p.contains("showing latest 20 of") {
                saw_rolling_window = true;
            }
            (
                p,
                agent::Menu::reference(agent::Profile::Progress)
                    .with_scroll_scope(task.scroll_scope()),
            )
        };
        if let Some(notice) = recoverable_notice.take() {
            prompt.push_str("\nPrior attempt notice: ");
            prompt.push_str(&notice);
        }
        let t0 = Instant::now();
        let plan = rt
            .block_on(agent::plan_with_menu(
                &cfg,
                &prompt,
                &[],
                &ctx,
                Some(&obs),
                None,
                menu,
                true,
                |_| {},
            ))
            .unwrap();
        eprintln!(
            "long-horizon iter={iter} steps={steps} ({}ms) tab={:?} modal={} plan={plan:?}",
            t0.elapsed().as_millis(),
            app.tab as u8,
            app.modal_open
        );
        match plan {
            Plan::Answer { text } => {
                final_answer = Some(text);
                break;
            }
            Plan::WindowStep { tool } | Plan::WindowAction { tool } => {
                if let Err(reason) = task.allow(&Plan::WindowStep { tool: tool.clone() }) {
                    recoverable_notice = Some(format!(
                        "{reason} Scroll boundary reached (`scroll_up`/`scroll_down` cannot run right now). Do NOT scroll—act directly on a visible control in the current view (e.g. click an unchecked `ax:item-...` button) or use `page_up`/`page_down`."
                    ));
                    continue;
                }
                let receipt = match app.apply(&tool) {
                    Ok(r) => r,
                    Err(reason) => {
                        recoverable_notice = Some(reason.to_owned());
                        continue;
                    }
                };
                steps += 1;
                // Keep scroll baseline fresh via FakeDesktop::read_scroll when scrolling.
                if matches!(
                    tool,
                    agent::WindowTool::ScrollDown { .. } | agent::WindowTool::ScrollUp { .. }
                ) {
                    let down = matches!(tool, agent::WindowTool::ScrollDown { .. });
                    let mut fake = native::FakeDesktop::default();
                    let scope = Scope::from(&obs.window);
                    fake.backend.observations.push(obs.clone());
                    let (prev_pct, after_pct) = match (down, app.scroll_pos) {
                        (true, 1) => (0., 10.),
                        (true, _) => (90., 100.),
                        (false, 1) => (20., 10.),
                        (false, _) => (10., 0.),
                    };
                    fake.state
                        .entry(scope)
                        .or_default()
                        .values
                        .insert("ax:checklist-scroll".into(), prev_pct);
                    let before = fake
                        .read_scroll(&obs.window, "ax:checklist-scroll", down)
                        .ok();
                    fake.state
                        .entry(scope)
                        .or_default()
                        .values
                        .insert("ax:checklist-scroll".into(), after_pct);
                    let after = fake
                        .read_scroll(&obs.window, "ax:checklist-scroll", down)
                        .ok();
                    task.remember_scroll(before.map(|b| (obs.window.clone(), b)), after);
                } else {
                    task.remember_scroll(None, None);
                }
                task.push_verified(tool, receipt);
            }
            other => panic!("Unexpected non-action plan at step {iter}: {other:?}"),
        }
    }

    eprintln!(
        "long-horizon finished: total_steps={steps}, saw_rolling_window={saw_rolling_window}, checked={:?}, title={:?}, summary={:?}, owner={:?}, ready={}, answer={:?}",
        app.checked, app.title_text, app.summary_text, app.owner_text, app.ready_for_review, final_answer
    );
    assert!(
        steps >= 22,
        "Expected a genuine 22+ step workflow, finished in {steps} steps"
    );
    assert!(
        saw_rolling_window,
        "Expected the 20-entry rolling history window to activate past step 20"
    );
    assert!(
        app.checked.iter().all(|&c| c),
        "All 9 checklist items must be checked: {:?}",
        app.checked
    );
    assert_eq!(app.title_text, "Q4 Launch v2");
    assert_eq!(app.summary_text, "All nine checks verified");
    assert_eq!(app.owner_text, "Alex");
    assert!(!app.modal_open, "Unexpected popup notice must be dismissed");
    assert!(app.ready_for_review, "Must reach Ready for Review");
    assert!(
        final_answer.is_some(),
        "Agent must finish with a final Answer after completing all steps"
    );
}
