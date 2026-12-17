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
pub(super) const MAX_DELAY: Duration = Duration::from_secs(2);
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
            CommandEvent::Final(text) if !pause(text) && goal::interrupt(text) => {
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
    onset: Option<Instant>,
    pub(super) foreground: Option<focus::Candidate>,
    partial: Option<(Instant, String)>,
    transcribing: bool,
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
            onset: None,
            foreground: None,
            partial: None,
            transcribing: false,
            last_final: None,
        }
    }
    pub(super) fn awaiting_speech(&self) -> bool {
        self.pending.is_none()
    }
    pub(super) fn onset(&self) -> Option<Instant> {
        self.onset
    }
    pub(super) fn partial(&self, turn: u64) -> Option<(Instant, &str)> {
        let (at, text) = self.partial.as_ref()?;
        (self.current()
            && self.listening()
            && self.pending == Some(turn)
            && !self.transcribing
            && at.elapsed() < Duration::from_millis(1000))
        .then_some((*at, text.as_str()))
    }
    pub(super) fn transcribing(&self) -> bool {
        self.transcribing
    }
    pub(crate) fn listening(&self) -> bool {
        self.lease.signal.ready.load(Ordering::Acquire) && self.lease.signal.active()
    }
    #[cfg(test)]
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

// A native decision remains available even if the hidden renderer misses an
// event. This record is session-only and never goes to planner history.
#[derive(Clone, Serialize)]
pub struct Card {
    pub(super) turn: u64,
    text: String,
    pub(super) route: goal::Route,
    #[serde(skip)]
    created: Instant,
}

impl Card {
    pub(super) fn hint(&self) -> &'static str {
        match self.route {
            goal::Route::Ask => "Click to review request",
            _ => "On device · Click for details",
        }
    }
}

impl Session {
    pub(super) fn visible_voice(&self) -> Option<&Card> {
        let card = self.voice.speech_card.as_ref()?;
        if !self.current(card.turn) {
            return None;
        }
        match card.route {
            goal::Route::Ask => self.reviewed_voice(card.turn),
            _ => Some(card),
        }
    }
    fn record_voice(&mut self, turn: u64, text: String, route: goal::Route) -> bool {
        if !self.current(turn) || self.voice.handsfree.is_none() {
            return false;
        }
        self.voice.speech_card = Some(Card {
            turn,
            text,
            route,
            created: Instant::now(),
        });
        true
    }

    fn reviewed_voice(&self, turn: u64) -> Option<&Card> {
        self.voice.speech_card.as_ref().filter(|card| {
            self.current(turn)
                && card.turn == turn
                && self.voice.handsfree.as_ref().is_some_and(Run::listening)
                && card.created.elapsed() < Duration::from_secs(30)
        })
    }

    pub(super) fn accept_spoken_question(
        &mut self,
        turn: u64,
        text: &str,
        extra: bool,
    ) -> Answer<()> {
        if extra
            || !self.settings.ready()
            || self.target.capture.is_some()
            || !self
                .reviewed_voice(turn)
                .is_some_and(|c| c.route == goal::Route::Ask && c.text == text)
        {
            return Err("Review the current question and choose what to share.");
        }
        // Retire the exact generation before leaving the local session. A
        // stopped mic cannot be restarted by a late renderer acknowledgment.
        let run = self.voice.handsfree.take().ok_or(LOST)?;
        if !run.current() {
            self.stop_all();
            return Err(LOST);
        }
        self.voice.speech_card = None;
        Ok(())
    }
}

pub(crate) fn panel_target(rt: &Runtime) -> Option<(u64, String, String)> {
    let s = lock_session(rt);
    if let Some((_, text)) = s.voice.handsfree.as_ref()?.partial(s.execution.active_id) {
        let preview: String = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(70)
            .collect();
        return Some((0, "Listening · Preview".into(), preview));
    }
    None
}

