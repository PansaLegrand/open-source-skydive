//! Pinned multilingual Whisper model tiers. No downloads, working-directory
//! search, webview-supplied paths or unverified filenames reach the decoder.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU8, Ordering},
};

const FILENAME: &str = "ggml-base.bin";
// ggerganov/whisper.cpp @ 5359861c739e955e79d9a303bcbc70fb988958b1
pub(super) const SIZE: usize = 147_951_465;
const SHA256: [u8; 32] = [
    0x60, 0xed, 0x5b, 0xc3, 0xdd, 0x14, 0xee, 0xa8, 0x56, 0x49, 0x3d, 0x33, 0x43, 0x49, 0xb4, 0x05,
    0x78, 0x2d, 0xdc, 0xaf, 0x00, 0x28, 0xd4, 0xb5, 0xdf, 0x40, 0x88, 0x34, 0x5f, 0xba, 0x2e, 0xfe,
];

/// Cryptographically pinned multilingual Whisper GGML model tiers.
/// `Base` remains the default bundled tier; larger tiers (`Small`, `Medium`,
/// `LargeV3TurboQ5`, `LargeV3Turbo`) can be selected when staged locally and
/// pass full byte-size + SHA-256 verification before reaching `whisper.cpp`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ModelTier {
    #[default]
    Base = 0,
    Small = 1,
    Medium = 2,
    LargeV3TurboQ5 = 3,
    LargeV3Turbo = 4,
}

impl ModelTier {
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Small,
            2 => Self::Medium,
            3 => Self::LargeV3TurboQ5,
            4 => Self::LargeV3Turbo,
            _ => Self::Base,
        }
    }

    pub fn parse(raw: &str) -> Result<Self, &'static str> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "base" | "ggml-base.bin" => Ok(Self::Base),
            "small" | "ggml-small.bin" => Ok(Self::Small),
            "medium" | "ggml-medium.bin" => Ok(Self::Medium),
            "turbo-q5" | "large-v3-turbo-q5" | "large-v3-turbo-q5_0"
            | "ggml-large-v3-turbo-q5_0.bin" => Ok(Self::LargeV3TurboQ5),
            "turbo" | "large-v3-turbo" | "ggml-large-v3-turbo.bin" => Ok(Self::LargeV3Turbo),
            _ => Err("Unsupported Whisper model tier. Choose base, small, medium, turbo-q5, or turbo."),
        }
    }

    pub const fn engine_label(self) -> &'static str {
        match self {
            Self::Base => "Whisper Base",
            Self::Small => "Whisper Small",
            Self::Medium => "Whisper Medium",
            Self::LargeV3TurboQ5 => "Whisper Large v3 Turbo (Q5)",
            Self::LargeV3Turbo => "Whisper Large v3 Turbo",
        }
    }

    pub const fn filename(self) -> &'static str {
        match self {
            Self::Base => FILENAME,
            Self::Small => "ggml-small.bin",
            Self::Medium => "ggml-medium.bin",
            Self::LargeV3TurboQ5 => "ggml-large-v3-turbo-q5_0.bin",
            Self::LargeV3Turbo => "ggml-large-v3-turbo.bin",
        }
    }

    pub const fn size_bytes(self) -> usize {
        match self {
            Self::Base => SIZE,
            Self::Small => 487_601_967,
            Self::Medium => 1_533_763_059,
            Self::LargeV3TurboQ5 => 574_041_195,
            Self::LargeV3Turbo => 1_624_555_275,
        }
    }

    pub const fn sha256(self) -> [u8; 32] {
        match self {
            Self::Base => SHA256,
            Self::Small => [
                0x1b, 0xe3, 0xa9, 0xb2, 0x06, 0x38, 0x67, 0xb9, 0x37, 0xe6, 0x4e, 0x2e, 0xc7, 0x48,
                0x33, 0x64, 0xa7, 0x99, 0x17, 0xe1, 0x57, 0xfa, 0x98, 0xc5, 0xd9, 0x4b, 0x5c, 0x1f,
                0xff, 0xea, 0x98, 0x7b,
            ],
            Self::Medium => [
                0x6c, 0x14, 0xd5, 0xad, 0xee, 0x5f, 0x86, 0x39, 0x40, 0x37, 0xb4, 0xe4, 0xe8, 0xb5,
                0x9f, 0x16, 0x73, 0xb6, 0xce, 0xe1, 0x0e, 0x3c, 0xf0, 0xb1, 0x1b, 0xbd, 0xbe, 0xe7,
                0x9c, 0x15, 0x62, 0x08,
            ],
            Self::LargeV3TurboQ5 => [
                0x39, 0x42, 0x21, 0x70, 0x9c, 0xd5, 0xad, 0x1f, 0x40, 0xc4, 0x6e, 0x60, 0x31, 0xca,
                0x61, 0xbc, 0xe8, 0x89, 0x31, 0xe6, 0xe0, 0x88, 0xc1, 0x88, 0x29, 0x4c, 0x6d, 0x5a,
                0x55, 0xff, 0xa7, 0xe2,
            ],
            Self::LargeV3Turbo => [
                0x1f, 0xc7, 0x0f, 0x77, 0x4d, 0x38, 0xeb, 0x16, 0x99, 0x93, 0xac, 0x39, 0x1e, 0xea,
                0x35, 0x7e, 0xf4, 0x7c, 0x88, 0x75, 0x7e, 0xf7, 0x2e, 0xe5, 0x94, 0x38, 0x79, 0xb7,
                0xe8, 0xe2, 0xbc, 0x69,
            ],
        }
    }
}

