//! English on-device commands. All raw audio lives in bounded volatile buffers.
//! No transcript authorizes a mutation. The session owner validates every action.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
pub enum CommandEvent {
    Onset,
    Transcribing,
    Discarded,
    Partial(String),
    Final(String),
    Error(&'static str),
}

pub struct LocalSpeech {
    meter: Arc<super::level::Meter>,
    accepting: Arc<AtomicBool>,
    locale: String,
    #[cfg(any(target_os = "macos", windows))]
    _microphone: super::Microphone,
    _offline: Option<super::offline::Pipeline>,
}

#[cfg(any(target_os = "macos", test))]
const NO_MODEL: &str = "No on-device English recognizer is available. In System Settings → Keyboard → Dictation → Languages, select an English region, then retry. You can still type.";

#[cfg(any(target_os = "macos", test))]
const UNAVAILABLE: &str =
    "On-device English recognition is temporarily unavailable. Retry or type your request.";

#[cfg(any(target_os = "macos", test))]
fn unavailable_reason(status: i32) -> Option<&'static str> {
    match status {
        0 => None,
        1 => Some("Local voice needs the packaged Mac app. Typed commands are available."),
        2 => Some(NO_MODEL),
        3 => Some("Speech Recognition is blocked. Check System Settings > Privacy & Security > Speech Recognition."),
        4 => Some("Microphone access is blocked. Check System Settings > Privacy & Security > Microphone."),
        5 => Some(UNAVAILABLE),
        _ => Some("Local voice is unavailable. Use a typed command."),
    }
}

impl LocalSpeech {
    pub(crate) fn take_level(&self) -> u8 {
        self.meter.take()
    }
    pub fn engine() -> Option<&'static str> {
        if cfg!(any(target_os = "macos", windows)) && skydive_local_asr::available() {
            let tier = skydive_local_asr::active_tier();
            if skydive_local_asr::available_for(tier) {
                Some(tier.engine_label())
            } else {
                Some(skydive_local_asr::ModelTier::Base.engine_label())
            }
        } else if cfg!(target_os = "macos") {
            Some("Apple Speech")
        } else {
            None
        }
    }
    pub fn unavailable() -> Option<&'static str> {
        if cfg!(any(target_os = "macos", windows)) && skydive_local_asr::available() {
            return super::offline::unavailable();
        }
        Self::check_locale(None)
    }

    /// Report the tag of the actual recognizer prepared for this session.
    pub fn locale(&self) -> &str {
        &self.locale
    }

    pub(crate) fn wait_for_audio(&self, deadline: std::time::Instant) -> Result<(), &'static str> {
        #[cfg(target_os = "macos")]
        {
            let started = std::time::Instant::now();
            while !self._microphone.has_audio() {
                self.check_delivery()?;
                if !self.accepting.load(Ordering::Acquire) || std::time::Instant::now() >= deadline
                {
                    return Err("Stopped.");
                }
                if started.elapsed() >= std::time::Duration::from_secs(3) {
                    return Err("No audio arrived. Check the microphone in System Settings → Sound → Input.");
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = deadline;
        self.check_delivery()
    }
    pub(crate) fn check_delivery(&self) -> Result<(), &'static str> {
        #[cfg(target_os = "macos")]
        self._microphone.check_delivery()?;
        Ok(())
    }
    pub fn check(&self) -> Result<(), &'static str> {
        self.check_delivery()?;
        if let Some(run) = &self._offline {
            return run.check();
        }
        match Self::check_locale(Some(self.locale())) {
            None => Ok(()),
            Some(reason) => Err(reason),
        }
    }

    fn check_locale(locale: Option<&str>) -> Option<&'static str> {
        #[cfg(target_os = "macos")]
        {
            unsafe extern "C" {
                fn skydive_speech_check(locale: *const u8, count: usize) -> i32;
            }
            let (ptr, count) = locale.map_or((std::ptr::null(), 0), |s| (s.as_ptr(), s.len()));
            // SAFETY: nil requests discovery. Otherwise, Swift reads exactly
            // count bytes synchronously and never retains this borrowed string.
            let status = unsafe { skydive_speech_check(ptr, count) };
            if status == 2 && locale.is_some() {
                return Some("This session’s English speech model is no longer available. Restart listening or type your request.");
            }
            unavailable_reason(status)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = locale;
            Some("Keep ggml-base.bin beside the app to enable local voice.")
        }
    }

    pub fn start(
        accepting: Arc<AtomicBool>,
        deadline: std::time::Instant,
        send: impl Fn(CommandEvent) + Send + Sync + 'static,
    ) -> Result<Self, &'static str> {
        if !accepting.load(Ordering::Acquire) || std::time::Instant::now() >= deadline {
            return Err("Stopped.");
        }
        #[cfg(any(target_os = "macos", windows))]
        if skydive_local_asr::available() {
            let stream =
                super::offline::Pipeline::start(accepting.clone(), deadline, Arc::new(send))?;
            let locale = stream.locale_label().to_owned();
            let input = stream.input();
            let meter = Arc::new(super::level::Meter::default());
            let peak = meter.clone();
            let mic = super::Microphone::start_guarded(
                Some((accepting.clone(), deadline)),
                move |pcm| {
                    peak.observe(&pcm);
                    input.push(&pcm)
                },
            )?;
            #[cfg(target_os = "macos")]
            mic.check_delivery()?;
            if !accepting.load(Ordering::Acquire) || std::time::Instant::now() >= deadline {
                return Err("Stopped.");
            }
            stream.started();
            return Ok(Self {
                meter,
                accepting,
                locale,
                _microphone: mic,
                _offline: Some(stream),
            });
        }
        #[cfg(target_os = "macos")]
        {
            mac::start(accepting, deadline, Arc::new(send))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (accepting, deadline, send);
            Err("Install the app with the local Whisper model or type a request.")
        }
    }
}

