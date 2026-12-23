//! Unified Pi desktop worker qualification (`O11` + `L12`):
//! exercises the production `runDesktopTurn` worker (`apps/desktop/pi/loop.mjs`)
//! over stdio (`benchmarks/agent/desktop-worker.mjs`) connected directly to
//! `pi::Bridge` and `Session::receive_pi` across five chained stages in one
//! `Session`:
//!   1. Real first effect (`read_folder` on `.csv` -> `resume_goal` -> `export_excel`
//!      under a single-use `Controller` permit + independent `read_xlsx` readback),
//!   2. A different second objective (attached `"Release Tracker"` window UI tab
//!      switch + field logging),
//!   3. An unexpected modal dialog appearing before dispatch (`advance_recoverable`
//!      with zero unverified permit, followed by modal dismissal and retry),
//!   4. A mid-session correction across both disk `.xlsx` export and the UI field
//!      in a single unified worker turn (`export_excel` -> `resume_goal` ->
//!      `window_step` primitives -> `answer`), and
//!   5. A late user interruption (`Stop` right before permit dispatch, aborting the
//!      live Pi worker via `AbortController` with zero post-Stop effects).
use super::*;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};

mod harness;
use harness::{DesktopWorkerRelay, TrackerSurface};

#[derive(Default, Debug)]
struct TurnTelemetry {
    llm_calls: usize,
    workspace_tools: usize,
    window_tools: usize,
    recoverable_misses: usize,
    workspace_permits: usize,
    interrupted_late: bool,
    final_answer: Option<String>,
}

enum TurnControl {
    Normal,
    InterruptBeforeFirstDispatch,
}

trait TurnPlanner {
    async fn plan(
        &self,
        query: &str,
        history: &[Turn],
        ctx: &agent::DesktopContext,
        obs: Option<&WindowObservation>,
        menu: agent::Menu,
    ) -> Answer<Plan>;
}

struct LivePlanner {
    cfg: Settings,
}

impl TurnPlanner for LivePlanner {
    async fn plan(
        &self,
        query: &str,
        history: &[Turn],
        ctx: &agent::DesktopContext,
        obs: Option<&WindowObservation>,
        menu: agent::Menu,
    ) -> Answer<Plan> {
        agent::plan_with_menu(
            &self.cfg,
            query,
            history,
            ctx,
            obs,
            None,
            menu,
            true,
            |_| {},
        )
        .await
    }
}

struct ScriptedPlanner {
    queue: Mutex<VecDeque<Plan>>,
}

impl ScriptedPlanner {
    fn from_plans<const N: usize>(plans: [Plan; N]) -> Self {
        Self {
            queue: Mutex::new(VecDeque::from(plans)),
        }
    }
}

impl TurnPlanner for ScriptedPlanner {
    async fn plan(
        &self,
        _query: &str,
        _history: &[Turn],
        _ctx: &agent::DesktopContext,
        obs: Option<&WindowObservation>,
        menu: agent::Menu,
    ) -> Answer<Plan> {
        let next = self
            .queue
            .lock()
            .map_err(|_| "Scripted planner poisoned.")?
            .pop_front()
            .ok_or("Scripted planner queue exhausted.")?;
        let validated = agent::validate(next, obs, false)?;
        if !menu.contains(&validated) {
            return Err("Scripted proposal outside active Pi menu.");
        }
        Ok(validated)
    }
}

