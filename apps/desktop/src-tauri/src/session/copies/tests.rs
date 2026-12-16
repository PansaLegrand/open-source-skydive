use super::*;
use std::{fs, path::Path, process::Command};

fn request(rt: &Runtime, request: Request) -> u64 {
    let mut s = lock_session(rt);
    let id = s.begin_turn().unwrap();
    s.arm_copy_for_turn(id, request);
    assert!(s.pending_action.is_none() && s.in_flight.is_none());
    id
}
fn replace(kind: Option<&'static str>) -> Request {
    Request::Replace {
        from: "Draft".into(),
        to: "Final".into(),
        kind,
    }
}

fn fixtures(action: &str, path: &Path) {
    let tool =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/verify-document-copy.py");
    let check = Command::new(if cfg!(windows) { "python" } else { "python3" })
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
    let mut s = Session::new();
    let view = View {
        window: 0,
        revision: 1,
        target: 1,
    };
    let id = s.alloc_id();
    let ticket = s.controller.arm_action(id, Mode::Act, view, 1, ()).unwrap();
    let _issued = s.controller.authorize(ticket, view).unwrap();
    s.stop_all();
    assert_eq!(settle(&mut s, id, view, Outcome::Unknown), Err(UNCERTAIN));
    assert!(s.begin_turn().is_err());
    s.reconcile(id).unwrap();
    assert!(s.begin_turn().is_ok());
}
