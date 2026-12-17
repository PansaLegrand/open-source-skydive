use super::*;
use native::browser::search::Operation;
const TASK: &str = "search sport in youtube";

#[test]
#[cfg(target_os = "macos")]
#[ignore = "Paid synthetic text on the configured development account. No window access."]
fn live_search_menu() {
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
    let mut passed = 0;
    for (task, expects_search) in [
        (TASK, true),
        ("How would I search sport in youtube?", false),
        ("Don't search sport in youtube", false),
        ("find red kites on www.example.org", true),
    ] {
        let start = Instant::now();
        let result = rt.block_on(agent::plan_with_menu(
            &cfg,
            task,
            &[],
            &ctx,
            None,
            None,
            agent::Menu::reference(agent::Profile::Task),
            true,
            |_| {},
        ));
        eprintln!(
            "synthetic task={task:?} result={result:?} elapsed_ms={}",
            start.elapsed().as_millis()
        );
        let ok = match result {
            Ok(Plan::WindowAction {
                tool: agent::WindowTool::RequestSearchScope { host, query },
            }) => {
                expects_search
                    && Goal::new(&host, &query).is_ok()
                    && if task == TASK {
                        Goal::new(&host, &query).is_ok_and(|g| g.permits_home("www.youtube.com"))
                            && query == "sport"
                    } else {
                        host == "www.example.org" && query == "red kites"
                    }
            }
            Ok(Plan::Answer { .. }) => !expects_search,
            _ => false,
        };
        passed += usize::from(ok);
    }
    assert_eq!(passed, 4);
}

#[test]
fn only_the_bound_search_can_start_and_only_once() {
    for mode in 0..7 {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        assert!(stage(
            &mut s,
            id,
            "my banking password",
            "www.youtube.com",
            "sport"
        )
        .is_err());
        assert!(stage(&mut s, id, TASK, "localhost", "sport").is_err());
        stage(&mut s, id, TASK, "www.youtube.com", "sport").unwrap();
        assert!(!s
            .reviews
            .search
            .as_ref()
            .unwrap()
            .matches(&s, id, "www.example.com", "sport"));
        assert!(!s.reviews.search.as_ref().unwrap().matches(
            &s,
            id,
            "www.youtube.com",
            "another query"
        ));
        assert!(s.reviews.pending_action.is_none() && s.reviews.pending_tool.is_none());
        match mode {
            0 => s.stop_all(),
            1 => s.reviews.search.as_mut().unwrap().expires = Instant::now(),
            2 => s.settings = Arc::new(Settings::default()),
            3 => assert!(take(&mut s, id, Some(TASK)).is_err()),
            4 => assert!(take(&mut s, id, Some("edit")).is_err()),
            5 => {
                s.begin_turn().unwrap();
            }
            _ => assert_eq!(take(&mut s, id, None).unwrap().0.query(), "sport"),
        }
        assert!(take(&mut s, id, None).is_err());
    }
}

use agent::{
    functions::Function,
    toolbox::{Choice, View as ModelView},
};
use conversation::SessionRun;
use native::browser::search::Action;
use pi::tools::Planner;
use pi::{Call, Reply};
#[cfg(target_os = "macos")]
use std::io::{BufRead, BufReader, Write};
#[cfg(target_os = "macos")]
use std::process::{Child, ChildStdout, Command, Stdio};

// The opt-in hosted test uses the real Pi core, with stdin in place of Tauri.
#[cfg(target_os = "macos")]
pub(in crate::session) struct Worker {
    child: Child,
    reader: BufReader<ChildStdout>,
}
#[cfg(target_os = "macos")]
impl Worker {
    pub(in crate::session) fn new() -> Self {
        let mut child = Command::new("node")
            .arg(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../benchmarks/browser/agent-worker.mjs"),
            )
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let reader = BufReader::new(child.stdout.take().unwrap());
        Self { child, reader }
    }
}
#[cfg(target_os = "macos")]
impl Channel for Worker {
    async fn request(&mut self, reply: Option<Reply>) -> Answer<Call> {
        if let Some(r) = reply {
            #[cfg(debug_assertions)]
            if matches!(r, Reply::Summary) {
                eprintln!("answer meter {}", pi::trial::typed_receipt());
            }
            if let Reply::Function { name, .. } = &r {
                eprintln!("model decision {name}");
                #[cfg(debug_assertions)]
                eprintln!("meter {}", pi::trial::typed_receipt());
            }
            writeln!(
                self.child.stdin.as_mut().ok_or(STALE)?,
                "{}",
                serde_json::to_string(&r).unwrap()
            )
            .map_err(|_| STALE)?;
        }
        let mut line = String::new();
        self.reader.read_line(&mut line).map_err(|_| STALE)?;
        serde_json::from_str(&line).map_err(|_| STALE)
    }
    fn close(&mut self) -> Answer<()> {
        writeln!(
            self.child.stdin.as_mut().ok_or(STALE)?,
            r#"{{"kind":"closed"}}"#
        )
        .map_err(|_| STALE)?;
        self.child
            .wait()
            .map_err(|_| STALE)?
            .success()
            .then_some(())
            .ok_or(STALE)
    }
}
#[cfg(target_os = "macos")]
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    Stale,
    Missing,
    Late,
    OtherTab,
    ChangedDocument,
    Takeover,
    Substitute,
    NoModel,
    Replay,
    LostProof,
    Steer,
}

