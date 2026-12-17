//! Cooperative foreground handoff to an already running application.
//! Focus has its own receipt. It never authorizes a subsequent operation.
use crate::{privacy, Desktop, DisplaySurface, FakeDesktop, Scope, SemanticSurface, WindowInfo};
use skydive_controller::{ActionPermit, ActionPolicy, RiskTier};
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
mod gesture;
#[cfg(target_os = "macos")]
pub use gesture::Gesture;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

type Result<T> = std::result::Result<T, &'static str>;
const CHANGED: &str = "The reviewed window changed or is ambiguous. Choose it again.";
const STOPPED: &str = "Focus changed or the request stopped. No activation sent.";
const LIFETIME: Duration = Duration::from_secs(30);
const READBACK: Duration = Duration::from_millis(750);

/// Capture immediately on approval, before any async window lookup. This
/// observes user priority only. It carries neither a window nor authority.
#[derive(Clone, Copy, Debug)]
pub struct Priority {
    approved: Instant,
    #[cfg(windows)]
    input: (u32, Instant),
}

impl Priority {
    pub fn capture() -> Result<Self> {
        #[cfg(windows)]
        let input = crate::windows::priority_sample().ok_or(STOPPED)?;
        let approved = Instant::now();
        #[cfg(not(windows))]
        crate::physical_input_age_ms().ok_or(STOPPED)?;
        Ok(Self {
            approved,
            #[cfg(windows)]
            input,
        })
    }

    pub fn uninterrupted(&self) -> bool {
        self.check_input() == Some(true)
    }

    /// None means access was lost. It must stop the operation without
    /// claiming that the user moved the pointer or pressed a key.
    pub fn check_input(&self) -> Option<bool> {
        #[cfg(windows)]
        {
            let sample = crate::windows::priority_sample()?;
            Some(same_input(self.approved, self.input, Some(sample)))
        }
        #[cfg(not(windows))]
        {
            let age = crate::physical_input_age_ms()?;
            Some(quiet_since(Some(age), self.approved.elapsed()))
        }
    }
}

#[cfg(any(windows, test))]
fn same_input(approved: Instant, original: (u32, Instant), fresh: Option<(u32, Instant)>) -> bool {
    // A changed timestamp restarts the monotonic quiet interval. Even a
    // later return to an old raw tick cannot resurrect an earlier approval.
    fresh == Some(original) && original.1 <= approved
}

#[cfg(any(not(windows), test))]
fn quiet_since(age: Option<u64>, elapsed: Duration) -> bool {
    age.is_some_and(|ms| u128::from(ms) > elapsed.as_millis())
}

#[derive(Clone, Debug)]
pub struct Focus {
    target: WindowInfo,
    until: Instant,
}

