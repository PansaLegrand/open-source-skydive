//! Local, model-independent time and cancellation. No network, OS input, or file access.
//! Realtime proposals are hints. Only the trusted host can mint an action permit.
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, OnceLock,
};
use std::time::Instant;

/// Stamp all sensors against this process-local origin at capture time.
pub fn now_ms() -> u64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_millis() as u64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interrupt {
    Speech,
    Mouse,
    Keyboard,
    Escape,
    Stop,
    ScopeChanged,
}

// Keep pause and generation atomic so a stale resume can never unpause a newer stop.
// The high bits carry a generation. Bit zero is set only when dispatch is enabled.
#[derive(Clone, Default)]
pub struct InterruptGate(Arc<AtomicU64>);

impl InterruptGate {
    pub fn generation(&self) -> u64 {
        self.0.load(Ordering::Acquire) >> 1
    }

    /// Call synchronously on the native input / VAD path BEFORE planner cancellation.
    /// This guard invalidates speculative work. It cannot retract already posted input.
    pub fn interrupt(&self, _reason: Interrupt) -> u64 {
        let mut current = self.0.load(Ordering::Acquire);
        loop {
            let stopped = (current & !1).saturating_add(2) & !1;
            match self.0.compare_exchange_weak(
                current,
                stopped,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return stopped >> 1,
                Err(actual) => current = actual,
            }
        }
    }
    /// Only a fresh, trusted intent can resume. Do not invoke on silence or reconnect.
    pub fn resume(&self, generation: u64) -> bool {
        if generation >= u64::MAX >> 1 {
            return false;
        }
        let paused = generation << 1;
        self.0
            .compare_exchange(paused, paused | 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            || self.can_dispatch(generation)
    }
    /// Necessary, never sufficient. The actual effect still requires host policy checks.
    pub fn can_dispatch(&self, generation: u64) -> bool {
        generation < u64::MAX >> 1 && self.0.load(Ordering::Acquire) == (generation << 1) | 1
    }
}

pub mod gemini;
mod utterance;

pub use gemini::LiveEvent;
use std::collections::VecDeque;
pub use utterance::{UtteranceEvent, UtteranceStream};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorSample {
    pub at_ms: u64,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceEdge {
    Started,
    Ended,
}

pub const SAMPLES_PER_CHUNK: usize = 320;
pub type Pcm16 = [i16; SAMPLES_PER_CHUNK];

/// Deterministic adaptive energy voice detector for 20 ms 16 kHz PCM16 frames.
/// Tracks a bounded ambient noise floor with hysteresis so steady fan hum
/// settles out instead of causing continuous false speech interruptions.
#[derive(Clone, Debug)]
pub struct AdaptiveVad {
    noise_mean_sq: i64,
    steady_anchor: i64,
    steady_count: u8,
    was_quiet: bool,
    voiced: bool,
}

impl Default for AdaptiveVad {
    fn default() -> Self {
        Self {
            noise_mean_sq: 200 * 200,
            steady_anchor: 0,
            steady_count: 0,
            was_quiet: true,
            voiced: false,
        }
    }
}

impl AdaptiveVad {
    const MIN_NOISE_SQ: i64 = 100 * 100;
    // A single command must not become the next interruption threshold.
    // Only a stable, moderate signal over 800 ms may calibrate a louder floor.
    const MAX_HUM_SQ: i64 = 1_000 * 1_000;
    const STEADY_BLOCKS: u8 = 40;
    const MIN_ONSET_SQ: i64 = 600 * 600;
    const MIN_HOLD_SQ: i64 = 420 * 420;

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn is_voiced(&self) -> bool {
        self.voiced
    }

    pub fn observe(&mut self, pcm: &Pcm16) -> bool {
        let mean_sq =
            pcm.iter().map(|&v| i64::from(v).pow(2)).sum::<i64>() / SAMPLES_PER_CHUNK as i64;
        // Preserve the conservative interruption edge even if the adaptive
        // floor would suppress the first block of a new, quieter command.
        let rising = self.was_quiet && mean_sq >= Self::MIN_ONSET_SQ;
        self.was_quiet = mean_sq < Self::MIN_HOLD_SQ;
        if (Self::MIN_HOLD_SQ..=Self::MAX_HUM_SQ).contains(&mean_sq) {
            if (mean_sq - self.steady_anchor).abs() <= self.steady_anchor / 8 {
                self.steady_count = self.steady_count.saturating_add(1);
            } else {
                self.steady_anchor = mean_sq;
                self.steady_count = 1;
            }
        } else {
            self.steady_count = 0;
            self.steady_anchor = 0;
        }
        if self.steady_count >= Self::STEADY_BLOCKS {
            self.noise_mean_sq = self.steady_anchor;
        } else if self.was_quiet {
            self.noise_mean_sq = (self.noise_mean_sq * 3 + mean_sq.max(Self::MIN_NOISE_SQ)) / 4;
        }
        let threshold = if self.voiced {
            Self::MIN_HOLD_SQ.max(self.noise_mean_sq * 5 / 4)
        } else {
            Self::MIN_ONSET_SQ.max(self.noise_mean_sq * 3 / 2)
        };
        let active = rising || mean_sq >= threshold;
        self.voiced = active;
        active
    }
}

/// Do not derive Debug or Serialize: media payloads must stay out of logs.
pub struct AudioChunk {
    pub at_ms: u64,
    pub pcm: Pcm16,
}

pub type FrameDigest = [u8; 256];

/// Compare two pre-encode 16x16 luminance digests. Ignores minor dither and a
/// single blinking caret while detecting localized UI highlights or scrolls.
pub fn frame_digest_changed(prev: &FrameDigest, next: &FrameDigest) -> bool {
    let mut max_diff = 0u8;
    let mut significant_cells = 0usize;
    for (&a, &b) in prev.iter().zip(next.iter()) {
        let diff = a.abs_diff(b);
        if diff > max_diff {
            max_diff = diff;
        }
        if diff >= 5 {
            significant_cells += 1;
        }
    }
    max_diff >= 12 || significant_cells >= 3
}

pub struct Frame {
    pub at_ms: u64,
    pub revision: u64,
    /// A host-redacted, window-only JPEG. Never a raw desktop image.
    pub jpeg: Vec<u8>,
    pub changed: bool,
}

/// Volatile sensor history for exactly one selected window. All timestamps
/// use the same monotonic origin. New observations replace older video.
pub struct MediaTimeline {
    pub gate: InterruptGate,
    cursors: VecDeque<CursorSample>,
    audio: VecDeque<AudioChunk>,
    latest: Option<Frame>,
    earliest_frame_ms: u64,
    dirty: bool,
    last_sent: Option<u64>,
    frame_gap_ms: u64,
    vad: AdaptiveVad,
    speaking: bool,
    quiet_blocks: u8,
}

impl MediaTimeline {
    pub fn new(max_fps: u8) -> Self {
        Self {
            gate: InterruptGate::default(),
            cursors: VecDeque::with_capacity(256),
            audio: VecDeque::with_capacity(25),
            latest: None,
            earliest_frame_ms: 0,
            dirty: false,
            last_sent: None,
            frame_gap_ms: 1000u64.div_ceil(u64::from(max_fps.clamp(1, 60))),
            vad: AdaptiveVad::default(),
            speaking: false,
            quiet_blocks: 0,
        }
    }
    /// Drop all observations and retire every ticket when the selected window changes.
    pub fn clear_scope(&mut self) {
        self.gate.interrupt(Interrupt::ScopeChanged);
        self.audio.clear();
        self.cursors.clear();
        self.latest = None;
        self.earliest_frame_ms = 0;
        self.dirty = false;
        self.vad.reset();
        self.speaking = false;
        self.quiet_blocks = 0;
        // Maintain the rate limit across windows on the same provider connection.
    }
    /// Retire a pointer that left the selected window or became unavailable.
    pub fn clear_cursor(&mut self) {
        self.cursors.clear();
    }

    pub fn push_cursor(&mut self, at_ms: u64, x: f64, y: f64) -> bool {
        if !x.is_finite() || !y.is_finite() || self.cursors.back().is_some_and(|s| s.at_ms > at_ms)
        {
            return false;
        }
        while self.cursors.len() >= 256
            || self.cursors.front().is_some_and(|s| at_ms - s.at_ms > 2000)
        {
            self.cursors.pop_front();
        }
        self.cursors.push_back(CursorSample { at_ms, x, y });
        true
    }
    /// Resolve "this" at the time of speech, never at planner completion.
    pub fn cursor_at(&self, at_ms: u64) -> Option<CursorSample> {
        self.cursors
            .iter()
            .rev()
            .find(|s| s.at_ms <= at_ms && at_ms - s.at_ms <= 2000)
            .copied()
    }
    pub fn pre_roll(&self) -> impl Iterator<Item = &AudioChunk> {
        self.audio.iter()
    }
    pub fn speaking(&self) -> bool {
        self.speaking
    }

    /// Adaptive energy fallback for fixtures and local microphones. Prefer a
    /// qualified echo-cancelled VAD via push_audio_with_vad when available.
    pub fn push_audio(&mut self, at_ms: u64, pcm: Pcm16) -> Option<VoiceEdge> {
        // A discarded sample must not train the detector or affect hysteresis.
        if self.audio.back().is_some_and(|s| s.at_ms >= at_ms) {
            return None;
        }
        let voiced = self.vad.observe(&pcm);
        self.push_audio_with_vad(at_ms, pcm, voiced)
    }
    pub fn push_audio_with_vad(
        &mut self,
        at_ms: u64,
        pcm: Pcm16,
        voiced: bool,
    ) -> Option<VoiceEdge> {
        if self.audio.back().is_some_and(|s| s.at_ms >= at_ms) {
            return None;
        }
        let gap = self.audio.back().is_some_and(|s| at_ms - s.at_ms > 200);
        while self.audio.len() >= 25 || self.audio.front().is_some_and(|s| at_ms - s.at_ms >= 500) {
            self.audio.pop_front();
        }
        self.audio.push_back(AudioChunk { at_ms, pcm });
        if voiced {
            self.quiet_blocks = 0;
            if !self.speaking || gap {
                self.gate.interrupt(Interrupt::Speech);
                // A keyframe request cannot spend this turn's budget on an
                // older cached JPEG, even if a timer runs before capture.
                self.earliest_frame_ms = at_ms;
                self.speaking = true;
                self.dirty = true;
                return Some(VoiceEdge::Started);
            }
        } else if self.speaking {
            self.quiet_blocks += 1;
            if self.quiet_blocks >= 12 || gap {
                self.speaking = false;
                self.quiet_blocks = 0;
                return Some(VoiceEdge::Ended);
            }
        }
        None
    }

    /// The change detector runs before encoding and sets changed. A newer
    /// unchanged frame must not lose an unsent change during provider backpressure.
    pub fn offer_frame(&mut self, frame: Frame) -> bool {
        if frame.at_ms < self.earliest_frame_ms
            || frame.jpeg.is_empty()
            || frame.jpeg.len() > 3_000_000
            || self
                .latest
                .as_ref()
                .is_some_and(|s| frame.at_ms < s.at_ms || frame.revision < s.revision)
        {
            return false;
        }
        self.dirty |= frame.changed || self.latest.is_none();
        self.latest = Some(frame);
        true
    }
    pub fn request_keyframe(&mut self) {
        self.dirty = true
    }
    /// Call only after the host has checked consent and redaction. No
    /// background polling can send data by itself, and no backlog is kept.
    pub fn sample(&mut self, at_ms: u64, active: bool) -> Option<&Frame> {
        if !active
            || !self.dirty
            || self
                .last_sent
                .is_some_and(|s| at_ms.saturating_sub(s) < self.frame_gap_ms)
        {
            return None;
        }
        let frame = self.latest.as_ref()?;
        if frame.at_ms < self.earliest_frame_ms || frame.at_ms > at_ms || at_ms - frame.at_ms > 1500
        {
            return None;
        }
        self.dirty = false;
        self.last_sent = Some(at_ms);
        Some(frame)
    }
}

/// A transport supplies messages and applies cancellation. This interface
/// keeps native sensing, provider encoding and host authority separate.
pub enum LiveInput<'a> {
    Audio(&'a Pcm16),
    Frame(&'a Frame),
    Text(&'a str),
    AudioEnd,
    GuideResult { id: &'a str, accepted: bool },
}
pub trait RealtimeBackend {
    type Wire;
    fn video_fps_limit(&self) -> u8;
    fn setup(&self) -> Self::Wire;
    fn encode(&self, input: LiveInput<'_>) -> Result<Self::Wire, &'static str>;
    fn decode(&self, message: &Self::Wire) -> Result<Vec<LiveEvent>, &'static str>;
}
