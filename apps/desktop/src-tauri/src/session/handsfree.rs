//! One explicitly started, on-device speech session. A recognized command is
//! untrusted text bound to a turn. Only the host router can propose an effect.
use super::*;
use crate::voice::{CommandEvent, LocalSpeech};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, SyncSender},
    OnceLock,
};

const LIMIT: Duration = Duration::from_secs(90);
const MAX_DELAY: Duration = Duration::from_secs(2);
const LOST: &str = "Speech input interrupted. Type your request or restart the microphone.";

#[derive(Clone, Copy)]
enum End {
    Stop,
    Error(&'static str),
}

// The recognizer's callbacks are serialized, but the receiver can be delayed
// by UI delivery. Revoke the old generation before queuing the new onset.
struct Signal {
    accepting: Arc<AtomicBool>,
    ready: AtomicBool,
    muted: AtomicBool,
    generation: AtomicU64,
    deadline: Instant,
    end: OnceLock<End>,
}

struct Packet {
    generation: u64,
    arrived: Instant,
    event: CommandEvent,
}

fn pause(text: &str) -> bool {
    let words = text
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .to_ascii_lowercase();
    matches!(
        words.strip_prefix("please ").unwrap_or(&words),
        "wait" | "hold on" | "pause"
    )
}

impl Signal {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            accepting: Arc::new(AtomicBool::new(true)),
            ready: AtomicBool::new(false),
            muted: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            deadline: Instant::now() + LIMIT,
            end: OnceLock::new(),
        })
    }

    fn active(&self) -> bool {
        self.accepting.load(Ordering::Acquire) && Instant::now() < self.deadline
    }

    fn finish(&self, reason: End) {
        let _ = self.end.set(reason);
        self.accepting.store(false, Ordering::Release);
    }

    // No session lock, OS queries, IPC or blocking sends on this path.
    fn receive(&self, tx: &SyncSender<Packet>, event: CommandEvent) {
        if !self.active() {
            return;
        }
        match &event {
            CommandEvent::Onset => {
                self.generation.fetch_add(1, Ordering::AcqRel);
            }
            CommandEvent::Error(message) => self.finish(End::Error(message)),
            // Stop must survive a subsequent onset and a full event queue.
            CommandEvent::Final(text)
                if !pause(text) && goal::Goal::from_final(text) == Ok(goal::Goal::Stop) =>
            {
                self.finish(End::Stop);
            }
            _ => {}
        }
        let packet = Packet {
            generation: self.generation.load(Ordering::Acquire),
            arrived: Instant::now(),
            event,
        };
        if tx.try_send(packet).is_err() {
            self.finish(End::Error(LOST));
        }
    }
}

/// Use this immutable generation at the actuator's last dispatch guard too.
#[derive(Clone)]
pub(crate) struct Lease {
    signal: Arc<Signal>,
    generation: u64,
}

impl Lease {
    pub(crate) fn current(&self) -> bool {
        // Explicit mute can leave an already accepted operation running.
        // A pending Stop, dropped audio or a newer onset always wins.
        (self.signal.active() || self.signal.muted.load(Ordering::Acquire))
            && self.signal.end.get().is_none()
            && self.generation == self.signal.generation.load(Ordering::Acquire)
    }
}

pub(crate) struct Run {
    lease: Lease,
    // A final is consumable only once and only for the turn born at its onset.
    pending: Option<u64>,
    last_final: Option<(u64, u64)>,
}

impl Run {
    fn new(signal: Arc<Signal>) -> Self {
        Self {
            lease: Lease {
                signal,
                generation: 0,
            },
            pending: None,
            last_final: None,
        }
    }
    pub(crate) fn listening(&self) -> bool {
        self.lease.signal.ready.load(Ordering::Acquire) && self.lease.signal.active()
    }
    pub(crate) fn lease(&self) -> Lease {
        self.lease.clone()
    }
    pub(crate) fn current(&self) -> bool {
        self.lease.current()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.lease.signal.accepting.store(false, Ordering::Release);
    }
}

