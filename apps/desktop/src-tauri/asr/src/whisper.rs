//! Offline multilingual recognition. The model loader authenticates the exact
//! byte slice. Only the weights persist between utterances, never prompt history.
use super::{
    model::{active_tier, read_tier, resolved_tier, set_model_tier, ModelTier, STOPPED},
    AsrBackend, CancelCheck,
};
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc, Mutex, MutexGuard, TryLockError,
    },
    time::Duration,
};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

const LOAD: &str = "Could not load the local speech model. Reinstall Skydive or type your request.";
const FAILED: &str = "Local speech recognition failed. Try again or type your request.";
const LONG: &str = "Please say a shorter command or type your request.";
const RATE: usize = 16_000;
const FRAME: usize = RATE / 50;
const TOKEN_LIMIT: i32 = 120;

/// Modular language recognition policy for local ASR backends.
/// All language tags map to `'static` string literals so `whisper.cpp` raw
/// C-string parameters never depend on dynamic allocations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LanguagePolicy {
    #[default]
    English,
    Auto,
    Pinned(&'static str),
}

const PINNED_LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("fr", "Français"),
    ("zh", "中文"),
    ("es", "Español"),
    ("de", "Deutsch"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("pt", "Português"),
    ("it", "Italiano"),
    ("ru", "Русский"),
    ("ar", "العربية"),
    ("hi", "हिन्दी"),
];