fn valid_label(label: &str) -> bool {
    !label.trim().is_empty()
        && label.encode_utf16().count() < 256
        && !label.chars().any(|c| {
            c.is_control() || matches!(c,'\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        })
}

impl Focus {
    /// Pure inventory check. The composer may take focus between review
    /// and dispatch. No other property of this window may change.
    pub fn bind(target: &WindowInfo, windows: &[WindowInfo]) -> Result<Self> {
        if target.id == 0
            || target.id > u64::from(u32::MAX)
            || target.pid == 0
            || target.pid == std::process::id()
            || target.pid > i32::MAX as u32
            || !target.bounds.is_valid()
            || !valid_label(&target.title)
            || !valid_label(&target.app_name)
            || target.app_name.eq_ignore_ascii_case("Unknown application")
        {
            return Err(CHANGED);
        }
        if privacy::sensitive(&target.app_name) || privacy::sensitive(&target.title) {
            return Err(privacy::PRIVATE);
        }
        let op = Self {
            target: target.clone(),
            until: Instant::now() + LIFETIME,
        };
        op.recheck(windows)?;
        Ok(op)
    }

    pub fn window(&self) -> &WindowInfo {
        &self.target
    }

    /// The host can narrow a subsequent operation to this exact deadline.
    pub fn expires_at(&self) -> Instant {
        self.until
    }

    pub fn recheck(&self, windows: &[WindowInfo]) -> Result<()> {
        let target = &self.target;
        let app = target.app_name.trim().to_lowercase();
        // AppKit activates a process. Even a different-title sibling or a
        // second process with the same display name makes this ambiguous.
        let mut candidates = windows.iter().filter(|w| {
            w.id == target.id || w.pid == target.pid || w.app_name.trim().to_lowercase() == app
        });
        let fresh = candidates.next().ok_or(CHANGED)?;
        if candidates.next().is_some()
            || windows.iter().filter(|w| w.is_focused).count() > 1
            || !self.matches(fresh)
            || Instant::now() >= self.until
        {
            return Err(CHANGED);
        }
        Ok(())
    }

    fn matches(&self, w: &WindowInfo) -> bool {
        let t = &self.target;
        Scope::from(t) == Scope::from(w)
            && t.title == w.title
            && t.app_name == w.app_name
            && t.bounds == w.bounds
    }

    fn ready(&self, windows: &[WindowInfo]) -> bool {
        self.recheck(windows).is_ok() && !windows.iter().any(|w| w.is_focused)
    }

    fn preflight(&self, surface: &impl SemanticSurface, revision: u64) -> Result<()> {
        if !self.ready(&surface.windows()) {
            return Err(STOPPED);
        }
        let obs = surface.snapshot(Scope::from(&self.target), revision)?;
        obs.check_disclosure()?;
        if !obs.semantic_available || !self.matches(&obs.window) || obs.window.is_focused {
            return Err(CHANGED);
        }
        Ok(())
    }

    fn foreground(&self, windows: &[WindowInfo]) -> Option<bool> {
        self.recheck(windows).ok()?;
        match windows.iter().find(|w| w.is_focused) {
            Some(w) => self.matches(w).then_some(true),
            None => Some(false),
        }
    }

    // A brief lack of focus while handing off is expected. Once the
    // target appears, losing it even once leaves the effect unresolved.
    fn readback(&self, samples: impl Iterator<Item = Vec<WindowInfo>>) -> Option<u64> {
        let mut seen = false;
        for windows in samples {
            match self.foreground(&windows)? {
                true if seen => return Some(1),
                true => seen = true,
                false if seen => return None,
                false => {}
            }
        }
        None
    }
}

impl ActionPolicy for Focus {
    fn risk_tier(&self) -> RiskTier {
        if Instant::now() < self.until {
            RiskTier::Bounded
        } else {
            RiskTier::Consequential
        }
    }
}

/// Run on a worker. The callback can also run synchronously on the macOS
/// main thread. The caller must keep Stop independent of this worker.
/// Err means no request. Once attempted, only positive readback can settle.
pub fn activate(
    permit: ActionPermit<Focus>,
    current: &(dyn Fn() -> bool + Sync),
) -> Result<Option<u64>> {
    let op = permit.operation();
    if permit.view().window != op.window().id || !current() {
        return Err(STOPPED);
    }
    let priority = Priority::capture()?;
    let active = || current() && Instant::now() < op.until && priority.uninterrupted();
    if !active() {
        return Err(STOPPED);
    }
    op.preflight(&Desktop, permit.view().revision)?;
    if !active() || !request(op, &active) {
        return Err(STOPPED);
    }

    let until = Instant::now() + READBACK;
    let samples = (0..).map_while(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(20));
        }
        if Instant::now() >= until || !active() {
            return None;
        }
        let windows = Desktop.windows();
        (Instant::now() < until && active()).then_some(windows)
    });
    Ok(op.readback(samples))
}

#[cfg(target_os = "macos")]
use mac::request;
#[cfg(windows)]
use win::request;
#[cfg(not(any(target_os = "macos", windows)))]
fn request(_: &Focus, _: &(dyn Fn() -> bool + Sync)) -> bool {
    false
}

/// Synthetic equivalent. As on device the composer owns focus initially,
/// so the external window inventory must have no foreground owner.
pub fn activate_fake(
    desktop: &mut FakeDesktop,
    permit: ActionPermit<Focus>,
    current: &(dyn Fn() -> bool + Sync),
) -> Result<Option<u64>> {
    let id = permit.id();
    let op = permit.operation();
    let view = permit.view();
    if view.window != op.window().id || desktop.issued.contains(&id) || !current() {
        return Err(STOPPED);
    }
    op.preflight(desktop, view.revision)?;
    if desktop.backend.escape || !op.ready(&desktop.windows()) || !current() {
        return Err(STOPPED);
    }
    let obs = desktop
        .backend
        .observations
        .iter_mut()
        .find(|o| op.matches(&o.window) && o.revision == view.revision)
        .ok_or(CHANGED)?;
    obs.revision = obs.revision.checked_add(1).ok_or(CHANGED)?;
    obs.window.is_focused = true;
    desktop.issued.push(id);
    let samples =
        (0..2).map_while(|_| (!desktop.lose_readback && current()).then(|| desktop.windows()));
    Ok(op.readback(samples))
}

#[cfg(test)]
mod tests;
