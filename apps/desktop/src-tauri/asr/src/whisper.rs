//! Offline English command recognition. The model loader authenticates the exact
//! byte slice. Only the weights persist between utterances, never prompt history.
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::atomic::{AtomicBool, Ordering},
};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

const LOAD: &str = "Could not load the local speech model. Reinstall Skydive or type your request.";
const FAILED: &str = "Local speech recognition failed. Try again or type your request.";
const LONG: &str = "Please say a shorter command or type your request.";
const RATE: usize = 16_000;
const FRAME: usize = RATE / 50;
const TOKEN_LIMIT: i32 = 120;

pub struct Decoder(WhisperContext);

impl Decoder {
    /// Check cancellation before reading, after integrity verification and
    /// again before giving the caller an initialized model.
    pub fn open(current: impl Fn() -> bool) -> Result<Self, &'static str> {
        if !current() {
            return Err("Stopped.");
        }
        let bytes = super::model::read()?;
        if !current() {
            return Err("Stopped.");
        }
        let decoder = Self::load(&bytes)?;
        current().then_some(decoder).ok_or("Stopped.")
    }

    fn load(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() != super::model::SIZE || !bytes.starts_with(b"lmgg") {
            return Err(LOAD);
        }
        // With both optional log backends disabled this silences whisper.cpp and ggml.
        whisper_rs::install_logging_hooks();
        let mut options = WhisperContextParameters::default();
        options.use_gpu(false);
        let context =
            WhisperContext::new_from_buffer_with_params(bytes, options).map_err(|_| LOAD)?;
        if !context.is_multilingual() {
            return Err(LOAD);
        }
        Ok(Self(context))
    }

    pub fn transcribe(
        &mut self,
        pcm: &[i16],
        current: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Option<String>, &'static str> {
        let guard = Guard {
            current: &current,
            stopped: AtomicBool::new(false),
        };
        if guard.cancelled() {
            return Ok(None);
        }
        if pcm.len() > 20 * RATE {
            return Err(LONG);
        }
        if !varied_signal(pcm) {
            return Ok(None);
        }
        let samples: Vec<_> = pcm.iter().map(|&x| f32::from(x) / 32768.0).collect();
        let mut state = self.0.create_state().map_err(|_| FAILED)?;
        // whisper.cpp 1.8.3 defaults to English. No detection, translation,
        // supplied prompt, previous utterance, or stochastic fallback.
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_translate(false);
        params.set_detect_language(false);
        params.set_no_context(true);
        params.set_temperature(0.0);
        params.set_temperature_inc(0.0);
        params.set_print_special(false);
        params.set_print_realtime(false);
        params.set_print_progress(false);
        params.set_print_timestamps(false);
        params.set_no_timestamps(true);
        params.set_single_segment(true);
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);
        params.set_max_tokens(TOKEN_LIMIT);
        params.set_n_threads(
            std::thread::available_parallelism().map_or(1, |n| n.get().min(4)) as i32,
        );
        // One encoder position per 20 ms, with a second of slack. Avoid the
        // full 30-second encoder cost on brief commands without truncating audio.
        params.set_audio_ctx((pcm.len().div_ceil(FRAME) + 50).max(640) as i32);
        // SAFETY: whisper_full_with_state calls this synchronously during
        // encode/decode. The shared, Sync guard lives until after state drops.
        // No pointer is retained, and the callback cannot unwind into C++.
        unsafe {
            params.set_abort_callback(Some(abort));
            params.set_abort_callback_user_data(std::ptr::from_ref(&guard).cast_mut().cast());
        }
        if guard.cancelled() {
            return Ok(None);
        }
        let result = state.full(params, &samples);
        if guard.cancelled() {
            return Ok(None);
        }
        result.map_err(|_| FAILED)?;
        let Some(segment) = state.get_segment(0) else {
            return Ok(None);
        };
        // A partial prefix of a longer request must never become a final command.
        if state.full_n_segments() != 1 || segment.n_tokens() >= TOKEN_LIMIT {
            return Err(LONG);
        }
        let mut total = 0.0;
        let mut count = 0;
        for i in 0..segment.n_tokens() {
            let token = segment.get_token(i).ok_or(FAILED)?;
            if (0..self.0.token_eot()).contains(&token.token_id()) {
                total += token.token_probability().ln();
                count += 1;
            }
        }
        let text = segment.to_str().map_err(|_| FAILED)?.trim();
        let credible =
            count > 0 && plausible(text, segment.no_speech_probability(), total / count as f32);
        Ok((credible && !guard.cancelled()).then(|| text.to_owned()))
    }
}