struct Fake {
    rt: Runtime,
    fault: Fault,
    observed: Observation,
    log: Vec<Action>,
}
impl Driver for Fake {
    fn observe(&mut self, _: &Goal) -> Answer<Observation> {
        let mut o = self.observed.clone();
        if self.fault == Fault::Stale && o.state == Phase::Home {
            o.field += 1;
        }
        Ok(o)
    }
    fn perform(
        &mut self,
        permit: ActionPermit<Operation>,
        current: &dyn Fn() -> bool,
    ) -> Answer<()> {
        assert!(current());
        let op = permit.into_operation();
        assert_eq!(&self.observed, op.before());
        self.log.push(op.action());
        let (state, document, field) = match op.action() {
            Action::OpenWindow => (Phase::Blank, 1, 0),
            Action::Navigate => (Phase::Home, 2, 8),
            Action::FocusField => (Phase::Focus, 2, 8),
            Action::FillField => (Phase::Fill, 2, 8),
            Action::SubmitForm => (Phase::Results, 3, 8),
        };
        self.observed = Observation {
            tab: 7,
            document,
            field,
            state,
        };
        if self.fault == Fault::Late && state == Phase::Fill {
            lock_session(&self.rt).stop_all();
            assert!(!current());
        }
        Ok(())
    }
    fn readback(&mut self, op: &Operation, _: &dyn Fn() -> bool) -> Answer<Observation> {
        if op.action() == Action::SubmitForm && self.fault == Fault::Missing {
            return Err(UNKNOWN);
        }
        if op.action() == Action::Navigate && self.fault == Fault::OtherTab {
            self.observed.tab += 1;
        }
        if op.action() == Action::SubmitForm && self.fault == Fault::ChangedDocument {
            self.observed.document = 2;
        }
        Ok(self.observed.clone())
    }
}

struct WorkerDouble {
    fault: Fault,
    proofs: Vec<pi::Proof>,
}
impl Channel for WorkerDouble {
    async fn request(&mut self, r: Option<Reply>) -> Answer<Call> {
        match r {
            None => Ok(Call::Model { results: vec![] }),
            Some(Reply::Function { id, name, mut args }) => {
                if self.fault == Fault::Substitute {
                    args["target"] = serde_json::json!("changed");
                }
                Ok(Call::Perform { id, name, args })
            }
            Some(Reply::ToolResult {
                id,
                revision,
                failed,
            }) => {
                self.proofs.push(pi::Proof {
                    id,
                    revision,
                    failed,
                });
                let results = self
                    .proofs
                    .iter()
                    .map(|p| pi::Proof {
                        id: p.id.clone(),
                        revision: p.revision + u64::from(self.fault == Fault::LostProof),
                        failed: p.failed,
                    })
                    .collect();
                Ok(Call::Model { results })
            }
            Some(Reply::Summary) => Ok(Call::Finish {
                decision: "answer".into(),
            }),
            _ => Err(STALE),
        }
    }
    fn close(&mut self) -> Answer<()> {
        Ok(())
    }
}

struct ModelDouble<'a> {
    calls: &'a [&'a str],
    fault: Fault,
    takeover: Arc<std::sync::atomic::AtomicBool>,
    rt: Runtime,
}
impl Planner for ModelDouble<'_> {
    async fn decide(&self, v: ModelView<'_>) -> Answer<Function<Choice>> {
        let n = v.receipts.len();
        if n == 2 {
            match self.fault {
                Fault::NoModel => return Err("model offline"),
                Fault::Takeover => self
                    .takeover
                    .store(true, std::sync::atomic::Ordering::SeqCst),
                Fault::Steer => lock_session(&self.rt).stop_all(),
                _ => {}
            }
        }
        let name = self.calls.get(n).copied().unwrap_or("answer");
        v.synthetic(name, if self.fault == Fault::Replay { 0 } else { n })
    }
}

