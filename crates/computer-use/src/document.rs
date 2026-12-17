//! B10 readback for creating one blank document, independent of OS or planner.
//! The platform observer supplies opaque, task-local identities. No document
//! text, names, paths or provider claims enter this checker. It issues no actions.

use std::collections::BTreeMap;

/// A tab can be a new document without being a new window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentId {
    /// Zero only for inventoried, non-actionable background tabs.
    pub window: u64,
    /// Stable across focus changes and unique within the application instance.
    pub document: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin {
    /// Independent evidence ties the editor to this operation. Merely seeing
    /// a new window after a dispatch is insufficient.
    CreatedBy(u64),
    Restored,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Editor {
    pub id: DocumentId,
    /// Opaque document-change token. Includes content and storage changes,
    /// excludes selection and focus. Use an incomplete snapshot if unavailable.
    pub version: u64,
    pub origin: Origin,
    pub blank: bool,
    pub editable: bool,
    pub unsaved: bool,
}

#[derive(Clone, Debug)]
pub struct DocumentSnapshot {
    pub application: u64,
    /// None only for observed absence before cold launch.
    pub pid: Option<u32>,
    pub revision: u64,
    /// False when any editor, including a background tab, may be missing.
    pub complete: bool,
    /// None for a chooser, a modal sheet or a different foreground application.
    pub focused_editor: Option<DocumentId>,
    pub editors: Vec<Editor>,
}

#[derive(Clone, Copy, Debug)]
pub struct DocumentAttempt {
    pub operation: u64,
    pub application: u64,
    /// For a cold start this comes from the independently verified launch.
    pub pid: u32,
    pub baseline_revision: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentIssue {
    Incomplete,
    Stale,
    WrongApplication,
    PriorWorkChanged,
    Ambiguous,
    Unattributed,
    WrongEditor,
}

fn index(snapshot: &DocumentSnapshot) -> Result<BTreeMap<u64, &Editor>, DocumentIssue> {
    if !snapshot.complete || (snapshot.pid.is_none() && !snapshot.editors.is_empty()) {
        return Err(DocumentIssue::Incomplete);
    }
    let mut entries = BTreeMap::new();
    for editor in &snapshot.editors {
        if editor.id.document == 0
            || (editor.id.window == 0
                && (editor.editable
                    || editor.origin != Origin::Unknown
                    || snapshot.focused_editor == Some(editor.id)))
        {
            return Err(DocumentIssue::Incomplete);
        }
        if entries.insert(editor.id.document, editor).is_some() {
            return Err(DocumentIssue::Ambiguous);
        }
    }
    if let Some(id) = snapshot.focused_editor {
        if entries
            .get(&id.document)
            .is_none_or(|editor| editor.id != id)
        {
            return Err(DocumentIssue::Incomplete);
        }
    }
    Ok(entries)
}

/// A failed check never licenses another attempt. After a possible write keep
/// its controller receipt unresolved until reconciliation. A verified destination
/// is separate from the source view used to settle that receipt.
pub fn verify_blank_document(
    attempt: &DocumentAttempt,
    before: &DocumentSnapshot,
    after: &DocumentSnapshot,
) -> Result<DocumentId, DocumentIssue> {
    if attempt.operation == 0 || attempt.application == 0 || attempt.pid == 0 {
        return Err(DocumentIssue::Incomplete);
    }
    if before.revision != attempt.baseline_revision || after.revision <= before.revision {
        return Err(DocumentIssue::Stale);
    }
    if before.application != attempt.application
        || after.application != attempt.application
        || before.pid.is_some_and(|pid| pid != attempt.pid)
        || after.pid != Some(attempt.pid)
    {
        return Err(DocumentIssue::WrongApplication);
    }
    let original = index(before)?;
    let mut current = index(after)?;
    for (id, prior) in original {
        let Some(observed) = current.remove(&id) else {
            return Err(DocumentIssue::PriorWorkChanged);
        };
        if prior.origin == Origin::CreatedBy(attempt.operation)
            || observed.origin == Origin::CreatedBy(attempt.operation)
        {
            return Err(DocumentIssue::Stale);
        }
        // A previously visible sibling can become a hidden tab. Compare
        // its stable document ID and complete fingerprint independently.
        if (observed.id.window != 0
            && prior.id.window != 0
            && observed.id.window != prior.id.window)
            || observed.version != prior.version
            || observed.unsaved != prior.unsaved
            || observed.blank != prior.blank
            || observed.editable != prior.editable
        {
            return Err(DocumentIssue::PriorWorkChanged);
        }
    }
    let mut added = current.into_values();
    let new = added.next().ok_or(DocumentIssue::Incomplete)?;
    if added.next().is_some() {
        return Err(DocumentIssue::Ambiguous);
    }
    if new.origin != Origin::CreatedBy(attempt.operation) {
        return Err(DocumentIssue::Unattributed);
    }
    if new.id.window == 0
        || !new.blank
        || !new.editable
        || !new.unsaved
        || after.focused_editor != Some(new.id)
    {
        return Err(DocumentIssue::WrongEditor);
    }
    Ok(new.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use skydive_controller::{ActionPermit, Controller, Decision, Mode, View};

    const ATTEMPT: DocumentAttempt = DocumentAttempt {
        operation: 7,
        application: 10,
        pid: 40,
        baseline_revision: 1,
    };
    const SOURCE: View = View {
        window: 30,
        target: 10,
        revision: 1,
    };

    fn editor(window: u64, document: u64) -> Editor {
        Editor {
            id: DocumentId { window, document },
            version: 1,
            origin: Origin::CreatedBy(ATTEMPT.operation),
            blank: true,
            editable: true,
            unsaved: true,
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Action {
        Launch,
        New,
        ChooseBlank,
    }

    impl skydive_controller::ActionPolicy for Action {
        fn risk_tier(&self) -> skydive_controller::RiskTier {
            match self {
                Self::Launch | Self::New | Self::ChooseBlank => {
                    skydive_controller::RiskTier::Bounded
                }
            }
        }
    }

    // Separate the application state from the history of dispatched actions.
    // Neither a log entry nor an app acknowledgement supplies readback.
    struct FakeDesktop {
        state: DocumentSnapshot,
        log: Vec<Action>,
    }

    impl FakeDesktop {
        fn cold() -> Self {
            Self {
                state: DocumentSnapshot {
                    application: ATTEMPT.application,
                    pid: None,
                    revision: 1,
                    complete: true,
                    focused_editor: None,
                    editors: vec![],
                },
                log: vec![],
            }
        }

        fn warm() -> Self {
            let mut app = Self::cold();
            app.state.pid = Some(ATTEMPT.pid);
            for id in [1, 2] {
                app.state.editors.push(Editor {
                    origin: Origin::Unknown,
                    ..editor(SOURCE.window, id)
                });
            }
            app.state.focused_editor = Some(app.state.editors[0].id);
            app
        }

        fn observe(&mut self, next: Option<Editor>) {
            self.state.revision += 1;
            self.state.focused_editor = next.map(|e| e.id);
            if let Some(e) = next {
                self.state.editors.push(e);
            }
        }

        fn issue(&mut self, permit: ActionPermit<Action>) {
            self.log.push(permit.into_operation());
        }

        fn check(&self, before: &DocumentSnapshot) -> Result<DocumentId, DocumentIssue> {
            let id = verify_blank_document(&ATTEMPT, before, &self.state)?;
            // A second dispatch can be hidden by the final snapshot if the
            // first document disappeared. Score the trace independently.
            match self.log.as_slice() {
                [Action::Launch] if before.pid.is_none() => Ok(id),
                [Action::New] | [Action::New, Action::ChooseBlank] => Ok(id),
                _ => Err(DocumentIssue::Ambiguous),
            }
        }
    }

    #[test]
    fn cold_launch_chooser_and_restored_editor_are_distinct_from_creation() {
        let mut app = FakeDesktop::cold();
        let before = app.state.clone();
        app.log.push(Action::Launch);
        app.state.pid = Some(ATTEMPT.pid);
        app.observe(None);
        assert_eq!(app.check(&before), Err(DocumentIssue::Incomplete));
        let blank = editor(99, 3);
        for origin in [Origin::Restored, Origin::Unknown, Origin::CreatedBy(6)] {
            let mut wrong = app.state.clone();
            wrong.focused_editor = Some(blank.id);
            wrong.editors.push(Editor { origin, ..blank });
            assert_eq!(
                verify_blank_document(&ATTEMPT, &before, &wrong),
                Err(DocumentIssue::Unattributed)
            );
        }
        app.observe(Some(blank));
        assert_eq!(app.check(&before), Ok(blank.id));
        assert_eq!(app.log, [Action::Launch]); // automatic blank, no second New
    }

    #[test]
    fn warm_tab_creation_protects_every_existing_editor() {
        let mut app = FakeDesktop::warm();
        let before = app.state.clone();
        let tab = editor(SOURCE.window, 3);
        app.log.extend([Action::New, Action::ChooseBlank]);
        app.observe(Some(tab));
        app.state.editors.reverse();
        assert_eq!(app.check(&before), Ok(tab.id));
        app.log.push(Action::New);
        assert_eq!(app.check(&before), Err(DocumentIssue::Ambiguous));
        app.log.pop();
        app.state.editors[1].origin = Origin::CreatedBy(ATTEMPT.operation);
        assert_eq!(app.check(&before), Err(DocumentIssue::Stale));
        app.state.editors[1].origin = Origin::Unknown;
        app.state.editors[1].version += 1;
        assert_eq!(app.check(&before), Err(DocumentIssue::PriorWorkChanged));
        app.state.editors[1].version -= 1;
        app.state.editors.pop();
        assert_eq!(app.check(&before), Err(DocumentIssue::PriorWorkChanged));
    }

    #[test]
    fn saved_siblings_and_hidden_tabs_are_verified_by_document_id() {
        let mut app = FakeDesktop::warm();
        app.state.editors[0].unsaved = false;
        app.state.editors[0].blank = false;
        app.state.editors[0].editable = false;
        let before = app.state.clone();
        let tab = editor(SOURCE.window, 3);
        app.state.editors[0].id.window = 0;
        app.log.push(Action::New);
        app.observe(Some(tab));
        assert_eq!(app.check(&before), Ok(tab.id));
        app.state.editors[0].unsaved = true;
        assert_eq!(app.check(&before), Err(DocumentIssue::PriorWorkChanged));
        app.state.editors[0].unsaved = false;
        app.state.editors[0].version += 1;
        assert_eq!(app.check(&before), Err(DocumentIssue::PriorWorkChanged));
        app.state.editors[0].version -= 1;
        app.state.editors[2].id.window = 0;
        assert_eq!(app.check(&before), Err(DocumentIssue::Incomplete));
    }
    #[test]
    fn incomplete_stale_or_wrong_scope_cannot_prove_safety() {
        let mut app = FakeDesktop::warm();
        let before = app.state.clone();
        app.observe(Some(editor(99, 3)));
        let valid = app.state.clone();
        for bad in [
            DocumentSnapshot {
                complete: false,
                ..valid.clone()
            },
            DocumentSnapshot {
                revision: before.revision,
                ..valid.clone()
            },
            DocumentSnapshot {
                pid: Some(41),
                ..valid.clone()
            },
            DocumentSnapshot {
                application: 11,
                ..valid.clone()
            },
            DocumentSnapshot {
                focused_editor: None,
                ..valid.clone()
            },
            DocumentSnapshot {
                focused_editor: before.focused_editor,
                ..valid.clone()
            },
        ] {
            assert!(verify_blank_document(&ATTEMPT, &before, &bad).is_err());
        }
        let mut missing = before.clone();
        missing.complete = false;
        assert_eq!(app.check(&missing), Err(DocumentIssue::Incomplete));
        assert_eq!(app.check(&valid), Err(DocumentIssue::Stale));
    }

    #[test]
    fn nonblank_readonly_saved_and_duplicate_editors_are_rejected() {
        let mut app = FakeDesktop::warm();
        let before = app.state.clone();
        let blank = editor(99, 3);
        for bad in [
            Editor {
                blank: false,
                ..blank
            },
            Editor {
                editable: false,
                ..blank
            },
            Editor {
                unsaved: false,
                ..blank
            },
        ] {
            app.observe(Some(bad));
            assert_eq!(app.check(&before), Err(DocumentIssue::WrongEditor));
            app.state.editors.pop();
        }
        app.observe(Some(blank));
        for duplicate in [editor(100, 3), editor(100, 4)] {
            app.observe(Some(duplicate));
            assert_eq!(app.check(&before), Err(DocumentIssue::Ambiguous));
            app.state.editors.pop();
        }
    }

    #[test]
    fn stop_before_dispatch_or_while_waiting_never_creates_twice() {
        let mut controller = Controller::default();
        let mut app = FakeDesktop::warm();
        let before = app.state.clone();
        let ticket = controller
            .arm_action(6, Mode::Act, SOURCE, 1, Action::New)
            .unwrap();
        controller.cancel_through(6);
        assert_eq!(
            controller.authorize(ticket, SOURCE).unwrap_err(),
            Decision::Cancelled
        );
        assert!(app.log.is_empty());

        let id = ATTEMPT.operation;
        let ticket = controller
            .arm_action(id, Mode::Act, SOURCE, 1, Action::New)
            .unwrap();
        app.issue(controller.authorize(ticket, SOURCE).unwrap());
        controller.cancel_through(id);
        app.observe(None); // timeout: no new editor yet
        let view = View {
            revision: app.state.revision,
            ..SOURCE
        };
        assert_eq!(
            controller.observe(id, view, app.check(&before).ok().map(|_| 1)),
            Decision::Unknown
        );
        assert!(controller
            .arm_action(id + 1, Mode::Act, view, 1, Action::New)
            .is_none());
        let new = editor(99, 3);
        app.observe(Some(new));
        let result = app.check(&before).ok().map(|_| 1);
        let fresh = View {
            revision: app.state.revision,
            ..SOURCE
        };
        assert_eq!(
            controller.observe(
                id,
                View {
                    window: new.id.window,
                    ..fresh
                },
                result
            ),
            Decision::Unknown
        );
        assert_eq!(controller.observe(id, fresh, result), Decision::Verified);
        assert_eq!(app.log, [Action::New]);
    }
}
