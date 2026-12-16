//! An opt-in end-to-end offline trial. No microphone, application launches,
//! provider calls or OS input. Only controlled synthetic fixtures are accepted.
use super::*;
use crate::voice::offline::Pipeline;

use std::{fs, io::Read, path::Path};

fn normalized(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn verify_note(rt: &Runtime, text: &str, turn: u64, folder: &Path) -> bool {
    // A predetermined model response exercises storage independently of ASR.
    if normalized(text)
        != "create a document titled meeting notes with text review the july metrics"
    {
        return false;
    }
    let id = {
        let mut s = lock_session(rt);
        if !s.current(turn) {
            return false;
        }
        s.voice.handsfree.take();
        let id = s.begin_turn().unwrap();
        s.arm_copy_for_turn(
            id,
            copies::Request::Create {
                title: Some("Meeting Notes".into()),
                body: "Review the July metrics.".into(),
            },
        );
        id
    };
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
        lock_session(&rt).voice.handsfree = Some(Run::new(signal.clone()));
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
                routed = goal::speech_route(&update.text) == Ok(goal::Route::Ask);
                if routed && name == "notes" {
                    saved = verify_note(&rt, &update.text, update.turn, output.path());
                }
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
        assert!(lock_session(&rt).execution.in_flight.is_none());
        drop(pipeline);
    }

    println!("Offline synthetic replay: {exact}/6 word matches, {passed}/6 speech handoffs or Stop. Fixture proposal document verified={saved}, Stop latched={stopped}.");
    assert!(
        saved && stopped && passed >= 4,
        "Report recognition failures separately from running the harness."
    );
}
