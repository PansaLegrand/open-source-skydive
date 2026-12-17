//! Native, user-selected, no-replace moves. The renderer supplies neither
//! path nor payload. OS credentials hold one unresolved receipt and Undo.
use super::*;
mod journal;
mod movement;
use crate::vault::Slot;
use journal::{Native, Store};
use movement::move_exclusive;

use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use tauri::Manager;
const STALE: &str = "The selected files, folder or approval changed. Check the locations.";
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
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy, Debug, Hash)]
enum Phase {
    Pending,
    Verified,
    Refused,
    Partial,
    Restored,
}
const MAX_FILES: usize = 32;

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Receipt {
    steps: Vec<Movement>,
    phase: Phase,
    restoring: bool,
    history: Vec<(u64, bool)>,
}
impl Receipt {
    fn prepare(files: Vec<PathBuf>, folder: &Path, count: Option<u8>) -> Answer<Self> {
        if !(1..=MAX_FILES).contains(&files.len())
            || count.is_some_and(|n| usize::from(n) != files.len())
        {
            return Err(STALE);
        }
        let steps = files
            .into_iter()
            .map(|from| Movement::prepare(from, folder.to_owned()))
            .collect::<Answer<Vec<_>>>()?;
        let row = Self {
            steps,
            phase: Phase::Refused,
            restoring: false,
            history: vec![],
        };
        row.validate()?;
        if row.observed() != Phase::Refused {
            return Err(STALE);
        }
        Ok(row)
    }
    fn validate(&self) -> Answer<()> {
        use std::collections::HashSet;
        if !(1..=MAX_FILES).contains(&self.steps.len()) || self.history.len() > 20 {
            return Err(LOCKED);
        }
        let mut ids = HashSet::new();
        let mut destinations = HashSet::new();
        for s in &self.steps {
            if s.size > LIMIT
                || !s.from.is_absolute()
                || !s.to.is_absolute()
                || s.from.file_name() != s.to.file_name()
                || s.source_folder == s.folder
                || s.to.parent() != self.steps[0].to.parent()
                || !ids.insert(s.identity)
                || !destinations.insert(s.to.to_str().ok_or(STALE)?.to_lowercase())
            {
                return Err(STALE);
            }
        }
        Ok(())
    }
    fn target(&self) -> u64 {
        let digest = Sha256::digest(serde_json::to_vec(&self.steps).expect("validated paths"));
        u64::from_be_bytes(digest[..8].try_into().unwrap())
    }
    fn positions(&self) -> Vec<Phase> {
        self.steps.iter().map(Movement::phase).collect()
    }
    fn observed(&self) -> Phase {
        let states = self.positions();
        if states.contains(&Phase::Pending) {
            Phase::Pending
        } else if states.iter().all(|s| *s == Phase::Verified) {
            Phase::Verified
        } else if states.iter().all(|s| *s == Phase::Refused) {
            if self.restoring {
                Phase::Restored
            } else {
                Phase::Refused
            }
        } else {
            Phase::Partial
        }
    }
}
fn recover(store: &impl Store) -> Answer<Option<Receipt>> {
    let Some(mut row) = store.read()? else {
        return Ok(None);
    };
    row.validate()?;
    if row.phase == Phase::Pending {
        row.phase = row.observed();
        if row.phase == Phase::Pending {
            return Err(LOCKED);
        }
        store.write(&row)?;
    }
    Ok(Some(row))
}

struct Approved {
    row: Receipt,
    baseline: Vec<Phase>,
    restore: bool,
    expires: Instant,
}
impl skydive_controller::ActionPolicy for Approved {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        if self.expires > Instant::now() && self.row.validate().is_ok() {
            skydive_controller::RiskTier::Bounded
        } else {
            skydive_controller::RiskTier::Consequential
        }
    }
}
impl Approved {
    fn target(&self) -> u64 {
        let mut hash = DefaultHasher::new();
        (self.row.target(), self.restore, &self.baseline).hash(&mut hash);
        hash.finish()
    }
}
fn confirm(row: Receipt, restore: bool, review: impl FnOnce(&str) -> bool) -> Answer<Approved> {
    row.validate()?;
    let baseline = row.positions();
    if !matches!(
        (restore, row.phase),
        (true, Phase::Verified | Phase::Partial) | (false, Phase::Refused)
    ) || baseline.contains(&Phase::Pending)
        || row.observed() != row.phase
    {
        return Err(LOCKED);
    }
    let mut details=String::from("No overwrite. Synced folders may publish changes. Paths and fingerprints stay in the OS credential store. Stop can leave a partial move.\n");
    for (step, position) in row.steps.iter().zip(&baseline) {
        if restore && *position == Phase::Refused {
            details.push_str(&format!("\nAlready in place · {}\n", step.from.display()));
            continue;
        }
        let (from, to) = if restore {
            (&step.to, &step.from)
        } else {
            (&step.from, &step.to)
        };
        details.push_str(&format!(
            "\n{}\n→ {}\n{} bytes\n",
            from.display(),
            to.display(),
            step.size
        ));
    }
    let expires = Instant::now() + Duration::from_secs(120);
    if !review(&details) || Instant::now() >= expires || row.positions() != baseline {
        return Err(STALE);
    }
    Ok(Approved {
        row,
        baseline,
        restore,
        expires,
    })
}