impl Drop for LocalSpeech {
    fn drop(&mut self) {
        self.accepting.store(false, Ordering::Release);
    }
}

pub(crate) mod events {
    use super::*;
    #[cfg(any(target_os = "macos", test))]
    use skydive_realtime_session::AdaptiveVad;
    use std::sync::Mutex;
    pub type Output = Arc<dyn Fn(CommandEvent) + Send + Sync>;
    #[cfg(any(target_os = "macos", test))]
    #[derive(Default)]
    pub struct Segmenter {
        vad: AdaptiveVad,
        active: bool,
        quiet: usize,
    }
    #[cfg(any(target_os = "macos", test))]
    #[derive(PartialEq, Eq, Clone, Copy, Debug)]
    pub enum Kind {
        Begin,
        Feed,
        End,
        Idle,
    }
    #[cfg(any(target_os = "macos", test))]
    impl Segmenter {
        #[cfg(target_os = "macos")]
        pub fn last_voiced(&self) -> bool {
            self.vad.is_voiced()
        }
        pub fn push(&mut self, pcm: &[i16; 320]) -> Kind {
            if self.vad.observe(pcm) {
                self.quiet = 0;
                if !self.active {
                    self.active = true;
                    return Kind::Begin;
                }
            } else if !self.active {
                return Kind::Idle;
            } else {
                self.quiet += 1;
                if self.quiet >= 30 {
                    self.active = false;
                    return Kind::End;
                }
            }
            Kind::Feed
        }
    }