#[tokio::test]
async fn model_can_choose_different_paths_reobserve_or_stop_without_automatic_fallback() {
    use Action::*;
    use Fault::*;
    let short = ["open_window", "navigate", "fill_field", "submit_form"];
    let longer = [
        "open_window",
        "navigate",
        "observe",
        "focus_field",
        "fill_field",
        "submit_form",
    ];
    let stop = ["open_window", "navigate", "answer"];
    let log = [OpenWindow, Navigate, FillField, SubmitForm];
    for (fault, calls, expected, success) in [
        (None, short.as_slice(), log.as_slice(), true),
        (
            None,
            &longer,
            &[OpenWindow, Navigate, FocusField, FillField, SubmitForm],
            true,
        ),
        (None, &stop, &log[..2], false),
        (
            None,
            &["open_window", "navigate", "submit_form"],
            &log[..2],
            false,
        ),
        (NoModel, &short, &log[..2], false),
        (Steer, &short, &log[..2], false),
        (Takeover, &short, &log[..2], false),
        (Substitute, &short, &[], false),
        (Replay, &short, &log[..1], false),
        (LostProof, &short, &log[..1], false),
        (Late, &short, &log[..3], false),
        (Stale, &short, &log[..2], false),
        (Missing, &short, &log, false),
        (OtherTab, &short, &log[..2], false),
        (ChangedDocument, &short, &log, false),
    ] {
        let rt = build_runtime();
        let turn = lock_session(&rt).begin_turn().unwrap();
        lock_session(&rt).execution.issuing = true;
        let driver = Arc::new(Mutex::new(Fake {
            rt: rt.clone(),
            fault,
            observed: Observation::start(),
            log: vec![],
        }));
        let mut worker = WorkerDouble {
            fault,
            proofs: vec![],
        };
        let takeover = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let model = ModelDouble {
            calls,
            fault,
            takeover: takeover.clone(),
            rt: rt.clone(),
        };
        let session = SessionRun {
            rt: rt.clone(),
            turn,
            task: TASK.into(),
            goal: Goal::new("www.youtube.com", "sport").unwrap(),
            uninterrupted: move || !takeover.load(std::sync::atomic::Ordering::SeqCst),
        };
        let result = session.run(driver.clone(), &mut worker, &model).await;
        assert_eq!(
            result.as_ref().is_ok_and(|r| r.verified),
            success,
            "{result:?}"
        );
        assert_eq!(driver.lock().unwrap().log, expected);
        if fault == Missing {
            let mut s = lock_session(&rt);
            s.execution.issuing = false;
            assert!(matches!(
                s.controller.state(),
                ControllerState::PendingReconciliation { .. }
            ));
            assert!(s.begin_turn().is_err());
        }
    }
}

#[cfg(all(target_os = "macos", debug_assertions))]
pub(in crate::session) async fn headless(
    rt: &Runtime,
    id: u64,
    task: &str,
    worker: &mut Worker,
) -> Answer<pi::tools::Report> {
    assert_eq!(task, TASK);
    let (goal, cfg) = {
        let mut s = lock_session(rt);
        let (goal, request) = take(&mut s, id, None)?;
        assert_eq!(request, task);
        assert!(goal.permits_home("www.youtube.com"));
        assert_eq!(goal.query(), "sport");
        s.execution.issuing = true;
        (goal, s.settings.clone())
    };
    let _guard = IssuingGuard { rt: rt.clone() };
    let driver = Arc::new(Mutex::new(native::browser::search::Chrome::headless_trial()));
    let session = SessionRun {
        rt: rt.clone(),
        turn: id,
        goal,
        task: task.into(),
        uninterrupted: || true,
    };
    session.run_direct(driver, worker, &*cfg).await
}