impl LanguagePolicy {
    pub fn parse(raw: &str) -> Result<Self, &'static str> {
        let trimmed = raw.trim().to_ascii_lowercase();
        let primary = trimmed.split(['-', '_']).next().unwrap_or("");
        match primary {
            "" | "en" | "eng" | "english" => Ok(Self::English),
            "auto" | "multilingual" | "detect" | "any" => Ok(Self::Auto),
            code => PINNED_LANGUAGES
                .iter()
                .find(|&&(tag, _)| tag == code)
                .map(|&(tag, _)| Self::Pinned(tag))
                .ok_or("Unsupported ASR language tag. Use 'auto' or a supported ISO-639-1 language code."),
        }
    }

    pub const fn whisper_tag(self) -> Option<&'static str> {
        match self {
            Self::English => Some("en"),
            Self::Auto => None,
            Self::Pinned(tag) => Some(tag),
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::English | Self::Pinned("en") => "English",
            Self::Auto => "Auto language",
            Self::Pinned(code) => PINNED_LANGUAGES
                .iter()
                .find(|&&(tag, _)| tag == code)
                .map_or("Pinned language", |&(_, label)| label),
        }
    }

    fn to_slot(self) -> u8 {
        match self {
            Self::English => 0,
            Self::Auto => 1,
            Self::Pinned(code) => PINNED_LANGUAGES
                .iter()
                .position(|&(tag, _)| tag == code)
                .map_or(0, |idx| (idx as u8) + 2),
        }
    }

    fn from_slot(slot: u8) -> Self {
        match slot {
            0 => Self::English,
            1 => Self::Auto,
            n => PINNED_LANGUAGES
                .get(usize::from(n - 2))
                .map_or(Self::English, |&(tag, _)| {
                    if tag == "en" {
                        Self::English
                    } else {
                        Self::Pinned(tag)
                    }
                }),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AsrConfig {
    pub tier: ModelTier,
    pub language: LanguagePolicy,
}

impl AsrConfig {
    pub fn from_env() -> Self {
        let tier = std::env::var("SKY_ASR_MODEL")
            .ok()
            .and_then(|v| ModelTier::parse(&v).ok())
            .unwrap_or(ModelTier::Base);
        let language = if let Ok(lang) = std::env::var("SKY_ASR_LANGUAGE") {
            LanguagePolicy::parse(&lang).unwrap_or(LanguagePolicy::Auto)
        } else if let Some(multi) = std::env::var_os("SKY_ASR_MULTILINGUAL") {
            if !multi.is_empty() && multi != "0" {
                LanguagePolicy::Auto
            } else {
                LanguagePolicy::English
            }
        } else {
            LanguagePolicy::Auto
        };
        Self { tier, language }
    }
}

static LANGUAGE_SLOT: AtomicU8 = AtomicU8::new(0);
static ENV_INITIALIZED: AtomicBool = AtomicBool::new(false);

pub fn init_from_env() {
    let cfg = AsrConfig::from_env();
    set_model_tier(cfg.tier);
    set_language_policy(cfg.language);
    ENV_INITIALIZED.store(true, Ordering::Release);
}

pub fn set_language_policy(policy: LanguagePolicy) {
    LANGUAGE_SLOT.store(policy.to_slot(), Ordering::Release);
    ENV_INITIALIZED.store(true, Ordering::Release);
}

pub fn active_language_policy() -> LanguagePolicy {
    if ENV_INITIALIZED.load(Ordering::Acquire) {
        LanguagePolicy::from_slot(LANGUAGE_SLOT.load(Ordering::Acquire))
    } else {
        AsrConfig::from_env().language
    }
}

// The cache lock serializes initialization only. A new microphone session can
// open while a cancelled utterance is still unwinding under the native lock.
#[cfg(test)]
type Cache<T> = Mutex<Option<Arc<T>>>;
static WEIGHTS: Mutex<Option<(ModelTier, Arc<Mutex<WhisperContext>>)>> = Mutex::new(None);

#[cfg(target_os = "macos")]
fn register_atexit_release() {
    static REGISTERED: AtomicBool = AtomicBool::new(false);
    extern "C" fn release_weights() {
        if let Ok(mut guard) = WEIGHTS.try_lock() {
            *guard = None;
        }
    }
    unsafe extern "C" {
        fn atexit(cb: extern "C" fn()) -> i32;
    }
    if !REGISTERED.swap(true, Ordering::AcqRel) {
        // Registered AFTER `ggml_metal_device_init()` so LIFO `atexit` order
        // frees `WhisperContext` Metal residency sets before `ggml_metal_device_free`.
        unsafe {
            let _ = atexit(release_weights);
        }
    }
}

// whisper-rs 0.16 stores the language as a raw C string. Build params using
// `'static` language tags only before attaching a per-call callback.
#[cfg(test)]
static MULTILINGUAL: std::sync::LazyLock<FullParams<'static, 'static>> =
    std::sync::LazyLock::new(|| {
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(None);
        params
    });

fn params_for(policy: LanguagePolicy) -> FullParams<'static, 'static> {
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(policy.whisper_tag());
    params
}

fn default_params() -> FullParams<'static, 'static> {
    params_for(active_language_policy())
}

fn acquire<T>(
    lock: &Mutex<T>,
    current: impl Fn() -> bool,
) -> Result<Option<MutexGuard<'_, T>>, &'static str> {
    while current() {
        match lock.try_lock() {
            Ok(guard) => return Ok(current().then_some(guard)),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
            Err(TryLockError::Poisoned(_)) => return Err(FAILED),
        }
    }
    Ok(None)
}

#[cfg(test)]
fn cached<T>(
    cache: &Cache<T>,
    current: &impl Fn() -> bool,
    load: impl FnOnce() -> Result<T, &'static str>,
) -> Result<Arc<T>, &'static str> {
    let mut slot = acquire(cache, current)?.ok_or(STOPPED)?;
    if let Some(value) = slot.as_ref() {
        return Ok(Arc::clone(value));
    }
    let value = Arc::new(load()?);
    if !current() {
        return Err(STOPPED);
    }
    *slot = Some(Arc::clone(&value));
    Ok(value)
}

pub struct Decoder {
    context: Arc<Mutex<WhisperContext>>,
    tier: ModelTier,
    language_override: Option<LanguagePolicy>,
}

impl Decoder {
    /// Check cancellation before reading, after integrity verification and
    /// again before giving the caller an initialized model.
    pub fn open(current: impl Fn() -> bool) -> Result<Self, &'static str> {
        Self::open_tier(active_tier(), None, current)
    }

    pub fn open_with_config(
        cfg: AsrConfig,
        current: impl Fn() -> bool,
    ) -> Result<Self, &'static str> {
        Self::open_tier(cfg.tier, Some(cfg.language), current)
    }

    fn open_tier(
        requested: ModelTier,
        language_override: Option<LanguagePolicy>,
        current: impl Fn() -> bool,
    ) -> Result<Self, &'static str> {
        let target = resolved_tier(requested);
        let mut slot = acquire(&WEIGHTS, &current)?.ok_or(STOPPED)?;
        if let Some((loaded_tier, value)) = slot.as_ref() {
            if *loaded_tier == target {
                return Ok(Self {
                    context: Arc::clone(value),
                    tier: *loaded_tier,
                    language_override,
                });
            }
        }
        let (actual_tier, bytes) = read_tier(target, &current)?;
        if !current() {
            return Err(STOPPED);
        }
        let value = Arc::new(Mutex::new(Self::load(actual_tier, &bytes)?));
        #[cfg(target_os = "macos")]
        register_atexit_release();
        if !current() {
            return Err(STOPPED);
        }
        *slot = Some((actual_tier, Arc::clone(&value)));
        Ok(Self {
            context: value,
            tier: actual_tier,
            language_override,
        })
    }

    pub fn tier(&self) -> ModelTier {
        self.tier
    }

    pub fn effective_language(&self) -> LanguagePolicy {
        self.language_override.unwrap_or_else(active_language_policy)
    }

    fn load(tier: ModelTier, bytes: &[u8]) -> Result<WhisperContext, &'static str> {
        if bytes.len() != tier.size_bytes() || !bytes.starts_with(b"lmgg") {
            return Err(LOAD);
        }
        // With both optional log backends disabled this silences whisper.cpp and ggml.
        whisper_rs::install_logging_hooks();
        let mut options = WhisperContextParameters::default();
        options.use_gpu(cfg!(target_os = "macos"));
        let context = match WhisperContext::new_from_buffer_with_params(bytes, options) {
            Ok(ctx) => ctx,
            Err(_) if cfg!(target_os = "macos") => {
                let mut cpu_fallback = WhisperContextParameters::default();
                cpu_fallback.use_gpu(false);
                WhisperContext::new_from_buffer_with_params(bytes, cpu_fallback)
                    .map_err(|_| LOAD)?
            }
            Err(_) => return Err(LOAD),
        };
        if !context.is_multilingual() {
            return Err(LOAD);
        }
        Ok(context)
    }

    pub fn transcribe(
        &mut self,
        pcm: &[i16],
        current: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Option<String>, &'static str> {
        let params = self
            .language_override
            .map_or_else(default_params, params_for);
        self.decode(pcm, current, params)
    }

    pub fn transcribe_with_language(
        &mut self,
        pcm: &[i16],
        language: LanguagePolicy,
        current: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Option<String>, &'static str> {
        self.decode(pcm, current, params_for(language))
    }

    fn decode(
        &mut self,
        pcm: &[i16],
        current: impl Fn() -> bool + Send + Sync + 'static,
        mut params: FullParams<'static, 'static>,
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
        let Some(context) = acquire(&self.context, || !guard.cancelled())? else {
            return Ok(None);
        };
        // Keep the exclusive guard until the new utterance state, token views
        // and native callbacks are all gone. No session owns the next state.
        let samples: Vec<_> = pcm.iter().map(|&x| f32::from(x) / 32768.0).collect();
        let mut state = context.create_state().map_err(|_| FAILED)?;
        params.set_translate(false);
        // A null language runs auto-detection *and* recognition. Setting
        // detect_language=true would stop whisper.cpp after detection.
        params.set_detect_language(false);
        params.set_no_context(true);
        params.set_temperature(0.0);
        params.set_temperature_inc(0.0);
        params.set_print_special(false);
        params.set_print_realtime(false);
        params.set_print_progress(false);
        params.set_print_timestamps(false);
        params.set_no_timestamps(false);
        params.set_single_segment(false);
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);
        params.set_max_tokens(TOKEN_LIMIT);
        params.set_n_threads(
            std::thread::available_parallelism().map_or(1, |n| n.get().min(6)) as i32,
        );
        // One encoder position per 20 ms, with slack. Keep short commands fast
        // without paying the 12s+ encoder window cost on 1–3 second utterances.
        params.set_audio_ctx((pcm.len().div_ceil(FRAME) + 32).max(256) as i32);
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
        let n_segments = state.full_n_segments();
        if n_segments <= 0 {
            return Ok(None);
        }
        let mut joined = String::new();
        let mut last_piece = String::new();
        let mut total = 0.0f32;
        let mut count = 0i32;
        let mut total_tokens = 0i32;
        let mut weighted_silence = 0.0f32;
        let mut non_empty_segments = 0i32;
        for seg_idx in 0..n_segments {
            let Some(segment) = state.get_segment(seg_idx) else {
                continue;
            };
            let piece = segment.to_str().map_err(|_| FAILED)?.trim();
            if piece.is_empty() || piece.eq_ignore_ascii_case(&last_piece) {
                continue;
            }
            let seg_tokens = segment.n_tokens();
            total_tokens += seg_tokens;
            if total_tokens >= TOKEN_LIMIT * 2 {
                return Err(LONG);
            }
            last_piece.clear();
            last_piece.push_str(piece);
            non_empty_segments += 1;
            weighted_silence += segment.no_speech_probability();
            for i in 0..seg_tokens {
                let token = segment.get_token(i).ok_or(FAILED)?;
                if (0..context.token_eot()).contains(&token.token_id()) {
                    total += token.token_probability().ln();
                    count += 1;
                }
            }
            if !joined.is_empty() {
                joined.push(' ');
            }
            joined.push_str(piece);
        }
        let avg_silence = if non_empty_segments > 0 {
            weighted_silence / non_empty_segments as f32
        } else {
            1.0
        };
        let text = joined.trim();
        let credible = count > 0 && plausible(text, avg_silence, total / count as f32);
        Ok((credible && !guard.cancelled()).then(|| text.to_owned()))
    }
}

