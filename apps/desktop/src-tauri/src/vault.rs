//! Native-only credential slots. No API accepts a renderer-supplied slot name.
pub(crate) const ERROR: &str = "The system credential store is unavailable or access was denied.";
pub(crate) type Result<T> = std::result::Result<T, &'static str>;
const SERVICE: &str = "io.github.pansalegrand.opensourceskydive";
#[derive(Clone, Copy)]
pub(crate) enum Slot {
    Planner,
    Journal,
    JournalPart(u8, u8),
}
impl Slot {
    fn name(self) -> String {
        match self {
            Self::Planner => "planner-v1".into(),
            Self::Journal => "receipt-v1".into(),
            Self::JournalPart(bank, index) => format!("move-v2-{bank}-{index}"),
        }
    }
    pub(crate) fn read(self) -> Result<Option<Vec<u8>>> {
        platform::read(&self.name())
    }
    pub(crate) fn save(self, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() || bytes.len() > 2500 {
            return Err("Credential record exceeds the platform limit.");
        }
        platform::write(&self.name(), Some(bytes))
    }
    pub(crate) fn remove(self) -> Result<()> {
        platform::write(&self.name(), None)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use security_framework::passwords::*;
    pub(super) fn read(account: &str) -> Result<Option<Vec<u8>>> {
        match get_generic_password(SERVICE, account) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.code() == -25300 => Ok(None),
            _ => Err(ERROR),
        }
    }
    pub(super) fn write(account: &str, bytes: Option<&[u8]>) -> Result<()> {
        match bytes {
            Some(v) => set_generic_password(SERVICE, account, v).map_err(|_| ERROR),
            None => match delete_generic_password(SERVICE, account) {
                Ok(()) => Ok(()),
                Err(e) if e.code() == -25300 => Ok(()),
                _ => Err(ERROR),
            },
        }
    }
}
#[cfg(windows)]
mod platform {
    use super::*;
    use windows::{
        core::{PCWSTR, PWSTR},
        Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::*},
    };
    fn target(account: &str) -> Vec<u16> {
        format!("{SERVICE}/{account}")
            .encode_utf16()
            .chain([0])
            .collect()
    }
    pub(super) fn read(account: &str) -> Result<Option<Vec<u8>>> {
        let name = target(account);
        let mut credential = std::ptr::null_mut();
        // SAFETY: CredReadW owns one allocation through CredFree. Copy only its bounded blob.
        unsafe {
            if let Err(e) = CredReadW(
                PCWSTR(name.as_ptr()),
                CRED_TYPE_GENERIC,
                None,
                &raw mut credential,
            ) {
                return if e.code() == ERROR_NOT_FOUND.to_hresult() {
                    Ok(None)
                } else {
                    Err(ERROR)
                };
            }
            let item = credential.as_ref().ok_or(ERROR)?;
            let bytes = if !item.CredentialBlob.is_null()
                && (1..=2500).contains(&item.CredentialBlobSize)
            {
                Ok(Some(
                    std::slice::from_raw_parts(
                        item.CredentialBlob,
                        item.CredentialBlobSize as usize,
                    )
                    .to_vec(),
                ))
            } else {
                Err(ERROR)
            };
            CredFree(credential.cast());
            bytes
        }
    }
    pub(super) fn write(account: &str, bytes: Option<&[u8]>) -> Result<()> {
        let mut name = target(account);
        // SAFETY: the two buffers live for the duration of the synchronous Win32 call.
        unsafe {
            if let Some(bytes) = bytes {
                let item = CREDENTIALW {
                    Type: CRED_TYPE_GENERIC,
                    TargetName: PWSTR(name.as_mut_ptr()),
                    CredentialBlob: bytes.as_ptr().cast_mut(),
                    CredentialBlobSize: bytes.len() as u32,
                    Persist: CRED_PERSIST_LOCAL_MACHINE,
                    ..Default::default()
                };
                CredWriteW(&raw const item, 0).map_err(|_| ERROR)
            } else {
                match CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) {
                    Ok(()) => Ok(()),
                    Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
                    _ => Err(ERROR),
                }
            }
        }
    }
}
#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use super::*;
    pub(super) fn read(_: &str) -> Result<Option<Vec<u8>>> {
        Err(ERROR)
    }
    pub(super) fn write(_: &str, _: Option<&[u8]>) -> Result<()> {
        Err(ERROR)
    }
}

#[cfg(test)]
#[test]
#[ignore = "Uses a new random temporary credential on the local OS"]
fn ephemeral_vault_roundtrip() {
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).unwrap();
    let name = format!("disposable-{nonce:x?}");
    assert!(platform::read(&name).unwrap().is_none());
    platform::write(&name, Some(b"synthetic credential")).unwrap();
    let observed = platform::read(&name);
    platform::write(&name, None).unwrap();
    assert_eq!(observed.unwrap().unwrap(), b"synthetic credential");
    assert!(platform::read(&name).unwrap().is_none());
}
