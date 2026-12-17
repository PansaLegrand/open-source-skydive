//! One native review, a write-ahead receipt for both files and a bounded
//! sequence of no-replace renames. Recovery observes, it never replays.
use super::*;

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Partner {
    other: Movement,
    both: bool,
    restoring: bool,
    roundtrip: bool,
}
impl Receipt {
    fn partner(&self) -> &Movement {
        &self.pair.as_ref().expect("pair receipt").other
    }
    pub(super) fn observed(&self) -> Phase {
        let Some(pair) = &self.pair else {
            return self.step.phase();
        };
        match (self.step.phase(), pair.other.phase()) {
            (Phase::Verified, Phase::Verified) => Phase::Verified,
            (Phase::Refused, Phase::Refused) if pair.both || pair.restoring => Phase::Restored,
            (Phase::Refused, Phase::Refused) => Phase::Refused,
            (Phase::Refused, Phase::Verified) | (Phase::Verified, Phase::Refused) => Phase::Partial,
            _ => Phase::Pending,
        }
    }
    fn positions(&self) -> [Phase; 2] {
        [self.step.phase(), self.partner().phase()]
    }
    fn key(&self, restore: bool) -> u64 {
        let mut h = Sha256::new();
        h.update(self.step.target().to_be_bytes());
        h.update(self.partner().target().to_be_bytes());
        h.update([restore as u8, self.pair.as_ref().unwrap().roundtrip as u8]);
        u64::from_le_bytes(h.finalize()[..8].try_into().unwrap())
    }
}
pub(in crate::session) struct Request {
    pub turn: u64,
    pub folder: String,
    pub undo: bool,
    pub until: Instant,
}
struct Pair {
    baseline: [Phase; 2],
    receipt: Receipt,
    restore: bool,
    until: Instant,
}
impl skydive_controller::ActionPolicy for Pair {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        if Instant::now() < self.until {
            skydive_controller::RiskTier::Bounded
        } else {
            skydive_controller::RiskTier::Consequential
        }
    }
}

fn prepare(from: [PathBuf; 2], folder: PathBuf, request: &Request) -> Answer<Receipt> {
    let [a, b] = from;
    if request.until <= Instant::now()
        || folder.file_name().and_then(|n| n.to_str()) != Some(request.folder.as_str())
        || a.parent() != b.parent()
        || a.parent() != folder.parent()
    {
        return Err(STALE);
    }
    let first = Movement::prepare(a, folder.clone())?;
    let other = Movement::prepare(b, folder)?;
    if first.identity == other.identity
        || first.folder != other.folder
        || first.source_folder != other.source_folder
        || first.to == other.to
        || first.source_folder == first.folder
    {
        return Err(STALE);
    }
    let receipt = Receipt {
        step: first,
        pair: Some(Partner {
            other,
            both: false,
            restoring: false,
            roundtrip: request.undo,
        }),
        phase: Phase::Refused,
        history: vec![],
    };
    if receipt.observed() != Phase::Refused {
        return Err(STALE);
    }
    Ok(receipt)
}

