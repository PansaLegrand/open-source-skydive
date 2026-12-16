//! A foreground candidate is a local hint, never a grant or an action permit.
//! Snapshot once at invocation, before the text composer can take focus. Drop
//! on Stop, any failed check, a new invocation or a scope change.

use super::{lock_session, native, smoke_requested, Answer, Runtime, Session};
use crate::native::{Scope, WindowInfo};
use std::time::{Duration, Instant};
use tauri::WebviewWindow;

const LIFETIME: Duration = Duration::from_secs(30);
const CHANGED: &str = "The original window changed. Confirm the target again.";
const PAUSED: &str = "You took over. No action was sent.";
const EXPIRED: &str = "The window suggestion expired. Choose the target again.";

#[derive(Clone)]
pub(crate) struct Candidate {
    original: WindowInfo,
    own_pid: u32,
    captured: Instant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Focus {
    /// The original target still owns focus. Normal operation checks apply.
    Target,
    /// Only the trusted composer has focus. Revalidate after dismissing it.
    Composer,
}

impl Candidate {
    pub(crate) fn capture(windows: &[WindowInfo], own_pid: u32, now: Instant) -> Option<Self> {
        let mut focused = windows.iter().filter(|w| w.is_focused);
        let target = focused.next()?;
        if own_pid == 0
            || target.pid == 0
            || target.pid == own_pid
            || target.id == 0
            || target.app_name.trim().is_empty()
            || !target.bounds.is_valid()
            || focused.next().is_some()
            || windows.iter().filter(|w| w.id == target.id).count() != 1
        {
            return None;
        }
        Some(Self {
            original: target.clone(),
            own_pid,
            captured: now,
        })
    }

    pub(crate) fn window(&self) -> &WindowInfo {
        &self.original
    }

    pub(crate) fn scope(&self) -> Scope {
        Scope::from(self.window())
    }

    /// The native owner must independently know the *composer* has focus.
    /// An empty foreground result alone might indicate a system prompt.
    /// `takeover` is latched by the caller across observations of this turn.
    pub(crate) fn revalidate(
        &self,
        windows: &[WindowInfo],
        composer_focused: bool,
        takeover: bool,
        now: Instant,
    ) -> Result<Focus, &'static str> {
        if takeover {
            return Err(PAUSED);
        }
        if !now
            .checked_duration_since(self.captured)
            .is_some_and(|age| age < LIFETIME)
        {
            return Err(EXPIRED);
        }
        let scope = self.scope();
        let mut same_id = windows.iter().filter(|w| w.id == scope.id);
        let current = same_id.next().ok_or(CHANGED)?;
        if same_id.next().is_some()
            || current.pid != scope.pid
            || current.app_name != self.original.app_name
            || current.title != self.original.title
            || current.bounds != self.original.bounds
        {
            return Err(CHANGED);
        }

        // Desktop.windows normally excludes this process. Also support a full
        // snapshot, refusing contradictory foreground reports in either case.
        let mut focused = windows.iter().filter(|w| w.is_focused);
        let owner = focused.next();
        if focused.next().is_some() {
            return Err(CHANGED);
        }
        match (composer_focused, owner) {
            (false, Some(w)) if Scope::from(w) == scope => Ok(Focus::Target),
            (true, None) => Ok(Focus::Composer),
            (true, Some(w)) if w.pid == self.own_pid => Ok(Focus::Composer),
            _ => Err(CHANGED),
        }
    }
}

pub(super) struct Suggestion {
    candidate: Candidate,
    command: String,
}

impl Session {
    pub(super) fn clear_suggestion(&mut self) {
        self.candidate = None;
        self.suggestion = None;
    }

    pub(super) fn suggest(&mut self, command: String) -> Answer<(u64, String)> {
        let candidate = self.candidate.take().ok_or(CHANGED)?;
        if candidate.captured.elapsed() >= LIFETIME {
            return Err(EXPIRED);
        }
        let name = candidate.window().app_name.clone();
        let id = self.begin_turn()?;
        self.suggestion = Some(Suggestion { candidate, command });
        Ok((id, name))
    }

    pub(super) fn accept_suggestion(
        &mut self,
        turn: u64,
        command: Option<&str>,
    ) -> Answer<Candidate> {
        if !self.current(turn) || self.scope().is_some() {
            return Err(CHANGED);
        }
        let suggestion = self.suggestion.take().ok_or(CHANGED)?;
        if Some(suggestion.command.as_str()) != command {
            return Err(CHANGED);
        }
        Ok(suggestion.candidate)
    }
}