fn dispatch(
    permit: ActionPermit<Approved>,
    store: &impl Store,
    active: impl Fn() -> bool,
) -> Option<Phase> {
    if permit.operation().target() != permit.view().target {
        return Some(Phase::Refused);
    }
    let Approved {
        mut row,
        baseline,
        restore,
        expires,
    } = permit.into_operation();
    let ready = || Instant::now() < expires && active();
    if !ready() || row.positions() != baseline {
        return Some(Phase::Refused);
    }
    let previous = store.read().ok()?;
    if restore {
        let prev = previous?;
        if prev.target() != row.target() || prev.phase != row.phase || prev.positions() != baseline
        {
            return None;
        }
    } else if let Some(prev) = previous {
        if matches!(prev.phase, Phase::Pending | Phase::Partial) {
            return None;
        }
        let entry = (prev.target(), prev.phase == Phase::Verified);
        row.history = prev.history;
        row.history.push(entry);
        if row.history.len() > 20 {
            row.history.remove(0);
        }
    }
    // The complete intent is durable before the first rename. Every source
    // identity has only two possible locations. Recovery never repeats work.
    row.phase = Phase::Pending;
    row.restoring = restore;
    if store.write(&row).is_err() {
        return Some(Phase::Refused);
    }
    for index in 0..row.steps.len() {
        if !ready() {
            break;
        }
        let i = if restore {
            row.steps.len() - 1 - index
        } else {
            index
        };
        if restore && baseline[i] == Phase::Refused {
            continue;
        }
        let step = &row.steps[i];
        let inverse;
        let next = if restore {
            let Ok(back) = step.inverse() else { break };
            inverse = back;
            &inverse
        } else {
            step
        };
        if next.phase() != Phase::Refused
            || !ready()
            || !move_exclusive(&next.from, &next.to)
            || next.phase() != Phase::Verified
        {
            break;
        }
    }
    row.phase = row.observed();
    store.write(&row).ok()?;
    (row.phase != Phase::Pending).then_some(row.phase)
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Move,
    Undo,
    Check,
    Proposed,
}
pub(super) struct Request {
    pub turn: u64,
    pub until: Instant,
    pub intent: Intent,
}
pub(super) enum Intent {
    Move {
        folder: Option<String>,
        count: Option<u8>,
    },
    Undo(u64),
}