impl AsrBackend for Decoder {
    fn engine_label(&self) -> &'static str {
        self.tier.engine_label()
    }

    fn language_policy(&self) -> LanguagePolicy {
        self.effective_language()
    }

    fn transcribe(
        &mut self,
        pcm: &[i16],
        current: CancelCheck,
    ) -> Result<Option<String>, &'static str> {
        let params = self
            .language_override
            .map_or_else(default_params, params_for);
        self.decode(pcm, current, params)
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
    if !(0.0..0.72).contains(&silence)
        || !(-1.55..=0.0).contains(&mean_log_p)
        || !text.chars().any(char::is_alphanumeric)
        || text.chars().any(char::is_control)
        || text.starts_with(['[', '(', '♪', '♫'])
    {
        return false;
    }
    // Common captions on background noise across English, Chinese and French.
    // Reject the whole utterance, never edit words or turn approximate
    // sound-alikes into executable commands.
    let trimmed = text.trim_end_matches(['.', '!', '?', '。', '！', '？']);
    !matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "thank you"
            | "thanks for watching"
            | "thank you for watching"
            | "you"
            | "谢谢观看"
            | "感谢观看"
            | "字幕"
            | "sous-titres réalisés par la communauté d'amara.org"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, sync::Barrier, time::Instant};

    #[test]
    fn failed_and_cancelled_loads_never_publish_a_model() {
        let cache = Mutex::new(None);
        let live = Cell::new(true);
        let current = || live.get();
        assert_eq!(cached(&cache, &current, || Err(LOAD)), Err(LOAD));
        assert_eq!(
            cached(&cache, &current, || {
                live.set(false);
                Ok(1)
            }),
            Err(STOPPED)
        );
        live.set(true);
        let first = cached(&cache, &current, || Ok(2)).unwrap();
        assert_eq!(*first, 2);
        let warm = cached(&cache, &current, || panic!("reloaded")).unwrap();
        assert!(Arc::ptr_eq(&first, &warm));
        live.set(false);
        assert_eq!(
            cached(&cache, &current, || panic!("cancelled")),
            Err(STOPPED)
        );
    }

    #[test]
    fn racing_opens_share_one_context_and_busy_inference_can_be_cancelled() {
        let cache = Mutex::new(None);
        let ready = Barrier::new(2);
        let open = || {
            ready.wait();
            cached(&cache, &|| true, || Ok(Mutex::new(()))).unwrap()
        };
        std::thread::scope(|threads| {
            let other = threads.spawn(open);
            let a = open();
            let b = other.join().unwrap();
            assert!(Arc::ptr_eq(&a, &b));
            let _held = a.lock().unwrap();
            let live = Cell::new(true);
            assert!(acquire(&b, || live.replace(false)).unwrap().is_none());
        });
    }

    #[test]
    fn bad_model_never_reaches_native_loader() {
        for bytes in [b"".as_slice(), b"lmgg", b"unsupported"] {
            assert!(Decoder::load(ModelTier::Base, bytes).is_err());
            assert!(Decoder::load(ModelTier::LargeV3TurboQ5, bytes).is_err());
        }
    }

    #[test]
    fn modular_language_policies_and_model_tiers_roundtrip_without_dynamic_allocation() {
        assert_eq!(LanguagePolicy::parse("en").unwrap(), LanguagePolicy::English);
        assert_eq!(LanguagePolicy::parse("en-US").unwrap(), LanguagePolicy::English);
        assert_eq!(LanguagePolicy::parse("auto").unwrap(), LanguagePolicy::Auto);
        assert_eq!(LanguagePolicy::parse("multilingual").unwrap(), LanguagePolicy::Auto);
        assert_eq!(LanguagePolicy::parse("fr-FR").unwrap(), LanguagePolicy::Pinned("fr"));
        assert_eq!(LanguagePolicy::parse("zh-CN").unwrap(), LanguagePolicy::Pinned("zh"));
        assert_eq!(LanguagePolicy::parse("ja").unwrap(), LanguagePolicy::Pinned("ja"));
        assert!(LanguagePolicy::parse("xx-invalid").is_err());

        for policy in [
            LanguagePolicy::English,
            LanguagePolicy::Auto,
            LanguagePolicy::Pinned("fr"),
            LanguagePolicy::Pinned("zh"),
            LanguagePolicy::Pinned("ja"),
        ] {
            set_language_policy(policy);
            assert_eq!(active_language_policy(), policy);
        }
        set_language_policy(LanguagePolicy::English);

        assert_eq!(ModelTier::parse("base").unwrap(), ModelTier::Base);
        assert_eq!(ModelTier::parse("small").unwrap(), ModelTier::Small);
        assert_eq!(ModelTier::parse("medium").unwrap(), ModelTier::Medium);
        assert_eq!(
            ModelTier::parse("turbo-q5").unwrap(),
            ModelTier::LargeV3TurboQ5
        );
        assert_eq!(ModelTier::parse("turbo").unwrap(), ModelTier::LargeV3Turbo);
        assert!(ModelTier::parse("unverified-custom").is_err());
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
        for (silence, lp) in [(0.75, -0.2), (0.2, -1.7), (f32::NAN, -0.1), (0.0, f32::NAN)] {
            assert!(!plausible("Open Notes.", silence, lp));
        }
        assert!(plausible("Open Notes.", 0.35, -1.35));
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

    fn noise_controls() -> Vec<Vec<i16>> {
        let mut seed = 17u32;
        (0..5)
            .map(|kind| {
                (0..4 * RATE)
                    .map(|i| {
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        let wave =
                            |hz: f32| (std::f32::consts::TAU * i as f32 * hz / RATE as f32).sin();
                        let ramp = (wave(2.) + 1.) / 2.;
                        let white = (seed >> 16) as i16 as f32 / 32768.;
                        let sample = match kind {
                            0 => white,
                            1 => wave(440.),
                            2 => wave(50.) * ramp,
                            3 => wave(440.) * ramp,
                            _ => white * ramp,
                        };
                        (sample * 4000.) as i16
                    })
                    .collect()
            })
            .collect()
    }

    // Supply SKY_WHISPER_MODEL_PATH and SKY_VOICE_FIXTURES_DIR from
    // scripts/bench-offline-voice.mjs --fixtures-only. No microphone, VAD,
    // transmission or output of transcripts. All prompts are test-only.
    #[test]
    #[ignore = "Requires verified weights and six synthetic PCM fixtures"]
    fn vocabulary_trial() {
        let dir = std::path::PathBuf::from(std::env::var_os("SKY_VOICE_FIXTURES_DIR").unwrap());
        let inputs = [
            (
                "notes",
                "create a document titled meeting notes with text review the july metrics",
            ),
            ("pages", "open a new doc in pages"),
            ("long-pages", "open a new document in pages"),
            ("wider", "make it wider"),
            ("replace", "replace draft with final in my presentation"),
            ("stop", "stop"),
        ]
        .map(|(name, reference)| {
            let bytes = std::fs::read(dir.join(format!("{name}.pcm"))).unwrap();
            assert!(bytes.len() <= 40 * RATE && bytes.len() % 2 == 0);
            let samples: Vec<_> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(i16::from_le_bytes)
                .collect();
            (samples, reference)
        });
        let noise = noise_controls();
        let start = Instant::now();
        let mut a = Decoder::open(|| true).unwrap();
        let cold = start.elapsed();
        let start = Instant::now();
        let mut b = Decoder::open(|| true).unwrap();
        println!("cold {cold:?}, cached {:?}", start.elapsed());
        assert!(Arc::ptr_eq(&a.context, &b.context));
        let first = a.transcribe(&inputs[0].0, || true).unwrap();
        assert!(first.is_some());
        // Cancel during native work and then exercise the second handle.
        let checks = std::sync::atomic::AtomicUsize::new(0);
        assert!(a
            .transcribe(&inputs[0].0, move || checks.fetch_add(1, Ordering::Relaxed)
                < 5)
            .unwrap()
            .is_none());
        for (name, prompt) in [
            ("Auto", ""),
            ("Glossary", "Pages, Finder, TextEdit, Word, PowerPoint, document, doc, presentation, wider, narrower, undo, select, toggle."),
            ("Nouns", "Pages, Finder, TextEdit, Word, PowerPoint, document, doc, presentation."),
        ] {
            let mut params = MULTILINGUAL.clone();
            if !prompt.is_empty() {
                params.set_initial_prompt(prompt);
            }
            let mut recognize = |pcm: &[i16]| b.decode(pcm, || true, params.clone());
            let start = Instant::now();
            let mut exact = 0;
            for (pcm, expected) in &inputs {
                let text = recognize(pcm).expect("Command decoding failed").unwrap_or_default();
                let words = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
                    .map(str::to_ascii_lowercase).collect::<Vec<_>>().join(" ");
                exact += usize::from(words == *expected);
            }
            let elapsed = start.elapsed();
            // Repetitive noise can exhaust the decoder budget. Surface the
            // refusal separately from clean silence and emitted captions.
            let (mut false_text, mut refused) = (0, 0);
            for pcm in &noise {
                match recognize(pcm) {
                    Ok(None) => {}
                    Ok(Some(_)) => false_text += 1,
                    Err(LONG) => refused += 1,
                    Err(error) => panic!("Noise decoding failed: {error}"),
                }
            }
            println!("{name}: {exact}/6 normalized matches in {elapsed:?}, {false_text}/5 false captions, {refused}/5 length refusals");
            if prompt.is_empty() {
                assert_eq!(false_text, 0);
            }
        }
        assert!(b.transcribe(&inputs[0].0, || true).unwrap() == first);
    }
}

