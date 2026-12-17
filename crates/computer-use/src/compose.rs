//! Create one visible, unaddressed, plain-text draft in an existing mail
//! client. There is no recipient, attachment, save or delivery operation.
use skydive_controller::{ActionPermit, ActionPolicy, RiskTier, View};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn skydive_mail_pid(permission: i32) -> i32;
    fn skydive_mail_compose(
        pid: i32,
        text: *const std::ffi::c_char,
        context: *const std::ffi::c_void,
        active: extern "C" fn(*const std::ffi::c_void) -> bool,
    ) -> i32;
}

fn owner(_permission: i32) -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        u32::try_from(unsafe { skydive_mail_pid(_permission) })
            .ok()
            .filter(|p| *p > 0)
    }
    #[cfg(windows)]
    {
        crate::windows::word::outlook::owner()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

pub struct Draft {
    pid: u32,
    body: String,
    until: Instant,
}
impl ActionPolicy for Draft {
    fn risk_tier(&self) -> RiskTier {
        if self.pid != 0 && self.until > Instant::now() && crate::editor::valid_text(&self.body) {
            RiskTier::Bounded
        } else {
            RiskTier::Consequential
        }
    }
}

impl Draft {
    pub fn review(body: String, review: impl FnOnce(&str, &str) -> bool) -> Option<Self> {
        if !crate::editor::valid_text(&body) || body.contains('\u{fffc}') {
            return None;
        }
        let pid = owner(0)?;
        let until = Instant::now() + Duration::from_secs(60);
        let app = if cfg!(windows) {
            "classic Outlook"
        } else {
            "Mail"
        };
        if !review(app, &body) || owner(2) != Some(pid) || Instant::now() >= until {
            return None;
        }
        Some(Self { pid, body, until })
    }
    pub fn view(&self, revision: u64) -> View {
        let mut digest = DefaultHasher::new();
        (self.pid, &self.body).hash(&mut digest);
        View {
            window: 0,
            revision,
            target: digest.finish(),
        }
    }
    pub fn create(
        permit: ActionPermit<Self>,
        current: &dyn Fn() -> bool,
    ) -> crate::editor::Result<Option<()>> {
        let op = permit.operation();
        let stopped = "Draft request expired or Mail changed. No new message requested.";
        let active = || Instant::now() < op.until && current();
        if op.view(permit.view().revision) != permit.view() || !active() || owner(1) != Some(op.pid)
        {
            return Err(stopped);
        }
        #[cfg(target_os = "macos")]
        {
            extern "C" fn check(ptr: *const std::ffi::c_void) -> bool {
                // SAFETY: only used synchronously while the Rust callback lives.
                unsafe { (&*ptr.cast::<&dyn Fn() -> bool>())() }
            }
            let check_now: &dyn Fn() -> bool = &active;
            let body = std::ffi::CString::new(op.body.as_bytes()).map_err(|_| stopped)?;
            match unsafe {
                skydive_mail_compose(
                    op.pid as i32,
                    body.as_ptr(),
                    (&raw const check_now).cast(),
                    check,
                )
            } {
                0 => Err(stopped),
                2 => Ok(Some(())),
                _ => Ok(None),
            }
        }
        #[cfg(windows)]
        {
            Ok(crate::windows::word::outlook::compose(
                op.pid, &op.body, &active,
            ))
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            Err(stopped)
        }
    }
}
#[cfg(test)]
#[test]
fn stop_and_payload_changes_cancel_before_client_access() {
    use skydive_controller::{Controller, Mode};
    let draft = |body: &str| Draft {
        pid: 1,
        body: body.into(),
        until: Instant::now() + Duration::from_secs(5),
    };
    let op = draft("Hello");
    let view = op.view(1);
    assert_ne!(view, draft("Changed").view(1));
    let mut c = Controller::default();
    let ticket = c.arm_action(1, Mode::Act, view, 1, op).unwrap();
    assert!(Draft::create(c.authorize(ticket, view).unwrap(), &|| false).is_err());
    assert_eq!(draft("a\0b").risk_tier(), RiskTier::Consequential);
}