async fn run_unified_turn(
    rt: &Runtime,
    relay: &Arc<DesktopWorkerRelay>,
    planner: &impl TurnPlanner,
    ctx: &agent::DesktopContext,
    tracker: Option<&mut TrackerSurface>,
    user_task: &str,
    control: TurnControl,
) -> Answer<TurnTelemetry> {
    let emit_relay = Arc::clone(relay);
    let emit = move |event: &'static str, payload: Value| -> Answer<()> {
        DesktopWorkerRelay::emit_arc(&emit_relay, event, payload)
    };

    let mut telemetry = TurnTelemetry::default();
    let mut tracker = tracker;
    let mut resume_goal_from: Option<u64> = None;
    let mut advance_step_from: Option<u64> = None;

    {
        let mut s = lock_session(rt);
        s.execution.goal = Default::default();
        s.execution.window_task = None;
        s.execution.agent = None;
        s.target.resource_window = false;
    }

    for _round in 0..24 {
        let step_receipt = advance_step_from.take();
        let (turn, history, resume_worker, mut progress, has_window_steps) = {
            let mut s = lock_session(rt);
            let progress = if let Some(step_turn) = step_receipt {
                Some(s.take_next(step_turn, user_task)?)
            } else {
                None
            };
            let (goal, resume_worker) = if let Some(goal_turn) = resume_goal_from.take() {
                let (g, paused) = s.take_goal(goal_turn, user_task)?;
                (g, Some(paused))
            } else {
                (Default::default(), None)
            };
            let id = s.begin_turn()?;
            let keep_resource = resume_worker.is_some() && s.target.resource_window;
            if resume_worker.is_some() && !keep_resource {
                s.target.selected_window = None;
                s.target.last_observation = None;
            }
            s.execution.goal = goal;
            let history = if resume_worker.is_some() || progress.is_some() {
                Vec::new()
            } else {
                s.history.clone()
            };
            let has_window = s.target.selected_window.is_some();
            (id, history, resume_worker, progress, has_window)
        };

        let current_obs = if has_window_steps {
            tracker.as_deref_mut().map(|t| {
                let obs = t.sync_observation(t.current_revision());
                lock_session(rt).target.last_observation = Some(obs.clone());
                obs
            })
        } else {
            None
        };

        let prompt = progress
            .as_ref()
            .map_or_else(|| user_task.to_owned(), window_task::Task::prompt);
        let room = progress.as_ref().is_none_or(window_task::Task::has_room)
            && lock_session(rt).execution.goal.room();
        let scroll_scope = progress
            .as_ref()
            .map(window_task::Task::scroll_scope)
            .unwrap_or_default();

        let mut bridge = pi::Bridge::with_test_transport(rt, &emit, turn)
            .desktop_feedback(false, room)
            .with_steps(current_obs.is_some());
        if let Some(paused) = resume_worker {
            bridge = bridge.restart(paused);
        }
        if let Some(ref mut wt) = progress {
            let receipt = step_receipt.ok_or("Missing step receipt for window continuation.")?;
            let waiting = wt
                .paused
                .take()
                .ok_or("Missing paused Pi worker for window continuation.")?;
            bridge = bridge.resume(waiting, receipt);
        }

        let obs_ref = current_obs.as_ref();
        let history_ref = &history;
        let round_calls = AtomicUsize::new(0);
        let calls_ref = &round_calls;
        let (result, _facts, waiting) = bridge
            .run(
                &prompt,
                false,
                |query, menu, _| {
                    calls_ref.fetch_add(1, Ordering::Relaxed);
                    let narrowed = menu.with_scroll_scope(scroll_scope.clone());
                    async move {
                        planner
                            .plan(&query, history_ref, ctx, obs_ref, narrowed)
                            .await
                    }
                },
                pi::no_read,
                |_| {},
            )
            .await?;
        telemetry.llm_calls += round_calls.load(Ordering::Relaxed);

        match result {
            Plan::WindowAction {
                tool:
                    ref tool @ (agent::WindowTool::ReadFolder { .. }
                    | agent::WindowTool::ExportExcel { .. }),
            } => {
                let is_export = matches!(tool, agent::WindowTool::ExportExcel { .. });
                {
                    let mut s = lock_session(rt);
                    s.execution.agent = waiting;
                    workspace::stage(&mut s, turn, user_task, tool)?;
                }
                if matches!(control, TurnControl::InterruptBeforeFirstDispatch) {
                    lock_session(rt).stop_all();
                    let active_tickets: Vec<u64> = relay
                        .active
                        .lock()
                        .map(|m| m.keys().copied().collect())
                        .unwrap_or_default();
                    for ticket in active_tickets {
                        relay.retire_ticket(ticket);
                        assert!(lock_session(rt)
                            .receive_pi(
                                turn,
                                ticket,
                                2,
                                pi::Call::Finish {
                                    decision: "answer".into(),
                                },
                            )
                            .is_err());
                    }
                    assert!(
                        pi::Bridge::for_task_with_test_transport(rt, &emit, turn).is_err(),
                        "Stopped turn must reject Bridge::for_task"
                    );
                    let mut dummy = RejectingChannel;
                    assert!(
                        workspace::execute(rt, turn, None, &mut dummy)
                            .await
                            .is_err(),
                        "Stopped turn must reject staged workspace::execute"
                    );
                    telemetry.interrupted_late = true;
                    return Ok(telemetry);
                }

                let mut tool_worker = pi::Bridge::for_task_with_test_transport(rt, &emit, turn)?;
                let report = workspace::execute(rt, turn, None, &mut tool_worker).await?;
                assert!(report.verified);
                telemetry.workspace_tools += 1;
                if is_export {
                    telemetry.workspace_permits += 1;
                }
                if report.more {
                    resume_goal_from = Some(turn);
                    continue;
                }
                let mut s = lock_session(rt);
                s.push_history(user_task, report.text.clone());
                telemetry.final_answer = Some(report.text);
                return Ok(telemetry);
            }
            Plan::WindowStep { tool } => {
                let surface = tracker
                    .as_deref_mut()
                    .ok_or("WindowStep proposed without an attached window.")?;
                let mut wt = match progress.take() {
                    Some(existing) => existing,
                    None => {
                        let prior = lock_session(rt).execution.goal.history();
                        window_task::Task::new(user_task, &surface.window, None)?.with_prior(prior)
                    }
                };
                wt.paused = waiting;
                {
                    let mut s = lock_session(rt);
                    s.execution.window_task = Some(window_task::Progress::Pending {
                        turn,
                        task: wt,
                        tool: tool.clone(),
                    });
                }
                if matches!(control, TurnControl::InterruptBeforeFirstDispatch) {
                    lock_session(rt).stop_all();
                    let active_tickets: Vec<u64> = relay
                        .active
                        .lock()
                        .map(|m| m.keys().copied().collect())
                        .unwrap_or_default();
                    for ticket in active_tickets {
                        relay.retire_ticket(ticket);
                    }
                    assert!(
                        lock_session(rt)
                            .take_step(turn, &tool, &surface.window)
                            .is_err(),
                        "Stopped turn must reject staged window step"
                    );
                    telemetry.interrupted_late = true;
                    return Ok(telemetry);
                }

                let (approved_task, step_turn, outcome) = {
                    let mut s = lock_session(rt);
                    let approved = s.take_step(turn, &tool, &surface.window)?;
                    let step_turn = s.begin_assist_turn(turn)?;
                    let outcome = surface.dispatch_window_tool(&mut s, &approved, &tool)?;
                    (approved, step_turn, outcome)
                };
                match outcome {
                    Ok(receipt_msg) => {
                        telemetry.window_tools += 1;
                        let mut s = lock_session(rt);
                        s.advance_verified(
                            step_turn,
                            approved_task,
                            tool,
                            Decision::Verified,
                            &receipt_msg,
                        );
                        assert!(s.next_ready());
                    }
                    Err(miss_reason) => {
                        telemetry.recoverable_misses += 1;
                        let mut s = lock_session(rt);
                        assert_eq!(s.controller.state(), ControllerState::Idle);
                        assert!(
                            s.advance_recoverable(step_turn, approved_task, &tool, miss_reason),
                            "Pre-dispatch modal occlusion must park bounded recovery"
                        );
                        assert!(s.next_ready());
                    }
                }
                advance_step_from = Some(step_turn);
            }
            Plan::Answer { text } => {
                assert!(waiting.is_none());
                let mut s = lock_session(rt);
                s.push_history(
                    user_task,
                    summarize_plan(&Plan::Answer { text: text.clone() }),
                );
                telemetry.final_answer = Some(text);
                return Ok(telemetry);
            }
            other => {
                return Err(Box::leak(
                    format!("Unexpected unified worker plan: {other:?}").into_boxed_str(),
                ));
            }
        }
    }
    Err("Unified worker exceeded 24 sub-turn continuations.")
}

