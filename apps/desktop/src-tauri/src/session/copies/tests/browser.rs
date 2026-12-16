//! Exercise a real isolated Chrome tab with the same planner, native controller,
//! image review and Word writer. User approvals are simulated in the test.
use super::*;
use native::browser::{Page, Receipt};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Stdio};

struct Tab {
    child: Child,
    reader: BufReader<ChildStdout>,
}

impl Tab {
    fn start() -> Self {
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../benchmarks/browser/driver.mjs");
        let mut cmd = Command::new("node");
        cmd.arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .env_clear();
        for key in [
            "PATH",
            "HOME",
            "USERPROFILE",
            "TMPDIR",
            "TMP",
            "TEMP",
            "SYSTEMROOT",
            "WINDIR",
            "PROGRAMFILES",
            "PROGRAMFILES(X86)",
            "LOCALAPPDATA",
            "LANG",
            "LC_ALL",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        let mut child = cmd.spawn().unwrap();
        let reader = BufReader::new(child.stdout.take().unwrap());
        Self { child, reader }
    }
    fn call(&mut self, msg: Value) -> Value {
        writeln!(self.child.stdin.as_mut().unwrap(), "{msg}").unwrap();
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).expect("Missing Chrome receipt")
    }
    fn page(&mut self, kind: &str) -> Page {
        serde_json::from_value(self.call(json!({"kind":kind}))).unwrap()
    }
}
impl Drop for Tab {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = self.child.wait();
    }
}

fn trial(paid: bool) {
    let rt = build_runtime();
    let mut tab = Tab::start();
    let clock = Some(time::Date::from_calendar_date(2026, time::Month::December, 16).unwrap());
    let cfg = if paid {
        Settings::from_env()
    } else {
        Settings::default()
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let request = "Find yesterday’s sales report, summarize it, and prepare a Word document.";
    let mut page = tab.page("observe");
    let mut clicks = 0;
    let mut verified = false;
    for attempt in 0..2 {
        let ctx = agent::DesktopContext {
            request_date: clock,
            browser: Some(page.clone()),
            ..Default::default()
        };
        let plan = if paid {
            runtime
                .block_on(agent::plan(&cfg, request, &[], &ctx, None, None, |_| {}))
                .unwrap()
        } else {
            let id = ["r1-1", "r2-0"][attempt];
            agent::validate_with_context(
                Plan::FollowLink {
                    element_id: id.into(),
                },
                None,
                Some(&ctx),
                false,
            )
            .unwrap()
        };
        let Plan::FollowLink { element_id } = plan else {
            panic!("No link proposal")
        };
        let review = {
            let mut s = lock_session(&rt);
            let turn = s.begin_turn().unwrap();
            page.arm(&mut s.controller, turn, &element_id).unwrap()
        };
        // Independent perturbation after planning. Only a pre-dispatch
        // invalidation can cause a retry; an uncertain receipt never does.
        let fresh = tab.page(if attempt == 0 { "reorder" } else { "observe" });
        let authorization = review.authorize(&mut lock_session(&rt).controller, &fresh);
        if let Err(Decision::Refresh) = authorization {
            assert_eq!(clicks, 0);
            page = fresh;
            continue;
        }
        let mut after = None;
        let receipt = Receipt::dispatch(authorization.unwrap(), |link| {
            clicks += 1;
            after=serde_json::from_value(tab.call(json!({"kind":"follow","id":link.id,"label":link.label,"destination":link.destination}))).ok();
        });
        let decision = receipt.settle(&mut lock_session(&rt).controller, after.as_ref());
        assert_eq!(decision, Decision::Verified);
        // This expected document ID is available only to the evaluator.
        assert_eq!(after.unwrap().document, 2, "Wrong reporting period");
        verified = true;
        break;
    }
    assert!(verified && clicks == 1);
    let capture = tab.call(json!({"kind":"capture"}));
    let image = capture["image"].as_str().unwrap();
    assert!(image.starts_with("data:image/jpeg;base64,/9j/") && image.len() > 10000);
    drop(tab);
    let summary = if paid {
        runtime.block_on(agent::plan(&cfg,
            "Summarize yesterday’s sales in this opened report for Word. Include the report date (Month D, YYYY), order count, gross sales, refunds, net sales, percentage change in net sales versus the previous day and leading channel with its net sales. Use dollar signs, thousands separators and % signs.",
            &[],&agent::DesktopContext{request_date:clock,..Default::default()},None,Some(image),|_|{})).unwrap()
    } else {
        Plan::Answer {
            text: SUMMARY.into(),
        }
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.local/browser-trials");
    fs::create_dir_all(&root).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(root)
        .unwrap();
    sales_trial(rt, summary, folder.path());
    if paid {
        println!("Verified browser document in {}", folder.keep().display());
    }
}

#[test]
#[ignore = "Requires local Chrome and installed npm dependencies. No provider."]
fn isolated_chrome_replay() {
    trial(false)
}

#[test]
#[ignore = "Three paid model calls, isolated Chrome and a synthetic report."]
fn live_chrome_recovery() {
    trial(true)
}
