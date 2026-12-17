//! Native, user-selected, no-replace moves. The renderer supplies neither
//! path nor payload. OS credentials hold one unresolved receipt and Undo.
use super::*;
mod pair;
use crate::vault::Slot;
pub(super) use pair::Request;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use tauri::Manager;
const STALE: &str = "The file, destination or approval changed. Nothing moved.";
const LOCKED: &str = "An earlier move is unresolved. Inspect both locations, then check again.";
const LIMIT: u64 = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Movement {
    from: PathBuf,
    to: PathBuf,
    digest: [u8; 32],
    identity: u128,
    source_folder: u128,
    folder: u128,
    size: u64,
}
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
enum Phase {
    Pending,
    Verified,
    Refused,
    Partial,
    Restored,
}
#[derive(Serialize, Deserialize)]
struct Receipt {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pair: Option<pair::Partner>,
    step: Movement,
    phase: Phase,
    // Last 20 settled operation fingerprints. No old paths or payloads.
    #[serde(default)]
    history: Vec<(u64, bool)>,
}
trait Store {
    fn read(&self) -> Answer<Option<Receipt>>;
    fn write(&self, row: &Receipt) -> Answer<()>;
}
struct Native;
impl Store for Native {
    fn read(&self) -> Answer<Option<Receipt>> {
        Slot::Journal
            .read()?
            .map(|b| serde_json::from_slice(&b).map_err(|_| LOCKED))
            .transpose()
    }
    fn write(&self, row: &Receipt) -> Answer<()> {
        Slot::Journal.save(&serde_json::to_vec(row).map_err(|_| LOCKED)?)
    }
}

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
    fn prepare(from: PathBuf, folder: PathBuf) -> Answer<Self> {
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
    fn phase(&self) -> Phase {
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
    fn inverse(&self) -> Answer<Self> {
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
    fn target(&self) -> u64 {
        let digest = Sha256::digest(serde_json::to_vec(self).expect("validated UTF-8 paths"));
        u64::from_be_bytes(digest[..8].try_into().unwrap())
    }
}

// Construction is private to the native confirmation path, and never deserialized.
struct Approved {
    step: Movement,
    expires: Instant,
}
impl skydive_controller::ActionPolicy for Approved {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        if self.expires > Instant::now() {
            skydive_controller::RiskTier::Bounded
        } else {
            skydive_controller::RiskTier::Consequential
        }
    }
}
fn confirm(step: Movement, review: impl FnOnce(&Movement) -> bool) -> Answer<Approved> {
    let expires = Instant::now() + Duration::from_secs(60);
    if step.phase() != Phase::Refused
        || !review(&step)
        || step.phase() != Phase::Refused
        || Instant::now() >= expires
    {
        return Err(STALE);
    }
    Ok(Approved { step, expires })
}
#[cfg(target_os = "macos")]
fn move_exclusive(from: &Path, to: &Path) -> bool {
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
fn move_exclusive(from: &Path, to: &Path) -> bool {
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
fn move_exclusive(_: &Path, _: &Path) -> bool {
    false
}

fn dispatch(
    permit: ActionPermit<Approved>,
    store: &impl Store,
    active: impl Fn() -> bool,
) -> Option<u64> {
    let view = permit.view();
    let Approved { step, expires } = permit.into_operation();
    if step.target() != view.target || !active() || step.phase() != Phase::Refused {
        return Some(0);
    }
    let history = match store.read() {
        Ok(Some(last)) if !matches!(last.phase, Phase::Partial | Phase::Pending) => {
            let mut entries = last.history;
            entries.push((last.step.target(), last.phase == Phase::Verified));
            if entries.len() > 20 {
                entries.remove(0);
            }
            entries
        }
        Ok(None) => Vec::new(),
        _ => return None,
    };
    let mut receipt = Receipt {
        pair: None,
        step,
        phase: Phase::Pending,
        history,
    };
    if store.write(&receipt).is_err() {
        return Some(0);
    }
    let step = &receipt.step;
    let issued = step.phase() == Phase::Refused
        && Instant::now() < expires
        && active()
        && move_exclusive(&step.from, &step.to);
    receipt.phase = if issued { step.phase() } else { Phase::Refused };
    if store.write(&receipt).is_err() {
        return None;
    }
    match receipt.phase {
        Phase::Verified => Some(1),
        Phase::Refused => Some(0),
        Phase::Pending | Phase::Partial | Phase::Restored => None,
    }
}
fn recover(store: &impl Store) -> Answer<Option<Receipt>> {
    let Some(mut row) = store.read()? else {
        return Ok(None);
    };
    if row.phase == Phase::Pending {
        row.phase = row.observed();
        if row.phase == Phase::Pending {
            return Err(LOCKED);
        }
        store.write(&row)?;
    }
    Ok(Some(row))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Pair,
    Move,
    Undo,
    Check,
}

#[tauri::command]
pub async fn organize_file(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, Runtime>,
    expected: u64,
    choice: Choice,
) -> Answer<String> {
    check_main(&window)?;
    if smoke_requested() {
        return Err(STALE);
    }
    let rt = Arc::clone(&state);
    let (turn, request) = {
        let mut s = lock_session(&rt);
        if !s.current(expected)
            || s.voice.handsfree.is_some()
            || s.execution.in_flight.is_some()
            || (s.scope().is_some() && !matches!(choice, Choice::Pair))
            || s.target.capture.is_some()
        {
            return Err(STALE);
        }
        let request = if matches!(choice, Choice::Pair) {
            Some(
                s.reviews
                    .pair
                    .take()
                    .filter(|r| r.turn == expected && r.until > Instant::now())
                    .ok_or(STALE)?,
            )
        } else {
            None
        };
        let id = s.begin_turn()?;
        if request.is_some() {
            s.target.selected_window = None;
            s.target.last_observation = None;
            s.history.clear();
        }
        s.execution.issuing = true;
        (id, request)
    };
    let guard = IssuingGuard { rt: rt.clone() };
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        let dir = app.path().app_local_data_dir().map_err(|_| LOCKED)?;
        fs::create_dir_all(&dir).map_err(|_| LOCKED)?;
        let lock = fs::OpenOptions::new().write(true).create(true).truncate(false)
            .open(dir.join("organizer.lock")).map_err(|_| LOCKED)?;
        lock.try_lock().map_err(|_| "Another organizer is active.")?;
        let previous = recover(&Native)?;
        let current = || lock_session(&rt).current(turn);
        if !current(){ return Err(STALE); }
        if !matches!(choice,Choice::Check) && (!native::capabilities().global_stop || native::physical_input_age_ms().is_none()){
            return Err("Enable global Stop and input monitoring before moving files.");
        }
        if previous.as_ref().is_some_and(|row|row.phase==Phase::Partial) && matches!(choice,Choice::Move|Choice::Pair) {
            return Err("A pair is partially moved. Check both files and use Undo first.");
        }
        if matches!(choice,Choice::Pair) || (matches!(choice,Choice::Undo) && previous.as_ref().is_some_and(|row|row.pair.is_some())) {
            return pair::run(&rt,&window,turn,previous,request);
        }
        let step = match choice {
            Choice::Pair=>return Err(STALE),
            Choice::Check => {
                if let Some(row)=previous.as_ref().filter(|row|row.pair.is_some()){
                    let status=match row.observed() {
                        Phase::Verified=>"Both drafts are at their destinations. Undo is available.",
                        Phase::Partial=>"Only one draft moved. Use Undo to review restoration.",
                        Phase::Restored|Phase::Refused=>"Both drafts are at their original locations.",
                        Phase::Pending=>return Err(LOCKED),
                    };
                    return Ok(status.into());
                }
                let verified=previous.is_some_and(|r| r.phase == Phase::Verified && r.step.phase()==Phase::Verified);
                return Ok(if verified {
                    "Last move verified. Undo will recheck both locations."
                } else {
                    "No current verified move to undo."
                }.into());
            }
            Choice::Undo => previous.filter(|r| r.phase == Phase::Verified)
                .ok_or("No verified move to undo.")?.step.inverse()?,
            Choice::Move => {
                let from = rfd::FileDialog::new().set_parent(&window)
                    .set_title("Choose a disposable local file").pick_file().ok_or(STALE)?;
                if !current(){return Err(STALE);}
                let folder = rfd::FileDialog::new().set_parent(&window)
                    .set_title("Choose a local destination").pick_folder().ok_or(STALE)?;
                Movement::prepare(from, folder)?
            }
        };
        let approved = confirm(step, |step| {
            let details = format!(
                "From\n{}\n\nTo\n{}\n\n{} bytes. No overwrite. Synced folders can publish changes. Paths and fingerprint stay in your OS credential store for verification and Undo.",
                step.from.display(),step.to.display(),step.size);
            current() && rfd::MessageDialog::new().set_parent(&window)
                .set_title("Move this file once?").set_description(details)
                .set_buttons(rfd::MessageButtons::OkCancel).show() == rfd::MessageDialogResult::Ok
        })?;
        let target = approved.step.target();
        let (permit, view) = {
            let mut s = lock_session(&rt);
            if !s.current(turn) {return Err(STALE);}
            let action = s.alloc_id();
            s.execution.revision += 1;
            let view = View { window:0, target, revision:s.execution.revision };
            let ticket = s.controller.arm_action(action, Mode::Act, view, 1, approved).ok_or(STALE)?;
            (s.controller.authorize(ticket,view).map_err(|_|STALE)?, view)
        };
        let action = permit.id();
        let start = Instant::now();
        let observed = dispatch(permit,&Native,|| {
            current() && native::physical_input_age_ms().is_some_and(|a| u128::from(a)>start.elapsed().as_millis())
        });
        let mut s = lock_session(&rt);
        s.execution.revision += 1;
        let after = View { revision:s.execution.revision, ..view };
        match s.controller.observe(action,after,observed) {
            Decision::Verified=>Ok("Move verified. The file is at the reviewed destination.".into()),
            Decision::Mismatch=>Err(STALE),
            _=>Err(LOCKED)
        }
    }).await.map_err(|_|LOCKED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    #[derive(Default)]
    pub(super) struct Memory(RefCell<Option<Vec<u8>>>);
    impl Store for Memory {
        fn read(&self) -> Answer<Option<Receipt>> {
            Ok(self
                .0
                .borrow()
                .as_ref()
                .map(|data| serde_json::from_slice(data).unwrap()))
        }
        fn write(&self, value: &Receipt) -> Answer<()> {
            *self.0.borrow_mut() = Some(serde_json::to_vec(value).unwrap());
            Ok(())
        }
    }
    pub(super) fn file() -> (tempfile::TempDir, Movement) {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let from = base.join("draft.txt");
        fs::write(&from, b"trial").unwrap();
        let folder = base.join("review");
        fs::create_dir(&folder).unwrap();
        (dir, Movement::prepare(from, folder).unwrap())
    }
    fn run(step: Movement, store: &impl Store, current: impl Fn() -> bool) -> Option<u64> {
        let mut c = Controller::default();
        let view = View {
            window: 0,
            revision: 1,
            target: step.target(),
        };
        let trusted = confirm(step, |_| true).unwrap();
        let ticket = c.arm_action(1, Mode::Act, view, 1, trusted).unwrap();
        dispatch(c.authorize(ticket, view).unwrap(), store, current)
    }
    #[test]
    fn twenty_verified_steps_move_and_undo_without_replacing_another_file() {
        let (_dir, first) = file();
        let store = Memory::default();
        let mut step = first.clone();
        for _ in 0..20 {
            assert_eq!(run(step, &store, || true), Some(1));
            step = recover(&store).unwrap().unwrap().step.inverse().unwrap();
        }
        assert_eq!(store.read().unwrap().unwrap().history.len(), 19);
        assert!(first.phase() == Phase::Refused);
        assert_eq!(fs::read(&first.from).unwrap(), b"trial");
    }
    #[test]
    fn crash_on_either_side_of_the_move_recovers_by_identity_without_dispatch() {
        for moved in [false, true] {
            let (_dir, step) = file();
            let store = Memory::default();
            store
                .write(&Receipt {
                    pair: None,
                    step: step.clone(),
                    phase: Phase::Pending,
                    history: vec![],
                })
                .unwrap();
            if moved {
                assert!(move_exclusive(&step.from, &step.to));
            }
            let restored = Memory(RefCell::new(store.0.into_inner()));
            let phase = recover(&restored).unwrap().unwrap().phase;
            assert_eq!(phase == Phase::Verified, moved);
            assert_eq!(step.to.exists(), moved);
            assert_eq!(step.from.exists(), !moved);
        }
    }
    #[test]
    fn edits_collision_denial_stop_or_unknown_do_not_authorize_a_move() {
        let (_dir, step) = file();
        let store = Memory::default();
        assert_eq!(run(step.clone(), &store, || false), Some(0));
        assert!(confirm(step.clone(), |_| false).is_err());
        assert!(confirm(step.clone(), |s| {
            fs::write(&s.from, b"edited").unwrap();
            true
        })
        .is_err());
        fs::write(&step.from, b"trial").unwrap();
        assert!(confirm(step.clone(), |s| {
            fs::write(&s.to, b"other").unwrap();
            true
        })
        .is_err());
        assert!(!move_exclusive(&step.from, &step.to));
        store
            .write(&Receipt {
                pair: None,
                step: step.clone(),
                phase: Phase::Pending,
                history: vec![],
            })
            .unwrap();
        assert_eq!(recover(&store).err(), Some(LOCKED));
        assert_eq!(fs::read(&step.to).unwrap(), b"other");
        assert_eq!(fs::read(&step.from).unwrap(), b"trial");
    }
}
