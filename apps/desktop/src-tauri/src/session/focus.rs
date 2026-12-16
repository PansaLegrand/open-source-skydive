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

impl Candidate {
    // Only the trusted, still-focused composer can yield. Never activate a
    // specific external application. After hiding, require the OS to return
    // focus to the same window. A different app or any input aborts the turn.
    pub(super) fn yield_focus(&self, window: &WebviewWindow) -> Answer<()> {
        let windows = native::list_windows();
        let composer = window.is_focused().unwrap_or(false);
        if self.revalidate(&windows, composer, false, Instant::now())? != Focus::Composer {
            return Err(CHANGED);
        }
        crate::symbol::collapse(window)?;
        #[cfg(target_os = "macos")]
        {
            unsafe extern "C" {
                fn skydive_yield_composer();
            }
            // SAFETY: schedules only a conditional deactivation on AppKit's main queue.
            unsafe { skydive_yield_composer() }
        }
        Ok(())
    }

    pub(super) fn returned(&self, since: Instant) -> Answer<WindowInfo> {
        let windows = native::list_windows();
        let now = Instant::now();
        let takeover = native::physical_input_age_ms()
            .is_none_or(|age| u128::from(age) < since.elapsed().as_millis());
        self.revalidate(&windows, false, takeover, now)?;
        windows
            .into_iter()
            .find(|w| w.id == self.original.id)
            .ok_or(CHANGED)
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