static ACTIVE_TIER: AtomicU8 = AtomicU8::new(ModelTier::Base as u8);

pub fn active_tier() -> ModelTier {
    ModelTier::from_u8(ACTIVE_TIER.load(Ordering::Acquire))
}

pub fn set_model_tier(tier: ModelTier) {
    ACTIVE_TIER.store(tier as u8, Ordering::Release);
}

const MISSING: &str =
    "The local speech model is missing. Install Skydive with voice support or type your request.";
const INVALID: &str =
    "The local speech model failed verification. Reinstall Skydive or type your request.";
pub(super) const STOPPED: &str = "Stopped.";

fn location_for(
    exe: &Path,
    mac: bool,
    development: Option<PathBuf>,
    filename: &str,
) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if mac && dir.ends_with("Contents/MacOS") {
        return Some(dir.parent()?.join("Resources").join(filename));
    }
    if let Some(path) = development {
        return path.is_absolute().then_some(path);
    }
    (!mac).then(|| dir.join(filename))
}

#[cfg(test)]
fn location(exe: &Path, mac: bool, development: Option<PathBuf>) -> Option<PathBuf> {
    location_for(exe, mac, development, FILENAME)
}

static INSTALL_ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
pub fn set_install_folder(root: PathBuf) {
    if root.is_absolute() {
        let _ = INSTALL_ROOT.set(root);
    }
}
pub fn verify_install(path: &Path) -> Result<(), &'static str> {
    verify_tier_install(path, ModelTier::Base)
}
pub fn verify_tier_install(path: &Path, tier: ModelTier) -> Result<(), &'static str> {
    verified(path, tier.size_bytes(), tier.sha256(), &|| true).map(drop)
}

fn path_for(tier: ModelTier) -> Option<PathBuf> {
    let size = tier.size_bytes();
    if let Some(local) = INSTALL_ROOT
        .get()
        .map(|root| root.join(tier.filename()))
        .filter(|p| candidate(p, size))
    {
        return Some(local);
    }
    let development = if cfg!(debug_assertions) {
        std::env::var_os("SKY_WHISPER_MODEL_PATH").map(PathBuf::from)
    } else {
        None
    };
    location_for(
        &std::env::current_exe().ok()?,
        cfg!(target_os = "macos"),
        development,
        tier.filename(),
    )
}

fn candidate(path: &Path, size: usize) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == size as u64)
}

/// Cheap readiness hint for a specific pinned tier. Recheck exact bytes on load.
pub fn available_for(tier: ModelTier) -> bool {
    path_for(tier).is_some_and(|p| candidate(&p, tier.size_bytes()))
}

