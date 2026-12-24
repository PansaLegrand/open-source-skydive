//! Incremental read-only previews and a separate final recognition pass. Audio delivery never waits for
//! inference. A new onset revokes both the decoder and the command it replaces.
use super::{
    local::events::{Gate, Output},
    CommandEvent,
};
use skydive_realtime_session::{UtteranceEvent, UtteranceStream};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex, MutexGuard, Weak,
    },
    time::{Duration, Instant},
};

static ACTIVE_INPUT: Mutex<Weak<Input>> = Mutex::new(Weak::new());

pub(crate) fn set_hold_active(hold: bool) {
    let active = ACTIVE_INPUT.lock().ok().and_then(|slot| slot.upgrade());
    if let Some(input) = active {
        input.set_hold_mode(hold);
    }
}

pub(crate) fn flush_active() {
    let active = ACTIVE_INPUT.lock().ok().and_then(|slot| slot.upgrade());
    if let Some(input) = active {
        input.flush();
    }
}

#[cfg(target_os = "macos")]
fn apple_fallback(pcm: &[i16]) -> Option<String> {
    unsafe extern "C" {
        fn skydive_apple_fallback_transcribe(
            pcm: *const i16,
            sample_count: usize,
            out: *mut u8,
            capacity: usize,
        ) -> i32;
    }
    if pcm.is_empty() {
        return None;
    }
    let mut buf = [0u8; 2048];
    let n = unsafe {
        skydive_apple_fallback_transcribe(pcm.as_ptr(), pcm.len(), buf.as_mut_ptr(), buf.len())
    };
    if !(1..=2048).contains(&n) {
        return None;
    }
    let text = std::str::from_utf8(&buf[..n as usize]).ok()?.trim();
    (!text.is_empty() && !text.chars().any(char::is_control)).then(|| text.to_owned())
}

type Answer<T> = Result<T, &'static str>;
const BUSY: &str = "The speech queue filled up. Listening stopped. Please try again.";
const LOST: &str = "Microphone input stopped. Check your input device and try again.";
const MAX_DECODE: Duration = Duration::from_secs(6);
const MAX_PREVIEW: Duration = Duration::from_millis(650);
const MAX_GAP: Duration = Duration::from_secs(3);