#[derive(Clone, Serialize)]
struct Update {
    phase: &'static str,
    turn: u64,
    text: String,
}

fn notify(app: &AppHandle, update: Update) -> Answer<()> {
    app.emit_to("main", "handsfree:update", update)
        .map_err(|_| "The speech controls are unavailable.")
}

fn owns(session: &Session, signal: &Arc<Signal>) -> bool {
    session
        .handsfree
        .as_ref()
        .is_some_and(|run| Arc::ptr_eq(&run.lease.signal, signal))
}

fn apply(session: &mut Session, signal: &Arc<Signal>, packet: Packet) -> Option<Update> {
    if !owns(session, signal)
        || !signal.active()
        || signal.generation.load(Ordering::Acquire) != packet.generation
    {
        return None;
    }
    if matches!(packet.event, CommandEvent::Onset) {
        if session.handsfree.as_ref()?.lease.generation >= packet.generation {
            return None;
        }
        let mut run = session.handsfree.take()?;
        // Preserve a completed read-only guide only for the very next phrase.
        let guided = if run
            .last_final
            .is_some_and(|(generation, _)| generation == run.lease.generation)
            && run.lease.generation.checked_add(1) == Some(packet.generation)
        {
            session.guided.take()
        } else {
            None
        };
        // Only the first uninterrupted utterance can use the original hint.
        let candidate = if run.lease.generation == 0 && packet.generation == 1 {
            session.candidate.take()
        } else {
            None
        };
        session.stop_all();
        session.candidate = candidate;
        session.guided = guided;
        run.lease.generation = packet.generation;
        run.pending = Some(session.active_id);
        run.last_final = None;
        session.handsfree = Some(run);
        return Some(Update {
            phase: "onset",
            turn: session.active_id,
            text: String::new(),
        });
    }
    let run = session.handsfree.as_mut()?;
    let turn = run.pending?;
    if session.active_id != turn || packet.generation != run.lease.generation {
        return None;
    }
    let (phase, text) = match packet.event {
        CommandEvent::Partial(text) => ("partial", text),
        CommandEvent::Final(text) => {
            run.pending = None;
            if packet.arrived.elapsed() > MAX_DELAY || text.trim().is_empty() || pause(&text) {
                session.guided = None;
                (
                    "listening",
                    "Paused. Say a fresh request or Stop.".to_owned(),
                )
            } else {
                run.last_final = Some((packet.generation, turn));
                ("final", text)
            }
        }
        _ => return None,
    };
    Some(Update { phase, turn, text })
}

fn listen(app: &AppHandle, rt: &Runtime, signal: &Arc<Signal>) -> Answer<()> {
    let (tx, rx) = mpsc::sync_channel(24);
    let sender = signal.clone();
    let _mic = LocalSpeech::start(signal.accepting.clone(), signal.deadline, move |event| {
        sender.receive(&tx, event)
    })?;
    let (turn, target) = {
        let s = lock_session(rt);
        if !owns(&s, signal) || !signal.active() {
            return Ok(());
        }
        signal.ready.store(true, Ordering::Release);
        (
            s.active_id,
            s.last_observation.as_ref().map(|obs| obs.window.clone()),
        )
    };
    notify(
        app,
        Update {
            phase: "listening",
            turn,
            text: String::new(),
        },
    )?;
    let mut check = Instant::now();
    while signal.active() {
        if check.elapsed() >= Duration::from_millis(500) {
            if let Some(reason) = LocalSpeech::unavailable() {
                return Err(reason);
            }
            if let Some(original) = &target {
                let fresh = Desktop.resolve_window(Scope::from(original))?;
                if fresh.title != original.title || fresh.app_name != original.app_name {
                    return Err("The selected window changed. Listening ended.");
                }
            }
            check = Instant::now();
        }
        let packet = match rx.recv_timeout(Duration::from_millis(60)) {
            Ok(p) => p,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(LOST),
        };
        let update = apply(&mut lock_session(rt), signal, packet);
        let Some(update) = update else { continue };
        let valid = {
            let s = lock_session(rt);
            owns(&s, signal) && s.current(update.turn)
        };
        if valid {
            if update.phase == "onset" {
                overlay::hide(app);
            }
            notify(app, update)?;
        }
    }
    Ok(())
}

