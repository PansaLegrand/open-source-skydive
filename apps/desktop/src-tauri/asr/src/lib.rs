//! Modular CPU speech recognition with no device, GUI, transport or action
//! dependencies. The host supplies bounded mono 16 kHz PCM and a cancellation
//! predicate. Every built-in decoder tier is constructed only from SHA-256
//! verified weights, while `AsrBackend` lets alternate local engines swap in
//! without changing session, voice-gate, or controller contracts.
mod model;
mod whisper;

pub use model::{
    active_tier, available, available_for, set_install_folder, set_model_tier, verify_install,
    verify_tier_install, ModelTier,
};
pub const MODEL_BYTES: usize = model::SIZE;
pub use whisper::{
    active_language_policy, init_from_env, set_language_policy, AsrConfig, Decoder, LanguagePolicy,
};

/// Synchronous cancellation predicate checked before, during, and after decode.
pub type CancelCheck = Box<dyn Fn() -> bool + Send + Sync>;

/// Engine-agnostic local speech-to-text contract for `voice::offline::Pipeline`.
/// Session and controller layers consume only `CommandEvent` transcripts from
/// the host gate, never engine-specific state.
pub trait AsrBackend: Send {
    fn engine_label(&self) -> &'static str;
    fn language_policy(&self) -> LanguagePolicy;
    fn transcribe(
        &mut self,
        pcm: &[i16],
        current: CancelCheck,
    ) -> Result<Option<String>, &'static str>;
}