fn execute(
    rt: &Runtime,
    turn: u64,
    window: &WebviewWindow,
    choice: Choice,
    request: Option<Request>,
) -> Answer<String> {
    let previous = recover(&Native)?;
    let current = || lock_session(rt).current(turn);
    if !current() {
        return Err(STALE);
    }
    if matches!(choice, Choice::Check) {
        return Ok(match previous.as_ref().map(Receipt::observed) {
            Some(Phase::Verified) => "All files are at their destinations. Undo is available.",
            Some(Phase::Partial) => "Some files moved. Review Undo to restore them.",
            Some(Phase::Pending) => return Err(LOCKED),
            _ => "No current verified move to undo.",
        }
        .into());
    }
    if !native::capabilities().global_stop || native::physical_input_age_ms().is_none() {
        return Err("Enable global Stop and input monitoring before moving files.");
    }
    let until = request.as_ref().map(|r| r.until);
    let intent = request.map(|r| r.intent);
    let restore = matches!(choice, Choice::Undo) || matches!(intent, Some(Intent::Undo(_)));
    let row = if restore {
        let row = previous.ok_or("No verified file move to undo.")?;
        if matches!(intent,Some(Intent::Undo(expected)) if expected!=row.target()) {
            return Err(STALE);
        }
        row
    } else {
        if previous.is_some_and(|r| r.phase == Phase::Partial) {
            return Err("Restore the partial move before starting another.");
        }
        let (folder, count) = match intent {
            Some(Intent::Move { folder, count }) => (folder, count),
            _ => (None, None),
        };
        let title = count.map_or_else(
            || "Choose 1–32 local files".into(),
            |n| format!("Choose exactly {n} local files"),
        );
        let files = rfd::FileDialog::new()
            .set_parent(window)
            .set_title(title)
            .pick_files()
            .ok_or(STALE)?;
        if !current()
            || !(1..=MAX_FILES).contains(&files.len())
            || count.is_some_and(|n| usize::from(n) != files.len())
        {
            return Err("Choose the requested number of files, from 1 to 32.");
        }
        let dir = rfd::FileDialog::new()
            .set_parent(window)
            .set_title("Choose an existing destination folder")
            .pick_folder()
            .ok_or(STALE)?;
        if folder
            .as_ref()
            .is_some_and(|name| dir.file_name().and_then(|v| v.to_str()) != Some(name.as_str()))
        {
            return Err(STALE);
        }
        Receipt::prepare(files, &dir, count)?
    };
    let target = row.target();
    let title = if restore {
        "Undo this file move?"
    } else {
        "Move the selected files?"
    };
    let approved = confirm(row, restore, |details| {
        current()
            && until.is_none_or(|t| Instant::now() < t)
            && rfd::MessageDialog::new()
                .set_parent(window)
                .set_title(title)
                .set_description(details)
                .set_buttons(rfd::MessageButtons::OkCancel)
                .show()
                == rfd::MessageDialogResult::Ok
    })?;
    let (permit, view) = {
        let mut s = lock_session(rt);
        if !s.current(turn) || until.is_some_and(|t| Instant::now() >= t) {
            return Err(STALE);
        }
        let id = s.alloc_id();
        s.execution.revision += 1;
        let view = View {
            window: 0,
            revision: s.execution.revision,
            target: approved.target(),
        };
        let ticket = s
            .controller
            .arm_action(id, Mode::Act, view, 1, approved)
            .ok_or(STALE)?;
        (
            s.controller.authorize(ticket, view).map_err(|_| STALE)?,
            view,
        )
    };
    let id = permit.id();
    let start = Instant::now();
    let phase = dispatch(permit, &Native, || {
        current()
            && native::physical_input_age_ms()
                .is_some_and(|a| u128::from(a) > start.elapsed().as_millis())
    });
    let expected = if restore {
        Phase::Restored
    } else {
        Phase::Verified
    };
    let mut s = lock_session(rt);
    s.execution.revision += 1;
    let after = View {
        revision: s.execution.revision,
        ..view
    };
    let decision = s
        .controller
        .observe(id, after, phase.map(|p| u64::from(p == expected)));
    if !s.current(turn) {
        return Err("Stopped. Check the last file move before continuing.");
    }
    if matches!(phase, Some(Phase::Verified | Phase::Partial)) {
        s.reviews.file_undo = Some(target);
        s.reviews.undo = None;
    }
    match decision {
        Decision::Verified if restore => {
            s.reviews.file_undo = None;
            Ok("Original file locations and contents verified.".into())
        }
        Decision::Verified => {
            s.push_history(
                "Move selected files",
                "Verified local file move. Use window_action undo to restore the files.".into(),
            );
            Ok("File move verified. Say or type “Undo” to restore the files.".into())
        }
        Decision::Mismatch if phase == Some(Phase::Partial) => {
            Err("Only part of the move completed. Review Undo to restore the moved files.")
        }
        Decision::Mismatch => Err(STALE),
        _ => Err(LOCKED),
    }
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
            || (s.scope().is_some() && !matches!(choice, Choice::Proposed))
            || s.target.capture.is_some()
        {
            return Err(STALE);
        }
        let request = if matches!(choice, Choice::Proposed) {
            Some(
                s.reviews
                    .files
                    .take()
                    .filter(|r| r.turn == expected && r.until > Instant::now())
                    .ok_or(STALE)?,
            )
        } else {
            None
        };
        let id = s.begin_turn()?;
        if request.is_some() {
            s.target.attached_draft = None;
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
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("organizer.lock"))
            .map_err(|_| LOCKED)?;
        lock.try_lock()
            .map_err(|_| "Another organizer is active.")?;
        execute(&rt, turn, &window, choice, request)
    })
    .await
    .map_err(|_| LOCKED)?
}
#[cfg(test)]
mod tests;