fn run(app: AppHandle, rt: Runtime, signal: Arc<Signal>) {
    // Dropping LocalSpeech disables the tap. This happens outside the mutex.
    let result = listen(&app, &rt, &signal);
    let turn = {
        let mut session = lock_session(&rt);
        if !owns(&session, &signal) {
            return;
        }
        session.stop_all();
        session.active_id
    };
    let end = signal.end.get().copied().unwrap_or_else(|| match result {
        Err(reason) => End::Error(reason),
        Ok(()) if Instant::now() >= signal.deadline => End::Stop,
        Ok(()) => End::Error(LOST),
    });
    let (phase, text) = match end {
        End::Stop => {
            emit_stop(&app, StopReason::UserButton);
            ("stopped", "Listening stopped.")
        }
        End::Error(error) => {
            overlay::hide(&app);
            ("error", error)
        }
    };
    let _ = notify(
        &app,
        Update {
            phase,
            turn,
            text: text.into(),
        },
    );
}

pub(crate) fn start(app: &AppHandle, rt: &Runtime, expected_turn: u64) -> Answer<u64> {
    if smoke_requested() {
        return Err("Speech is disabled during smoke checks.");
    }
    let signal = Signal::new();
    let turn = {
        let mut s = lock_session(rt);
        if !s.current(expected_turn) || s.handsfree.is_some() || s.capture.is_some() {
            return Err("The request changed. Check the selected app and try again.");
        }
        let candidate = s.candidate.take();
        let turn = s.begin_turn()?;
        s.candidate = candidate;
        s.handsfree = Some(Run::new(signal.clone()));
        turn
    };
    overlay::hide(app);
    let worker = signal.clone();
    let runtime = rt.clone();
    let handle = app.clone();
    if std::thread::Builder::new()
        .name("hands-free".into())
        .spawn(move || run(handle, runtime, worker))
        .is_err()
    {
        let mut s = lock_session(rt);
        if owns(&s, &signal) {
            s.stop_all();
        }
        return Err("Could not start speech. Type your request.");
    }
    Ok(turn)
}

