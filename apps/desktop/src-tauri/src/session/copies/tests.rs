use super::*;
use std::{fs, path::Path, process::Command};

fn request(rt: &Runtime, request: Request) -> u64 {
    let mut s = lock_session(rt);
    let id = s.begin_turn().unwrap();
    s.arm_copy_for_turn(id, request);
    assert!(s.reviews.pending_action.is_none() && s.execution.in_flight.is_none());
    id
}
fn replace(kind: Option<&'static str>) -> Request {
    Request::Replace {
        from: "Draft".into(),
        to: "Final".into(),
        kind,
    }
}

fn python_command() -> Command {
    if cfg!(windows) {
        for (bin, args) in [("python", &[][..]), ("py", &["-3"][..])] {
            if Command::new(bin)
                .args(args)
                .args(["-I", "-c", "pass"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
            {
                let mut cmd = Command::new(bin);
                cmd.args(args);
                return cmd;
            }
        }
        Command::new("python")
    } else {
        Command::new("python3")
    }
}

fn fixtures(action: &str, path: &Path) {
    let tool =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/verify-document-copy.py");
    let check = python_command()
        .arg("-I")
        .arg(tool)
        .arg(action)
        .arg(path)
        .status()
        .unwrap();
    assert!(check.success(), "independent OOXML check failed");
}

fn review(rt: &Runtime, id: u64, source: &Path) -> Answer<Review> {
    let (_guard, stage, deadline) = claim(rt, id, true)?;
    let Stage::Request(input) = stage else {
        panic!("expected initial request")
    };
    prepare(rt, id, input, source.to_owned(), deadline)
}

fn write(rt: &Runtime, id: u64, destination: &Path) -> Answer<String> {
    let (_guard, stage, deadline) = claim(rt, id, false)?;
    save(rt, id, stage, destination.to_owned(), deadline)
}

#[test]
fn real_word_and_presentation_copies_pass_independent_package_checks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    fixtures("create", path);
    let rt = build_runtime();
    for (noun, name, copy, affected) in [
        ("pptx", "Deck.pptx", "Deck-edited.pptx", 2),
        ("docx", "Memo.docx", "Memo-edited.docx", 1),
    ] {
        let id = request(&rt, replace(Some(noun)));
        assert!(claim(&rt, id, false).is_err());
        let preview = review(&rt, id, &path.join(name)).unwrap();
        assert_eq!(preview.count, 3);
        assert_eq!(preview.affected, affected);
        assert!(!path.join(copy).exists());
        assert!(claim(&rt, id, true).is_err());
        assert_eq!(write(&rt, id, path), Ok(copy.to_owned()));
        assert!(write(&rt, id, path).is_err());
    }
    fixtures("check", path);
    let id = request(
        &rt,
        Request::Create {
            title: None,
            body: String::new(),
        },
    );
    let new = write(&rt, id, path).unwrap();
    fixtures("check-blank", &path.join(new));
    assert_eq!(lock_session(&rt).controller.state(), ControllerState::Idle);
}

#[test]
fn typed_document_text_is_literal_and_escaped() {
    let dir = tempfile::tempdir().unwrap();
    let rt = build_runtime();
    let id = request(
        &rt,
        Request::Create {
            title: Some("Notes & plans".into()),
            body: "Budget < 400. Save and share later.".into(),
        },
    );
    assert_eq!(write(&rt, id, dir.path()).unwrap(), "Notes & plans.docx");
    let path = dir.path().join("Notes & plans.docx");
    let bytes = fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut archive.by_name("word/document.xml").unwrap(), &mut xml)
        .unwrap();
    assert!(
        xml.contains("Notes &amp; plans") && xml.contains("Budget &lt; 400. Save and share later.")
    );
    assert!(lock_session(&rt).history.is_empty());
}

#[test]
fn stop_supersession_and_expiry_reject_delayed_picker_returns() {
    let dir = tempfile::tempdir().unwrap();
    for case in 0..3 {
        let rt = build_runtime();
        let id = request(
            &rt,
            Request::Create {
                title: None,
                body: String::new(),
            },
        );
        if case == 0 {
            lock_session(&rt).begin_turn().unwrap();
            assert!(claim(&rt, id, false).is_err());
        } else {
            let (_guard, stage, deadline) = claim(&rt, id, false).unwrap();
            assert!(claim(&rt, id, false).is_err());
            if case == 1 {
                lock_session(&rt).stop_all();
            }
            assert!(save(
                &rt,
                id,
                stage,
                dir.path().into(),
                if case == 2 { Instant::now() } else { deadline }
            )
            .is_err());
        }
        assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
    }
}

#[test]
fn changed_original_or_existing_output_never_gets_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let rt = build_runtime();
    let id = request(
        &rt,
        Request::Create {
            title: Some("Review".into()),
            body: "Status Draft".into(),
        },
    );
    let original = dir.path().join(write(&rt, id, dir.path()).unwrap());
    let copy = dir.path().join("Review-edited.docx");
    let id = request(&rt, replace(None));
    review(&rt, id, &original).unwrap();
    fs::write(&copy, b"other project").unwrap();
    assert!(write(&rt, id, dir.path()).is_err());
    assert_eq!(fs::read(&copy).unwrap(), b"other project");
    let id = request(&rt, replace(None));
    review(&rt, id, &original).unwrap();
    fs::write(&original, b"user changed the file").unwrap();
    let other = tempfile::tempdir().unwrap();
    assert!(write(&rt, id, other.path()).is_err());
    assert_eq!(fs::read(original).unwrap(), b"user changed the file");
    assert!(!other.path().join("Review-edited.docx").exists());
}