pub(crate) fn forget(rt: &Runtime) {
    lock_session(rt).clear_suggestion();
}

// Called only for a user invocation. No startup enumeration, image, or AX
// element tree. Keep only one local identity, separate from selected_window.
pub(crate) fn remember(rt: &Runtime, turn: u64) {
    let available = |s: &Session| {
        s.current(turn)
            && s.scope().is_none()
            && s.assist.is_none()
            && s.live.is_none()
            && s.handsfree.is_none()
            && s.capture.is_none()
            && s.pending_action.is_none()
            && s.in_flight.is_none()
            && s.suggestion.is_none()
            && !s.issuing
    };
    if smoke_requested() || !available(&lock_session(rt)) {
        return;
    }
    let caps = native::capabilities();
    if !caps.global_stop || (caps.platform == "macos" && !caps.accessibility) {
        forget(rt);
        return;
    }
    let then = Instant::now();
    let candidate = Candidate::capture(&native::list_windows(), std::process::id(), then);
    let mut s = lock_session(rt);
    if available(&s) {
        s.candidate = candidate;
        s.feedback = None;
    }
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn skydive_motion_count() -> u32;
    fn skydive_only_motion(seconds: f64) -> bool;
    fn skydive_foreground_pid() -> i32;
}

#[cfg(any(target_os = "macos", test))]
fn tiny_motion(moves: u32, distance: f64, only_motion: bool, when: Duration) -> bool {
    only_motion && moves == 1 && distance <= 1.0 && when <= Duration::from_millis(110)
}

// Resolve the confirming gesture while Skydive still owns focus. Do not
// introduce an input grace period during handoff, preview or dispatch.
#[cfg(target_os = "macos")]
fn settle_click() -> Answer<()> {
    let start = Instant::now();
    // SAFETY: these read only event counts and ages, never key data.
    let count = unsafe { skydive_motion_count() };
    let before = native::cursor_position().ok_or(PAUSED)?;
    std::thread::sleep(Duration::from_millis(115));
    let elapsed = start.elapsed();
    let latest = Duration::from_millis(native::physical_input_age_ms().ok_or(PAUSED)?);
    if latest >= elapsed {
        return Ok(());
    }
    let after = native::cursor_position().ok_or(PAUSED)?;
    let distance = (before.x - after.x).hypot(before.y - after.y);
    let (moves, motion) = unsafe {
        (
            skydive_motion_count().wrapping_sub(count),
            skydive_only_motion(start.elapsed().as_secs_f64()),
        )
    };
    tiny_motion(moves, distance, motion, elapsed.saturating_sub(latest))
        .then_some(())
        .ok_or(PAUSED)
}

#[derive(Default)]
struct ReturnCheck {
    matched: bool,
}

impl ReturnCheck {
    // Wait briefly only while the foreground is still ours. Once the original
    // app returns, any loss of matching focus ends this attempt immediately.
    fn observe(
        &mut self,
        candidate: &Candidate,
        windows: &[WindowInfo],
        ours: bool,
        age: Option<u64>,
        since: Instant,
        now: Instant,
    ) -> Answer<Option<WindowInfo>> {
        let elapsed = now.saturating_duration_since(since);
        if elapsed >= Duration::from_millis(1200) {
            return Err(CHANGED);
        }
        let age = age.ok_or(PAUSED)?;
        let takeover = u128::from(age) < elapsed.as_millis();
        match candidate.revalidate(windows, ours, takeover, now)? {
            Focus::Composer if !self.matched => Ok(None),
            Focus::Composer => Err(CHANGED),
            Focus::Target => {
                self.matched = true;
                if age < 350 {
                    return Ok(None);
                }
                Ok(Some(candidate.window().clone()))
            }
        }
    }
}

// Reacquire only a hint for a later phrase. It needs a new, named Use
// decision and can never replace an explicitly selected window.
pub(super) fn remember_utterance(rt: &Runtime, turn: u64) {
    let eligible = |s: &Session| {
        s.current(turn)
            && s.handsfree.is_some()
            && s.scope().is_none()
            && s.candidate.is_none()
            && !s.issuing
    };
    if !eligible(&lock_session(rt)) || smoke_requested() {
        return;
    }
    let caps = native::capabilities();
    if !caps.accessibility || !caps.global_stop {
        return;
    }
    let then = Instant::now();
    let candidate = Candidate::capture(&native::list_windows(), std::process::id(), then);
    let mut s = lock_session(rt);
    if eligible(&s) {
        s.candidate = candidate;
    }
}