pub(super) fn unavailable() -> Option<&'static str> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn skydive_mic_status() -> i32;
        }
        // SAFETY: synchronous, no arguments, no prompt and no capture.
        match unsafe { skydive_mic_status() } {
            0 => None,
            1 => Some("Open the packaged Mac app to use its microphone."),
            _ => Some(
                "Allow microphone access in System Settings → Privacy & Security → Microphone.",
            ),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

struct Job {
    id: u64,
    pcm: Vec<i16>,
    end: Instant,
}

struct Capture {
    frames: UtteranceStream,
    id: u64,
    last: Option<Instant>,
    preview_at: usize,
}

pub(crate) struct Input {
    capture: Mutex<Capture>,
    gate: Gate,
    tx: SyncSender<Job>,
    deadline: Instant,
}

impl Input {
    // Check before replacing the timestamp, while decoding and immediately
    // before emitting a result. A resumed device cannot conceal a lost interval.
    fn active_capture(&self) -> Option<(MutexGuard<'_, Capture>, Instant)> {
        let mut capture = self.capture.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if !self.gate.accepting.load(Ordering::Acquire) || now >= self.deadline {
            return None;
        }
        if capture
            .last
            .is_some_and(|last| now.duration_since(last) > MAX_GAP)
        {
            capture.frames.reset();
            self.gate.emit(0, CommandEvent::Error(LOST));
            return None;
        }
        Some((capture, now))
    }

    fn preview(&self) -> Option<Job> {
        let (mut c, now) = self.active_capture()?;
        if !self.gate.current(c.id) || now.duration_since(c.last?) > Duration::from_millis(200) {
            return None;
        }
        let (elapsed, pcm) = c.frames.preview(c.preview_at)?;
        c.preview_at = elapsed;
        Some(Job {
            id: c.id,
            pcm,
            end: now,
        })
    }

    pub(crate) fn push(&self, frame: &[i16; 320]) {
        let Some((mut c, now)) = self.active_capture() else {
            return;
        };
        c.last = Some(now);
        match c.frames.push(frame) {
            UtteranceEvent::None => {}
            UtteranceEvent::Onset => {
                c.preview_at = 0;
                c.id = self.gate.begin();
            }
            UtteranceEvent::Discarded => self.gate.emit(c.id, CommandEvent::Discarded),
            UtteranceEvent::Complete(pcm) => {
                self.gate.emit(c.id, CommandEvent::Transcribing);
                if self
                    .tx
                    .try_send(Job {
                        id: c.id,
                        pcm,
                        end: now,
                    })
                    .is_err()
                {
                    self.gate.emit(0, CommandEvent::Error(BUSY));
                }
            }
        }
    }

    pub(crate) fn set_hold_mode(&self, hold: bool) {
        if let Some((mut c, _)) = self.active_capture() {
            c.frames.set_hold_mode(hold);
        }
    }

    pub(crate) fn flush(&self) {
        let Some((mut c, now)) = self.active_capture() else {
            return;
        };
        match c.frames.flush() {
            UtteranceEvent::Complete(pcm) => {
                self.gate.emit(c.id, CommandEvent::Transcribing);
                if self
                    .tx
                    .try_send(Job {
                        id: c.id,
                        pcm,
                        end: now,
                    })
                    .is_err()
                {
                    self.gate.emit(0, CommandEvent::Error(BUSY));
                }
            }
            UtteranceEvent::Discarded => self.gate.emit(c.id, CommandEvent::Discarded),
            _ => {}
        }
    }
}

pub(crate) struct Pipeline {
    input: Arc<Input>,
    worker: std::thread::JoinHandle<()>,
    locale_label: String,
}

type Current = Box<dyn Fn() -> bool + Send + Sync>;

impl Pipeline {
    pub(crate) fn start(
        accepting: Arc<AtomicBool>,
        deadline: Instant,
        send: Output,
    ) -> Answer<Self> {
        let decoder = skydive_local_asr::Decoder::open(|| {
            accepting.load(Ordering::Acquire) && Instant::now() < deadline
        })?;
        Self::start_with_backend(accepting, deadline, send, Box::new(decoder))
    }

    pub(crate) fn start_with_backend(
        accepting: Arc<AtomicBool>,
        deadline: Instant,
        send: Output,
        mut backend: Box<dyn skydive_local_asr::AsrBackend>,
    ) -> Answer<Self> {
        let locale_label = format!(
            "{} · {}",
            backend.engine_label(),
            backend.language_policy().display_label()
        );
        let mut pipe = Self::spawn(accepting, deadline, send, move |pcm, current| {
            backend.transcribe(pcm, current)
        })?;
        pipe.locale_label = locale_label;
        Ok(pipe)
    }

    pub(crate) fn locale_label(&self) -> &str {
        &self.locale_label
    }

    fn spawn(
        accepting: Arc<AtomicBool>,
        deadline: Instant,
        send: Output,
        mut recognize: impl FnMut(&[i16], Current) -> Answer<Option<String>> + Send + 'static,
    ) -> Answer<Self> {
        if !accepting.load(Ordering::Acquire) || Instant::now() >= deadline {
            return Err("Stopped.");
        }
        let (tx, rx) = mpsc::sync_channel::<Job>(1);
        let input = Arc::new(Input {
            capture: Mutex::new(Capture {
                frames: UtteranceStream::default(),
                id: 0,
                last: None,
                preview_at: 0,
            }),
            gate: Gate::new(accepting.clone(), send),
            tx,
            deadline,
        });
        if let Ok(mut slot) = ACTIVE_INPUT.lock() {
            *slot = Arc::downgrade(&input);
        }
        let source = Arc::downgrade(&input);
        let worker = std::thread::Builder::new()
            .name("whisper-local".into())
            .spawn(move || {
                // Never hold the capture lock across inference. Polling the same
                // watchdog while idle also covers a delayed session listener.
                while accepting.load(Ordering::Acquire) && Instant::now() < deadline {
                    let next = rx.recv_timeout(Duration::from_millis(40));
                    let Some(input) = source.upgrade() else {
                        return;
                    };
                    if input.active_capture().is_none() {
                        return;
                    }
                    // Finals own the queue. A preview only pulls current audio
                    // when the queue is idle and never occupies a pending slot.
                    let (job, preview) = match next {
                        Ok(job) => (job, false),
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            let Some(job) = input.preview() else {
                                continue;
                            };
                            (job, true)
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    };
                    let limit = if preview { MAX_PREVIEW } else { MAX_DECODE };
                    let Job { id, pcm, end } = job;
                    if !input.gate.current(id) {
                        continue;
                    }
                    let cancel = source.clone();
                    let current: Current = Box::new(move || {
                        end.elapsed() < limit
                            && cancel.upgrade().is_some_and(|input| {
                                input.active_capture().is_some_and(|(capture, _)| {
                                    (!preview || capture.frames.recording())
                                        && input.gate.current(id)
                                })
                            })
                    });
                    let outcome = recognize(&pcm, current);
                    let Some((capture, now)) = input.active_capture() else {
                        return;
                    };
                    if preview {
                        // A delayed prefix (including a native error) must
                        // never supersede the final or terminate a newer turn.
                        if capture.frames.recording() && now.duration_since(end) < limit {
                            if let Ok(Some(text)) = outcome {
                                if !text.trim().is_empty() {
                                    input.gate.emit(id, CommandEvent::Partial(text));
                                }
                            }
                        }
                        continue;
                    }
                    #[allow(unused_mut)]
                    let mut outcome = outcome;
                    #[cfg(target_os = "macos")]
                    if matches!(outcome, Ok(None)) && now.duration_since(end) < MAX_DECODE {
                        if let Some(fallback_text) = apple_fallback(&pcm) {
                            outcome = Ok(Some(fallback_text));
                        }
                    }
                    let event = match outcome {
                        Ok(Some(text))
                            if now.duration_since(end) < MAX_DECODE && !text.trim().is_empty() =>
                        {
                            CommandEvent::Final(text)
                        }
                        Ok(_) => CommandEvent::Discarded,
                        Err(reason) => CommandEvent::Error(reason),
                    };
                    input.gate.emit(id, event);
                }
            })
            .map_err(|_| "Unable to start local recognition.")?;
        Ok(Self {
            input,
            worker,
            locale_label: "Custom ASR".into(),
        })
    }

    pub(crate) fn input(&self) -> Arc<Input> {
        self.input.clone()
    }

    // Time spent waiting for permission is not missing audio. If an early
    // hardware callback already started the clock, never move it forward here.
    pub(super) fn started(&self) {
        self.input
            .capture
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last
            .get_or_insert_with(Instant::now);
    }

    pub(super) fn check(&self) -> Answer<()> {
        if let Some(reason) = unavailable() {
            return Err(reason);
        }
        if self.worker.is_finished() || self.input.active_capture().is_none() {
            return Err(LOST);
        }
        Ok(())
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        // Never join from Stop, including when a C++ decode is still draining.
        self.input.gate.accepting.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speak_long(input: &Input) {
        for i in 0..65 {
            input.push(&[if i % 2 == 0 { 2800 } else { 1300 }; 320]);
        }
    }

    #[test]
    fn preview_arrives_during_speech_and_only_final_gets_the_complete_audio() {
        let (tx, rx) = mpsc::channel();
        let mut calls = 0;
        let run = Pipeline::spawn(
            Arc::new(AtomicBool::new(true)),
            Instant::now() + Duration::from_secs(10),
            Arc::new(move |e| tx.send(e).unwrap()),
            move |pcm, _| {
                calls += 1;
                if calls == 1 {
                    assert!(pcm.len() <= 65 * 320);
                    Ok(Some("show me".into()))
                } else {
                    assert_eq!(pcm.len(), 90 * 320);
                    Ok(Some("show me the menu".into()))
                }
            },
        )
        .unwrap();
        let input = run.input();
        speak_long(&input);
        let receive = || rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(receive(), CommandEvent::Onset);
        assert_eq!(receive(), CommandEvent::Partial("show me".into()));
        for _ in 0..25 {
            input.push(&[0; 320]);
        }
        assert_eq!(receive(), CommandEvent::Transcribing);
        assert_eq!(receive(), CommandEvent::Final("show me the menu".into()));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn final_preempts_an_in_flight_partial_without_losing_its_slot() {
        let (tx, rx) = mpsc::channel();
        let (entered, wait) = mpsc::channel();
        let (resume, stall) = mpsc::channel();
        let mut first = true;
        let run = Pipeline::spawn(
            Arc::new(AtomicBool::new(true)),
            Instant::now() + Duration::from_secs(10),
            Arc::new(move |e| tx.send(e).unwrap()),
            move |_, current| {
                if first {
                    first = false;
                    entered.send(()).unwrap();
                    stall.recv_timeout(Duration::from_secs(2)).unwrap();
                    assert!(!current());
                    return Ok(Some("open something".into()));
                }
                assert!(current());
                Ok(Some("do not open".into()))
            },
        )
        .unwrap();
        let input = run.input();
        speak_long(&input);
        wait.recv_timeout(Duration::from_secs(2)).unwrap();
        for _ in 0..25 {
            input.push(&[0; 320]);
        }
        resume.send(()).unwrap();
        for expected in [
            CommandEvent::Onset,
            CommandEvent::Transcribing,
            CommandEvent::Final("do not open".into()),
        ] {
            assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), expected);
        }
        assert!(rx.try_recv().is_err());
    }

    fn say(input: &Input) {
        for _ in 0..18 {
            input.push(&[2500; 320]);
        }
        for _ in 0..30 {
            input.push(&[0; 320]);
        }
    }

    fn stall(input: &Input) {
        input.capture.lock().unwrap().last =
            Some(Instant::now() - MAX_GAP - Duration::from_millis(1));
    }

    #[test]
    fn resumed_frames_cannot_finish_a_command_after_device_loss() {
        let accepting = Arc::new(AtomicBool::new(true));
        let (tx, rx) = mpsc::channel();
        let run = Pipeline::spawn(
            accepting.clone(),
            Instant::now() + Duration::from_secs(10),
            Arc::new(move |event| tx.send(event).unwrap()),
            |_, _| panic!("the interrupted recording must never reach the decoder"),
        )
        .unwrap();
        let input = run.input();
        assert!(input.capture.lock().unwrap().last.is_none());
        for _ in 0..18 {
            input.push(&[2500; 320]);
        }
        stall(&input);
        run.started(); // A late startup notification cannot erase a gap.
        input.push(&[0; 320]);
        say(&input);
        assert!(!accepting.load(Ordering::Acquire));
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [CommandEvent::Onset, CommandEvent::Error(LOST)]
        );
    }

    #[test]
    fn a_stalled_device_cancels_inference_and_rejects_an_uncooperative_result() {
        for poll in [true, false] {
            let accepting = Arc::new(AtomicBool::new(true));
            let (tx, rx) = mpsc::channel();
            let (entered, wait) = mpsc::channel();
            let (resume, blocked) = mpsc::channel();
            let run = Pipeline::spawn(
                accepting.clone(),
                Instant::now() + Duration::from_secs(10),
                Arc::new(move |event| tx.send(event).unwrap()),
                move |_, current| {
                    entered.send(()).unwrap();
                    blocked.recv_timeout(Duration::from_secs(2)).unwrap();
                    if poll {
                        assert!(!current());
                    }
                    Ok(Some("stale".into()))
                },
            )
            .unwrap();
            let input = run.input();
            say(&input);
            wait.recv_timeout(Duration::from_secs(2)).unwrap();
            stall(&input);
            resume.send(()).unwrap();
            for expected in [
                CommandEvent::Onset,
                CommandEvent::Transcribing,
                CommandEvent::Error(LOST),
            ] {
                assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), expected);
            }
            // Synchronize with the terminal emission before checking revocation.
            assert!(input.active_capture().is_none());
            assert!(!accepting.load(Ordering::Acquire));
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn next_onset_beats_a_blocked_decoder_even_if_it_returns_stale_words() {
        let accepting = Arc::new(AtomicBool::new(true));
        let (tx, rx) = mpsc::channel();
        let (entered, wait) = mpsc::channel();
        let (resume, stall) = mpsc::channel();
        let mut first = true;
        let run = Pipeline::spawn(
            accepting,
            Instant::now() + Duration::from_secs(10),
            Arc::new(move |e| tx.send(e).unwrap()),
            move |_, current| {
                if first {
                    first = false;
                    entered.send(()).unwrap();
                    stall.recv_timeout(Duration::from_secs(2)).unwrap();
                    assert!(!current());
                    Ok(Some("old".into()))
                } else {
                    assert!(current());
                    Ok(Some("corrected".into()))
                }
            },
        )
        .unwrap();
        let input = run.input();
        say(&input);
        wait.recv_timeout(Duration::from_secs(2)).unwrap();
        say(&input);
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            vec![
                CommandEvent::Onset,
                CommandEvent::Transcribing,
                CommandEvent::Onset,
                CommandEvent::Transcribing
            ]
        );
        resume.send(()).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            CommandEvent::Final("corrected".into())
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn silence_short_bursts_and_stop_never_authorize_a_command() {
        let accepting = Arc::new(AtomicBool::new(true));
        let (tx, rx) = mpsc::channel();
        let run = Pipeline::spawn(
            accepting.clone(),
            Instant::now() + Duration::from_secs(3),
            Arc::new(move |e| tx.send(e).unwrap()),
            |_, _| panic!("inference should not run"),
        )
        .unwrap();
        let input = run.input();
        for _ in 0..40 {
            input.push(&[0; 320]);
        }
        assert!(rx.try_recv().is_err());
        input.push(&[2400; 320]);
        for _ in 0..40 {
            input.push(&[0; 320]);
        }
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [CommandEvent::Onset, CommandEvent::Discarded]
        );
        drop(run);
        say(&input);
        assert!(!accepting.load(Ordering::Acquire));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn custom_asr_backend_swaps_in_without_changing_pipeline_or_gate_contract() {
        struct FakeMultilingualBackend;
        impl skydive_local_asr::AsrBackend for FakeMultilingualBackend {
            fn engine_label(&self) -> &'static str {
                "Whisper Large v3 Turbo (Q5)"
            }
            fn language_policy(&self) -> skydive_local_asr::LanguagePolicy {
                skydive_local_asr::LanguagePolicy::Auto
            }
            fn transcribe(
                &mut self,
                _pcm: &[i16],
                current: skydive_local_asr::CancelCheck,
            ) -> Result<Option<String>, &'static str> {
                Ok(current().then(|| "打开新的文档".into()))
            }
        }

        let (tx, rx) = mpsc::channel();
        let run = Pipeline::start_with_backend(
            Arc::new(AtomicBool::new(true)),
            Instant::now() + Duration::from_secs(10),
            Arc::new(move |e| tx.send(e).unwrap()),
            Box::new(FakeMultilingualBackend),
        )
        .unwrap();
        assert_eq!(
            run.locale_label(),
            "Whisper Large v3 Turbo (Q5) · Auto language"
        );
        let input = run.input();
        say(&input);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            CommandEvent::Onset
        );
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            CommandEvent::Transcribing
        );
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            CommandEvent::Final("打开新的文档".into())
        );
    }
}
