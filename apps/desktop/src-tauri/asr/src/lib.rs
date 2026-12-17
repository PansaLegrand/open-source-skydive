//! CPU speech recognition with no device, GUI, transport or action dependencies.
//! The host supplies bounded mono 16 kHz PCM and a cancellation predicate.
//! A decoder can be constructed only from the verified model.
mod model;
mod whisper;

pub use model::{available, set_install_folder, verify_install};
pub const MODEL_BYTES: usize = model::SIZE;
pub use whisper::Decoder;
