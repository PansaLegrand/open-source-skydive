//! End-of-utterance recognition. The audio delivery worker never waits for
//! inference. A new onset revokes both the decoder and the command it replaces.
use super::{
    local::events::{Gate, Output},
    model,
    whisper::Decoder,
    CommandEvent,
};
use skydive_realtime_session::{UtteranceEvent, UtteranceStream};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

type Answer<T> = Result<T, &'static str>;
const BUSY: &str = "The speech queue filled up. Listening stopped. Please try again.";
const LOST: &str = "Microphone input stopped. Check your input device and try again.";
const MAX_DECODE: Duration = Duration::from_secs(6);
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

    pub(crate) fn push(&self, frame: &[i16; 320]) {
        let Some((mut c, now)) = self.active_capture() else {
            return;
        };
        c.last = Some(now);
        match c.frames.push(frame) {
            UtteranceEvent::None => {}
            UtteranceEvent::Onset => c.id = self.gate.begin(),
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
}

pub(crate) struct Pipeline {
    input: Arc<Input>,
    worker: std::thread::JoinHandle<()>,
}

type Current = Box<dyn Fn() -> bool + Send + Sync>;

impl Pipeline {
    pub(crate) fn start(
        accepting: Arc<AtomicBool>,
        deadline: Instant,
        send: Output,
    ) -> Answer<Self> {
        if !accepting.load(Ordering::Acquire) || Instant::now() >= deadline {
            return Err("Stopped.");
        }
        let bytes = model::read()?;
        if !accepting.load(Ordering::Acquire) || Instant::now() >= deadline {
            return Err("Stopped.");
        }
        let mut decoder = Decoder::load(&bytes)?;
        drop(bytes);
        Self::spawn(accepting, deadline, send, move |pcm, current| {
            decoder.transcribe(pcm, current)
        })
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
            }),
            gate: Gate::new(accepting.clone(), send),
            tx,
            deadline,
        });
        let source = Arc::downgrade(&input);
        let worker = std::thread::Builder::new()
            .name("whisper-local".into())
            .spawn(move || {
                // Never hold the capture lock across inference. Polling the same
                // watchdog while idle also covers a delayed session listener.
                while accepting.load(Ordering::Acquire) && Instant::now() < deadline {
                    let next = rx.recv_timeout(Duration::from_millis(80));
                    let Some(input) = source.upgrade() else {
                        return;
                    };
                    if input.active_capture().is_none() {
                        return;
                    }
                    let job = match next {
                        Ok(job) => job,
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    };
                    let Job { id, pcm, end } = job;
                    if !input.gate.current(id) {
                        continue;
                    }
                    let cancel = source.clone();
                    let current: Current = Box::new(move || {
                        end.elapsed() < MAX_DECODE
                            && cancel.upgrade().is_some_and(|input| {
                                input.active_capture().is_some() && input.gate.current(id)
                            })
                    });
                    let outcome = recognize(&pcm, current);
                    let Some((_capture, now)) = input.active_capture() else {
                        return;
                    };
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
        Ok(Self { input, worker })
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
}