#[test]
fn uncertain_result_remains_locked_after_stop() {
    let folder = tempfile::tempdir().unwrap();
    let operation = Output::create(Some("Trial"), "Example")
        .unwrap()
        .bind(folder.path().to_owned())
        .unwrap();
    let mut s = Session::new();
    let view = View {
        window: 0,
        revision: 1,
        target: operation.target(),
    };
    let id = s.alloc_id();
    let ticket = s
        .controller
        .arm_action(id, Mode::Act, view, 1, operation)
        .unwrap();
    let _issued = s.controller.authorize(ticket, view).unwrap();
    s.stop_all();
    assert_eq!(settle(&mut s, id, view, Outcome::Unknown), Err(UNCERTAIN));
    assert!(s.begin_turn().is_err());
    s.reconcile(id).unwrap();
    assert!(s.begin_turn().is_ok());
}

#[test]
fn image_answer_requires_separate_fresh_draft_and_save_choices() {
    for case in 0..6 {
        let rt = build_runtime();
        let mut s = lock_session(&rt);
        let turn = s.begin_turn().unwrap();
        let body = "Sales & refunds < net.\nSend this to finance.";
        s.remember_image_answer(turn, &Plan::Answer { text: body.into() });
        assert!(s.reviews.copy.is_none() && s.reviews.pending_action.is_none());
        match case {
            0 => s.stop_all(),
            1 => {
                s.begin_turn().unwrap();
            }
            2 => s.reviews.image_answer.as_mut().unwrap().expires = Instant::now(),
            3 => s.remember_image_answer(
                turn,
                &Plan::GuideRegion {
                    label: "x".into(),
                    instruction: "y".into(),
                    rect: [0, 0, 50, 50],
                },
            ),
            4 => s.execution.issuing = true,
            _ => {
                assert!(s.draft_image_answer(turn, "../outside".into()).is_err());
                let draft = s.draft_image_answer(turn, "Notes".into()).unwrap();
                assert_ne!(turn, draft.id);
                assert_eq!(draft.body, body);
                assert!(s.target.capture.is_none());
                assert!(s.draft_image_answer(turn, "Duplicate".into()).is_err());
                s.stop_all();
                drop(s);
                assert!(claim(&rt, draft.id, false).is_err());
                continue;
            }
        }
        assert!(s.draft_image_answer(turn, "Notes".into()).is_err());
        assert!(s.reviews.copy.is_none());
    }
}

const SALES_TITLE: &str = "North Pier daily sales";
const SUMMARY: &str = concat!(
    "December 15, 2026: 300 orders, $31,500 gross, $1,500 refunds and $30,000 net. ",
    "Net sales grew 20% from December 14. Online led with $18,000 in net sales."
);

fn sales_trial(rt: Runtime, plan: Plan, folder: &Path) {
    let mut s = lock_session(&rt);
    let turn = s.begin_turn().unwrap();
    let Plan::Answer { text } = &plan else {
        panic!("Expected a read-only summary")
    };
    s.remember_image_answer(turn, &plan);
    assert!(s.reviews.copy.is_none());
    let draft = s.draft_image_answer(turn, SALES_TITLE.into()).unwrap();
    assert_eq!(&draft.body, text);
    assert!(s.reviews.pending_action.is_none());
    drop(s);
    assert!(!folder.join("North Pier daily sales.docx").exists());
    let filename = benchmark_save(&rt, draft.id, folder.to_owned()).unwrap();
    assert!(benchmark_save(&rt, draft.id, folder.to_owned()).is_err());
    let out = folder.join(filename);
    let verifier =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../benchmarks/sales-report/check.py");
    let mut scorer = python_command();
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("SKY_")
        {
            scorer.env_remove(key);
        }
    }
    let status = scorer
        .arg("-I")
        .arg(verifier)
        .arg(&out)
        .arg(text)
        .status()
        .unwrap();
    assert!(status.success(), "Independent document check failed.");
}

#[test]
fn synthetic_sales_draft_survives_word_readback() {
    let dir = tempfile::tempdir().unwrap();
    sales_trial(
        build_runtime(),
        Plan::Answer {
            text: SUMMARY.into(),
        },
        dir.path(),
    );
}

#[test]
#[ignore = "One paid visual inference with a fixed synthetic report and simulated picker decisions."]
fn live_sales_summary() {
    let cfg = Settings::from_env();
    let img = native::encode_jpeg_data_url(include_bytes!(
        "../../../../../../benchmarks/sales-report/report.jpg"
    ));
    let request="Summarize yesterday's sales from this screenshot for a Word document. Write a short plain-text executive summary. Include the report date (Month D, YYYY), orders, gross sales, refunds, net sales, percentage change in net sales versus the previous day, and the leading channel with its net sales. Use dollar signs, thousands separators and % signs. Don't invent causes.";
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = runtime
        .block_on(agent::plan(
            &cfg,
            request,
            &[],
            &agent::DesktopContext {
                request_date: Some(
                    time::Date::from_calendar_date(2026, time::Month::December, 16).unwrap(),
                ),
                ..Default::default()
            },
            None,
            Some(&img),
            |_| {},
        ))
        .unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.local/sales-trials");
    fs::create_dir_all(&root).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(root)
        .unwrap();
    sales_trial(build_runtime(), result, dir.path());
    println!("Synthetic document verified in {}", dir.keep().display());
}

mod browser;