#[cfg(test)]
#[test]
#[ignore = "Requires verified multilingual weights and synthetic fixtures"]
fn language_trial() {
    let dir = std::path::PathBuf::from(std::env::var_os("SKY_VOICE_FIXTURES_DIR").unwrap());
    let mut decoder = Decoder::open(|| true).unwrap();
    let mut matches = 0;
    for (name, expected) in [
        ("long-pages", "document"),
        ("french", "document"),
        ("chinese", "会议"),
        ("notes", "meeting"),
    ] {
        let bytes = std::fs::read(dir.join(format!("{name}.pcm"))).unwrap();
        let samples: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
            .collect();
        let text = decoder
            .decode(&samples, || true, MULTILINGUAL.clone())
            .unwrap()
            .unwrap_or_default();
        let found = (text.to_lowercase().contains(expected)
            || (name == "chinese" && text.contains("會議")))
            && (name != "french" || text.to_lowercase().contains("bonjour"));
        println!("language_trial={name} matched={found}");
        matches += usize::from(found);
    }
    assert_eq!(matches, 4);
}

#[cfg(test)]
#[test]
#[ignore = "Requires verified multilingual weights and synthetic/Freefall audio fixtures"]
fn freefall_audio_and_pause_trial() {
    let dir = std::path::PathBuf::from(std::env::var_os("SKY_VOICE_FIXTURES_DIR").unwrap());
    let mut decoder = Decoder::open(|| true).unwrap();
    let read_pcm = |name: &str| -> Option<Vec<i16>> {
        let bytes = std::fs::read(dir.join(format!("{name}.pcm"))).ok()?;
        Some(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(i16::from_le_bytes)
                .collect(),
        )
    };

    // 1. Mid-sentence 800 ms thinking pause ("Search for Jev. [[slnc 800]] Then open the second result.")
    //    must decode BOTH clauses across the pause when `single_segment = false`.
    let pause_pcm = read_pcm("pause-jev").expect("pause-jev.pcm must exist");
    let pause_text = decoder
        .decode(&pause_pcm, || true, MULTILINGUAL.clone())
        .unwrap()
        .unwrap_or_default();
    let lower_pause = pause_text.to_lowercase();
    println!("freefall_audio=pause-jev text={pause_text:?}");
    assert!(
        lower_pause.contains("search") && lower_pause.contains("second") && lower_pause.contains("result"),
        "800 ms mid-sentence pause must preserve both clauses, got: {pause_text:?}"
    );

    // 2. If Freefall's committed WAV fixtures were resampled into the directory,
    //    verify multilingual spoken files and confirm silence/cough produce zero false commands.
    for (name, must_have_any) in [
        ("ff-search", &["search", "type", "jev", "jeb"][..]),
        ("ff-answer", &["result", "label", "what", "say"]),
        ("ff-click", &["click", "search", "button"]),
        ("ff-find", &["find", "open", "bar"]),
        ("ff-scroll", &["scroll", "down"]),
        ("ff-pause", &["press", "search", "then"]),
        ("ff-trailing", &["bit", "more"]),
        ("ff-en-fast", &["open", "note", "hello"]),
        ("ff-fr-open-type", &["ouvr", "notes", "bonjour", "tape"]),
        ("ff-ar-open-type", &["افتح", "الملاحظات", "كتب", "مرحب"]),
    ] {
        if let Some(samples) = read_pcm(name) {
            let text = decoder
                .decode(&samples, || true, MULTILINGUAL.clone())
                .unwrap()
                .unwrap_or_default();
            let lc = text.to_lowercase();
            let ok = !text.trim().is_empty()
                && text.chars().count() <= 140
                && must_have_any.iter().any(|k| lc.contains(k.trim()));
            println!("freefall_audio={name} ok={ok} text={text:?}");
            assert!(
                ok,
                "expected {name} (<= 140 chars, non-looping) to match one of {must_have_any:?}, got {text:?}"
            );
        }
    }

    for noise_name in ["ff-silence", "ff-cough"] {
        if let Some(samples) = read_pcm(noise_name) {
            let out = decoder
                .decode(&samples, || true, MULTILINGUAL.clone())
                .unwrap();
            println!("freefall_noise={noise_name} decoded={out:?}");
            assert!(
                out.as_deref().is_none_or(|t| t.trim().is_empty()),
                "noise fixture {noise_name} must not produce a command: {out:?}"
            );
        }
    }
}
