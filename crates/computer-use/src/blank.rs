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
    #[cfg(target_os = "macos")]
    pub(crate) fn is_empty_session(&self, pid: u32) -> bool {
        self.pid == pid && self.prior.is_empty()
    }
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
    fn skydive_pages_inventory(pid: i32, buffer: *mut u64, capacity: i32, foreground: bool) -> i32;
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
    pages_inventory(pid, true)
}
#[cfg(target_os = "macos")]
fn pages_inventory(pid: u32, foreground: bool) -> Option<Vec<Editor>> {
    let mut raw = [0u64; 32];
    // Four fixed words per document, no names, IDs or raw body text leave Swift.
    let len = unsafe { skydive_pages_inventory(pid as i32, raw.as_mut_ptr(), 32, foreground) };
    if !(0..=8).contains(&len) {
        return None;
    }
    raw.as_chunks::<4>()
        .0
        .iter()
        .take(len as usize)
        .map(|&[document, window, version, blank]| {
            (document != 0 && blank <= 3).then_some(Editor {
                id: DocumentId { document, window },
                version,
                origin: Origin::Unknown,
                blank: blank & 1 != 0,
                unsaved: blank & 2 == 0,
                editable: false,
            })
        })
        .collect()
}
/// A visible script document must still be the one created by this
/// receipt. A different selected tab, saved version or hidden tab fails.
#[cfg(target_os = "macos")]
pub(crate) fn current_pages_document(pid: u32, id: DocumentId) -> bool {
    pages_inventory(pid, false).is_some_and(|docs| {
        docs.iter()
            .any(|d| d.id == id && d.unsaved && d.id.window != 0)
    })
}
#[cfg(windows)]
fn inventory(pid: u32) -> Option<Vec<Editor>> {
    crate::windows::word::inventory(pid)
}
#[cfg(not(any(windows, target_os = "macos")))]
fn inventory(_: u32) -> Option<Vec<Editor>> {
    None
}

fn trace(stage: &str) {
    if cfg!(debug_assertions) && std::env::var_os("SKY_ASSIST_TRACE").is_some() {
        eprintln!("blank_check={stage}");
    }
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
            trace("target_readback_missing");
            return Ok(None);
        };
        let Some(mut editors) = inventory(op.pid) else {
            trace("inventory_unavailable");
            return Ok(None);
        };
        let Some(new) = editors.iter_mut().find(|e| e.id == id) else {
            trace("window_or_document_changed");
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
        let outcome = verify_blank_document(&attempt, &before, &after);
        if outcome.is_err() {
            trace("prior_or_new_editor_mismatch");
        }
        Ok(outcome.ok())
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
        .flat_map(|e| {
            [
                e.id.document,
                e.id.window,
                e.version,
                u64::from(e.blank) | (u64::from(!e.unsaved) << 1),
            ]
        })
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
        _ => {
            trace("create_reply_unverified");
            return Ok(None);
        }
    }
    let focused = || {
        crate::list_windows()
            .into_iter()
            .find(|w| w.pid == pid && w.is_focused)
    };
    let start = Instant::now();
    while current() && start.elapsed() < Duration::from_secs(3) {
        if let Some(w) = focused() {
            if crate::macos::actions::verify_pages_body(&w, &current).is_some()
                && focused().as_ref() == Some(&w)
                && current()
            {
                return Ok(Some(DocumentId {
                    window: w.id,
                    document: token,
                }));
            }
        }
        std::thread::sleep(Duration::from_millis(65));
    }
    trace("body_unavailable");
    Ok(None)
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

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "Creates exactly one unsaved draft. Requires a foreground, verified empty Pages session."]
fn pages_empty_session_trial() {
    use skydive_controller::{Controller, Mode};
    assert!(std::env::var_os("CI").is_none());
    assert_eq!(std::env::var("SKY_B10_EMPTY_PAGES").as_deref(), Ok("1"));
    let op =
        NewBlank::prepare("Pages", 1).expect("Check Automation, picker and template readiness");
    assert!(op.prior.is_empty(), "Requires an empty Pages session");
    let pid = op.pid;
    let mut controller = Controller::default();
    let view = op.view();
    let ticket = controller.arm_action(1, Mode::Act, view, 1, op).unwrap();
    let result = BlankDriver(|| crate::frontmost_bundle_pid(pages()) == Some(pid))
        .execute(controller.authorize(ticket, view).unwrap());
    let after = inventory(pid);
    let id = result
        .expect("No create operation requested")
        .expect("Creation could not be verified. Inspect Pages before any further action.");
    let actual = after.unwrap();
    assert!(actual.len() == 1 && actual[0].blank && actual[0].id == id && actual[0].unsaved);
}

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "Verify a foreground disposable blank Pages document with scoped accessibility"]
fn pages_body_readback() {
    let op = NewBlank::prepare("Pages", 1).expect("Pages inventory");
    assert_eq!(op.prior.len(), 1);
    let doc = &op.prior[0];
    assert!(doc.blank && doc.unsaved);
    let w = crate::find_window(doc.id.window)
        .filter(|w| w.pid == op.pid && w.is_focused)
        .unwrap();
    crate::macos::actions::verify_pages_body(&w, &|| {
        crate::frontmost_bundle_pid(pages()) == Some(op.pid)
    })
    .expect("No matching, settable body");
}

/// Read-only development observer. It never issues New or controls focus.
#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "Run only with two disposable Pages documents and a separate launcher"]
fn pages_warm_observer() {
    unsafe extern "C" {
        fn skydive_editor_pid(pages: bool) -> i32;
    }
    assert!(std::env::var_os("CI").is_none());
    let pid = u32::try_from(unsafe { skydive_editor_pid(true) })
        .ok()
        .filter(|n| *n != 0)
        .expect("Start Pages first");
    let before = pages_inventory(pid, false).expect("Pages inventory unavailable");
    assert_eq!(before.len(), 2, "Requires exactly two prior documents");
    assert!(
        before.iter().all(|d| d.blank),
        "Use blank disposable documents"
    );
    println!(
        "warm_baseline=2 saved={} hidden={}",
        before.iter().filter(|e| !e.unsaved).count(),
        before.iter().filter(|e| e.id.window == 0).count()
    );
    let start = Instant::now();
    let mut verified = None;
    while start.elapsed() < Duration::from_secs(300) {
        std::thread::sleep(Duration::from_millis(550));
        assert_eq!(unsafe { skydive_editor_pid(true) }, pid as i32);
        let Some(after) = pages_inventory(pid, false) else {
            continue;
        };
        for prior in &before {
            assert!(
                after.iter().any(|e| e.id.document == prior.id.document
                    && e.version == prior.version
                    && e.blank == prior.blank
                    && e.unsaved == prior.unsaved),
                "Prior work changed"
            );
        }
        if after.len() == 2 {
            assert!(verified.is_none(), "New document disappeared");
            continue;
        }
        assert_eq!(after.len(), 3);
        let new = after
            .iter()
            .find(|e| before.iter().all(|p| p.id.document != e.id.document))
            .unwrap();
        assert!(new.unsaved && new.blank && new.id.window != 0);
        if let Some(id) = verified {
            assert_eq!(id, new.id);
            println!("warm_after=3 added=1 preserved=2 unsaved_blank=true");
            return;
        }
        verified = Some(new.id);
    }
    panic!("No verified new document during observation");
}
