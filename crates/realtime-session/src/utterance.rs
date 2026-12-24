//! Bounded segmentation for an offline recognizer. No clocks, I/O or inference
//! on the capture path. Each input block is 20 ms of mono PCM16 at 16 kHz.
use crate::{AdaptiveVad, Pcm16, SAMPLES_PER_CHUNK};
use std::collections::VecDeque;

const PRE_ROLL: usize = 12; // 240 ms of unvoiced audio before the onset.
const MIN_RUN: usize = 5; // 100 ms of consecutive activity, not isolated clicks.
const END_QUIET: usize = 25; // 500 ms permits short pauses inside one command.
const MAX_SPAN: usize = 15 * 50; // Onset through the last voiced block, including pauses.
const CAPACITY: usize = PRE_ROLL + MAX_SPAN + END_QUIET;

/// PCM must never appear in diagnostic logs or automatically serialized events.
#[must_use = "handle Onset synchronously before scheduling any recognition"]
pub enum UtteranceEvent {
    None,
    /// Interrupt the previous generation immediately, even for a false start.
    Onset,
    /// One bounded candidate for recognition. Audio alone grants no authority.
    Complete(Vec<i16>),
    /// Retire the candidate. Do not resume earlier work or reset the detector.
    Discarded,
}

enum Phase {
    Idle,
    Recording {
        elapsed: usize,
        quiet: usize,
        run: usize,
        sustained: bool,
    },
    // Never turn the end of an overlong utterance into a new instruction.
    Draining,
}

/// Feed consecutive blocks from a single device and session. The ring is
/// allocated up front. Preview snapshots are pulled by the decoder worker.
pub struct UtteranceStream {
    vad: AdaptiveVad,
    frames: VecDeque<Pcm16>,
    phase: Phase,
    hold_mode: bool,
}

impl Default for UtteranceStream {
    fn default() -> Self {
        Self {
            vad: AdaptiveVad::default(),
            frames: VecDeque::with_capacity(CAPACITY),
            phase: Phase::Idle,
            hold_mode: false,
        }
    }
}

impl UtteranceStream {
    /// Enable or disable Hold-to-Talk mode. While `hold` is true, mid-sentence
    /// thinking pauses (`>= 500 ms`, up to `MAX_SPAN`) do not prematurely cut off
    /// the utterance before key release (`flush()`).
    pub fn set_hold_mode(&mut self, hold: bool) {
        self.hold_mode = hold;
    }

    /// End the capture scope without producing a partial command. After a
    /// dropped input block, retire that stream instead of joining the pieces.
    pub fn reset(&mut self) {
        self.frames.clear();
        self.vad.reset();
        self.phase = Phase::Idle;
        self.hold_mode = false;
    }

    fn keep_quiet_tail(&mut self) {
        self.frames
            .drain(..self.frames.len().saturating_sub(PRE_ROLL));
        self.phase = Phase::Idle;
    }

    /// A preview is a read-only snapshot. Do not infer an end of utterance or
    /// consume audio from this ring. Poll from the decoder worker, never the tap.
    pub fn preview(&self, previous: usize) -> Option<(usize, Vec<i16>)> {
        let Phase::Recording {
            elapsed,
            quiet,
            sustained: true,
            ..
        } = self.phase
        else {
            return None;
        };
        // First look at 1s, then at most one every 700ms. Avoid speculative
        // work near the final silence boundary. Keep at most the newest 6s.
        if elapsed < 50 || elapsed.saturating_sub(previous) < 35 || quiet > 8 {
            return None;
        }
        let n = self.frames.len().min(300);
        let mut out = Vec::with_capacity(n * SAMPLES_PER_CHUNK);
        for frame in self.frames.range(self.frames.len() - n..) {
            out.extend_from_slice(frame);
        }
        Some((elapsed, out))
    }

    pub fn recording(&self) -> bool {
        matches!(self.phase, Phase::Recording { .. })
    }

