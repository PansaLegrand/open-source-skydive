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
                tool: agent::WindowTool::SearchSite { host, query },
            }) => {
                expects_search
                    && Goal::new(&host, &query)
                        .and_then(|g| g.check_request(task))
                        .is_ok()
                    && if task == TASK {
                        host == "www.youtube.com" && query == "sport"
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

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    Stale,
    Missing,
    Stop,
    WrongTab,
    WrongResult,
    Takeover,
}

struct Fake {
    rt: Runtime,
    fault: Fault,
    observed: Observation,
    log: Vec<Phase>,
}
impl Driver for Fake {
    fn observe(&mut self, _: &Goal) -> Answer<Observation> {
        let mut o = self.observed.clone();
        if self.fault == Fault::Stale && o.state == Phase::Focus {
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
        self.log.push(op.phase());
        self.observed = Observation {
            tab: 7,
            field: 8,
            document: match op.phase() {
                Phase::Blank => 1,
                Phase::Results => 3,
                _ => 2,
            },
            state: op.phase(),
        };
        if self.fault == Fault::Stop && op.phase() == Phase::Fill {
            lock_session(&self.rt).stop_all();
            assert!(!current());
        }
        Ok(())
    }
    fn readback(&mut self, op: &Operation, _: &dyn Fn() -> bool) -> Answer<Observation> {
        if op.phase() == Phase::Results && self.fault == Fault::Missing {
            return Err(UNKNOWN);
        }
        if op.phase() == Phase::Focus && self.fault == Fault::WrongTab {
            self.observed.tab += 1;
        }
        if op.phase() == Phase::Results && self.fault == Fault::WrongResult {
            self.observed.document = 2;
        }
        Ok(self.observed.clone())
    }
}

#[test]
fn only_the_original_review_can_start_and_only_once() {
    for mode in 0..7 {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        assert!(stage(&mut s, id, TASK, "www.example.com", "sport").is_err());
        assert!(stage(&mut s, id, TASK, "www.youtube.com", "another query").is_err());
        stage(&mut s, id, TASK, "www.youtube.com", "sport").unwrap();
        assert!(s.reviews.pending_action.is_none() && s.reviews.pending_tool.is_none());
        match mode {
            0 => s.stop_all(),
            1 => s.reviews.search.as_mut().unwrap().expires = Instant::now(),
            2 => s.settings = Arc::new(Settings::default()),
            3 => assert!(take(&mut s, id, None).is_err()),
            4 => assert!(take(&mut s, id, Some("edit")).is_err()),
            5 => {
                s.begin_turn().unwrap();
            }
            _ => assert_eq!(take(&mut s, id, Some(TASK)).unwrap().query(), "sport"),
        }
        assert!(take(&mut s, id, Some(TASK)).is_err());
    }
}

#[test]
fn one_permit_per_change_rejects_stale_late_and_unverified_results() {
    use Fault::*;
    for fault in [None, Stale, Missing, Stop, WrongTab, WrongResult, Takeover] {
        let rt = build_runtime();
        let id = lock_session(&rt).begin_turn().unwrap();
        lock_session(&rt).execution.issuing = true;
        let mut driver = Fake {
            rt: rt.clone(),
            fault,
            observed: Observation::start(),
            log: vec![],
        };
        let goal = Goal::new("www.example.org", "test & demo").unwrap();
        let checks = std::cell::Cell::new(0);
        let result = run(&rt, id, &goal, &mut driver, || {
            checks.set(checks.get() + 1);
            fault != Takeover || checks.get() < 10
        });
        assert_eq!(result.is_ok(), fault == None);
        let mut s = lock_session(&rt);
        s.execution.issuing = false;
        let steps = [
            Phase::Blank,
            Phase::Home,
            Phase::Focus,
            Phase::Fill,
            Phase::Results,
        ];
        match fault {
            None | Missing | WrongResult => assert_eq!(driver.log, steps),
            Stop => assert_eq!(driver.log, steps[..4]),
            WrongTab | Stale => assert_eq!(driver.log, steps[..3]),
            Takeover => assert!(driver.log.len() < 4),
        }
        if fault == Missing {
            assert!(matches!(
                s.controller.state(),
                ControllerState::PendingReconciliation { .. }
            ));
            assert!(s.begin_turn().is_err());
        }
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "Uses a separate visible Chrome window, Input Monitoring and a public synthetic search"]
async fn visible_search() {
    let rt = build_runtime();
    let id = lock_session(&rt).begin_turn().unwrap();
    stage(&mut lock_session(&rt), id, TASK, "www.youtube.com", "sport").unwrap();
    let goal = take(&mut lock_session(&rt), id, Some(TASK)).unwrap();
    let priority = native::focus::Priority::capture().unwrap();
    lock_session(&rt).execution.issuing = true;
    let _guard = IssuingGuard { rt: rt.clone() };
    let mut driver = native::browser::search::Chrome::default();
    let started = Instant::now();
    let result = run(&rt, id, &goal, &mut driver, || priority.uninterrupted());
    eprintln!(
        "Public search {result:?} in {}ms",
        started.elapsed().as_millis()
    );
    assert!(result.is_ok());
    assert_eq!(lock_session(&rt).controller.state(), ControllerState::Idle);
}