fn present(app: &AppHandle, rt: &Runtime, turn: u64, text: String, route: goal::Route) {
    if lock_session(rt).record_voice(turn, text, route) {
        let _ = notify(
            app,
            Update {
                phase: "resolved",
                turn,
                text: String::new(),
            },
        );
    }
}

pub(super) fn result(
    app: &AppHandle,
    rt: &Runtime,
    turn: u64,
    text: String,
    result: Answer<String>,
) {
    let message = result.unwrap_or_else(str::to_owned);
    present(app, rt, turn, text, goal::Route::Reply { message });
}

// The listener never waits for a WebView or an OS launch. Receipt ownership
// and the generation checks remain with the same native session as typed input.
fn timely(arrived: Instant) -> bool {
    arrived.elapsed() < MAX_DELAY
}
async fn dispatch(app: AppHandle, rt: Runtime, update: Update, arrived: Instant) {
    let Update { turn, text, .. } = update;
    if !timely(arrived) {
        return;
    }
    match goal::speech_route(&text) {
        Ok(goal::Route::Ask) => present(&app, &rt, turn, text, goal::Route::Ask),
        Ok(_) => {} // Local interruption was latched at the speech callback.
        Err(reason) => result(&app, &rt, turn, text, Err(reason)),
    }
}

fn notify(app: &AppHandle, update: Update) -> Answer<()> {
    app.emit_to("main", "handsfree:update", update)
        .map_err(|_| "The speech controls are unavailable.")
}

