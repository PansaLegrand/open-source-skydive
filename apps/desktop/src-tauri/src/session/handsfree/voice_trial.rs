//! An opt-in end-to-end offline trial. No microphone, application launches,
//! provider calls or OS input. Only controlled synthetic fixtures are accepted.
use super::*;
use crate::voice::offline::Pipeline;
use goal::Goal;
use std::{fs, io::Read, path::Path};

fn normalized(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn verify_note(rt: &Runtime, text: &str, turn: u64, folder: &Path) -> bool {
    let route = tauri::async_runtime::block_on(goal::route(
        rt,
        text.to_owned(),
        turn,
        Some(Instant::now()),
    ))
    .unwrap();
    let goal::Route::Document {
        ref title,
        ref to,
        ref from,
        id,
    } = route
    else {
        return false;
    };
    if !from.is_empty()
        || !title
            .as_ref()
            .is_some_and(|name| normalized(name) == "meeting notes")
        || normalized(to) != "review the july metrics"
    {
        return false;
    }
    assert!(lock_session(rt).record_voice(id, text.to_owned(), route));
    assert!(!folder.join("Meeting Notes.docx").exists());
    // Simulate the explicit Save click and folder selection only. Use the
    // normal single-use controller and storage code in an empty test folder.
    let name = copies::benchmark_save(rt, id, folder.to_path_buf()).unwrap();
    let mut doc = zip::ZipArchive::new(fs::File::open(folder.join(name)).unwrap()).unwrap();
    let mut xml = String::new();
    doc.by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut text = Vec::new();
    loop {
        match r.read_event().unwrap() {
            quick_xml::events::Event::Text(t) => text.push(normalized(t.as_ref())),
            quick_xml::events::Event::Eof => break,
            _ => {}
        }
    }
    assert_eq!(text, ["meeting notes", "review the july metrics"]);
    assert!(copies::benchmark_save(rt, id, folder.to_path_buf()).is_err());
    assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
    true
}

pub(super) fn run() {
    let directory = std::path::PathBuf::from(
        std::env::var_os("SKY_VOICE_FIXTURES_DIR").expect("Use the offline voice benchmark"),
    );
    let output = tempfile::tempdir().unwrap();
    let mut exact = 0;
    let mut passed = 0;
    let mut saved = false;
    let mut stopped = false;
    for (name, reference) in [
        (
            "notes",
            "create a document titled meeting notes with text review the july metrics",
        ),
        ("pages", "open a new doc in pages"),
        ("long-pages", "open a new document in pages"),
        ("replace", "replace draft with final in my presentation"),
        ("wider", "make it wider"),
        ("stop", "stop"),
    ] {
        let pcm = fs::read(directory.join(format!("{name}.pcm"))).unwrap();
        assert!(pcm.len() <= 640000 && pcm.len().is_multiple_of(640));
        let signal = Signal::new();
        let rt = build_runtime();
        lock_session(&rt).handsfree = Some(Run::new(signal.clone()));
        let sender = signal.clone();
        let (tx, rx) = mpsc::sync_channel(24);
        let start = Instant::now();
        let pipeline = Pipeline::start(
            signal.accepting.clone(),
            signal.deadline,
            Arc::new(move |event| sender.receive(&tx, event)),
        )
        .unwrap();
        let load_us = start.elapsed().as_micros();
        signal.ready.store(true, Ordering::Release);
        let input = pipeline.input();
        for frame in pcm.as_chunks::<640>().0 {
            input.push(&std::array::from_fn(|i| {
                i16::from_le_bytes([frame[2 * i], frame[2 * i + 1]])
            }));
        }
        let start = Instant::now();
        let mut final_text = None;
        let mut onsets = 0;
        let mut routed = false;
        while let Ok(packet) = rx.recv_timeout(Duration::from_secs(8)) {
            match &packet.event {
                CommandEvent::Onset => onsets += 1,
                CommandEvent::Final(words) => final_text = Some(words.clone()),
                CommandEvent::Discarded => break,
                CommandEvent::Error(reason) => panic!("offline recognition error: {reason}"),
                _ => {}
            }
            let update = apply(&mut lock_session(&rt), &signal, packet);
            if let Some(update) = update.filter(|u| u.phase == "final") {
                assert_eq!(onsets, 1, "An ambiguous fixture cannot be acted on.");
                let intent = Goal::from_final(&update.text);
                routed = match name {
                    "notes" => {
                        saved = verify_note(&rt, &update.text, update.turn, output.path());
                        saved
                    }
                    "pages" | "long-pages" => {
                        matches!(intent,Ok(Goal::CreateDocument{app}) if app.eq_ignore_ascii_case("pages"))
                    }
                    "wider" => matches!(intent, Ok(Goal::LocalControl)),
                    "replace" => {
                        matches!(intent,Ok(Goal::LocalFile(copies::Request::Replace{from,to,kind:Some("pptx")})) if from.eq_ignore_ascii_case("draft") && to.eq_ignore_ascii_case("final"))
                    }
                    _ => false,
                };
            }
            if final_text.is_some() {
                break;
            }
        }
        if name == "stop" {
            stopped = matches!(signal.end.get(), Some(End::Stop)) && !signal.active();
            routed = stopped;
        }
        let matched = final_text.is_some_and(|s| normalized(&s) == reference);
        exact += usize::from(matched);
        passed += usize::from(routed);
        println!("fixture={name} load_us={load_us} after_feed_ms={} onsets={onsets} words_match={matched} result={routed}",start.elapsed().as_millis());
        assert!(lock_session(&rt).in_flight.is_none());
        drop(pipeline);
    }
    preview_trial(&directory);
    println!("Offline synthetic replay: {exact}/6 word matches, {passed}/6 expected outcomes. Document verified={saved}, Stop latched={stopped}.");
    assert!(
        saved && stopped && passed >= 4,
        "Report recognition failures separately from running the harness."
    );
}

// Speak in real time for this separate test. The observation is synthetic.
// Measure when a provisional mark is ready, never claim a rendered frame.
fn preview_trial(directory: &Path) {
    let pcm = fs::read(directory.join("preview.pcm")).unwrap();
    assert!(pcm.len() <= 640000 && pcm.len().is_multiple_of(640));
    let signal = Signal::new();
    let mut session = Session::new();
    let sender = signal.clone();
    let (tx, rx) = mpsc::sync_channel(24);
    let pipeline = Pipeline::start(
        signal.accepting.clone(),
        signal.deadline,
        Arc::new(move |event| sender.receive(&tx, event)),
    )
    .unwrap();
    let input = pipeline.input();
    let window = assist::tests::target();
    let mut bounds = window.bounds;
    bounds.width = 70.;
    bounds.height = 30.;
    let mut obs = WindowObservation {
        window: window.clone(),
        captured_at_ms: 0,
        revision: 0,
        cursor: None,
        semantic_available: true,
        elements: vec![native::UiElement {
            id: "demo".into(),
            label: "Save".into(),
            role: "AXButton".into(),
            bounds,
            value: None,
            enabled: true,
        }],
    };
    session.selected_window = Some(Scope::from(&window));
    session.last_observation = Some(obs.clone());
    session.handsfree = Some(Run::new(signal.clone()));
    signal.ready.store(true, Ordering::Release);
    let audio = pcm.as_chunks::<640>().0;
    let speech_end = audio
        .iter()
        .rposition(|frame| frame.iter().any(|&b| b != 0))
        .unwrap()
        * 20;
    let start = Instant::now();
    let mut first = None;
    let mut interim = 0;
    let mut final_seen = false;
    for (index, frame) in audio.iter().enumerate() {
        std::thread::sleep(
            (start + Duration::from_millis(index as u64 * 20))
                .saturating_duration_since(Instant::now()),
        );
        input.push(&std::array::from_fn(|i| {
            i16::from_le_bytes([frame[2 * i], frame[2 * i + 1]])
        }));
        while let Ok(packet) = rx.try_recv() {
            if let Some(update) = apply(&mut session, &signal, packet) {
                if update.phase == "final" {
                    final_seen = true;
                }
                if update.phase != "partial" {
                    continue;
                }
                interim += 1;
                if let Some(q) = voice_ink::Query::from_session(&session) {
                    obs.revision = update.turn;
                    obs.captured_at_ms = native::now_ms();
                    if let Some(mark) = q.mark(&obs) {
                        assert_eq!(mark.bounds, bounds);
                        first.get_or_insert(start.elapsed().as_millis());
                    }
                }
                assert!(
                    session.speech_card.is_none()
                        && session.pending_action.is_none()
                        && session.in_flight.is_none()
                        && session.control_review.is_none()
                        && session.controller.state() == ControllerState::Idle
                );
            }
        }
    }
    while !final_seen {
        let packet = rx.recv_timeout(Duration::from_secs(8)).unwrap();
        final_seen = apply(&mut session, &signal, packet).is_some_and(|u| u.phase == "final");
    }
    assert!(voice_ink::Query::from_session(&session).is_none());
    println!("Synthetic preview: partials={interim} first_semantic_mark_ms={first:?} last_nonzero_audio_ms={speech_end} actions=0");
    assert!(
        first.is_some_and(|t| t < speech_end as u128),
        "No useful match during the utterance"
    );
}