    /// Immediately finalize an in-progress utterance on Hold-to-Talk key release
    /// without waiting for the 500 ms trailing quiet window.
    pub fn flush(&mut self) -> UtteranceEvent {
        use UtteranceEvent::*;
        self.hold_mode = false;
        match self.phase {
            Phase::Recording { elapsed, .. } if elapsed >= 3 => {
                let (head, tail) = self.frames.as_slices();
                let mut samples = Vec::with_capacity(self.frames.len() * SAMPLES_PER_CHUNK);
                samples.extend_from_slice(head.as_flattened());
                samples.extend_from_slice(tail.as_flattened());
                self.keep_quiet_tail();
                Complete(samples)
            }
            Phase::Recording { .. } => {
                self.keep_quiet_tail();
                Discarded
            }
            _ => None,
        }
    }

    pub fn push(&mut self, pcm: &Pcm16) -> UtteranceEvent {
        use UtteranceEvent::*;
        let voiced = self.vad.observe(pcm);
        match &mut self.phase {
            Phase::Idle => {
                self.frames.push_back(*pcm);
                if !voiced {
                    self.keep_quiet_tail();
                    return None;
                }
                self.phase = Phase::Recording {
                    elapsed: 1,
                    quiet: 0,
                    run: 1,
                    sustained: false,
                };
                Onset
            }
            Phase::Draining => {
                if voiced {
                    self.frames.clear();
                } else {
                    self.frames.push_back(*pcm);
                    if self.frames.len() == END_QUIET {
                        self.keep_quiet_tail();
                    }
                }
                None
            }
            Phase::Recording {
                elapsed,
                quiet,
                run,
                sustained,
            } => {
                if voiced && *elapsed >= MAX_SPAN {
                    self.frames.clear();
                    self.phase = Phase::Draining;
                    return Discarded;
                }
                self.frames.push_back(*pcm);
                *elapsed += 1;
                if voiced {
                    *quiet = 0;
                    *run += 1;
                    *sustained |= *run >= MIN_RUN;
                    return None;
                }
                // AdaptiveVad can reclassify a steady signal as ambient noise.
                // If that signal covered the entire candidate, it was the fan
                // calibration itself. Preserve the learned floor for the next word.
                if self.vad.steady_count >= AdaptiveVad::STEADY_BLOCKS
                    && usize::from(self.vad.steady_count) >= *elapsed
                {
                    self.frames.clear();
                    self.phase = Phase::Idle;
                    return Discarded;
                }
                *run = 0;
                *quiet += 1;
                if *quiet < END_QUIET || self.hold_mode {
                    return None;
                }
                let result = if *sustained {
                    // The ring may have wrapped during a long idle interval.
                    let (head, tail) = self.frames.as_slices();
                    let mut samples = Vec::with_capacity(self.frames.len() * SAMPLES_PER_CHUNK);
                    samples.extend_from_slice(head.as_flattened());
                    samples.extend_from_slice(tail.as_flattened());
                    Complete(samples)
                } else {
                    Discarded
                };
                self.keep_quiet_tail();
                result
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::UtteranceEvent::*;
    use super::*;
    use crate::{Interrupt, InterruptGate};

    const QUIET: Pcm16 = [0; SAMPLES_PER_CHUNK];
    const SPEECH: Pcm16 = [1_600; SAMPLES_PER_CHUNK];

    fn feed(stream: &mut UtteranceStream, frame: &Pcm16, blocks: usize) {
        for _ in 0..blocks {
            assert!(matches!(stream.push(frame), None));
        }
    }

    fn finish(stream: &mut UtteranceStream, quiet: &Pcm16) -> Vec<i16> {
        feed(stream, quiet, END_QUIET - 1);
        let Complete(samples) = stream.push(quiet) else {
            panic!("expected a single completed utterance");
        };
        samples
    }

    #[test]
    fn immediate_interruption_even_when_a_click_is_later_discarded() {
        let mut stream = UtteranceStream::default();
        let gate = InterruptGate::default();
        let prior = gate.generation();
        assert!(gate.resume(prior));
        let mut click = QUIET;
        click[317] = i16::MIN;
        assert!(matches!(stream.push(&click), Onset));
        gate.interrupt(Interrupt::Speech);
        assert!(!gate.can_dispatch(prior));
        // Scattered transients cannot add up to a word.
        for _ in 0..8 {
            feed(&mut stream, &QUIET, 3);
            feed(&mut stream, &click, 1);
        }
        feed(&mut stream, &QUIET, END_QUIET - 1);
        assert!(matches!(stream.push(&QUIET), Discarded));
        assert!(!gate.resume(prior));
        assert!(!gate.can_dispatch(gate.generation()));
    }

    #[test]
    fn chronological_pre_roll_short_pause_and_the_very_next_command() {
        let mut stream = UtteranceStream::default();
        // Force a wrap and make the order of the retained quiet blocks visible.
        feed(&mut stream, &QUIET, CAPACITY - PRE_ROLL - 3);
        for n in 1..=PRE_ROLL {
            feed(&mut stream, &[n as i16; SAMPLES_PER_CHUNK], 1);
        }
        assert!(matches!(stream.push(&SPEECH), Onset));
        feed(&mut stream, &SPEECH, 8);
        feed(&mut stream, &QUIET, END_QUIET - 1);
        feed(&mut stream, &SPEECH, 3);
        let pcm = finish(&mut stream, &QUIET);
        let blocks = pcm.as_chunks::<SAMPLES_PER_CHUNK>();
        assert!(blocks.1.is_empty());
        let frames = blocks.0;
        assert_eq!(frames.len(), PRE_ROLL + 9 + END_QUIET - 1 + 3 + END_QUIET);
        for (i, frame) in frames[..PRE_ROLL].iter().enumerate() {
            assert!(frame.iter().all(|&x| x == (i + 1) as i16));
        }
        assert!(frames[PRE_ROLL..PRE_ROLL + 9].iter().all(|f| *f == SPEECH));
        let next = [600; SAMPLES_PER_CHUNK];
        assert!(matches!(stream.push(&next), Onset));
        feed(&mut stream, &next, MIN_RUN - 1);
        let pcm = finish(&mut stream, &QUIET);
        assert_eq!(
            pcm.len(),
            (PRE_ROLL + MIN_RUN + END_QUIET) * SAMPLES_PER_CHUNK
        );
        assert!(pcm.iter().all(|&x| x == 0 || x == 600));
    }

    #[test]
    fn short_bursts_are_discarded_without_losing_the_next_word() {
        let mut stream = UtteranceStream::default();
        for n in 1..MIN_RUN {
            assert!(matches!(stream.push(&SPEECH), Onset));
            feed(&mut stream, &SPEECH, n - 1);
            feed(&mut stream, &QUIET, END_QUIET - 1);
            assert!(matches!(stream.push(&QUIET), Discarded));
        }
        assert!(matches!(stream.push(&SPEECH), Onset));
        feed(&mut stream, &SPEECH, MIN_RUN - 1);
        finish(&mut stream, &QUIET);
    }

    #[test]
    fn steady_fan_calibration_is_not_an_utterance() {
        let mut stream = UtteranceStream::default();
        let fan = [700; SAMPLES_PER_CHUNK];
        assert!(matches!(stream.push(&fan), Onset));
        feed(
            &mut stream,
            &fan,
            usize::from(AdaptiveVad::STEADY_BLOCKS) - 2,
        );
        assert!(matches!(stream.push(&fan), Discarded));
        feed(&mut stream, &fan, 200);
        assert!(matches!(stream.push(&SPEECH), Onset));
        feed(&mut stream, &SPEECH, 12);
        let pcm = finish(&mut stream, &fan);
        assert_eq!(pcm.len(), (PRE_ROLL + 13 + END_QUIET) * SAMPLES_PER_CHUNK);
    }

    #[test]
    fn exact_limit_allows_a_full_quiet_tail_without_growing_the_ring() {
        let mut stream = UtteranceStream::default();
        let capacity = stream.frames.capacity();
        feed(&mut stream, &QUIET, PRE_ROLL);
        assert!(matches!(stream.push(&SPEECH), Onset));
        feed(&mut stream, &SPEECH, MAX_SPAN - 1);
        let pcm = finish(&mut stream, &QUIET);
        assert_eq!(pcm.len(), CAPACITY * SAMPLES_PER_CHUNK);
        assert_eq!(stream.frames.capacity(), capacity);
    }

    #[test]
    fn overflow_never_yields_a_prefix_or_reinterprets_the_tail() {
        let mut stream = UtteranceStream::default();
        let capacity = stream.frames.capacity();
        let loud = [i16::MIN; SAMPLES_PER_CHUNK];
        assert!(matches!(stream.push(&loud), Onset));
        feed(&mut stream, &loud, MAX_SPAN - 1);
        assert!(matches!(stream.push(&loud), Discarded));
        feed(&mut stream, &loud, MAX_SPAN * 4);
        feed(&mut stream, &QUIET, END_QUIET - 1);
        feed(&mut stream, &loud, MIN_RUN + 1);
        feed(&mut stream, &QUIET, END_QUIET);
        assert_eq!(stream.frames.capacity(), capacity);
        assert!(matches!(stream.push(&SPEECH), Onset));
        feed(&mut stream, &SPEECH, 8);
        let pcm = finish(&mut stream, &QUIET);
        assert!(!pcm.contains(&i16::MIN));
    }

    #[test]
    fn reset_removes_partial_speech_pre_roll_and_drain_state() {
        for active in [0, MIN_RUN, MAX_SPAN + 1] {
            let mut stream = UtteranceStream::default();
            feed(&mut stream, &[300; SAMPLES_PER_CHUNK], PRE_ROLL);
            for _ in 0..active {
                let _ = stream.push(&SPEECH);
            }
            stream.reset();
            let next = [-900; SAMPLES_PER_CHUNK];
            assert!(matches!(stream.push(&next), Onset));
            feed(&mut stream, &next, MIN_RUN - 1);
            let pcm = finish(&mut stream, &QUIET);
            assert_eq!(pcm.len(), (MIN_RUN + END_QUIET) * SAMPLES_PER_CHUNK);
            assert!(pcm.iter().all(|&x| x == 0 || x == -900));
        }
    }

    #[test]
    fn hold_to_talk_preserves_mid_sentence_thinking_pauses_until_key_release() {
        let mut stream = UtteranceStream::default();
        stream.set_hold_mode(true);
        feed(&mut stream, &QUIET, PRE_ROLL);
        assert!(matches!(stream.push(&SPEECH), Onset));
        feed(&mut stream, &SPEECH, 14);
        // 45 blocks = 900 ms thinking pause (exceeding Freefall's 800 ms `pause.wav` gap)
        // must NOT cut off while the user is still holding the Push-to-Talk key.
        feed(&mut stream, &QUIET, 45);
        feed(&mut stream, &SPEECH, 15);
        let Complete(samples) = stream.flush() else {
            panic!("Hold-to-Talk release must flush the unbroken two-clause utterance");
        };
        assert_eq!(samples.len(), (PRE_ROLL + 15 + 45 + 15) * SAMPLES_PER_CHUNK);
        // After flush, hold_mode resets to normal hands-free endpointing.
        assert!(matches!(stream.push(&SPEECH), Onset));
        feed(&mut stream, &SPEECH, MIN_RUN - 1);
        let _ = finish(&mut stream, &QUIET);
    }
}
