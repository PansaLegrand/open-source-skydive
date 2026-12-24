//! One explicitly started, on-device speech session. A recognized command is
//! untrusted text bound to a turn. Only the host router can propose an effect.
use super::*;
mod activity;
use crate::voice::{CommandEvent, LocalSpeech};
pub(crate) use activity::Activity;
use activity::Event;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, SyncSender},
    OnceLock,
};

const LIMIT: Duration = Duration::from_secs(600);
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
    diagnostics: bool,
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

fn window_safe_for_listening(original: &WindowInfo, fresh: &WindowInfo) -> bool {
    Scope::from(original) == Scope::from(fresh)
        && fresh.app_name == original.app_name
        && !native::privacy::sensitive(&fresh.title)
        && !native::privacy::sensitive(&fresh.app_name)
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
            diagnostics: activity::take_trace(),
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
    meter: activity::MeterState,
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
            meter: Default::default(),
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
    pub(super) fn stopping(&self) -> bool {
        !self.lease.signal.active()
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
            return Err("This spoken request changed or expired. Speak again.");
        }
        // Retire the exact generation before leaving the local session. A
        // stopped mic cannot be restarted by a late renderer acknowledgment.
        let run = self.voice.handsfree.take().ok_or(LOST)?;
        if !run.current() {
            self.stop_all();
            return Err(LOST);
        }
        self.voice.speech_card = None;
        run.lease.signal.trace(Event::Accepted);
        Ok(())
    }
}

pub(crate) fn panel_target(rt: &Runtime) -> Option<(u64, String, String)> {
    let s = lock_session(rt);
    let h = s.voice.handsfree.as_ref()?;
    if !h.current() || !h.listening() {
        return None;
    }
    let (heading, words) =
        if let Some(card) = s.visible_voice().filter(|c| c.route == goal::Route::Ask) {
            ("Heard · Click to review", card.text.as_str())
        } else {
            ("Listening · Preview", h.partial(s.execution.active_id)?.1)
        };
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut preview = words.chars().take(70).collect::<String>();
    if preview.len() < words.len() {
        preview.push('…');
    }
    Some((0, heading.into(), preview))
}

fn present(app: &AppHandle, rt: &Runtime, turn: u64, text: String, route: goal::Route) {
    let signal = {
        let mut s = lock_session(rt);
        if !s.record_voice(turn, text, route) {
            return;
        }
        s.voice
            .handsfree
            .as_ref()
            .map(|run| run.lease.signal.clone())
    };
    if let Some(signal) = signal {
        signal.trace(Event::Review);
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
        Err(reason) => present(
            &app,
            &rt,
            turn,
            text,
            goal::Route::InputError {
                message: reason.into(),
            },
        ),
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
        run.meter = Default::default();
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
            run.meter.unclear = Some(Instant::now());
            run.pending = None;
            run.transcribing = false;
            session.target.guided = None;
            ("listening", "Incomplete speech. Listening…".into())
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
    // The engine starting does not prove we have received any audio.
    mic.wait_for_audio(signal.deadline)?;
    let (turn, mut target) = {
        let s = lock_session(rt);
        if !owns(&s, signal) || !signal.active() {
            return mic.check_delivery();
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
    signal.trace(Event::Ready);
    let mut reporter = activity::Reporter::default();
    let mut check = Instant::now();
    while signal.active() {
        reporter.poll(rt, app, signal, &mic);
        if check.elapsed() >= Duration::from_millis(500) {
            mic.check()?;
            if let Some(original) = &target {
                let ok = Desktop
                    .resolve_window(Scope::from(original))
                    .is_ok_and(|fresh| window_safe_for_listening(original, &fresh));
                if !ok {
                    let mut s = lock_session(rt);
                    if s.voice.voice_scope.is_some() {
                        return Err("The selected window changed. Listening ended.");
                    }
                    if s.target
                        .last_observation
                        .as_ref()
                        .is_some_and(|obs| Scope::from(&obs.window) == Scope::from(original))
                    {
                        s.target.selected_window = None;
                        s.target.last_observation = None;
                    }
                    target = None;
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
        match &packet.event {
            CommandEvent::Onset => signal.trace(Event::Speech),
            CommandEvent::Transcribing => signal.trace(Event::Decoding),
            CommandEvent::Discarded => signal.trace(Event::Discarded),
            CommandEvent::Partial(_) => signal.trace(Event::Preview),
            CommandEvent::Final(_) => signal.trace(Event::Final),
            CommandEvent::Error(_) => {}
        }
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
                super::warm_selected_window(rt);
            } else if update.phase == "transcribing" {
                super::warm_selected_window(rt);
            }
            let _ = notify(app, update);
        }
    }
    mic.check_delivery()
}

impl Session {
    pub(super) fn voice_failure(&self) -> Option<&'static str> {
        self.execution
            .voice_error
            .filter(|(turn, _)| {
                self.current(*turn) && self.voice.handsfree.is_none() && self.voice.live.is_none()
            })
            .map(|(_, reason)| reason)
    }
    fn record_voice_failure(&mut self, turn: u64, reason: &'static str) -> bool {
        if !self.current(turn) || self.voice.handsfree.is_some() || self.voice.live.is_some() {
            return false;
        }
        self.execution.voice_error = Some((turn, reason));
        self.execution.feedback = Some((Instant::now(), false));
        true
    }
}

pub(crate) fn failure(app: &AppHandle, rt: &Runtime, turn: u64, reason: &'static str) {
    if lock_session(rt).record_voice_failure(turn, reason) {
        let _ = notify(
            app,
            Update {
                phase: "error",
                turn,
                text: reason.into(),
            },
        );
    }
}

fn run(app: AppHandle, rt: Runtime, signal: Arc<Signal>) {
    // Dropping LocalSpeech disables the tap. This happens outside the mutex.
    let result = listen(&app, &rt, &signal);
    signal.trace(Event::Ended);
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
        End::Error(error) => return failure(&app, &rt, turn, error),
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
    crate::voice::native_tts_stop();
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
mod tests;