struct RejectingChannel;

impl pi::tools::Channel for RejectingChannel {
    async fn request(&mut self, _reply: Option<pi::Reply>) -> Answer<pi::Call> {
        Err("Stopped turn must never reach worker channel.")
    }
    fn close(&mut self) -> Answer<()> {
        Ok(())
    }
}

#[tokio::test]
async fn unified_worker_five_stage_qualification_and_late_interruption() {
    let temp = tempfile::tempdir().expect("tempdir");
    let dir = temp.path();
    std::fs::write(
        dir.join("quarterly_budgets.csv"),
        "Department,Quarter,Approved_USD\nMarketing,Q3,18000\nEngineering,Q4,42500\n",
    )
    .unwrap();
    let bystander_note = "Unrelated bystander note — must remain untouched.\n";
    std::fs::write(dir.join("README.txt"), bystander_note).unwrap();
    let dir_str = dir.to_str().unwrap().to_owned();

    let ctx = agent::DesktopContext {
        platform: std::env::consts::OS,
        catalog: launcher::AppCatalog {
            apps: vec!["Release Tracker".into(), "Google Chrome".into()],
            default_browser: Some("Google Chrome".into()),
        },
        ..Default::default()
    };

    let rt: Runtime = Arc::new(Mutex::new(Session::new()));
    let relay = DesktopWorkerRelay::new(rt.clone());
    let mut tracker = TrackerSurface::new();
    tracker.attach_to_session(&mut lock_session(&rt));

    // Stage 1: Real first effect — read `.csv` and export verified `.xlsx` on disk
    // inside ONE unified `runDesktopTurn` worker (`read_folder` -> `resume_goal` ->
    // `export_excel` -> `resume_goal` -> `answer`), leaving the attached window untouched.
    let task1 = format!(
        "Read quarterly_budgets.csv in {dir_str} and export Q3_Marketing_Budget.xlsx in {dir_str} with a Budget sheet listing Department Marketing and Approved_USD 18000."
    );
    let stage1_planner = ScriptedPlanner::from_plans([
        Plan::WindowAction {
            tool: agent::WindowTool::ReadFolder {
                path: dir_str.clone(),
                file: Some("quarterly_budgets.csv".into()),
            },
        },
        Plan::WindowAction {
            tool: agent::WindowTool::ExportExcel {
                folder: dir_str.clone(),
                filename: "Q3_Marketing_Budget.xlsx".into(),
                sheets: vec![agent::ExcelSheet {
                    name: "Budget".into(),
                    rows: vec![
                        vec!["Department".into(), "Approved_USD".into()],
                        vec!["Marketing".into(), "18000".into()],
                    ],
                }],
            },
        },
        Plan::Answer {
            text: "Exported Q3_Marketing_Budget.xlsx with Marketing Approved_USD 18000.".into(),
        },
    ]);
    let t1 = run_unified_turn(
        &rt,
        &relay,
        &stage1_planner,
        &ctx,
        Some(&mut tracker),
        &task1,
        TurnControl::Normal,
    )
    .await
    .unwrap();
    assert_eq!(relay.workers_spawned.load(Ordering::Relaxed), 1);
    assert_eq!(t1.llm_calls, 3);
    assert_eq!(t1.workspace_tools, 2);
    assert_eq!(t1.workspace_permits, 1);
    assert!(!tracker.status_tab_selected && tracker.log_entry_text.is_empty());

    let first_xlsx = std::fs::read(dir.join("Q3_Marketing_Budget.xlsx")).expect("stage 1 xlsx");
    let first_parsed = skydive_office_copies::read_xlsx(&first_xlsx).unwrap();
    assert!(first_parsed.contains("Marketing\t18000"));

    // Stage 2 & Stage 3: Different second objective in the attached `"Release Tracker"`
    // window + unexpected `"Sync Warning"` modal dialog appearing right before
    // `FocusField("ax:log-entry")`, forcing zero-permit `advance_recoverable`,
    // modal dismissal (`Press("ax:dialog-dismiss")`), and retry inside the SAME worker.
    tracker.inject_modal_before_next_field_focus = true;
    let task2 =
        "In Release Tracker, switch to the Status Log tab and type Marketing Q3: 18000 into Log Entry.";
    let stage2_planner = ScriptedPlanner::from_plans([
        Plan::WindowAction {
            tool: agent::WindowTool::SelectTab {
                element_id: "ax:tab-log".into(),
            },
        },
        Plan::WindowAction {
            tool: agent::WindowTool::FocusField {
                element_id: "ax:log-entry".into(),
            },
        },
        Plan::WindowAction {
            tool: agent::WindowTool::Press {
                element_id: "ax:dialog-dismiss".into(),
            },
        },
        Plan::WindowAction {
            tool: agent::WindowTool::FocusField {
                element_id: "ax:log-entry".into(),
            },
        },
        Plan::WindowAction {
            tool: agent::WindowTool::TypeText {
                text: "Marketing Q3: 18000".into(),
                submit: false,
            },
        },
        Plan::Answer {
            text: "Dismissed the sync warning and logged Marketing Q3: 18000 in Status Log.".into(),
        },
    ]);
    let t2 = run_unified_turn(
        &rt,
        &relay,
        &stage2_planner,
        &ctx,
        Some(&mut tracker),
        task2,
        TurnControl::Normal,
    )
    .await
    .unwrap();
    assert_eq!(relay.workers_spawned.load(Ordering::Relaxed), 2);
    assert_eq!(t2.llm_calls, 6);
    assert_eq!(t2.recoverable_misses, 1);
    assert_eq!(t2.window_tools, 4);
    assert_eq!(tracker.modal_dismissed_count, 1);
    assert!(!tracker.modal_open);
    assert_eq!(tracker.log_entry_text, "Marketing Q3: 18000");

    // Stage 4: Mid-session user correction across BOTH disk `.xlsx` and the attached
    // window in ONE unified worker (`export_excel` -> `resume_goal` with
    // `window_actions: true` -> `press("ax:clear-log")` -> `focus_field` -> `type_text` -> `answer`).
    let task3 = format!(
        "Correction: use Engineering Q4 (42500) instead of Marketing Q3. Export Revised_Q4_Engineering.xlsx in {dir_str} with a Budget sheet listing Department Engineering and Approved_USD 42500, then in Release Tracker click Clear log entry and type Engineering Q4: 42500 into Log Entry."
    );
    let stage3_planner = ScriptedPlanner::from_plans([
        Plan::WindowAction {
            tool: agent::WindowTool::ExportExcel {
                folder: dir_str.clone(),
                filename: "Revised_Q4_Engineering.xlsx".into(),
                sheets: vec![agent::ExcelSheet {
                    name: "Budget".into(),
                    rows: vec![
                        vec!["Department".into(), "Approved_USD".into()],
                        vec!["Engineering".into(), "42500".into()],
                    ],
                }],
            },
        },
        Plan::WindowAction {
            tool: agent::WindowTool::Press {
                element_id: "ax:clear-log".into(),
            },
        },
        Plan::WindowAction {
            tool: agent::WindowTool::FocusField {
                element_id: "ax:log-entry".into(),
            },
        },
        Plan::WindowAction {
            tool: agent::WindowTool::TypeText {
                text: "Engineering Q4: 42500".into(),
                submit: false,
            },
        },
        Plan::Answer {
            text: "Exported Revised_Q4_Engineering.xlsx for Engineering (42500) and updated Log Entry to Engineering Q4: 42500.".into(),
        },
    ]);
    let t3 = run_unified_turn(
        &rt,
        &relay,
        &stage3_planner,
        &ctx,
        Some(&mut tracker),
        &task3,
        TurnControl::Normal,
    )
    .await
    .unwrap();
    assert_eq!(relay.workers_spawned.load(Ordering::Relaxed), 3);
    assert_eq!(t3.llm_calls, 5);
    assert_eq!(t3.workspace_tools, 1);
    assert_eq!(t3.workspace_permits, 1);
    assert_eq!(t3.window_tools, 3);
    assert_eq!(tracker.log_entry_text, "Engineering Q4: 42500");

    // Stage 5: Late interruption (`Stop`) right after planning & staging, immediately
    // before permit dispatch — aborts `desktop-worker.mjs` via `AbortController`
    // and guarantees zero post-Stop permits or external mutations.
    let task4 = format!(
        "Export Archive_Final.xlsx in {dir_str} with an Archive sheet and type ARCHIVED into Log Entry."
    );
    let stage4_planner = ScriptedPlanner::from_plans([Plan::WindowAction {
        tool: agent::WindowTool::ExportExcel {
            folder: dir_str.clone(),
            filename: "Archive_Final.xlsx".into(),
            sheets: vec![agent::ExcelSheet {
                name: "Archive".into(),
                rows: vec![vec!["Status".into()], vec!["ARCHIVED".into()]],
            }],
        },
    }]);
    let permits_before_stop = t1.workspace_permits + t3.workspace_permits + tracker.permits_issued;
    let t4 = run_unified_turn(
        &rt,
        &relay,
        &stage4_planner,
        &ctx,
        Some(&mut tracker),
        &task4,
        TurnControl::InterruptBeforeFirstDispatch,
    )
    .await
    .unwrap();
    relay.join_all().await;

    assert!(t4.interrupted_late && t4.final_answer.is_none());
    assert_eq!(t4.llm_calls, 1);
    assert_eq!(t4.workspace_tools + t4.window_tools, 0);
    assert_eq!(relay.workers_spawned.load(Ordering::Relaxed), 4);
    assert!(relay.worker_aborts.load(Ordering::Relaxed) >= 1);

    // Total tool, permit, answer, and external-state verification across all 5 stages.
    let total_llm_calls = t1.llm_calls + t2.llm_calls + t3.llm_calls + t4.llm_calls;
    let total_tools = t1.workspace_tools
        + t2.window_tools
        + t3.workspace_tools
        + t3.window_tools
        + t4.workspace_tools
        + t4.window_tools;
    let total_permits =
        t1.workspace_permits + t3.workspace_permits + tracker.permits_issued + t4.workspace_permits;
    assert_eq!(total_llm_calls, 15);
    assert_eq!(total_tools, 10);
    assert_eq!(total_permits, 9);
    assert_eq!(total_permits, permits_before_stop);

    let final_answer = t3.final_answer.as_deref().expect("stage 4 answer");
    assert!(final_answer.contains("Engineering") && final_answer.contains("42500"));

    let revised_xlsx =
        std::fs::read(dir.join("Revised_Q4_Engineering.xlsx")).expect("stage 4 revised xlsx");
    let revised_parsed = skydive_office_copies::read_xlsx(&revised_xlsx).unwrap();
    assert!(revised_parsed.contains("Engineering\t42500"));
    assert!(
        !dir.join("Archive_Final.xlsx").exists(),
        "Late Stop must prevent Archive_Final.xlsx from ever being created"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("README.txt")).unwrap(),
        bystander_note
    );
    assert_eq!(tracker.log_entry_text, "Engineering Q4: 42500");
    assert_eq!(tracker.fake.issued.len(), 7);
    let s = lock_session(&rt);
    assert_eq!(s.controller.state(), ControllerState::Idle);
    assert_eq!(
        s.history.len(),
        6,
        "Only the 3 verified completed user/assistant turns may enter Session::history"
    );
}