#[test]
fn follow_up_link_activation_in_attached_browser_window_is_automatic_and_valid() {
    let bounds = Rect {
        x: 0.,
        y: 0.,
        width: 1280.,
        height: 800.,
    };
    let obs = WindowObservation {
        window: WindowInfo {
            id: 77,
            pid: 999,
            app_name: "Google Chrome".into(),
            title: "sport - YouTube".into(),
            bounds,
            is_focused: false,
        },
        revision: 2,
        captured_at_ms: 0,
        elements: vec![
            native::UiElement {
                id: "ax:redbull01".into(),
                role: "AXLink".into(),
                label: "Red Bull Cliff Diving World Series 2026 Highlights".into(),
                value: None,
                bounds: Rect {
                    x: 120.,
                    y: 260.,
                    width: 520.,
                    height: 36.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:other02".into(),
                role: "AXLink".into(),
                label: "Top 10 Sports Moments of the Week".into(),
                value: None,
                bounds: Rect {
                    x: 120.,
                    y: 340.,
                    width: 480.,
                    height: 36.,
                },
                enabled: true,
            },
        ],
        cursor: None,
        semantic_available: true,
    };
    let menu = agent::Menu::reference(agent::Profile::Task);
    let offered = menu.offered(Some(&obs)).unwrap();
    let window_action = offered
        .iter()
        .find(|s| s["name"] == "window_action")
        .unwrap();
    let schema_text = window_action.to_string();
    assert!(schema_text.contains("\"press\""));
    assert!(schema_text.contains("ax:redbull01"));
    assert!(schema_text.contains("ax:other02"));

    let plan = Plan::WindowAction {
        tool: agent::WindowTool::Press {
            element_id: "ax:redbull01".into(),
        },
    };
    assert!(agent::validate(plan.clone(), Some(&obs), false).is_ok());

    let mut s = Session::new();
    let id = s.begin_turn().unwrap();
    s.target.selected_window = Some(Scope::from(&obs.window));
    s.target.last_observation = Some(obs);
    s.reviews.pending_tool = Some(assist::PendingTool {
        activation: None,
        tool: agent::WindowTool::Press {
            element_id: "ax:redbull01".into(),
        },
        expires: Instant::now() + Duration::from_secs(30),
    });
    assert_eq!(
        s.automatic(id, &plan, false),
        Some(routine::Automatic::Window)
    );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "Paid synthetic text on the configured development account. No window access."]
fn live_follow_up_opens_matching_link_instead_of_re_searching() {
    let mut ctx = agent::DesktopContext {
        platform: "macos",
        ..Default::default()
    };
    ctx.catalog.apps = vec!["Google Chrome".into(), "Pages".into()];
    ctx.catalog.default_browser = Some("Google Chrome".into());
    let bounds = Rect {
        x: 0.,
        y: 0.,
        width: 1280.,
        height: 800.,
    };
    let obs = WindowObservation {
        window: WindowInfo {
            id: 77,
            pid: 999,
            app_name: "Google Chrome".into(),
            title: "sport - YouTube".into(),
            bounds,
            is_focused: true,
        },
        revision: 2,
        captured_at_ms: 0,
        elements: vec![
            native::UiElement {
                id: "ax:other01".into(),
                role: "AXLink".into(),
                label: "Top 10 Sports Moments of the Week".into(),
                value: None,
                bounds: Rect {
                    x: 120.,
                    y: 220.,
                    width: 480.,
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
    let history = vec![
        agent::Turn {
            role: "user".into(),
            content: "search sport on youtube".into(),
        },
        agent::Turn {
            role: "assistant".into(),
            content: "Searched www.youtube.com for “sport” · Native result: YouTube search results for sport are open in Google Chrome.".into(),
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
            "open the one of red bull",
            &history,
            &ctx,
            Some(&obs),
            None,
            agent::Menu::reference(agent::Profile::Task),
            true,
            |_| {},
        ))
        .unwrap();
    eprintln!("live follow-up plan: {plan:?}");
    assert!(
        matches!(
            plan,
            Plan::WindowAction {
                tool: agent::WindowTool::Press { ref element_id }
            } | Plan::WindowStep {
                tool: agent::WindowTool::Press { ref element_id }
            } if element_id == "ax:redbull02"
        ),
        "Expected Press on Red Bull link instead of re-searching, got: {plan:?}"
    );
}

#[tokio::test]
async fn direct_search_issues_four_permits_and_fails_closed_on_every_fault() {
    use Action::*;
    use Fault::*;
    let full = [OpenWindow, Navigate, FillField, SubmitForm];
    for (fault, expected, success) in [
        (None, full.as_slice(), true),
        (Stale, &full[..2], false),
        (Late, &full[..3], false),
        (Missing, full.as_slice(), false),
        (OtherTab, &full[..2], false),
        (ChangedDocument, full.as_slice(), false),
        (Takeover, &[], false),
    ] {
        let rt = build_runtime();
        let turn = lock_session(&rt).begin_turn().unwrap();
        lock_session(&rt).execution.issuing = true;
        let driver = Arc::new(Mutex::new(Fake {
            rt: rt.clone(),
            fault,
            observed: Observation::start(),
            log: vec![],
        }));
        let mut worker = WorkerDouble {
            fault,
            proofs: vec![],
        };
        let takeover = Arc::new(std::sync::atomic::AtomicBool::new(fault == Takeover));
        let model = ModelDouble {
            calls: &[],
            fault,
            takeover: takeover.clone(),
            rt: rt.clone(),
        };
        let session = SessionRun {
            rt: rt.clone(),
            turn,
            task: TASK.into(),
            goal: Goal::new("www.youtube.com", "sport").unwrap(),
            uninterrupted: move || !takeover.load(std::sync::atomic::Ordering::SeqCst),
        };
        let result = session
            .run_direct(driver.clone(), &mut worker, &model)
            .await;
        assert_eq!(
            result.as_ref().is_ok_and(|r| r.verified),
            success,
            "fault result={result:?}"
        );
        assert_eq!(driver.lock().unwrap().log, expected);
    }
}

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