/// Cheap readiness hint for the currently configured tier (falling back to Base
/// if an optional higher tier is not staged locally).
pub fn available() -> bool {
    let tier = active_tier();
    available_for(tier) || (tier != ModelTier::Base && available_for(ModelTier::Base))
}

pub(super) fn resolved_tier(requested: ModelTier) -> ModelTier {
    if available_for(requested) || requested == ModelTier::Base {
        requested
    } else if available_for(ModelTier::Base) {
        ModelTier::Base
    } else {
        requested
    }
}

pub(super) fn read_tier(
    tier: ModelTier,
    current: &impl Fn() -> bool,
) -> Result<(ModelTier, Vec<u8>), &'static str> {
    let chosen = resolved_tier(tier);
    let bytes = verified(
        &path_for(chosen).ok_or(MISSING)?,
        chosen.size_bytes(),
        chosen.sha256(),
        current,
    )?;
    Ok((chosen, bytes))
}

fn verified(
    path: &Path,
    size: usize,
    digest: [u8; 32],
    current: &impl Fn() -> bool,
) -> Result<Vec<u8>, &'static str> {
    if !candidate(path, size) {
        return Err(MISSING);
    }
    let mut file = File::open(path).map_err(|_| MISSING)?;
    // Bound allocation even if the file grows or is replaced after preflight.
    // Pass these exact bytes to Whisper, never reopen the path after hashing.
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size)
        .map_err(|_| "Not enough memory for local voice. Type your request.")?;
    // Check cancellation between chunks, including during slow debug-mode
    // hashing. No partial buffer can reach the native model loader.
    let mut hash = Sha256::new();
    while bytes.len() < size {
        if !current() {
            return Err(STOPPED);
        }
        let start = bytes.len();
        bytes.resize(size.min(start + 1024 * 1024), 0);
        file.read_exact(&mut bytes[start..]).map_err(|_| INVALID)?;
        hash.update(&bytes[start..]);
    }
    let actual: [u8; 32] = hash.finalize().into();
    if file.read(&mut [0]).map_err(|_| INVALID)? != 0 || actual != digest {
        return Err(INVALID);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_mac_uses_its_resources_and_windows_uses_an_exe_sibling() {
        let mac = Path::new("App.app/Contents/MacOS/skydive");
        let win = Path::new("Skydive/skydive.exe");
        let other = std::env::temp_dir().join("other");
        assert_eq!(
            location(mac, true, Some(other.clone())).unwrap(),
            Path::new("App.app/Contents/Resources/ggml-base.bin")
        );
        assert_eq!(
            location(win, false, None).unwrap(),
            Path::new("Skydive/ggml-base.bin")
        );
        let dev = Path::new("target/debug/skydive");
        assert_eq!(location(dev, true, None), None);
        assert_eq!(location(dev, true, Some(other.clone())), Some(other));
        assert_eq!(location(dev, true, Some("relative.bin".into())), None);
    }

    #[test]
    fn readiness_is_not_proof_of_integrity() {
        let expected: [u8; 32] = Sha256::digest(b"abc").into();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILENAME);
        assert!(!candidate(dir.path(), 3));
        assert!(!candidate(&file, 3));
        for wrong in ["ab", "abcd"] {
            fs::write(&file, wrong).unwrap();
            assert!(verified(&file, 3, expected, &|| true).is_err());
        }
        fs::write(&file, "bad").unwrap();
        assert!(candidate(&file, 3));
        assert_eq!(verified(&file, 3, expected, &|| true), Err(INVALID));
        fs::write(&file, "abc").unwrap();
        assert_eq!(verified(&file, 3, expected, &|| true).unwrap(), b"abc");
        #[cfg(unix)]
        {
            let link = dir.path().join("alias");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            assert!(!candidate(&link, 3));
        }
    }

    #[test]
    fn cancelled_read_stops_before_hashing_the_next_chunk() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILENAME);
        let size = 1024 * 1024 + 1;
        File::create(&file).unwrap().set_len(size as u64).unwrap();
        let first = std::cell::Cell::new(true);
        assert!(matches!(
            verified(&file, size, [0; 32], &|| first.replace(false)),
            Err(STOPPED)
        ));
    }
}
