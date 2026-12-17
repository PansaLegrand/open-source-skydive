//! A packaged Whisper base model. No downloads, working-directory search,
//! webview-supplied paths or unverified filenames reach the decoder.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

const FILENAME: &str = "ggml-base.bin";
// ggerganov/whisper.cpp @ 5359861c739e955e79d9a303bcbc70fb988958b1
pub(super) const SIZE: usize = 147_951_465;
const SHA256: [u8; 32] = [
    0x60, 0xed, 0x5b, 0xc3, 0xdd, 0x14, 0xee, 0xa8, 0x56, 0x49, 0x3d, 0x33, 0x43, 0x49, 0xb4, 0x05,
    0x78, 0x2d, 0xdc, 0xaf, 0x00, 0x28, 0xd4, 0xb5, 0xdf, 0x40, 0x88, 0x34, 0x5f, 0xba, 0x2e, 0xfe,
];
const MISSING: &str =
    "The local speech model is missing. Install Skydive with voice support or type your request.";
const INVALID: &str =
    "The local speech model failed verification. Reinstall Skydive or type your request.";
pub(super) const STOPPED: &str = "Stopped.";

fn location(exe: &Path, mac: bool, development: Option<PathBuf>) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if mac && dir.ends_with("Contents/MacOS") {
        return Some(dir.parent()?.join("Resources").join(FILENAME));
    }
    if let Some(path) = development {
        return path.is_absolute().then_some(path);
    }
    (!mac).then(|| dir.join(FILENAME))
}

static INSTALL: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
pub fn set_install_folder(root: PathBuf) {
    if root.is_absolute() {
        let _ = INSTALL.set(root.join(FILENAME));
    }
}
pub fn verify_install(path: &Path) -> Result<(), &'static str> {
    verified(path, SIZE, SHA256, &|| true).map(drop)
}
fn path() -> Option<PathBuf> {
    if let Some(local) = INSTALL.get().filter(|p| candidate(p, SIZE)) {
        return Some(local.clone());
    }
    let development = if cfg!(debug_assertions) {
        std::env::var_os("SKY_WHISPER_MODEL_PATH").map(PathBuf::from)
    } else {
        None
    };
    location(
        &std::env::current_exe().ok()?,
        cfg!(target_os = "macos"),
        development,
    )
}

fn candidate(path: &Path, size: usize) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == size as u64)
}

/// Cheap readiness hint only. Recheck the exact bytes on every model load.
pub fn available() -> bool {
    path().is_some_and(|p| candidate(&p, SIZE))
}

pub(super) fn read(current: &impl Fn() -> bool) -> Result<Vec<u8>, &'static str> {
    verified(&path().ok_or(MISSING)?, SIZE, SHA256, current)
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
