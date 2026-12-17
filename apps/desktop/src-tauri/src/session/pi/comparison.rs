//! Effects-disabled differential smoke. The identical scripted provider and
//! sensor run through the old Rust reference and the actual WebView Pi worker.
use super::*;
use agent::{Inspection, WindowTool};
use std::{
    future::ready,
    sync::atomic::{AtomicBool, Ordering},
};

const TASK: &str = "Check Comfortable before Show details.";
const FAILED: &str = "Pi comparison failed.";

#[derive(Clone, Copy, PartialEq)]
enum Case {
    Unmet,
    Done,
    Change,
    Drift,
    Missing,
    Repeat,
    WrongTarget,
}

fn script(case: Case) -> Vec<Plan> {
    let inspect = |id: &str| Plan::InspectControl {
        element_id: id.into(),
    };
    let stop = Plan::Answer {
        text: "No change.".into(),
    };
    let mut steps = vec![inspect("view")];
    match case {
        Case::Unmet | Case::Drift => steps.push(stop),
        Case::Repeat => steps.push(inspect("view")),
        Case::Missing => (),
        _ => {
            steps.push(inspect("details"));
            steps.push(if case == Case::Done {
                stop
            } else {
                Plan::WindowAction {
                    tool: WindowTool::Toggle {
                        element_id: if case == Case::WrongTarget {
                            "view"
                        } else {
                            "details"
                        }
                        .into(),
                    },
                }
            });
        }
    }
    steps
}

fn read(id: &str, case: Case, index: usize) -> Answer<Inspection> {
    if case == Case::Missing {
        return Err("Missing synthetic read.");
    }
    let state = match id {
        "view" => case != Case::Unmet && !(case == Case::Drift && index > 1),
        "details" => case == Case::Done,
        _ => return Err(FAILED),
    };
    let bounds = Rect {
        x: 10.,
        y: 10.,
        width: 120.,
        height: 40.,
    };
    let w = WindowInfo {
        id: 1,
        pid: 1,
        title: "Sample".into(),
        app_name: "Reports".into(),
        bounds,
        is_focused: true,
    };
    let element = native::UiElement {
        id: id.into(),
        role: "AXCheckBox".into(),
        label: id.into(),
        bounds,
        enabled: true,
        value: None,
    };
    let obs = WindowObservation {
        window: w,
        revision: 1,
        captured_at_ms: 0,
        cursor: None,
        semantic_available: true,
        elements: vec![element.clone()],
    };
    Inspection::read(&obs, id, |_, _| Ok((element, i64::from(state))))
}

#[derive(PartialEq)]
struct Trial {
    queries: Vec<String>,
    reads: Vec<String>,
    result: Answer<(Plan, Vec<String>)>,
}

async fn trial(case: Case, worker: Option<Bridge<'_>>) -> Trial {
    let mut steps = script(case).into_iter();
    let mut queries = vec![];
    let mut reads = vec![];
    let mut ask = |query: String| {
        queries.push(query);
        ready(steps.next().ok_or(FAILED))
    };
    let sensor = |id: String| {
        reads.push(id.clone());
        ready(read(&id, case, reads.len()))
    };
    let result = if let Some(worker) = worker {
        worker
            .run(TASK, true, |q, _, _| ask(q), sensor, |_| {})
            .await
            .map(|(plan, facts, _)| (plan, facts))
    } else {
        let first = ask(TASK.into()).await.expect("fixed initial inspection");
        agent::reason(first, TASK, || true, sensor, ask, |_| {}).await
    };
    Trial {
        queries,
        reads,
        result: result.map(|(p, f)| (p, f.labels())),
    }
}

pub(in crate::session) async fn once(rt: &Runtime, app: &AppHandle, id: u64) -> Answer<()> {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !smoke_requested() || STARTED.swap(true, Ordering::Relaxed) {
        return Ok(());
    }
    let (mut old, mut pi) = (Duration::ZERO, Duration::ZERO);
    let mut cold = Duration::ZERO;
    for case in [
        Case::Unmet,
        Case::Done,
        Case::Change,
        Case::Drift,
        Case::Missing,
        Case::Repeat,
        Case::WrongTarget,
    ] {
        let start = Instant::now();
        let baseline = trial(case, None).await;
        old += start.elapsed();
        let start = Instant::now();
        let observed = trial(case, Some(Bridge::new(rt, app, id))).await;
        let elapsed = start.elapsed();
        if case == Case::Unmet {
            cold = elapsed;
        }
        pi += elapsed;
        if observed != baseline
            || observed.result.is_ok() != matches!(case, Case::Unmet | Case::Done | Case::Change)
        {
            return Err(FAILED);
        }
    }
    // Re-run the identical first case after the WebView has warmed up.
    // This uses the local script even in the opt-in live benchmark.
    let start = Instant::now();
    let warm = trial(Case::Unmet, Some(Bridge::new(rt, app, id))).await;
    let warm_time = start.elapsed();
    if warm != trial(Case::Unmet, None).await {
        return Err(FAILED);
    }
    println!(
        "pi_first_us={} repeat_us={}",
        cold.as_micros(),
        warm_time.as_micros()
    );
    resume_trial(rt, app, id).await?;
    scoped_trial(rt, app, id).await?;
    super::trial::run(rt, app, id).await?;
    println!("pi_resume=verified");
    println!(
        "pi_comparison=7/7 rust_us={} worker_us={}",
        old.as_micros(),
        pi.as_micros()
    );
    Ok(())
}

