//! Application-scoped new-document operation. No prior editors, no
//! restoration, no chooser or default-template inference. No retry.
use crate::{document::*, InputActuator};
use skydive_controller::{ActionPermit, ActionPolicy, RiskTier, View};
use std::time::{Duration, Instant};

#[derive(PartialEq, Eq)]
pub struct NewBlank {
    application: u64,
    pid: u32,
    revision: u64,
}

impl ActionPolicy for NewBlank {
    fn risk_tier(&self) -> RiskTier {
        RiskTier::Bounded
    }
}
impl NewBlank {
    pub fn view(&self) -> View {
        View {
            window: 0,
            revision: self.revision,
            target: self.application,
        }
    }
    fn baseline(&self) -> DocumentSnapshot {
        DocumentSnapshot {
            application: self.application,
            pid: Some(self.pid),
            revision: self.revision,
            complete: true,
            focused_editor: None,
            editors: vec![],
        }
    }

    pub fn prepare(app: &str, revision: u64) -> Option<Self> {
        if revision == 0 {
            return None;
        }
        #[cfg(target_os = "macos")]
        if app == "Pages" {
            let pid = crate::frontmost_bundle_pid(pages())?;
            // SAFETY: non-prompting inventory. Never sends a create request.
            if unsafe { skydive_pages_empty(pid as i32) } {
                return Some(Self {
                    application: u64::from(pid),
                    pid,
                    revision,
                });
            }
        }
        let _ = app;
        None
    }
}

#[cfg(target_os = "macos")]
fn pages() -> &'static std::path::Path {
    std::path::Path::new("/Applications/Pages.app")
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn skydive_pages_empty(pid: i32) -> bool;
    fn skydive_pages_blank(
        pid: i32,
        context: *const std::ffi::c_void,
        active: extern "C" fn(*const std::ffi::c_void) -> bool,
        token: *mut u64,
    ) -> i32;
}

pub struct BlankDriver<F>(pub F);
const STALE: &str = "Pages changed or creation access is missing. Nothing was created.";

impl<F: Fn() -> bool> InputActuator for BlankDriver<F> {
    type Op = NewBlank;
    type Receipt = Result<Option<DocumentId>, &'static str>;
    fn execute(&mut self, permit: ActionPermit<NewBlank>) -> Self::Receipt {
        let start = Instant::now();
        let valid = || {
            (self.0)()
                && start.elapsed() < Duration::from_secs(4)
                && crate::physical_input_age_ms()
                    .is_some_and(|age| u128::from(age) > start.elapsed().as_millis() + 350)
        };
        let op = permit.operation();
        if op.view() != permit.view() || !valid() {
            return Err(STALE);
        }
        let before = op.baseline();
        let attempt = DocumentAttempt {
            operation: permit.id(),
            application: op.application,
            pid: op.pid,
            baseline_revision: op.revision,
        };
        let Some(id) = dispatch(op.pid, &valid)? else {
            return Ok(None);
        };
        let after = DocumentSnapshot {
            revision: op.revision + 1,
            focused_editor: Some(id),
            editors: vec![Editor {
                id,
                version: 1,
                origin: Origin::CreatedBy(permit.id()),
                blank: true,
                editable: true,
                unsaved: true,
            }],
            ..before.clone()
        };
        Ok(verify_blank_document(&attempt, &before, &after).ok())
    }
}

#[cfg(not(target_os = "macos"))]
fn dispatch(_: u32, _: &dyn Fn() -> bool) -> Result<Option<DocumentId>, &'static str> {
    Err(STALE)
}

#[cfg(target_os = "macos")]
fn dispatch(pid: u32, current: &dyn Fn() -> bool) -> Result<Option<DocumentId>, &'static str> {
    use std::ffi::c_void;
    extern "C" fn active(data: *const c_void) -> bool {
        // SAFETY: Swift calls synchronously while this borrowed function is live.
        let check = unsafe { &*data.cast::<&dyn Fn() -> bool>() };
        check()
    }
    let mut token = 0;
    // SAFETY: no retained pointers, synchronous callback before the only mutation.
    match unsafe {
        skydive_pages_blank(
            pid as i32,
            (&raw const current).cast(),
            active,
            &raw mut token,
        )
    } {
        0 => return Err(STALE),
        2 if token != 0 => {}
        _ => return Ok(None),
    }
    let focused = || {
        crate::list_windows()
            .into_iter()
            .find(|w| w.pid == pid && w.is_focused)
    };
    Ok(focused()
        .filter(|w| {
            crate::macos::document::editable_blank(pages(), pid)
                && focused().as_ref() == Some(w)
                && current()
        })
        .map(|w| DocumentId {
            window: w.id,
            document: token,
        }))
}

#[cfg(test)]
#[test]
fn cancelled_blank_attempt_never_reaches_the_os() {
    use skydive_controller::{Controller, Mode};
    assert!(NewBlank::prepare("Not Pages", 1).is_none());
    let op = NewBlank {
        application: 22,
        pid: 22,
        revision: 9,
    };
    let view = op.view();
    let mut controller = Controller::default();
    let ticket = controller.arm_action(3, Mode::Act, view, 1, op).unwrap();
    let permit = controller.authorize(ticket, view).unwrap();
    assert_eq!(BlankDriver(|| false).execute(permit), Err(STALE));
}