fn owns(session: &Session, signal: &Arc<Signal>) -> bool {
    session
        .voice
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
        if session.voice.handsfree.as_ref()?.lease.generation >= packet.generation {
            return None;
        }
        let mut run = session.voice.handsfree.take()?;
        // Planning consumes the listener, so the next scoped voice
        // request starts at generation one in a new listener.
        let first = run.lease.generation == 0 && packet.generation == 1;
        let guided = if first {
            session.target.guided.take()
        } else {
            None
        };
        // Only the first uninterrupted utterance can use the original hint.
        let candidate = if first {
            session.target.candidate.take()
        } else {
            None
        };
        // Retire pending work on speech onset without cancelling the
        // explicit sharing choice. A true Stop or Mute clears both.
        let sharing = session.voice.voice_scope.take();
        session.stop_all();
        session.voice.voice_scope = sharing;
        session.target.candidate = candidate;
        session.target.guided = guided;
        run.lease.generation = packet.generation;
        run.pending = Some(session.execution.active_id);
        run.onset = Some(packet.arrived);
        run.partial = None;
        run.transcribing = false;
        run.last_final = None;
        session.voice.handsfree = Some(run);
        return Some(Update {
            phase: "onset",
            turn: session.execution.active_id,
            text: String::new(),
        });
    }
    let run = session.voice.handsfree.as_mut()?;
    let turn = run.pending?;
    if session.execution.active_id != turn || packet.generation != run.lease.generation {
        return None;
    }
    run.partial = None;
    let (phase, text) = match packet.event {
        CommandEvent::Transcribing => {
            run.transcribing = true;
            ("transcribing", "Transcribing on this device…".into())
        }
        CommandEvent::Discarded => {
            run.pending = None;
            run.transcribing = false;
            session.target.guided = None;
            (
                "listening",
                "I couldn’t make out a complete command. Please repeat.".into(),
            )
        }
        CommandEvent::Partial(text) => {
            if run.transcribing || packet.arrived.elapsed() > Duration::from_millis(500) {
                return None;
            }
            if !text.trim().is_empty() && text.len() <= 1024 && !text.chars().any(char::is_control)
            {
                run.partial = Some((packet.arrived, text.clone()));
            }
            ("partial", text)
        }
        CommandEvent::Final(text) => {
            run.pending = None;
            run.transcribing = false;
            if packet.arrived.elapsed() > MAX_DELAY || text.trim().is_empty() || pause(&text) {
                session.target.guided = None;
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
    let mic = LocalSpeech::start(signal.accepting.clone(), signal.deadline, move |event| {
        sender.receive(&tx, event)
    })?;
    let (turn, target) = {
        let s = lock_session(rt);
        if !owns(&s, signal) || !signal.active() {
            return Ok(());
        }
        signal.ready.store(true, Ordering::Release);
        (
            s.execution.active_id,
            s.target
                .last_observation
                .as_ref()
                .map(|obs| obs.window.clone()),
        )
    };
    let _ = notify(
        app,
        Update {
            phase: "listening",
            turn,
            text: format!("Listening on this device · {}", mic.locale()),
        },
    );
    let mut check = Instant::now();
    while signal.active() {
        if check.elapsed() >= Duration::from_millis(500) {
            mic.check()?;
            if let Some(original) = &target {
                let fresh = Desktop.resolve_window(Scope::from(original))?;
                if fresh.title != original.title || fresh.app_name != original.app_name {
                    return Err("The selected window changed. Listening ended.");
                }
            }
            check = Instant::now();
        }
        focus::watch_utterance(rt);
        let packet = match rx.recv_timeout(Duration::from_millis(60)) {
            Ok(p) => p,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(LOST),
        };
        let arrived = packet.arrived;
        let update = apply(&mut lock_session(rt), signal, packet);
        let Some(update) = update else { continue };
        let valid = {
            let s = lock_session(rt);
            owns(&s, signal) && s.current(update.turn)
        };
        if valid {
            if update.phase == "final" {
                tauri::async_runtime::spawn(dispatch(app.clone(), rt.clone(), update, arrived));
                continue;
            }
            if update.phase == "onset" {
                overlay::hide(app);
                focus::remember_utterance(rt, update.turn, arrived);
            }
            let _ = notify(app, update);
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
        session.execution.active_id
    };
    let end = signal.end.get().copied().unwrap_or_else(|| match result {
        Err(reason) => End::Error(reason),
        Ok(()) if Instant::now() >= signal.deadline => End::Stop,
        Ok(()) => End::Error(LOST),
    });
    // Only a turn-tagged completion may reach the composer. A generic
    // session:stopped event could clear a later turn while this worker exits.
    if !lock_session(&rt).current(turn) {
        return;
    }
    overlay::hide(&app);
    let (phase, text) = match end {
        End::Stop => ("stopped", "Listening stopped."),
        End::Error(error) => {
            let mut s = lock_session(&rt);
            if s.current(turn) {
                s.execution.feedback = Some((Instant::now(), false));
            }
            drop(s);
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

fn begin_listening(s: &mut Session, expected_turn: u64, signal: Arc<Signal>) -> Answer<u64> {
    if !s.current(expected_turn) || s.voice.handsfree.is_some() || s.target.capture.is_some() {
        return Err("The request changed. Check the selected app and try again.");
    }
    let guide = s.completed_guide(expected_turn);
    let candidate = s.target.candidate.take();
    let turn = s.begin_turn()?;
    s.target.candidate = candidate;
    s.target.guided = guide;
    s.voice.handsfree = Some(Run::new(signal));
    Ok(turn)
}

pub(crate) fn start(app: &AppHandle, rt: &Runtime, expected_turn: u64) -> Answer<u64> {
    if smoke_requested() {
        return Err("Speech is disabled during smoke checks.");
    }
    let signal = Signal::new();
    let turn = begin_listening(&mut lock_session(rt), expected_turn, signal.clone())?;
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
    s.voice.voice_scope = None;
    if let Some(run) = s.voice.handsfree.take() {
        s.voice.speech_card = None;
        // Retire any queued transcript. Mute does not cancel a distinct turn
        // already accepted by the router. Stop always invalidates everything.
        if !run.current()
            || run.pending == Some(s.execution.active_id)
            || run
                .last_final
                .is_some_and(|(_, id)| id == s.execution.active_id)
        {
            s.stop_all();
        } else {
            run.lease.signal.muted.store(true, Ordering::Release);
        }
    }
    s.execution.active_id
}

#[cfg(test)]
mod voice_trial;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires pinned Whisper weights and local synthetic PCM. Run npm run bench:offline-voice."]
    fn offline_voice_benchmark() {
        super::voice_trial::run();
    }

    fn fixture() -> (Session, Arc<Signal>) {
        let mut s = Session::new();
        let signal = Signal::new();
        s.voice.handsfree = Some(Run::new(signal.clone()));
        (s, signal)
    }

    fn packet(signal: &Signal, event: CommandEvent) -> Packet {
        let (tx, rx) = mpsc::sync_channel(1);
        signal.receive(&tx, event);
        rx.try_recv().unwrap()
    }

    fn final_question() -> (Session, Arc<Signal>, Update) {
        let (mut s, signal) = fixture();
        signal.ready.store(true, Ordering::Release);
        s.settings = Arc::new(Settings {
            model: "local-test".into(),
            base: "http://localhost:9876/v1".into(),
            ..Settings::default()
        });
        apply(&mut s, &signal, packet(&signal, CommandEvent::Onset)).unwrap();
        let final_text = apply(
            &mut s,
            &signal,
            packet(
                &signal,
                CommandEvent::Final("Why is format not available?".into()),
            ),
        )
        .unwrap();
        (s, signal, final_text)
    }

    #[tokio::test]
    async fn native_final_routes_without_a_webview_and_rejects_a_late_or_superseded_turn() {
        let (s, signal, question) = final_question();
        let rt = Arc::new(Mutex::new(s));
        let route = goal::speech_route(&question.text).unwrap();
        assert_eq!(route, goal::Route::Ask);
        assert!(!timely(Instant::now() - MAX_DELAY));
        let mut s = lock_session(&rt);
        assert!(s.record_voice(question.turn, question.text.clone(), route));
        assert!(
            s.reviews.pending_action.is_none()
                && s.execution.in_flight.is_none()
                && s.history.is_empty()
        );
        assert_eq!(s.voice.speech_card.as_ref().unwrap().text, question.text);
        // The onset is on the callback thread, the worker has not seen it yet.
        let _ = packet(&signal, CommandEvent::Onset);
        assert!(s
            .accept_spoken_question(question.turn, &question.text, false)
            .is_err());
        assert!(!s.record_voice(question.turn, question.text, goal::Route::Ask));
    }

    #[test]
    fn spoken_window_requires_a_current_review_and_is_revoked_by_onset_or_blur() {
        let candidate = || {
            focus::Candidate::capture(&[super::super::assist::tests::target()], 80, Instant::now())
        };
        for mode in 0..4 {
            let (mut s, signal, question) = final_question();
            s.target.candidate = candidate();
            let turn = question.turn;
            assert!(s.window_hint().is_none());
            assert!(s.record_voice(turn, question.text.clone(), goal::Route::Ask));
            let token = s.window_hint().unwrap().token;
            assert!(s.spoken_candidate(turn, token + 1).is_err());
            assert!(s.spoken_candidate(turn + 1, token).is_err());
            assert!(s.spoken_candidate(turn, token).is_ok());
            assert!(s.scope().is_none() && s.target.last_observation.is_none());
            match mode {
                0 => {
                    let _ = packet(&signal, CommandEvent::Onset);
                }
                1 => s.voice.speech_card.as_mut().unwrap().created -= Duration::from_secs(31),
                2 => s.target.candidate = candidate(),
                _ => {
                    s.accept_spoken_question(turn, &question.text, false)
                        .unwrap();
                    let hint = s.target.candidate.take();
                    let id = s.begin_turn().unwrap();
                    s.target.candidate = hint;
                    assert!(s.check_spoken_target(id, token).is_ok());
                    s.clear_suggestion();
                    assert!(s.check_spoken_target(id, token).is_err());
                }
            }
            assert!(s.spoken_candidate(turn, token).is_err());
            assert!(s.scope().is_none() && s.reviews.pending_tool.is_none());
        }
    }

    fn completed_report() -> (Session, u64) {
        let mut s = Session::new();
        let turn = s.begin_turn().unwrap();
        let window = assist::tests::target();
        let bounds = Rect {
            x: -720.,
            y: 120.,
            width: 240.,
            height: 30.,
        };
        let frame = WindowObservation {
            window: window.clone(),
            revision: 1,
            captured_at_ms: 0,
            cursor: None,
            semantic_available: true,
            elements: vec![native::UiElement {
                id: "row-a".into(),
                role: "AXRow".into(),
                label: "Blue Report".into(),
                enabled: true,
                value: None,
                bounds,
            }],
        };
        let guide = Plan::GuideElement {
            element_id: "row-a".into(),
            label: "Blue".into(),
            instruction: "Here.".into(),
        };
        s.target.active_marks = build_marks(&guide, Some(&frame), 1, DEFAULT_INK).0;
        s.target.guided = Some(
            assist::Reference::capture(
                &frame,
                "row-a",
                &[("Blue Report".into(), bounds)],
                |_, _| Ok((bounds, 7)),
            )
            .unwrap(),
        );
        s.target.selected_window = Some(Scope::from(&window));
        s.target.last_observation = Some(frame);
        s.push_history("Wait, the blue one.", "Guided Blue Report".into());
        (s, turn)
    }

    #[test]
    fn only_a_current_completed_guide_keeps_the_original_typed_window_return() {
        for case in 0..5 {
            let (mut s, turn) = completed_report();
            let mut w = s.target.last_observation.as_ref().unwrap().window.clone();
            w.is_focused = true;
            if case == 1 {
                w.title.push_str(" changed");
            }
            let captured = Instant::now() - Duration::from_secs(if case == 2 { 31 } else { 1 });
            s.target.candidate = focus::Candidate::capture(&[w], 99999, captured);
            assert!(s.target.candidate.is_some());
            if case == 3 {
                s.clear_suggestion();
            }
            s.interrupt_for_edit((case != 4).then_some(turn));
            assert_eq!(s.target.candidate.is_some(), case == 0);
            assert!(s.target.suggestion.is_none() && s.reviews.pending_tool.is_none());
            s.stop_all();
            assert!(s.target.candidate.is_none());
        }
    }

    #[test]
    fn completed_guide_is_only_a_constraint_for_the_next_voice_or_typed_request() {
        let (mut s, turn) = completed_report();
        let signal = Signal::new();
        signal.ready.store(true, Ordering::Release);
        begin_listening(&mut s, turn, signal.clone()).unwrap();
        apply(&mut s, &signal, packet(&signal, CommandEvent::Onset)).unwrap();
        let request = apply(
            &mut s,
            &signal,
            packet(&signal, CommandEvent::Final("Select it.".into())),
        )
        .unwrap();
        assert_eq!(request.text, "Select it.");
        assert!(s.target.guided.is_some() && s.target.active_marks.is_empty());
        assert!(s.reviews.pending_tool.is_none() && s.reviews.pending_action.is_none());
        apply(&mut s, &signal, packet(&signal, CommandEvent::Onset)).unwrap();
        assert!(s.target.guided.is_none());

        let (mut s, turn) = completed_report();
        s.interrupt_for_edit(Some(turn));
        assert!(
            s.target.guided.is_some()
                && s.reviews.pending_tool.is_none()
                && s.target.active_marks.is_empty()
        );
        s.interrupt_for_edit(None);
        assert!(s.target.guided.is_none());

        for mode in 0..3 {
            let (mut s, turn) = completed_report();
            match mode {
                0 => s.interrupt_for_edit(Some(turn + 1)),
                1 => s.interrupt_for_edit(None),
                _ => {
                    s.reviews.pending_tool = Some(assist::PendingTool {
                        tool: agent::WindowTool::SelectRow {
                            element_id: "row-a".into(),
                        },
                        expires: Instant::now() + Duration::from_secs(30),
                    });
                    s.interrupt_for_edit(Some(turn));
                }
            }
            assert!(s.target.guided.is_none() && s.reviews.pending_tool.is_none());
        }
    }

    #[test]
    fn voice_window_consent_survives_onset_but_never_stop_or_retargeting() {
        for mode in 0..6 {
            let (mut s, turn) = completed_report();
            let w = s.target.last_observation.as_ref().unwrap().window.clone();
            s.voice.voice_scope = Some(VoiceScope {
                id: turn,
                planner: Arc::downgrade(&s.settings),
                window: SpeechWindow {
                    id: w.id,
                    pid: w.pid,
                    title: w.title,
                    app_name: w.app_name,
                },
            });
            let signal = Signal::new();
            signal.ready.store(true, Ordering::Release);
            begin_listening(&mut s, turn, signal.clone()).unwrap();
            apply(&mut s, &signal, packet(&signal, CommandEvent::Onset)).unwrap();
            assert_eq!(s.voice_grant(), Some(turn));
            match mode {
                0 => s.stop_all(),
                1 => s.target.selected_window = None,
                2 => s
                    .target
                    .last_observation
                    .as_mut()
                    .unwrap()
                    .window
                    .title
                    .push('!'),
                3 => s.settings = Arc::new(Settings::default()),
                4 => s.target.last_observation.as_mut().unwrap().window.pid += 1,
                _ => {
                    let rt = Arc::new(Mutex::new(s));
                    mute(&rt);
                    assert!(lock_session(&rt).voice_grant().is_none());
                    continue;
                }
            }
            assert!(s.voice_grant().is_none());
        }
    }

    #[test]
    fn expired_speech_review_cannot_reappear_in_a_new_snapshot() {
        let (mut s, _signal, question) = final_question();
        let id = question.turn;
        assert!(s.record_voice(id, question.text, goal::Route::Ask));
        assert!(s.visible_voice().is_some());
        s.voice.speech_card.as_mut().unwrap().created -= Duration::from_secs(31);
        assert!(s.visible_voice().is_none());
    }

    #[test]
    fn one_shot_question_requires_the_exact_reviewed_transcript_and_no_attachments() {
        let (mut s, signal, question) = final_question();
        let turn = question.turn;
        let text = question.text;
        assert!(s.accept_spoken_question(turn, &text, false).is_err());
        s.record_voice(turn, text.clone(), goal::Route::Ask);
        assert!(s
            .accept_spoken_question(turn, "another question", false)
            .is_err());
        assert!(s.accept_spoken_question(turn, &text, true).is_err());
        assert!(s.accept_spoken_question(turn + 1, &text, false).is_err());
        assert!(signal.active());
        s.accept_spoken_question(turn, &text, false).unwrap();
        assert!(!signal.active());
        assert!(s.voice.handsfree.is_none() && s.voice.speech_card.is_none());
        assert!(s.accept_spoken_question(turn, &text, false).is_err());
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
        assert!(s.reviews.pending_action.is_none());
        assert!(s.history.is_empty());
    }

    #[test]
    fn onset_interrupts_before_receiving_worker_is_scheduled() {
        let (mut s, voice) = fixture();
        let turn = s.begin_turn().unwrap();
        s.arm_launch(turn, "Example".into()).unwrap();
        let lease = s.voice.handsfree.as_ref().unwrap().lease();
        let onset = packet(&voice, CommandEvent::Onset);
        assert!(!lease.current());
        assert!(!s.current(turn));
        assert!(s.reviews.pending_action.is_some());
        let update = apply(&mut s, &voice, onset).unwrap();
        assert!(s.reviews.pending_action.is_none());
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
            assert!(!s.voice.handsfree.as_ref().unwrap().current());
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
        s.voice.handsfree = Some(Run::new(replacement.clone()));
        let current = s.execution.active_id;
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
            assert!(lock_session(&rt).voice.handsfree.is_none());
        }
    }
}