pub(crate) fn mute(rt: &Runtime) -> u64 {
    let mut s = lock_session(rt);
    if let Some(run) = s.handsfree.take() {
        // Retire any queued transcript. Mute does not cancel a distinct turn
        // already accepted by the router. Stop always invalidates everything.
        if !run.current()
            || run.pending == Some(s.active_id)
            || run.last_final.is_some_and(|(_, id)| id == s.active_id)
        {
            s.stop_all();
        } else {
            run.lease.signal.muted.store(true, Ordering::Release);
        }
    }
    s.active_id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Session, Arc<Signal>) {
        let mut s = Session::new();
        let signal = Signal::new();
        s.handsfree = Some(Run::new(signal.clone()));
        (s, signal)
    }

    fn packet(signal: &Signal, event: CommandEvent) -> Packet {
        let (tx, rx) = mpsc::sync_channel(1);
        signal.receive(&tx, event);
        rx.try_recv().unwrap()
    }

    #[test]
    fn partial_never_dispatches_and_final_is_consumed_once() {
        let (mut s, voice) = fixture();
        let onset = apply(&mut s, &voice, packet(&voice, CommandEvent::Onset)).unwrap();
        let phrase = "open a new doc in pages";
        let partial = apply(
            &mut s,
            &voice,
            packet(&voice, CommandEvent::Partial("open".into())),
        )
        .unwrap();
        assert_eq!(partial.phase, "partial");
        let receipt = apply(
            &mut s,
            &voice,
            packet(&voice, CommandEvent::Final(phrase.into())),
        )
        .unwrap();
        assert_eq!(receipt.turn, onset.turn);
        assert_eq!(receipt.text, phrase);
        assert_eq!(receipt.phase, "final");
        assert!(apply(
            &mut s,
            &voice,
            packet(&voice, CommandEvent::Final(phrase.into()))
        )
        .is_none());
        assert!(s.pending_action.is_none());
        assert!(s.history.is_empty());
    }

    #[test]
    fn onset_interrupts_before_receiving_worker_is_scheduled() {
        let (mut s, voice) = fixture();
        let turn = s.begin_turn().unwrap();
        s.arm_launch(turn, "Example".into()).unwrap();
        let lease = s.handsfree.as_ref().unwrap().lease();
        let onset = packet(&voice, CommandEvent::Onset);
        assert!(!lease.current());
        assert!(!s.current(turn));
        assert!(s.pending_action.is_some());
        let update = apply(&mut s, &voice, onset).unwrap();
        assert!(s.pending_action.is_none());
        assert!(s.current(update.turn));
        assert!(!lease.current());
        let stale = packet(&voice, CommandEvent::Final("open Pages".into()));
        let newer = packet(&voice, CommandEvent::Onset);
        assert!(apply(&mut s, &voice, stale).is_none());
        assert_eq!(apply(&mut s, &voice, newer).unwrap().phase, "onset");
    }

    #[test]
    fn stop_or_queue_loss_cannot_be_rearmed_by_another_phrase() {
        for text in ["Stop!", "cancel", "open Pages"] {
            let (s, voice) = fixture();
            let (tx, rx) = mpsc::sync_channel(1);
            voice.receive(&tx, CommandEvent::Onset);
            voice.receive(&tx, CommandEvent::Final(text.into()));
            voice.receive(&tx, CommandEvent::Onset);
            assert!(!voice.active());
            assert!(!s.handsfree.as_ref().unwrap().current());
            assert_eq!(rx.try_iter().count(), 1);
            assert_eq!(
                matches!(voice.end.get(), Some(End::Stop)),
                text != "open Pages"
            );
        }
    }

    #[test]
    fn pause_continues_listening_but_stale_or_late_finals_do_nothing() {
        let (mut s, voice) = fixture();
        for value in ["Wait.", "pause", "hold on", "please wait"] {
            apply(&mut s, &voice, packet(&voice, CommandEvent::Onset));
            let update = apply(
                &mut s,
                &voice,
                packet(&voice, CommandEvent::Final(value.into())),
            )
            .unwrap();
            assert_eq!(update.phase, "listening");
            assert!(voice.active());
        }
        apply(&mut s, &voice, packet(&voice, CommandEvent::Onset));
        let mut late = packet(&voice, CommandEvent::Final("open Pages".into()));
        late.arrived = Instant::now() - Duration::from_secs(3);
        assert_eq!(apply(&mut s, &voice, late).unwrap().phase, "listening");
        let retired = packet(&voice, CommandEvent::Onset);
        s.stop_all();
        let replacement = Signal::new();
        s.handsfree = Some(Run::new(replacement.clone()));
        let current = s.active_id;
        assert!(apply(&mut s, &voice, retired).is_none());
        assert!(s.current(current));
        assert!(owns(&s, &replacement));
    }

    #[test]
    fn mute_rejects_in_flight_transcript_without_ending_a_new_turn() {
        for next in [false, true] {
            let (mut s, voice) = fixture();
            let onset = apply(&mut s, &voice, packet(&voice, CommandEvent::Onset)).unwrap();
            apply(
                &mut s,
                &voice,
                packet(&voice, CommandEvent::Final("open Pages".into())),
            );
            let accepted = if next {
                Some(s.begin_turn().unwrap())
            } else {
                None
            };
            let rt = Arc::new(Mutex::new(s));
            let turn = mute(&rt);
            assert_ne!(turn, onset.turn);
            if let Some(id) = accepted {
                assert_eq!(turn, id);
            }
            assert!(!voice.active());
            assert!(lock_session(&rt).handsfree.is_none());
        }
    }
}