    // Serialize emission with the generation check: a prior final cannot land
    // after the user has started correcting it. The host callback must not block.
    #[derive(Default)]
    struct State {
        generation: u64,
        closed: bool,
        terminal: bool,
    }
    pub struct Gate {
        state: Mutex<State>,
        pub accepting: Arc<AtomicBool>,
        send: Output,
    }
    impl Gate {
        pub fn new(accepting: Arc<AtomicBool>, send: Output) -> Self {
            Self {
                state: Mutex::default(),
                accepting,
                send,
            }
        }
        pub fn begin(&self) -> u64 {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !s.closed && self.accepting.load(Ordering::Acquire) {
                s.generation += 1;
                s.terminal = false;
                (self.send)(CommandEvent::Onset);
            }
            s.generation
        }
        pub fn current(&self, generation: u64) -> bool {
            let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            self.accepting.load(Ordering::Acquire)
                && !s.closed
                && !s.terminal
                && generation != 0
                && s.generation == generation
        }
        pub fn emit(&self, generation: u64, event: CommandEvent) {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if s.closed || !self.accepting.load(Ordering::Acquire) {
                return;
            }
            // Only stream failures use generation zero. A decoder error must
            // still belong to the live utterance when it acquires this lock.
            let error = matches!(event, CommandEvent::Error(_));
            if generation == 0 {
                if !error {
                    return;
                }
            } else if s.terminal || generation != s.generation {
                return;
            }
            s.closed = error;
            s.terminal = matches!(event, CommandEvent::Final(_) | CommandEvent::Discarded);
            (self.send)(event);
            if error {
                // The receiver must see the failure before its input is retired.
                self.accepting.store(false, Ordering::Release);
            }
        }
    }
}

#[cfg(any(target_os = "macos", test))]
mod apple {
    use super::{events::Gate, CommandEvent};

    pub(super) const FAILED: &str =
        "On-device recognition failed. Check local English speech support and try again.";