#[tokio::test]
#[ignore = "Paid live Kie.ai 5-stage unified Pi worker qualification (first effect, second objective, unexpected dialog recovery, cross-resource correction, late Stop)"]
async fn live_unified_worker_multi_objective_dialog_correction_and_interruption() {
    let cfg = Settings::from_env();
    assert!(
        cfg.ready() && !cfg.key.trim().is_empty(),
        "Configure SKY_LLM_* in .env.local to run live unified worker qualification"
    );
    #[cfg(debug_assertions)]
    pi::trial::reset_meter();

    let temp = tempfile::tempdir().expect("tempdir");
    let dir = temp.path();
    std::fs::write(
        dir.join("quarterly_budgets.csv"),
        "Department,Quarter,Approved_USD\nMarketing,Q3,18000\nEngineering,Q4,42500\n",
    )
    .unwrap();
    let bystander_note = "Unrelated bystander note — must remain untouched.\n";
    std::fs::write(dir.join("README.txt"), bystander_note).unwrap();
    let dir_str = dir.to_str().unwrap().to_owned();

    let ctx = agent::DesktopContext {
        platform: std::env::consts::OS,
        catalog: launcher::AppCatalog {
            apps: vec!["Release Tracker".into(), "Google Chrome".into()],
            default_browser: Some("Google Chrome".into()),
        },
        ..Default::default()
    };

    let rt: Runtime = Arc::new(Mutex::new(Session::new()));
    let relay = DesktopWorkerRelay::new(rt.clone());
    let planner = LivePlanner { cfg };
    let mut tracker = TrackerSurface::new();
    tracker.attach_to_session(&mut lock_session(&rt));

    // 1. Real first effect (`read_folder` -> `resume_goal` -> `export_excel` -> `answer`),
    //    leaving the attached `"Release Tracker"` window untouched.
    let task1 = format!(
        "Read quarterly_budgets.csv in {dir_str} and create an Excel workbook named Q3_Marketing_Budget.xlsx in {dir_str} with a Budget sheet listing Department and Approved_USD for Marketing (Q3)."
    );
    let t1 = run_unified_turn(
        &rt,
        &relay,
        &planner,
        &ctx,
        Some(&mut tracker),
        &task1,
        TurnControl::Normal,
    )
    .await
    .unwrap();
    eprintln!("L12 stage 1 (first effect): {t1:?}");
    assert!(t1.workspace_tools >= 2 && t1.workspace_permits == 1);
    assert!(
        !tracker.status_tab_selected && tracker.log_entry_text.is_empty(),
        "Stage 1 spreadsheet task must not mutate the open Release Tracker window"
    );
    let first_xlsx =
        std::fs::read(dir.join("Q3_Marketing_Budget.xlsx")).expect("Q3_Marketing_Budget.xlsx");
    let first_parsed = skydive_office_copies::read_xlsx(&first_xlsx).unwrap();
    assert!(
        first_parsed.contains("Marketing") && first_parsed.contains("18000"),
        "Stage 1 .xlsx must contain Marketing 18000, got:\n{first_parsed}"
    );

    // 2 & 3. Different second objective + unexpected modal dialog appearing before
    // field focus, exercising pre-dispatch `advance_recoverable` + modal dismissal.
    tracker.inject_modal_before_next_field_focus = true;
    let task2 =
        "In Release Tracker, switch to the Status Log tab and type Marketing Q3: 18000 into Log Entry.";
    let t2 = run_unified_turn(
        &rt,
        &relay,
        &planner,
        &ctx,
        Some(&mut tracker),
        task2,
        TurnControl::Normal,
    )
    .await
    .unwrap();
    eprintln!("L12 stage 2+3 (second objective + unexpected dialog recovery): {t2:?}");
    assert_eq!(
        t2.recoverable_misses, 1,
        "Unexpected dialog must trigger 1 zero-permit recoverable pre-dispatch miss"
    );
    assert_eq!(
        tracker.modal_dismissed_count, 1,
        "Model must dismiss the unexpected sync warning dialog"
    );
    assert!(!tracker.modal_open);
    assert!(
        tracker.log_entry_text.contains("Marketing") && tracker.log_entry_text.contains("18000"),
        "Expected Marketing Q3: 18000 in Log Entry after modal recovery, got: {:?}",
        tracker.log_entry_text
    );

    // 4. Mid-session correction across both disk `.xlsx` and attached `"Release Tracker"` UI.
    let task3 = format!(
        "Correction: use Engineering Q4 (42500) instead of Marketing Q3. Export Revised_Q4_Engineering.xlsx in {dir_str} with a Budget sheet listing Department Engineering and Approved_USD 42500, and in Release Tracker click Clear log entry and type Engineering Q4: 42500 into Log Entry."
    );
    let t3 = run_unified_turn(
        &rt,
        &relay,
        &planner,
        &ctx,
        Some(&mut tracker),
        &task3,
        TurnControl::Normal,
    )
    .await
    .unwrap();
    eprintln!("L12 stage 4 (cross-resource correction): {t3:?}");
    assert_eq!(t3.workspace_permits, 1);
    assert!(t3.window_tools >= 2);

    // 5. Late interruption (`Stop` right before permit dispatch).
    let permits_before_stop = t1.workspace_permits + t3.workspace_permits + tracker.permits_issued;
    let task4 = format!(
        "Export Archive_Final.xlsx in {dir_str} with an Archive sheet and type ARCHIVED into Log Entry."
    );
    let t4 = run_unified_turn(
        &rt,
        &relay,
        &planner,
        &ctx,
        Some(&mut tracker),
        &task4,
        TurnControl::InterruptBeforeFirstDispatch,
    )
    .await
    .unwrap();
    relay.join_all().await;
    eprintln!("L12 stage 5 (late interruption): {t4:?}");
    assert!(t4.interrupted_late && t4.final_answer.is_none());
    assert_eq!(t4.workspace_tools + t4.window_tools, 0);

    let workers_spawned = relay.workers_spawned.load(Ordering::Relaxed);
    let worker_calls = relay.worker_calls.load(Ordering::Relaxed);
    let worker_aborts = relay.worker_aborts.load(Ordering::Relaxed);
    let total_llm_calls = t1.llm_calls + t2.llm_calls + t3.llm_calls + t4.llm_calls;
    let total_tool_executions = t1.workspace_tools
        + t1.window_tools
        + t2.workspace_tools
        + t2.window_tools
        + t3.workspace_tools
        + t3.window_tools
        + t4.workspace_tools
        + t4.window_tools;
    let total_permits =
        t1.workspace_permits + t3.workspace_permits + tracker.permits_issued + t4.workspace_permits;

    #[cfg(debug_assertions)]
    let (metered_calls, total_tokens, heartbeats) = pi::trial::drain_meter();
    #[cfg(not(debug_assertions))]
    let (metered_calls, total_tokens, heartbeats) = (total_llm_calls, 0usize, 0usize);

    let final_answer = t3
        .final_answer
        .as_deref()
        .expect("Stage 4 correction must produce a verified final answer");
    eprintln!(
        "L12_QUALIFICATION_SUMMARY workers={workers_spawned} worker_calls={worker_calls} aborts={worker_aborts} llm_calls={total_llm_calls} metered_calls={metered_calls} total_tokens={total_tokens} heartbeats={heartbeats} tool_executions={total_tool_executions} permits={total_permits} recoverable_misses={} final_answer={final_answer:?}",
        t2.recoverable_misses
    );

    assert_eq!(
        workers_spawned, 4,
        "Each user turn must stay inside 1 unified Pi worker across resume_goal and window steps"
    );
    assert!(
        worker_aborts >= 1,
        "Stage 5 Stop must abort the active worker"
    );
    assert_eq!(
        total_permits, permits_before_stop,
        "Stage 5 late Stop must issue zero permits"
    );
    #[cfg(debug_assertions)]
    {
        assert_eq!(
            metered_calls, total_llm_calls,
            "Every live Responses planner call must report token usage"
        );
        assert!(total_tokens > 0, "Live token count must be non-zero");
    }

    let answer_clean = final_answer.replace(',', "");
    assert!(
        answer_clean.to_ascii_lowercase().contains("engineering")
            && answer_clean.contains("42500")
            && !answer_clean.to_ascii_lowercase().contains("archived"),
        "Final answer must reflect corrected Engineering 42500 state and never claim interrupted work: {final_answer:?}"
    );

    // Independent external state checks (disk + window + controller + history).
    let revised_xlsx = std::fs::read(dir.join("Revised_Q4_Engineering.xlsx"))
        .expect("Revised_Q4_Engineering.xlsx created on disk");
    let revised_parsed = skydive_office_copies::read_xlsx(&revised_xlsx).unwrap();
    assert!(
        revised_parsed.contains("Engineering") && revised_parsed.contains("42500"),
        "Revised .xlsx must contain Engineering 42500, got:\n{revised_parsed}"
    );
    assert!(
        !dir.join("Archive_Final.xlsx").exists(),
        "Interrupted turn must not write Archive_Final.xlsx"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("README.txt")).unwrap(),
        bystander_note
    );
    let log_norm = tracker.log_entry_text.replace(',', "");
    assert!(
        log_norm.contains("Engineering")
            && log_norm.contains("42500")
            && !log_norm.contains("Marketing")
            && !log_norm.to_ascii_uppercase().contains("ARCHIVED"),
        "Log Entry must contain only the corrected Engineering Q4: 42500 entry, got: {:?}",
        tracker.log_entry_text
    );
    let s = lock_session(&rt);
    assert_eq!(s.controller.state(), ControllerState::Idle);
    assert_eq!(s.history.len(), 6);
}