// Keep the real worker waiting while a separate native session consumes a
// synthetic controller receipt. No app launch, input or OS observation.
async fn resume_trial(rt: &Runtime, app: &AppHandle, id: u64) -> Answer<()> {
    let goal = "Make the sample wider and then show the result.";
    let proposal = Plan::WindowStep {
        tool: WindowTool::Wider { app: None },
    };
    let (plan, _, waiting) = Bridge::new(rt, app, id)
        .with_steps(true)
        .run(
            goal,
            false,
            |_, _, _| ready(Ok(proposal.clone())),
            no_read,
            |_| {},
        )
        .await?;
    if plan != proposal || waiting.is_none() {
        return Err(FAILED);
    }
    let w = WindowInfo {
        id: 1,
        pid: 1,
        title: "Sample".into(),
        app_name: "Reports".into(),
        bounds: Rect {
            x: 0.,
            y: 0.,
            width: 800.,
            height: 500.,
        },
        is_focused: true,
    };
    let mut task = window_task::Task::new(goal, &w, None)?;
    task.paused = waiting;
    let (mut verified, receipt) = task.simulated_receipt();
    let continuation = verified.paused.take().ok_or(FAILED)?;
    let answer = Plan::Answer {
        text: "Sample result".into(),
    };
    let (result, _, wait) = Bridge::new(rt, app, id)
        .with_steps(true)
        .resume(continuation, receipt)
        .run(
            &verified.prompt(),
            false,
            |query, _, _| {
                ready(
                    if query.contains(goal) && query.contains("Verified width") {
                        Ok(answer.clone())
                    } else {
                        Err(FAILED)
                    },
                )
            },
            no_read,
            |_| {},
        )
        .await?;
    if result != answer || wait.is_some() {
        return Err(FAILED);
    }
    Ok(())
}

// Use the production desktop worker and native bridge across an approval.
// Synthetic tools here have no actuator, app catalog or provider.
async fn scoped_trial(rt: &Runtime, app: &AppHandle, id: u64) -> Answer<()> {
    use agent::{
        functions::Function,
        toolbox::{Choice, Snapshot, Verb, View as ModelView},
    };
    use serde_json::json;
    struct Sample(bool);
    impl tools::Device for Sample {
        fn current(&self) -> bool {
            true
        }
        fn snapshot(&self) -> Snapshot {
            if self.0 {
                Snapshot::verified(json!({"observed":true}))
            } else {
                Snapshot::working(json!({"available":true}), vec![Verb::Observe])
            }
        }
        async fn perform(&mut self, v: Verb) -> Answer<()> {
            if self.0 || v != Verb::Observe {
                return Err(FAILED);
            }
            self.0 = true;
            Ok(())
        }
    }
    struct Script;
    impl tools::Planner for Script {
        async fn decide(&self, view: ModelView<'_>) -> Answer<Function<Choice>> {
            view.synthetic(
                if view.receipts.is_empty() {
                    "observe"
                } else {
                    "answer"
                },
                view.receipts.len(),
            )
        }
    }
    let mut first = Bridge::new(rt, app, id);
    first.desktop = true;
    let proposal = Plan::WindowAction {
        tool: WindowTool::RequestSearchScope {
            host: "example.org".into(),
            query: "sample".into(),
        },
    };
    let (_, _, paused) = first
        .run(
            "Check sample",
            false,
            |_, _, _| ready(Ok(proposal.clone())),
            no_read,
            |_| {},
        )
        .await?;
    let ticket = paused.as_ref().ok_or(FAILED)?.ticket;
    lock_session(rt).execution.agent = paused;
    let mut bridge = Bridge::for_task(rt, app, id)?;
    if bridge.ticket != ticket {
        return Err(FAILED);
    }
    let mut sample = Sample(false);
    let report = tools::drive("Check sample", json!({}), &mut sample, &mut bridge, &Script).await?;
    if !sample.0 || !report.verified || !report.more {
        return Err(FAILED);
    }
    let pending = {
        let mut s = lock_session(rt);
        let cfg = s.settings.clone();
        s.execution.goal.resume(id, "Check sample", &cfg)?
    };
    let parent = Bridge::new(rt, app, id).restart(pending);
    if parent.ticket != ticket {
        return Err(FAILED);
    }
    let result = parent
        .run(
            "Check sample",
            false,
            |query, menu, _| {
                ready(
                    if query.contains("verified_tool_results")
                        && !menu.contains(&Plan::OpenApp {
                            app: "Other".into(),
                        })
                    {
                        Ok(Plan::Answer {
                            text: "Sample result".into(),
                        })
                    } else {
                        Err(FAILED)
                    },
                )
            },
            no_read,
            |_| {},
        )
        .await;
    lock_session(rt).execution.goal = Default::default();
    if !matches!(result, Ok((Plan::Answer { .. }, _, None))) {
        return Err(FAILED);
    }
    println!("pi_scope=verified");
    Ok(())
}
