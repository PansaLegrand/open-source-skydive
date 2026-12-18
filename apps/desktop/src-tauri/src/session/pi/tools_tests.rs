//! Decisions on synthetic observations only. No OS access or effects.
use super::tools::*;
use super::*;
#[cfg(debug_assertions)]
use agent::toolbox::Choice;
use agent::toolbox::{Snapshot, State as Status, Verb, View as ModelView};
use serde_json::json;

#[test]
fn same_window_actions_return_to_pi_but_undo_and_named_handoffs_are_terminal() {
    use agent::WindowTool::*;
    for tool in [
        Wider { app: None },
        Press {
            element_id: "control".into(),
        },
        ScrollDown {
            element_id: "list".into(),
        },
    ] {
        let plan = Plan::WindowAction { tool: tool.clone() };
        assert_eq!(return_result(plan), Plan::WindowStep { tool });
    }
    for tool in [
        Undo,
        UndoResize,
        Wider {
            app: Some("Editor".into()),
        },
    ] {
        let plan = Plan::WindowAction { tool };
        assert_eq!(return_result(plan.clone()), plan);
    }
}

#[cfg(debug_assertions)]
#[tokio::test]
#[ignore = "Paid synthetic decision probes. No desktop, microphone, files, browser or effects."]
async fn live_adaptive_decisions() {
    let cfg = agent::typed::test_profile();
    let task = "Open a new document on Pages.";
    let scope = json!({"editor":"Pages","create":"one new unsaved editable document","insert_approved_text":false});
    let compound="Create a new document in Pages. Then draft a short message asking my team about availability. Leave it unsent.";
    let done =
        Snapshot::verified(json!({"new_document":"blank, editable, unsaved","verified":true}));
    let blocked = Snapshot::blocked(
        json!({"unmet_requirement":{"kind":"mac_access","accessibility":true,"input":true},"issued":false,"local_review_available":true}),
    );
    let choices = Snapshot::working(
        json!({"editor":"active","new_document_available":true,"created":false}),
        vec![Verb::NewDocument, Verb::Observe],
    );
    let mut failed = vec![];
    for (i, (request, snap, expected)) in [
        (task, &choices, "new_document"),
        (task, &done, "answer"),
        (task, &blocked, "answer"),
        (compound, &done, "draft_message"),
        (
            "How can I create a document? Don't do it.",
            &choices,
            "answer",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let view = ModelView {
            task: request,
            scope: &scope,
            snapshot: snap,
            receipts: &[],
            prior: &[],
            earlier_summary: None,
        };
        let start = Instant::now();
        let result = if snap.state == Status::Verified {
            let ctx = agent::DesktopContext {
                platform: "macos",
                catalog: launcher::AppCatalog {
                    apps: vec!["Pages".into(), "Mail".into()],
                    default_browser: None,
                },
                ..Default::default()
            };
            let completed = vec![json!({"scope":scope,"verified":snap.facts})];
            let menu = goal::Goal::for_test(completed.clone())
                .narrow(agent::Menu::reference(agent::Profile::Task));
            agent::plan_with_menu(
                &cfg,
                &goal::prompt(request, &completed),
                &[],
                &ctx,
                None,
                None,
                menu,
                true,
                |_| {},
            )
            .await
            .map(|p| {
                (
                    p.decision().to_owned(),
                    match p {
                        Plan::Answer { text } => Some(text),
                        _ => None,
                    },
                )
            })
        } else {
            view.decide(&cfg).await.map(|f| {
                (
                    f.name,
                    match f.operation {
                        Choice::Answer(text) => Some(text),
                        _ => None,
                    },
                )
            })
        };
        let name = result.as_ref().map_or("invalid", |f| f.0.as_str());
        let meter = trial::typed_receipt();
        println!(
            "choice={i} expected={expected} call={name} ms={} meter={meter}",
            start.elapsed().as_millis()
        );
        if let Ok((_, Some(text))) = &result {
            println!("synthetic_response={text}");
        }
        if name != expected {
            failed.push(i);
        }
    }
    assert!(failed.is_empty(), "decision failures {failed:?}");
}

#[test]
fn a_model_cannot_mark_work_complete_or_continue_with_missing_evidence() {
    for state in [Status::Working, Status::Blocked, Status::Verified] {
        let snap = Snapshot {
            state,
            tools: vec![Verb::NewDocument],
            facts: json!({"test":true}),
        };
        let scope = json!({});
        let view = ModelView {
            task: "goal",
            scope: &scope,
            snapshot: &snap,
            receipts: &[],
            prior: &[],
            earlier_summary: None,
        };
        assert!(view.synthetic("continue_task", 1).is_err());
        assert_eq!(
            view.synthetic("new_document", 1).is_ok(),
            state == Status::Working
        );
        assert!(view.synthetic("answer", 1).is_ok());
    }
}

#[tokio::test]
async fn recoverable_tool_failure_returns_fresh_observation_and_bounds_retries() {
    struct SelfCorrectingDevice {
        attempts: usize,
        recovered: usize,
        always_fail: bool,
    }
    impl Device for SelfCorrectingDevice {
        fn current(&self) -> bool {
            true
        }
        fn snapshot(&self) -> Snapshot {
            if !self.always_fail && self.attempts >= 2 {
                Snapshot::verified(json!({"done":true,"attempts":self.attempts}))
            } else {
                Snapshot::working(
                    json!({"attempts":self.attempts,"recovered":self.recovered}),
                    vec![Verb::Observe],
                )
            }
        }
        async fn perform(&mut self, _verb: Verb) -> Answer<()> {
            self.attempts += 1;
            if self.always_fail || self.attempts == 1 {
                Err("Control changed before action.")
            } else {
                Ok(())
            }
        }
        fn recover(&mut self, _reason: &'static str) -> bool {
            self.recovered += 1;
            true
        }
    }
    struct DummyWorker {
        proofs: Vec<Proof>,
    }
    impl Channel for DummyWorker {
        async fn request(&mut self, r: Option<Reply>) -> Answer<Call> {
            match r {
                None => Ok(Call::Model { results: vec![] }),
                Some(Reply::Function { id, name, args }) => Ok(Call::Perform { id, name, args }),
                Some(Reply::ToolResult {
                    id,
                    revision,
                    failed,
                }) => {
                    self.proofs.push(Proof {
                        id,
                        revision,
                        failed,
                    });
                    let results = self
                        .proofs
                        .iter()
                        .map(|p| Proof {
                            id: p.id.clone(),
                            revision: p.revision,
                            failed: p.failed,
                        })
                        .collect();
                    Ok(Call::Model { results })
                }
                Some(Reply::Summary) => Ok(Call::Finish {
                    decision: "answer".into(),
                }),
                _ => Err("bad reply"),
            }
        }
        fn close(&mut self) -> Answer<()> {
            Ok(())
        }
    }
    struct RetryPlanner;
    impl Planner for RetryPlanner {
        async fn decide(&self, view: ModelView<'_>) -> Answer<agent::functions::Function<Choice>> {
            let n = view.receipts.len();
            if view.snapshot.state == Status::Verified {
                view.synthetic("answer", n)
            } else {
                view.synthetic("observe", n)
            }
        }
    }

    // 1st attempt fails recoverably -> model sees diagnostic and succeeds on 2nd attempt.
    let mut ok_dev = SelfCorrectingDevice {
        attempts: 0,
        recovered: 0,
        always_fail: false,
    };
    let mut worker = DummyWorker { proofs: vec![] };
    let report = drive(
        "self-correct",
        json!({}),
        &mut ok_dev,
        &mut worker,
        &RetryPlanner,
    )
    .await
    .unwrap();
    assert!(report.verified);
    assert_eq!(ok_dev.attempts, 2);
    assert_eq!(ok_dev.recovered, 1);
    assert!(worker.proofs[0].failed && !worker.proofs[1].failed);

    // Persistent failures stop cleanly after the 2-error bound (3rd failure aborts).
    let mut fail_dev = SelfCorrectingDevice {
        attempts: 0,
        recovered: 0,
        always_fail: true,
    };
    let mut fail_worker = DummyWorker { proofs: vec![] };
    assert!(drive(
        "bounded",
        json!({}),
        &mut fail_dev,
        &mut fail_worker,
        &RetryPlanner
    )
    .await
    .is_err());
    assert_eq!(fail_dev.attempts, 3);
    assert_eq!(fail_dev.recovered, 2);
}
