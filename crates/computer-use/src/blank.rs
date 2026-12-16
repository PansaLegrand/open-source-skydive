//! Application-scoped new-document operation. Checks prior unsaved documents, no
//! restoration, no chooser or default-template inference. No retry.
use crate::{document::*, InputActuator};
use skydive_controller::{ActionPermit, ActionPolicy, RiskTier, View};
use std::time::{Duration, Instant};

#[derive(PartialEq, Eq)]
pub struct NewBlank {
    application: u64,
    pid: u32,
    prior: Vec<Editor>,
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
            editors: self.prior.clone(),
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
            let prior = inventory(pid)?;
            if prior.len() < 8 {
                return Some(Self {
                    application: u64::from(pid),
                    pid,
                    prior,
                    revision,
                });
            }
        }
        #[cfg(windows)]
        if app == "Word" {
            let pid = crate::windows::word::candidate()? as u32;
            let prior = inventory(pid)?;
            return Some(Self {
                application: u64::from(pid),
                pid,
                prior,
                revision,
            });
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
    fn skydive_pages_inventory(pid: i32, buffer: *mut u64, capacity: i32) -> i32;
    fn skydive_pages_blank(
        pid: i32,
        prior: *const u64,
        count: i32,
        context: *const std::ffi::c_void,
        active: extern "C" fn(*const std::ffi::c_void) -> bool,
        token: *mut u64,
    ) -> i32;
}

#[cfg(target_os = "macos")]
fn inventory(pid: u32) -> Option<Vec<Editor>> {
    let mut raw = [0u64; 32];
    // Four fixed words per document, no names, IDs or raw body text leave Swift.
    let len = unsafe { skydive_pages_inventory(pid as i32, raw.as_mut_ptr(), 32) };
    if !(0..=8).contains(&len) {
        return None;
    }
    raw.as_chunks::<4>()
        .0
        .iter()
        .take(len as usize)
        .map(|&[document, window, version, blank]| {
            (document != 0 && window != 0 && blank <= 1).then_some(Editor {
                id: DocumentId { document, window },
                version,
                origin: Origin::Unknown,
                blank: blank == 1,
                unsaved: true,
                editable: false,
            })
        })
        .collect()
}
#[cfg(windows)]
fn inventory(pid: u32) -> Option<Vec<Editor>> {
    crate::windows::word::inventory(pid)
}
#[cfg(not(any(windows, target_os = "macos")))]
fn inventory(_: u32) -> Option<Vec<Editor>> {
    None
}

pub struct BlankDriver<F>(pub F);
const STALE: &str = "The editor changed or creation access is missing. Nothing was created.";

impl<F: Fn() -> bool> InputActuator for BlankDriver<F> {
    type Op = NewBlank;
    type Receipt = Result<Option<DocumentId>, &'static str>;
    fn execute(&mut self, permit: ActionPermit<NewBlank>) -> Self::Receipt {
        let start = Instant::now();
        let valid = || {
            (self.0)()
                && start.elapsed() < Duration::from_secs(12)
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
        let Some(id) = dispatch(op, &valid)? else {
            return Ok(None);
        };
        let Some(mut editors) = inventory(op.pid) else {
            return Ok(None);
        };
        let Some(new) = editors.iter_mut().find(|e| e.id == id) else {
            return Ok(None);
        };
        if !valid() {
            return Ok(None);
        }
        new.origin = Origin::CreatedBy(permit.id());
        new.editable = true;
        let after = DocumentSnapshot {
            revision: op.revision + 1,
            focused_editor: Some(id),
            editors,
            ..before.clone()
        };
        Ok(verify_blank_document(&attempt, &before, &after).ok())
    }
}

#[cfg(windows)]
fn dispatch(op: &NewBlank, current: &dyn Fn() -> bool) -> Result<Option<DocumentId>, &'static str> {
    crate::windows::word::create(op.pid, &op.prior, current)
}
#[cfg(not(any(windows, target_os = "macos")))]
fn dispatch(_: &NewBlank, _: &dyn Fn() -> bool) -> Result<Option<DocumentId>, &'static str> {
    Err(STALE)
}

#[cfg(target_os = "macos")]
fn dispatch(op: &NewBlank, current: &dyn Fn() -> bool) -> Result<Option<DocumentId>, &'static str> {
    use std::ffi::c_void;
    extern "C" fn active(data: *const c_void) -> bool {
        // SAFETY: Swift calls synchronously while this borrowed function is live.
        let check = unsafe { &*data.cast::<&dyn Fn() -> bool>() };
        check()
    }
    let mut token = 0;
    let pid = op.pid;
    let expected: Vec<u64> = op
        .prior
        .iter()
        .flat_map(|e| [e.id.document, e.id.window, e.version, u64::from(e.blank)])
        .collect();
    // SAFETY: no retained pointers, synchronous callback before the only mutation.
    match unsafe {
        skydive_pages_blank(
            pid as i32,
            expected.as_ptr(),
            op.prior.len() as i32,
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
        prior: vec![],
        pid: 22,
        revision: 9,
    };
    let view = op.view();
    let mut controller = Controller::default();
    let ticket = controller.arm_action(3, Mode::Act, view, 1, op).unwrap();
    let permit = controller.authorize(ticket, view).unwrap();
    assert_eq!(BlankDriver(|| false).execute(permit), Err(STALE));
}