impl Candidate {
    pub(super) fn confirm_foreground(&self) -> Answer<Instant> {
        let since = Instant::now();
        let windows = native::list_windows();
        if self.revalidate(&windows, false, false, since)? != Focus::Target {
            return Err(CHANGED);
        }
        Ok(since)
    }

    pub(super) fn yield_focus(
        &self,
        window: &WebviewWindow,
        active: impl Fn() -> bool,
    ) -> Answer<Instant> {
        #[cfg(target_os = "macos")]
        settle_click()?;
        let since = Instant::now();
        let windows = native::list_windows();
        let composer = window.is_focused().unwrap_or(false);
        if self.revalidate(&windows, composer, false, Instant::now())? != Focus::Composer
            || !active()
        {
            return Err(CHANGED);
        }
        crate::symbol::yield_composer(window)?;
        Ok(since)
    }

    pub(super) fn returned(&self, since: Instant, active: impl Fn() -> bool) -> Answer<WindowInfo> {
        let mut check = ReturnCheck::default();
        while active() {
            std::thread::sleep(Duration::from_millis(35));
            let windows = native::list_windows();
            // SAFETY: only check whether the frontmost process is Skydive.
            #[cfg(target_os = "macos")]
            let ours = unsafe { skydive_foreground_pid() } == self.own_pid as i32;
            #[cfg(not(target_os = "macos"))]
            let ours = false;
            let age = native::physical_input_age_ms();
            if let Some(w) = check.observe(self, &windows, ours, age, since, Instant::now())? {
                return active().then_some(w).ok_or(PAUSED);
            }
        }
        Err(PAUSED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::Rect;

    const OWN: u32 = 80;
    fn window(id: u64, pid: u32, is_focused: bool) -> WindowInfo {
        WindowInfo {
            id,
            pid,
            app_name: "Editor".into(),
            title: "Untitled".into(),
            bounds: Rect {
                x: -800.,
                y: 45.,
                width: 600.,
                height: 420.,
            },
            is_focused,
        }
    }

    #[test]
    fn only_one_small_confirming_motion_is_eligible_before_yield() {
        let at = Duration::from_millis(60);
        assert!(tiny_motion(1, 1., true, at));
        for (moves, delta, motion, when) in [
            (2, 1., true, at),
            (1, 1.01, true, at),
            (1, 0., false, at),
            (0, 0., true, at),
            (1, 1., true, Duration::from_millis(111)),
        ] {
            assert!(!tiny_motion(moves, delta, motion, when));
        }
    }

    #[test]
    fn handoff_waits_only_for_our_own_window_and_refuses_secondary_input() {
        let since = Instant::now();
        let at = |ms| since + Duration::from_millis(ms);
        let target = [window(2, 10, true)];
        let background = [window(2, 10, false)];
        let c = Candidate::capture(&target, OWN, since).unwrap();
        let mut check = ReturnCheck::default();
        assert_eq!(
            check.observe(&c, &background, true, Some(200), since, at(40)),
            Ok(None)
        );
        assert_eq!(
            check.observe(&c, &target, false, Some(220), since, at(130)),
            Ok(None)
        );
        assert!(check
            .observe(&c, &target, false, Some(370), since, at(300))
            .unwrap()
            .is_some());
        assert_eq!(
            check.observe(&c, &background, true, Some(450), since, at(380)),
            Err(CHANGED)
        );
        for age in [Some(390), None] {
            assert_eq!(
                ReturnCheck::default().observe(&c, &target, false, age, since, at(400)),
                Err(PAUSED)
            );
        }
        assert_eq!(
            ReturnCheck::default().observe(&c, &background, true, Some(2000), since, at(1200)),
            Err(CHANGED)
        );
        let other = [window(2, 10, false), window(3, 11, true)];
        assert_eq!(
            ReturnCheck::default().observe(&c, &other, false, Some(500), since, at(50)),
            Err(CHANGED)
        );
    }

    #[test]
    fn a_suggestion_is_one_use_local_and_bound_to_the_request() {
        let mut s = Session::new();
        for mode in 0..5 {
            s.candidate = Candidate::capture(&[window(2, 10, true)], OWN, Instant::now());
            let (id, label) = s.suggest("wider".into()).unwrap();
            assert_eq!(label, "Editor");
            assert!(s.scope().is_none() && s.last_observation.is_none());
            match mode {
                0 => s.stop_all(),
                1 => s.clear_suggestion(),
                2 => {
                    s.begin_turn().unwrap();
                }
                3 => assert!(s.accept_suggestion(id, Some("narrower")).is_err()),
                _ => {
                    assert!(s.accept_suggestion(id - 1, Some("wider")).is_err());
                    assert_eq!(
                        s.accept_suggestion(id, Some("wider")).unwrap().window().id,
                        2
                    );
                }
            }
            assert!(s.accept_suggestion(id, Some("wider")).is_err());
            assert!(s.scope().is_none() && s.last_observation.is_none());
        }
    }

    #[test]
    fn invocation_requires_one_real_foreground_and_unique_window_identity() {
        let now = Instant::now();
        let target = window(2, 10, true);
        for bad in [
            vec![],
            vec![window(2, OWN, true)],
            vec![window(2, 10, false)],
            vec![target.clone(), window(3, 11, true)],
            vec![target.clone(), window(2, 11, false)],
        ] {
            assert!(Candidate::capture(&bad, OWN, now).is_none());
        }
        // A different same-title window in front of the list is not preferred.
        let candidate =
            Candidate::capture(&[window(1, 10, false), target.clone()], OWN, now).unwrap();
        assert_eq!(candidate.scope(), Scope::from(&target));
    }

    #[test]
    fn composer_is_transient_and_never_authorizes_an_effect() {
        let now = Instant::now();
        let candidate = Candidate::capture(&[window(2, 10, true)], OWN, now).unwrap();
        let background = window(2, 10, false);
        assert_eq!(
            candidate.revalidate(std::slice::from_ref(&background), true, false, now),
            Ok(Focus::Composer)
        );
        assert_eq!(
            candidate.revalidate(
                &[background.clone(), window(4, OWN, true)],
                true,
                false,
                now
            ),
            Ok(Focus::Composer)
        );
        assert_eq!(
            candidate.revalidate(&[background], false, false, now),
            Err(CHANGED)
        );
        assert_eq!(
            candidate.revalidate(
                &[window(2, 10, true)],
                false,
                false,
                now + Duration::from_secs(1)
            ),
            Ok(Focus::Target)
        );
    }

    #[test]
    fn bystander_ambiguous_focus_recycled_ids_and_changed_targets_are_refused() {
        let now = Instant::now();
        let candidate = Candidate::capture(&[window(2, 10, true)], OWN, now).unwrap();
        let mut moved = window(2, 10, true);
        moved.bounds.x += 1.;
        for windows in [
            vec![window(2, 10, false), window(3, 10, true)],
            vec![window(2, 10, false), window(3, 20, true)],
            vec![window(2, 10, true), window(3, 20, true)],
            vec![window(2, 10, true), window(2, 10, false)],
            vec![window(2, 20, true)],
            vec![window(3, 10, true)],
            vec![WindowInfo {
                title: "Different".into(),
                ..window(2, 10, true)
            }],
            vec![WindowInfo {
                app_name: "Different".into(),
                ..window(2, 10, true)
            }],
            vec![moved],
            vec![],
        ] {
            for composer in [false, true] {
                assert_eq!(
                    candidate.revalidate(&windows, composer, false, now),
                    Err(CHANGED)
                );
            }
        }
    }

    #[test]
    fn returning_to_the_right_window_cannot_clear_takeover_or_extend_expiry() {
        let now = Instant::now();
        let matched = [window(2, 10, true)];
        let candidate = Candidate::capture(&matched, OWN, now).unwrap();
        assert_eq!(
            candidate.revalidate(&matched, false, true, now),
            Err(PAUSED)
        );
        assert_eq!(
            candidate.revalidate(&[window(2, 10, false)], true, true, now),
            Err(PAUSED)
        );
        assert_eq!(
            candidate.revalidate(&matched, false, false, now + LIFETIME),
            Err(EXPIRED)
        );
        assert_eq!(
            candidate.revalidate(&matched, false, false, now - Duration::from_millis(1)),
            Err(EXPIRED)
        );
    }
}