struct Guard<'a> {
    current: &'a (dyn Fn() -> bool + Sync),
    stopped: AtomicBool,
}

impl Guard<'_> {
    fn cancelled(&self) -> bool {
        if self.stopped.load(Ordering::Acquire) {
            return true;
        }
        if !catch_unwind(AssertUnwindSafe(self.current)).unwrap_or(false) {
            self.stopped.store(true, Ordering::Release);
            return true;
        }
        false
    }
}

unsafe extern "C" fn abort(data: *mut c_void) -> bool {
    // SAFETY: only installed above, with a shared reference to this exact type.
    let guard = unsafe { &*data.cast::<Guard<'_>>() };
    guard.cancelled()
}

// Reject silence, DC, isolated clicks and stationary hum before inference.
// A second, independent speech/confidence check uses the model's probabilities.
fn varied_signal(pcm: &[i16]) -> bool {
    let mut frames = 0;
    let mut low = i64::MAX;
    let mut high = 0;
    for frame in pcm.as_chunks::<FRAME>().0 {
        let mean = frame.iter().map(|&x| i64::from(x)).sum::<i64>() / FRAME as i64;
        let power = frame
            .iter()
            .map(|&x| (i64::from(x) - mean).pow(2))
            .sum::<i64>()
            / FRAME as i64;
        if power >= 250 * 250 {
            frames += 1;
            low = low.min(power);
            high = high.max(power);
        }
    }
    frames >= 4 && high > 2 * low
}

fn plausible(text: &str, silence: f32, mean_log_p: f32) -> bool {
    if !(0.0..0.6).contains(&silence)
        || !(-1.0..=0.0).contains(&mean_log_p)
        || !text.chars().any(char::is_alphanumeric)
        || text.chars().any(char::is_control)
        || text.starts_with(['[', '(', '♪', '♫'])
    {
        return false;
    }
    // Common captions on background noise. Reject the whole utterance, never
    // edit words or turn approximate sound-alikes into executable commands.
    !matches!(
        text.trim_end_matches(['.', '!', '?'])
            .to_ascii_lowercase()
            .as_str(),
        "thank you" | "thanks for watching" | "thank you for watching" | "you"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_model_never_reaches_native_loader() {
        for bytes in [b"".as_slice(), b"lmgg", b"unsupported"] {
            assert!(Decoder::load(bytes).is_err());
        }
    }

    #[test]
    fn rejects_silence_offset_clicks_and_stationary_noise() {
        assert!(!varied_signal(&[]));
        let mut pcm = [0; FRAME * 20];
        assert!(!varied_signal(&pcm));
        pcm[350] = i16::MAX;
        assert!(!varied_signal(&pcm));
        pcm.fill(i16::MIN);
        assert!(!varied_signal(&pcm));
        for (i, s) in pcm.iter_mut().enumerate() {
            *s = if i % 2 == 0 { 1500 } else { -1500 };
        }
        assert!(!varied_signal(&pcm));
        for s in &mut pcm[FRAME * 5..] {
            *s /= 3;
        }
        assert!(varied_signal(&pcm));
    }

    #[test]
    fn low_confidence_noise_and_blank_captions_do_not_become_commands() {
        for text in [
            "",
            "...",
            "[Music]",
            "(noise)",
            "Thanks for watching!",
            "Thank you.",
        ] {
            assert!(!plausible(text, 0.01, -0.2));
        }
        for (silence, lp) in [(0.61, -0.2), (0.2, -1.2), (f32::NAN, -0.1), (0.0, f32::NAN)] {
            assert!(!plausible("Open Notes.", silence, lp));
        }
        assert!(plausible("Wait!", 0.02, -0.3));
        assert!(plausible("Type thank you.", 0.04, -0.45));
    }

    #[test]
    fn abort_is_latched_even_if_an_old_turn_looks_current_again() {
        let live = AtomicBool::new(true);
        let check = || live.load(Ordering::Acquire);
        let guard = Guard {
            current: &check,
            stopped: AtomicBool::new(false),
        };
        let data = std::ptr::from_ref(&guard).cast_mut().cast();
        // SAFETY: use the same live stack pointer as the synchronous native call.
        unsafe {
            assert!(!abort(data));
            live.store(false, Ordering::Release);
            assert!(abort(data));
            live.store(true, Ordering::Release);
            assert!(abort(data));
        }
        assert!(guard.cancelled());
    }
}
