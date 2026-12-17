use super::*;
fn identity(path: &Path, directory: bool) -> Answer<u128> {
    let meta = fs::symlink_metadata(path).map_err(|_| STALE)?;
    if !path.is_absolute()
        || path.to_str().is_none_or(|s| {
            s.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        })
        || meta.is_symlink()
        || (directory && !meta.is_dir())
        || (!directory && (!meta.is_file() || meta.len() > LIMIT))
    {
        return Err(STALE);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if !directory && meta.nlink() != 1 {
            return Err(STALE);
        }
        Ok((u128::from(meta.dev()) << 64) | u128::from(meta.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::{
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        };
        use windows::Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{
                GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
                FILE_FLAG_OPEN_REPARSE_POINT,
            },
        };
        if meta.file_attributes() & 0x400 != 0 {
            return Err(STALE);
        }
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(path)
            .map_err(|_| STALE)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe {
            GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &raw mut info)
                .map_err(|_| STALE)?;
        }
        if !directory && info.nNumberOfLinks != 1 {
            return Err(STALE);
        }
        Ok((u128::from(info.dwVolumeSerialNumber) << 64)
            | (u128::from(info.nFileIndexHigh) << 32)
            | u128::from(info.nFileIndexLow))
    }
}

fn fingerprint(path: &Path) -> Answer<(u128, u64, [u8; 32])> {
    let id = identity(path, false)?;
    let mut hash = Sha256::new();
    let mut file = fs::File::open(path).map_err(|_| STALE)?.take(LIMIT + 1);
    let mut len = 0;
    let mut buf = [0u8; 65536];
    loop {
        let count = file.read(&mut buf).map_err(|_| STALE)?;
        if count == 0 {
            break;
        }
        len += count as u64;
        hash.update(&buf[..count]);
    }
    if len > LIMIT || identity(path, false)? != id {
        return Err(STALE);
    }
    Ok((id, len, hash.finalize().into()))
}
impl Movement {
    pub(super) fn prepare(from: PathBuf, folder: PathBuf) -> Answer<Self> {
        let source_folder = identity(from.parent().ok_or(STALE)?, true)?;
        let (identity_file, size, digest) = fingerprint(&from)?;
        let parent = identity(&folder, true)?;
        let to = folder.join(from.file_name().ok_or(STALE)?);
        if to.try_exists().map_err(|_| STALE)? || identity_file >> 64 != parent >> 64 {
            return Err(STALE);
        }
        Ok(Self {
            from,
            to,
            identity: identity_file,
            source_folder,
            folder: parent,
            size,
            digest,
        })
    }
    pub(super) fn phase(&self) -> Phase {
        let expected = (self.identity, self.size, self.digest);
        let absent = |path: &Path| {
            fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        };
        if self.to.parent().and_then(|p| identity(p, true).ok()) != Some(self.folder)
            || self.from.parent().and_then(|p| identity(p, true).ok()) != Some(self.source_folder)
        {
            return Phase::Pending;
        }
        if absent(&self.from) && fingerprint(&self.to).ok() == Some(expected) {
            Phase::Verified
        } else if absent(&self.to) && fingerprint(&self.from).ok() == Some(expected) {
            Phase::Refused
        } else {
            Phase::Pending
        }
    }
    pub(super) fn inverse(&self) -> Answer<Self> {
        if self.phase() != Phase::Verified {
            return Err(LOCKED);
        }
        let reverse = Self::prepare(self.to.clone(), self.from.parent().ok_or(STALE)?.to_owned())?;
        if reverse.digest != self.digest
            || reverse.identity != self.identity
            || reverse.to != self.from
        {
            return Err(STALE);
        }
        Ok(reverse)
    }
}
#[cfg(target_os = "macos")]
pub(super) fn move_exclusive(from: &Path, to: &Path) -> bool {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let (Ok(a), Ok(b)) = (
        CString::new(from.as_os_str().as_bytes()),
        CString::new(to.as_os_str().as_bytes()),
    ) else {
        return false;
    };
    unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) == 0 }
}
#[cfg(windows)]
pub(super) fn move_exclusive(from: &Path, to: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH},
    };
    let a: Vec<_> = from.as_os_str().encode_wide().chain([0]).collect();
    let b: Vec<_> = to.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        MoveFileExW(
            PCWSTR(a.as_ptr()),
            PCWSTR(b.as_ptr()),
            MOVEFILE_WRITE_THROUGH,
        )
        .is_ok()
    }
}
#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn move_exclusive(_: &Path, _: &Path) -> bool {
    false
}