fn confirm_pair(row: Receipt, restore: bool, review: impl FnOnce(&str) -> bool) -> Answer<Pair> {
    let until = Instant::now() + Duration::from_secs(60);
    if row.pair.is_none()
        || row.observed() != row.phase
        || !matches!(
            (restore, row.phase),
            (true, Phase::Partial | Phase::Verified) | (false, Phase::Refused)
        )
    {
        return Err(LOCKED);
    }
    let baseline = row.positions();
    let operation = if restore {
        "Restore the moved files to their original locations"
    } else if row.pair.as_ref().unwrap().roundtrip {
        "Move both, verify, then restore both"
    } else {
        "Move both and keep Undo available"
    };
    let mut details=format!("{operation}. No overwrites. A stop can leave one file moved. Synced folders can publish changes. Paths and fingerprints stay in the OS credential store.\n");
    for (step, position) in [&row.step, row.partner()].into_iter().zip(baseline) {
        if restore && position == Phase::Refused {
            details.push_str(&format!(
                "\nAlready in place, unchanged\n{}\n",
                step.from.display()
            ));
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
    if !review(&details)
        || Instant::now() >= until
        || row.observed() != row.phase
        || row.positions() != baseline
    {
        return Err(STALE);
    }
    Ok(Pair {
        baseline,
        receipt: row,
        restore,
        until,
    })
}

fn dispatch_pair(
    permit: ActionPermit<Pair>,
    store: &impl Store,
    active: impl Fn() -> bool,
) -> Option<Phase> {
    let target = permit.view().target;
    let Pair {
        baseline,
        receipt: mut row,
        restore,
        until,
    } = permit.into_operation();
    let ready = || Instant::now() < until && active();
    if target != row.key(restore)
        || !ready()
        || row.observed() != row.phase
        || row.positions() != baseline
    {
        return Some(Phase::Refused);
    }
    let prior = store.read().ok()?;
    if restore {
        let previous =
            prior.filter(|r| r.pair.is_some() && r.key(true) == target && r.phase == row.phase)?;
        if previous.observed() != row.phase {
            return None;
        }
    } else if let Some(prior) = prior {
        if matches!(prior.phase, Phase::Partial | Phase::Pending) {
            return None;
        }
        row.history = prior.history;
        row.history
            .push((prior.step.target(), prior.phase == Phase::Verified));
        if row.history.len() > 20 {
            row.history.remove(0);
        }
    }
    row.phase = Phase::Pending;
    row.pair.as_mut()?.restoring = restore;
    // This durable write precedes the first rename. An oversized receipt
    // or unavailable credential store must leave both originals untouched.
    if store.write(&row).is_err() {
        return Some(Phase::Refused);
    }
    let roundtrip = row.pair.as_ref()?.roundtrip;
    if !restore {
        for (step, expected) in [(&row.step, Phase::Refused), (row.partner(), Phase::Partial)] {
            if row.observed() != expected
                || step.phase() != Phase::Refused
                || !ready()
                || !move_exclusive(&step.from, &step.to)
                || step.phase() != Phase::Verified
            {
                break;
            }
            store.write(&row).ok()?;
        }
        if row.observed() == Phase::Verified {
            row.pair.as_mut()?.both = true;
            store.write(&row).ok()?;
        }
    }
    // Restore in reverse order on request, or compensate a definite partial
    // failure. Stop takes priority over compensation. Never touch an unknown.
    if restore || roundtrip || row.observed() == Phase::Partial {
        for (i, step) in [(1, row.partner()), (0, &row.step)] {
            if restore && baseline[i] != Phase::Verified {
                continue;
            }
            if row.observed() == Phase::Pending {
                break;
            }
            if step.phase() == Phase::Refused {
                continue;
            }
            let Ok(back) = step.inverse() else { break };
            if back.phase() != Phase::Refused
                || !ready()
                || !move_exclusive(&back.from, &back.to)
                || back.phase() != Phase::Verified
            {
                break;
            }
            store.write(&row).ok()?;
        }
    }
    row.phase = row.observed();
    store.write(&row).ok()?;
    (row.phase != Phase::Pending).then_some(row.phase)
}

pub(super) fn run(
    rt: &Runtime,
    window: &WebviewWindow,
    turn: u64,
    previous: Option<Receipt>,
    request: Option<Request>,
) -> Answer<String> {
    let current = || lock_session(rt).current(turn);
    let restore = request.is_none();
    let row = if let Some(request) = request {
        if previous.is_some_and(|row| row.phase == Phase::Partial) {
            return Err(LOCKED);
        }
        let files = rfd::FileDialog::new()
            .set_parent(window)
            .set_title("Choose exactly two local drafts in one folder")
            .pick_files()
            .ok_or(STALE)?;
        if !current() || files.len() != 2 {
            return Err(STALE);
        }
        let folder = rfd::FileDialog::new()
            .set_parent(window)
            .set_title(format!("Choose the existing {} subfolder", request.folder))
            .pick_folder()
            .ok_or(STALE)?;
        prepare(files.try_into().map_err(|_| STALE)?, folder, &request)?
    } else {
        previous.ok_or(LOCKED)?
    };
    let pair = confirm_pair(row, restore, |details| {
        current()
            && rfd::MessageDialog::new()
                .set_parent(window)
                .set_title("Review both files")
                .set_description(details)
                .set_buttons(rfd::MessageButtons::OkCancel)
                .show()
                == rfd::MessageDialogResult::Ok
    })?;
    let expected = if restore || pair.receipt.pair.as_ref().unwrap().roundtrip {
        Phase::Restored
    } else {
        Phase::Verified
    };
    let (permit, view) = {
        let mut s = lock_session(rt);
        if !s.current(turn) {
            return Err(STALE);
        }
        let id = s.alloc_id();
        s.execution.revision += 1;
        let view = View {
            window: 0,
            revision: s.execution.revision,
            target: pair.receipt.key(restore),
        };
        let ticket = s
            .controller
            .arm_action(id, Mode::Act, view, 1, pair)
            .ok_or(STALE)?;
        (
            s.controller.authorize(ticket, view).map_err(|_| STALE)?,
            view,
        )
    };
    let id = permit.id();
    let start = Instant::now();
    let phase = dispatch_pair(permit, &Native, || {
        current()
            && native::physical_input_age_ms()
                .is_some_and(|a| u128::from(a) > start.elapsed().as_millis())
    });
    let mut s = lock_session(rt);
    s.execution.revision += 1;
    let after = View {
        revision: s.execution.revision,
        ..view
    };
    match s.controller.observe(id,after,phase.map(|p|u64::from(p==expected))) {
        Decision::Verified if expected==Phase::Restored=>Ok("Both originals verified in place. No file was overwritten.".into()),
        Decision::Verified=>Ok("Both files verified at their new locations. Undo is available.".into()),
        Decision::Mismatch=>Err("The full sequence did not finish. Check both locations and use Undo for any verified moves."),
        _=>Err(LOCKED)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{file, Memory};
    use super::*;
    fn pair(undo: bool) -> (tempfile::TempDir, Receipt) {
        let (dir, step) = file();
        let second = step.from.with_file_name("two.txt");
        fs::write(&second, b"second").unwrap();
        let request = Request {
            turn: 1,
            folder: "review".into(),
            undo,
            until: Instant::now() + Duration::from_secs(5),
        };
        let receipt = prepare(
            [step.from, second],
            step.to.parent().unwrap().into(),
            &request,
        )
        .unwrap();
        (dir, receipt)
    }
    fn approved(row: Receipt, restore: bool) -> ActionPermit<Pair> {
        let mut c = Controller::default();
        let view = View {
            window: 0,
            revision: 1,
            target: row.key(restore),
        };
        let op = confirm_pair(row, restore, |details| {
            details.contains("two.txt") && details.contains("draft.txt")
        })
        .unwrap();
        let ticket = c.arm_action(1, Mode::Act, view, 1, op).unwrap();
        c.authorize(ticket, view).unwrap()
    }
    #[test]
    fn both_destinations_are_observed_before_automatic_undo() {
        let (_dir, row) = pair(true);
        let a = row.step.clone();
        let b = row.partner().clone();
        let store = Memory::default();
        let saw_both = std::cell::Cell::new(false);
        let status = dispatch_pair(approved(row, false), &store, || {
            if a.phase() == Phase::Verified && b.phase() == Phase::Verified {
                saw_both.set(true);
            }
            true
        });
        assert!(saw_both.get() && status == Some(Phase::Restored));
        assert!(store.read().unwrap().unwrap().observed() == Phase::Restored);
        assert_eq!(fs::read(&a.from).unwrap(), b"trial");
        assert_eq!(fs::read(&b.from).unwrap(), b"second");
    }
    #[test]
    fn collision_after_review_or_denied_confirmation_preserves_both_sources() {
        let (_dir, row) = pair(true);
        let path = row.partner().to.clone();
        assert!(confirm_pair(row, false, |_| {
            fs::write(&path, b"bystander").unwrap();
            true
        })
        .is_err());
        assert_eq!(fs::read(&path).unwrap(), b"bystander");
        let (_dir, row) = pair(false);
        assert!(confirm_pair(row, false, |_| false).is_err());
    }
    #[test]
    fn crash_or_stop_between_renames_requires_an_explicit_restoration() {
        for crash in [true, false] {
            let (_dir, mut row) = pair(true);
            let first = row.step.clone();
            let store = Memory::default();
            if crash {
                row.phase = Phase::Pending;
                store.write(&row).unwrap();
                assert!(move_exclusive(&first.from, &first.to));
            } else {
                assert!(
                    dispatch_pair(approved(row, false), &store, || first.from.exists())
                        == Some(Phase::Partial)
                );
            }
            let saved = recover(&store).unwrap().unwrap();
            assert!(
                saved.phase == Phase::Partial && first.to.exists() && saved.partner().from.exists()
            );
            assert!(dispatch_pair(approved(saved, true), &store, || true) == Some(Phase::Restored));
            assert!(first.from.exists() && !first.to.exists());
        }
    }
    #[test]
    fn one_collision_blocks_undo_of_the_entire_pair() {
        let (_dir, row) = pair(false);
        let store = Memory::default();
        assert!(dispatch_pair(approved(row, false), &store, || true) == Some(Phase::Verified));
        let saved = recover(&store).unwrap().unwrap();
        let b = saved.partner().to.clone();
        fs::write(&saved.step.from, b"new").unwrap();
        assert!(confirm_pair(saved, true, |_| true).is_err());
        assert_eq!(fs::read(&b).unwrap(), b"second");
    }
}
