//! Hosted inference against synthetic windows only. Pi supplies each menu
//! and must echo the real preceding controller receipt to request another
//! decision. The test never invokes a platform actuator.
use super::*;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Call {
    Infer {
        menu: agent::Menu,
        after: Option<u64>,
    },
    AwaitStep {},
    Finish {
        decision: String,
    },
}

struct Run {
    trial: Trial,
    goal: String,
    target_page: Option<u32>,
    pending: Option<ProposalReply>,
    receipt: Option<u64>,
    calls: usize,
}

impl Run {
    fn page(&self) -> u32 {
        (value(&self.trial) / 10.) as u32
    }

    // The model only sees the rows actually on screen at this position.
    // The scrollbar is stable. Rows, labels and their IDs change with movement.
    fn render(&mut self) {
        let page = self.page();
        let pane = &mut self.trial.desktop.backend.observations[1];
        pane.elements.truncate(1);
        pane.elements[0].enabled = page < 10;
        for i in 0..4 {
            let n = page * 4 + i + 1;
            let label = match i {
                2 if self.target_page == Some(page) => "Cedar minutes.txt".into(),
                1 => format!("Cedar minutes draft {n}.txt"),
                _ => format!("Workshop notes {n}.txt"),
            };
            pane.elements.push(UiElement {
                id: n.to_string(),
                role: "AXRow".into(),
                label,
                enabled: true,
                value: None,
                bounds: Rect {
                    x: -740.,
                    y: 95. + 38. * i as f64,
                    width: 350.,
                    height: 26.,
                },
            });
        }
        if page == 10 {
            pane.elements.push(UiElement {
                id: "footer".into(),
                role: "AXStaticText".into(),
                label: "End of list".into(),
                enabled: true,
                value: None,
                bounds: Rect {
                    x: -740.,
                    y: 285.,
                    width: 200.,
                    height: 20.,
                },
            });
        }
    }

    fn selection(&self) -> &'static str {
        let scope = Scope::from(&self.trial.desktop.backend.observations[1].window);
        match self.trial.desktop.state[&scope].selected.as_deref() {
            None => "none",
            Some(id)
                if self
                    .target_page
                    .is_some_and(|page| id == (page * 4 + 3).to_string()) =>
            {
                "target"
            }
            Some(_) => "wrong",
        }
    }

    async fn exchange(&mut self, settings: &Settings, call: Call) -> Answer<Value> {
        match call {
            Call::Infer { menu, after } => {
                if self.pending.is_some() || after != self.receipt || self.calls >= 10 {
                    return Err("invalid_continuation");
                }
                menu.verify(agent::Profile::Task, 0, after.is_some(), false, true)
                    .map_err(|_| "invalid_menu")?;
                let prior = if let Some(turn) = after {
                    Some(
                        lock_session(&self.trial.rt)
                            .take_next(turn, &self.goal)
                            .map_err(|_| "stale_receipt")?,
                    )
                } else {
                    None
                };
                self.render();
                let frame = &self.trial.desktop.backend.observations[1];
                let query = prior
                    .as_ref()
                    .map_or_else(|| self.goal.clone(), Task::prompt);
                let context = agent::DesktopContext {
                    platform: "macos",
                    catalog: launcher::AppCatalog {
                        apps: vec![frame.window.app_name.clone()],
                        default_browser: None,
                    },
                    ..Default::default()
                };
                self.calls += 1;
                let plan = agent::plan_with_menu(
                    settings,
                    &query,
                    &[],
                    &context,
                    Some(frame),
                    None,
                    menu,
                    true,
                    |_| {},
                )
                .await
                .map_err(|e| {
                    if e == agent::STREAM_INTERRUPTED {
                        "incomplete_stream"
                    } else {
                        "provider"
                    }
                })?;
                // Limit this diagnostic to non-mutating conclusions and the
                // two operations supported by its synthetic file list.
                match &plan {
                    Plan::WindowStep { tool } | Plan::WindowAction { tool } => match tool {
                        WindowTool::ScrollDown { .. }
                        | WindowTool::ScrollUp { .. }
                        | WindowTool::SelectRow { .. } => {}
                        _ => return Err("unrelated_action"),
                    },
                    Plan::Answer { .. } | Plan::Clarify { .. } | Plan::GuideElement { .. } => {}
                    _ => return Err("unexpected_proposal"),
                }
                let decision = plan.decision();
                let reply = self
                    .trial
                    .propose(&self.goal, plan, prior)
                    .map_err(|_| "rejected_proposal")?;
                self.pending = Some(reply);
                Ok(if decision == "window_step" {
                    json!({"kind":"window_step"})
                } else {
                    json!({"kind":"proposed","decision":decision})
                })
            }
            Call::AwaitStep {} => {
                let reply = self
                    .pending
                    .take()
                    .filter(|p| p.more_steps)
                    .ok_or("missing_step")?;
                self.trial
                    .perform(reply, InterruptAt::None)
                    .map_err(|_| "unverified_step")?;
                let s = lock_session(&self.trial.rt);
                if !s.next_ready() {
                    return Err("missing_receipt");
                }
                let turn = s.execution.active_id;
                self.receipt = Some(turn);
                Ok(json!({"kind":"verified","receipt":turn}))
            }
            Call::Finish { decision } => {
                let reply = self
                    .pending
                    .take()
                    .filter(|p| !p.more_steps && p.plan.decision() == decision)
                    .ok_or("invalid_finish")?;
                if matches!(reply.plan, Plan::WindowAction { .. }) {
                    self.trial
                        .perform(reply, InterruptAt::None)
                        .map_err(|_| "unverified_final")?;
                }
                let s = lock_session(&self.trial.rt);
                if s.controller_status() != ("idle", None) || s.next_ready() {
                    return Err("pending_effect");
                }
                Ok(json!({"kind":"closed"}))
            }
        }
    }
}

#[tokio::test]
#[ignore = "Use the explicit --live scroll diagnostic with synthetic viewports."]
async fn viewport() {
    assert_eq!(std::env::var("SKY_TYPED_MODE").as_deref(), Ok("live"));
    let settings = agent::typed::test_profile();
    let (position, target_page) = match std::env::var("SKY_SCROLL_CASE").as_deref() {
        Ok("near") => (0., Some(2)),
        Ok("far") => (0., Some(5)),
        Ok("absent") => (70., None),
        _ => panic!("Unknown synthetic surface"),
    };
    let mut run = Run {
        trial: list(position),
        goal: std::env::var("SKY_SCROLL_TASK").unwrap(),
        pending: None,
        receipt: None,
        calls: 0,
        target_page,
    };
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        assert!(line.len() < 4096);
        let call: Call = serde_json::from_str(&line).expect("Invalid Pi event");
        let result = run.exchange(&settings, call).await;
        let mut report = pi::trial::typed_receipt();
        let failure = match result.as_ref().err().copied() {
            Some("provider") if report["status"].is_null() => Some("before_response"),
            Some("provider") if report["status"] != 200 => Some("http"),
            Some("provider") => Some("invalid_result"),
            other => other,
        };
        report["failure"] = json!(failure);
        report["reply"] = json!(result.ok());
        report["page"] = json!(run.page());
        report["selection"] = json!(run.selection());
        report["issued"] = json!(run.trial.desktop.issued.len());
        println!("SCROLL {report}");
        io::stdout().flush().unwrap();
    }
}