    // Keep this protocol in sync with TranscriptSlot.poll in LocalSpeech.swift.
    // A negative status is never a byte count. Unknown statuses fail closed.
    fn decode(n: i32, last: u8, buf: &[u8]) -> Result<Option<CommandEvent>, &'static str> {
        match (n, last) {
            (-2, 0) => return Ok(Some(CommandEvent::Discarded)),
            (0, 0) => return Ok(None),
            (1..=2048, 0 | 1) => {}
            _ => return Err(FAILED),
        }
        let len = usize::try_from(n).map_err(|_| FAILED)?;
        let bytes = buf.get(..len).ok_or(FAILED)?;
        let text = std::str::from_utf8(bytes).map_err(|_| FAILED)?.trim();
        Ok(match (last, text.is_empty()) {
            (0, true) => None,
            (0, false) => Some(CommandEvent::Partial(text.to_owned())),
            (_, true) => Some(CommandEvent::Discarded),
            (_, false) => Some(CommandEvent::Final(text.to_owned())),
        })
    }

    // A recognizer may finish before the local quiet window. Hold its final
    // until End, and retire it on noise, a correction or a terminal status.
    #[derive(Default)]
    pub(super) struct Utterance {
        pub(super) generation: u64,
        pub(super) draining: bool,
        held: Option<String>,
    }

    impl Utterance {
        pub(super) fn begin(&mut self, gate: &Gate, id: u64) -> bool {
            if id <= self.generation || !gate.current(id) {
                return false;
            }
            *self = Self {
                generation: id,
                ..Self::default()
            };
            true
        }

        pub(super) fn has_final(&self) -> bool {
            self.held.is_some()
        }

        pub(super) fn continued(&mut self, gate: &Gate, voiced: bool) -> bool {
            if voiced && self.held.take().is_some() {
                gate.emit(self.generation, CommandEvent::Discarded);
                return true;
            }
            false
        }

        pub(super) fn receive(&mut self, gate: &Gate, n: i32, last: u8, buf: &[u8]) {
            let id = self.generation;
            if !gate.current(id) {
                return;
            }
            match decode(n, last, buf) {
                Ok(Some(CommandEvent::Final(text))) => self.held = Some(text),
                Ok(Some(CommandEvent::Discarded)) => {
                    self.held = None;
                    gate.emit(id, CommandEvent::Discarded);
                    return;
                }
                Ok(Some(event)) => gate.emit(id, event),
                Ok(None) => {}
                Err(reason) => {
                    self.held = None;
                    gate.emit(id, CommandEvent::Error(reason));
                    return;
                }
            }
            if self.draining {
                if let Some(text) = self.held.take() {
                    gate.emit(id, CommandEvent::Final(text));
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::apple::{Utterance, FAILED};
    use super::{events::*, *};
    use std::{
        collections::VecDeque,
        ffi::c_void,
        ptr::NonNull,
        sync::{mpsc, Mutex},
        time::{Duration, Instant},
    };
    type Pcm = [i16; 320];
    type Block = (u64, Kind, bool, Pcm);

    unsafe extern "C" {
        fn skydive_speech_prepare(raw: *mut *mut c_void, locale: *mut u8, capacity: usize) -> i32;
        fn skydive_speech_authorize_mic() -> bool;
        fn skydive_speech_begin(raw: *mut c_void) -> bool;
        fn skydive_speech_append(raw: *mut c_void, samples: *const i16) -> bool;
        fn skydive_speech_end(raw: *mut c_void);
        fn skydive_speech_poll(
            raw: *mut c_void,
            buf: *mut u8,
            capacity: usize,
            is_final: *mut u8,
        ) -> i32;
        fn skydive_speech_release(raw: *mut c_void);
    }

    struct Recognizer(NonNull<c_void>);
    // SAFETY: The handle is moved once from the startup worker to the single
    // recognition worker. Swift task callbacks only write to a locked mailbox.
    unsafe impl Send for Recognizer {}
    impl Drop for Recognizer {
        fn drop(&mut self) {
            // SAFETY: No other Rust owner exists or retains this handle.
            unsafe { skydive_speech_release(self.0.as_ptr()) }
        }
    }
    impl Recognizer {
        fn new() -> Result<(Self, String), &'static str> {
            let mut ptr = std::ptr::null_mut();
            let mut tag = [0u8; 5];
            // SAFETY: Both output slots remain valid for synchronous
            // preparation. Swift writes the five-byte en-XX tag on success.
            let status = unsafe { skydive_speech_prepare(&mut ptr, tag.as_mut_ptr(), tag.len()) };
            let failure = match status {
                1 => "Open the packaged macOS app with microphone and speech descriptions.",
                2 => NO_MODEL,
                3 => "Speech permission request timed out. Try again.",
                4 => "Allow Speech Recognition in System Settings → Privacy & Security.",
                5 => UNAVAILABLE,
                _ => FAILED,
            };
            let recognizer = Self(NonNull::new(ptr).ok_or(failure)?);
            if status != 0
                || !tag.starts_with(b"en-")
                || !tag[3..].iter().all(u8::is_ascii_uppercase)
            {
                return Err(failure);
            }
            let locale = std::str::from_utf8(&tag).map_err(|_| FAILED)?;
            Ok((recognizer, locale.to_owned()))
        }
        fn append(&self, pcm: &Pcm) -> Result<(), &'static str> {
            // SAFETY: Swift synchronously copies exactly 320 signed samples.
            if unsafe { skydive_speech_append(self.0.as_ptr(), pcm.as_ptr()) } {
                Ok(())
            } else {
                Err(FAILED)
            }
        }
        fn poll(&self, utterance: &mut Utterance, gate: &Gate) {
            let mut buf = [0u8; 2048];
            let mut last = 0;
            // SAFETY: Swift writes no more than capacity and does not retain these buffers.
            let n = unsafe {
                skydive_speech_poll(self.0.as_ptr(), buf.as_mut_ptr(), buf.len(), &mut last)
            };
            utterance.receive(gate, n, last, &buf);
        }
        fn listen(self, rx: mpsc::Receiver<Block>, gate: &Gate) -> Result<(), &'static str> {
            let mut lead: VecDeque<Pcm> = VecDeque::with_capacity(10);
            let mut active = None;
            let mut utterance = Utterance::default();
            while gate.accepting.load(Ordering::Acquire) {
                let (generation, kind, is_voiced, pcm) = match rx
                    .recv_timeout(Duration::from_secs(2))
                {
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(_) => {
                        return Err("Microphone input stopped. Check the selected input device.")
                    }
                    Ok(input) => input,
                };
                if kind == Kind::Begin {
                    if !utterance.begin(gate, generation) {
                        continue;
                    }
                    active = Some(Instant::now());
                    // SAFETY: Owned recognizer, separate mailbox for each Begin.
                    if !unsafe { skydive_speech_begin(self.0.as_ptr()) } {
                        return Err(FAILED);
                    }
                    for frame in lead.drain(..) {
                        self.append(&frame)?
                    }
                }
                if generation != utterance.generation {
                    continue;
                }
                if kind == Kind::Idle {
                    if lead.len() == 10 {
                        lead.pop_front();
                    }
                    lead.push_back(pcm);
                }
                let Some(start) = active else { continue };
                if !gate.current(generation) {
                    active = None;
                    continue;
                }
                if start.elapsed() > Duration::from_secs(16) {
                    return Err("Command timed out. Try a shorter phrase.");
                }
                // Apple can close an utterance before the local quiet window.
                // A later voiced block could negate it: never emit a stale prefix.
                if utterance.continued(gate, is_voiced) {
                    active = None;
                    continue;
                }
                if kind != Kind::Idle && !utterance.has_final() {
                    self.append(&pcm)?
                }
                if kind == Kind::End {
                    utterance.draining = true;
                    // SAFETY: Called once for a live task from the sole worker.
                    unsafe { skydive_speech_end(self.0.as_ptr()) }
                }
                self.poll(&mut utterance, gate);
                if !gate.current(generation) {
                    active = None;
                }
            }
            Ok(())
        }
    }

    pub fn start(
        accepting: Arc<AtomicBool>,
        deadline: Instant,
        send: Output,
    ) -> Result<LocalSpeech, &'static str> {
        if !accepting.load(Ordering::Acquire) || Instant::now() >= deadline {
            return Err("Stopped.");
        }
        let (recognizer, locale) = Recognizer::new()?;
        if !accepting.load(Ordering::Acquire) || Instant::now() >= deadline {
            return Err("Stopped.");
        }
        // SAFETY: Called on a blocking worker after checking the usage strings.
        if !unsafe { skydive_speech_authorize_mic() } {
            return Err("Allow microphone access in System Settings → Privacy & Security.");
        }
        if !accepting.load(Ordering::Acquire) || Instant::now() >= deadline {
            return Err("Stopped.");
        }
        let gate = Arc::new(Gate::new(accepting.clone(), send));
        // Keep the recognizer off the onset path even during cold model load.
        let (tx, rx) = mpsc::sync_channel::<Block>(25);
        let input_gate = gate.clone();
        let state = Mutex::new((Segmenter::default(), 0));
        let meter = Arc::new(super::super::level::Meter::default());
        let peak = meter.clone();
        let mic = super::super::Microphone::start_guarded(
            Some((accepting.clone(), deadline)),
            move |pcm| {
                if !input_gate.accepting.load(Ordering::Acquire) {
                    return;
                }
                peak.observe(&pcm);
                let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
                let kind = state.0.push(&pcm);
                let is_voiced = state.0.last_voiced();
                if kind == Kind::Begin {
                    state.1 = input_gate.begin()
                }
                if tx.try_send((state.1, kind, is_voiced, pcm)).is_err() {
                    input_gate.emit(
                        0,
                        CommandEvent::Error("Speech input overrun. Restart voice commands."),
                    );
                }
            },
        )?;
        if !accepting.load(Ordering::Acquire) || Instant::now() >= deadline {
            return Err("Stopped.");
        }
        std::thread::Builder::new()
            .name("on-device-speech".into())
            .spawn(move || {
                if let Err(reason) = recognizer.listen(rx, &gate) {
                    gate.emit(0, CommandEvent::Error(reason));
                }
            })
            .map_err(|_| "Could not start speech processing.")?;
        Ok(LocalSpeech {
            meter,
            accepting,
            locale,
            _microphone: mic,
            _offline: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{events::*, *};
    use std::sync::mpsc::{channel, Receiver};

    fn fixture() -> (Gate, Receiver<CommandEvent>) {
        let (tx, rx) = channel();
        let gate = Gate::new(
            Arc::new(AtomicBool::new(true)),
            Arc::new(move |e| tx.send(e).unwrap()),
        );
        (gate, rx)
    }

    #[test]
    fn quiet_correction_after_a_loud_command_starts_a_new_segment() {
        let mut s = Segmenter::default();
        assert_eq!(s.push(&[2400; 320]), Kind::Begin);
        for _ in 1..20 {
            assert_eq!(s.push(&[2400; 320]), Kind::Feed);
        }
        for _ in 0..29 {
            assert_eq!(s.push(&[0; 320]), Kind::Feed);
        }
        assert_eq!(s.push(&[0; 320]), Kind::End);
        assert_eq!(s.push(&[900; 320]), Kind::Begin);
        for _ in 1..20 {
            assert_eq!(s.push(&[900; 320]), Kind::Feed);
        }
    }

    #[test]
    fn only_explicit_readiness_allows_the_voice_button() {
        assert_eq!(super::unavailable_reason(0), None);
        assert_eq!(super::unavailable_reason(2), Some(NO_MODEL));
        assert_eq!(super::unavailable_reason(5), Some(UNAVAILABLE));
        assert_ne!(NO_MODEL, UNAVAILABLE);
        for status in [-1, 1, 2, 3, 4, 5, 99] {
            assert!(super::unavailable_reason(status).is_some());
        }
    }

    #[test]
    fn no_session_or_permissions_after_pre_cancel() {
        let cancelled = Arc::new(AtomicBool::new(false));
        assert!(LocalSpeech::start(
            cancelled,
            std::time::Instant::now() + std::time::Duration::from_secs(10),
            |_| panic!("unexpected input")
        )
        .is_err());
    }

    #[test]
    fn expired_session_does_not_ask_for_permissions() {
        let accepting = Arc::new(AtomicBool::new(true));
        assert!(
            LocalSpeech::start(accepting, std::time::Instant::now(), |_| panic!("expired"))
                .is_err()
        );
    }

    #[test]
    fn onset_precedes_text_and_quiet_rearms_multiple_commands() {
        let mut s = Segmenter::default();
        for _ in 0..3 {
            assert_eq!(s.push(&[0; 320]), Kind::Idle);
            assert_eq!(s.push(&[i16::MIN; 320]), Kind::Begin);
            assert_eq!(s.push(&[1100; 320]), Kind::Feed);
            for _ in 0..29 {
                assert_eq!(s.push(&[0; 320]), Kind::Feed);
            }
            assert_eq!(s.push(&[0; 320]), Kind::End);
        }
    }
    #[test]
    fn correction_suppresses_late_and_duplicate_finals() {
        let (gate, rx) = fixture();
        let first = gate.begin();
        gate.emit(first, CommandEvent::Partial("Second".into()));
        let next = gate.begin();
        gate.emit(first, CommandEvent::Final("Second".into()));
        gate.emit(next, CommandEvent::Final("Third".into()));
        gate.emit(next, CommandEvent::Final("Third".into()));
        gate.emit(next, CommandEvent::Partial("Third".into()));
        gate.accepting.store(false, Ordering::Release);
        gate.begin();
        gate.emit(next, CommandEvent::Error("late"));
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                CommandEvent::Onset,
                CommandEvent::Partial("Second".into()),
                CommandEvent::Onset,
                CommandEvent::Final("Third".into())
            ]
        );
    }

    #[test]
    fn apple_no_speech_rearms_and_only_the_next_live_command_can_finish() {
        use CommandEvent::*;
        let (gate, rx) = fixture();
        let mut task = apple::Utterance::default();
        let first = gate.begin();
        assert!(task.begin(&gate, first));
        task.receive(&gate, 0, 0, &[]);
        task.receive(&gate, 4, 0, b"open");
        task.draining = true;
        task.receive(&gate, -2, 0, &[]);
        assert!(!gate.current(first));
        assert!(gate.accepting.load(Ordering::Acquire));
        task.receive(&gate, 4, 1, b"open");
        task.receive(&gate, -1, 0, &[]);
        assert!(!task.begin(&gate, first + 1));

        let next = gate.begin();
        assert!(task.begin(&gate, next));
        assert!(!task.begin(&gate, first));
        assert!(!task.begin(&gate, next + 1));
        gate.emit(first, Discarded);
        gate.emit(next + 1, Error("future"));
        task.receive(&gate, 8, 1, b"narrower");
        assert!(task.has_final() && gate.current(next));
        assert!(!task.continued(&gate, false));
        task.draining = true;
        task.receive(&gate, 0, 0, &[]);
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                Onset,
                Partial("open".into()),
                Discarded,
                Onset,
                Final("narrower".into()),
            ]
        );
    }

    #[test]
    fn apple_noisy_or_superseded_prefix_never_dispatches() {
        use CommandEvent::*;
        let (gate, rx) = fixture();
        let mut task = apple::Utterance::default();
        assert!(task.begin(&gate, gate.begin()));
        task.receive(&gate, 3, 1, b" \t\n");
        assert!(task.begin(&gate, gate.begin()));
        task.receive(&gate, 5, 1, b"wider");
        assert!(task.continued(&gate, true));
        assert!(!task.has_final());
        assert!(task.begin(&gate, gate.begin()));
        let corrected = gate.begin();
        task.receive(&gate, -1, 0, &[]);
        assert!(task.begin(&gate, corrected));
        task.draining = true;
        task.receive(&gate, 4, 1, b"Stop");
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                Onset,
                Discarded,
                Onset,
                Discarded,
                Onset,
                Onset,
                Final("Stop".into()),
            ]
        );
    }

    #[test]
    fn apple_real_failures_and_malformed_packets_stop_the_session() {
        for (count, last) in [(-1, 0), (-9, 0), (-2, 1), (0, 1), (2, 1), (1, 2), (1, 1)] {
            let (gate, rx) = fixture();
            let mut task = apple::Utterance::default();
            assert!(task.begin(&gate, gate.begin()));
            task.receive(&gate, count, last, &[0xff]);
            assert!(!gate.accepting.load(Ordering::Acquire));
            assert!(!task.begin(&gate, gate.begin()));
            assert_eq!(
                rx.try_iter().collect::<Vec<_>>(),
                [CommandEvent::Onset, CommandEvent::Error(apple::FAILED),]
            );
        }
    }

    #[test]
    fn only_stream_failures_can_close_a_newer_or_completed_generation() {
        let (gate, rx) = fixture();
        let old = gate.begin();
        let next = gate.begin();
        gate.emit(old, CommandEvent::Error("old decode"));
        gate.emit(next, CommandEvent::Final("corrected".into()));
        gate.emit(next, CommandEvent::Error("after final"));
        assert!(gate.accepting.load(Ordering::Acquire));
        gate.emit(0, CommandEvent::Error("device lost"));
        assert!(!gate.accepting.load(Ordering::Acquire));
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                CommandEvent::Onset,
                CommandEvent::Onset,
                CommandEvent::Final("corrected".into()),
                CommandEvent::Error("device lost"),
            ]
        );
    }

    #[test]
    fn session_error_is_terminal() {
        let (gate, rx) = fixture();
        let active = gate.begin();
        gate.emit(active, CommandEvent::Error("test"));
        gate.emit(active, CommandEvent::Final("late".into()));
        gate.begin();
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [CommandEvent::Onset, CommandEvent::Error("test")]
        );
    }
}
