use super::*;
use std::cell::{Cell, RefCell};
#[derive(Default)]
struct Memory(RefCell<Option<Vec<u8>>>);
impl Store for Memory {
    fn read(&self) -> Answer<Option<Receipt>> {
        Ok(self
            .0
            .borrow()
            .as_ref()
            .map(|bytes| serde_json::from_slice(bytes).unwrap()))
    }
    fn write(&self, row: &Receipt) -> Answer<()> {
        *self.0.borrow_mut() = Some(serde_json::to_vec(row).unwrap());
        Ok(())
    }
}
pub(super) fn fixture(count: usize) -> (tempfile::TempDir, Receipt) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let folder = root.join("Review");
    fs::create_dir(&folder).unwrap();
    fs::write(root.join("bystander"), b"untouched").unwrap();
    let files = (0..count)
        .map(|i| {
            let p = root.join(format!("draft{i}.txt"));
            fs::write(&p, format!("note {i}")).unwrap();
            p
        })
        .collect();
    (
        dir,
        Receipt::prepare(files, &folder, Some(count as u8)).unwrap(),
    )
}
fn run(row: Receipt, undo: bool, store: &impl Store, current: impl Fn() -> bool) -> Option<Phase> {
    let mut controller = Controller::default();
    let approved = confirm(row, undo, |s| s.contains("draft0.txt")).unwrap();
    let view = View {
        window: 0,
        target: approved.target(),
        revision: 2,
    };
    let ticket = controller
        .arm_action(2, Mode::Act, view, 1, approved)
        .unwrap();
    dispatch(controller.authorize(ticket, view).unwrap(), store, current)
}
#[test]
fn one_two_three_fifteen_and_thirty_two_have_distinct_move_and_undo_permits() {
    for n in [1, 2, 3, 15, 32] {
        let (dir, row) = fixture(n);
        let store = Memory::default();
        assert_eq!(
            run(row.clone(), false, &store, || true),
            Some(Phase::Verified)
        );
        assert!(row.steps.iter().all(|m| m.phase() == Phase::Verified));
        let previous = recover(&store).unwrap().unwrap();
        assert_eq!(previous.steps.len(), n);
        assert_eq!(run(previous, true, &store, || true), Some(Phase::Restored));
        assert!(row.steps.iter().all(|m| m.phase() == Phase::Refused));
        assert_eq!(
            fs::read(dir.path().join("bystander")).unwrap(),
            b"untouched"
        );
        assert!(confirm(recover(&store).unwrap().unwrap(), true, |_| true).is_err());
    }
}
#[test]
fn reject_empty_oversize_wrong_count_and_duplicates() {
    let (_dir, row) = fixture(2);
    let first = &row.steps[0];
    let folder = first.to.parent().unwrap();
    for n in [0, 2, 33] {
        assert!(Receipt::prepare(vec![first.from.clone(); n], folder, None).is_err());
    }
    assert!(Receipt::prepare(vec![first.from.clone()], folder, Some(3)).is_err());
}
#[test]
fn denied_review_stale_payload_or_occupied_destination_refuses_every_step() {
    let (_dir, row) = fixture(3);
    assert!(confirm(row.clone(), false, |_| false).is_err());
    assert!(confirm(row.clone(), false, |_| {
        fs::write(&row.steps[1].to, b"other").unwrap();
        true
    })
    .is_err());
    assert!(row.steps.iter().all(|m| m.from.exists()));
    let (_dir, row) = fixture(3);
    assert!(confirm(row.clone(), false, |_| {
        fs::write(&row.steps[1].from, b"changed").unwrap();
        true
    })
    .is_err());
}
#[test]
fn takeover_and_restart_only_restore_observed_effects() {
    for undo in [false, true] {
        let (_dir, row) = fixture(15);
        let store = Memory::default();
        let mut op = row.clone();
        if undo {
            assert_eq!(run(op, false, &store, || true), Some(Phase::Verified));
            op = recover(&store).unwrap().unwrap();
        }
        let calls = Cell::new(0);
        assert_eq!(
            run(op, undo, &store, || {
                calls.set(calls.get() + 1);
                calls.get() < 8
            }),
            Some(Phase::Partial)
        );
        let restarted = Memory(RefCell::new(store.0.into_inner()));
        let saved = recover(&restarted).unwrap().unwrap();
        assert_eq!(saved.observed(), Phase::Partial);
        assert_eq!(run(saved, true, &restarted, || true), Some(Phase::Restored));
        assert_eq!(row.observed(), Phase::Refused);
    }
}
#[test]
fn crash_before_during_or_after_renames_is_observed_without_replay() {
    for n in 0..=3 {
        let (_dir, mut row) = fixture(3);
        let store = Memory::default();
        row.phase = Phase::Pending;
        store.write(&row).unwrap();
        for s in row.steps.iter().take(n) {
            assert!(move_exclusive(&s.from, &s.to));
        }
        let checked = recover(&store).unwrap().unwrap();
        assert_eq!(
            checked.phase,
            [
                Phase::Refused,
                Phase::Partial,
                Phase::Partial,
                Phase::Verified
            ][n]
        );
        assert_eq!(row.steps.iter().filter(|s| s.to.exists()).count(), n);
    }
}
#[test]
fn occupied_original_blocks_undo_including_the_other_files() {
    let (_dir, row) = fixture(3);
    let store = Memory::default();
    run(row.clone(), false, &store, || true).unwrap();
    fs::write(&row.steps[1].from, b"unrelated").unwrap();
    assert!(confirm(recover(&store).unwrap().unwrap(), true, |_| true).is_err());
    assert!(row.steps.iter().all(|s| s.to.exists()));
    assert_eq!(fs::read(&row.steps[1].from).unwrap(), b"unrelated");
}
#[test]
fn twenty_moves_and_restores_keep_bounded_history() {
    let (_dir, row) = fixture(1);
    let store = Memory::default();
    for _ in 0..20 {
        assert_eq!(
            run(row.clone(), false, &store, || true),
            Some(Phase::Verified)
        );
        assert_eq!(
            run(recover(&store).unwrap().unwrap(), true, &store, || true),
            Some(Phase::Restored)
        );
    }
    assert_eq!(store.read().unwrap().unwrap().history.len(), 19);
}
#[test]
fn failed_destination_readback_stays_unresolved() {
    let (_dir, mut row) = fixture(3);
    let store = Memory::default();
    row.phase = Phase::Pending;
    store.write(&row).unwrap();
    fs::write(&row.steps[1].to, b"unknown").unwrap();
    assert!(recover(&store).is_err());
    assert_eq!(store.read().unwrap().unwrap().phase, Phase::Pending);
}
