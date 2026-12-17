//! A foreground candidate is a local hint, never a grant or an action permit.
//! Snapshot once at invocation, before the text composer can take focus. Drop
//! on Stop, any failed check, a new invocation or a scope change.

use super::{lock_session, native, smoke_requested, Answer, Runtime, Session};
use crate::native::{Scope, WindowInfo};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::WebviewWindow;

const LIFETIME: Duration = Duration::from_secs(30);
const CHANGED: &str = "The original window changed. Confirm the target again.";
const PAUSED: &str = "You took over. No action was sent.";
const EXPIRED: &str = "The window suggestion expired. Choose the target again.";
const SAMPLE_INTERVAL: Duration = Duration::from_millis(120);
const MAX_GAP: Duration = Duration::from_millis(300);

// Shared by the listening worker and the handoff to Assist. An observed
// mismatch permanently retires this phrase, even if the window returns.
struct Tracking {
    onset: Instant,
    last: Mutex<Option<Instant>>,
}

#[derive(Clone)]
pub(crate) struct Candidate {
    token: u64,
    original: WindowInfo,
    own_pid: u32,
    captured: Instant,
    speech: Option<Arc<Tracking>>,
    pub(super) draft: Option<native::editor::Draft>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Focus {
    /// The original target still owns focus. Normal operation checks apply.
    Target,
    /// Only the trusted composer has focus. Revalidate after dismissing it.
    Composer,
}

/// A reused OS handle can refer to a different tab or document. Check this
/// before disclosing the observation, independently of execution checks.
pub(super) fn check_identity(expected: &WindowInfo, fresh: &WindowInfo) -> Answer<()> {
    if Scope::from(expected) != Scope::from(fresh)
        || expected.title != fresh.title
        || expected.app_name != fresh.app_name
    {
        return Err("The window or document changed. Choose the target again before sharing.");
    }
    Ok(())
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
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Some(Self {
            token: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            original: target.clone(),
            own_pid,
            captured: now,
            speech: None,
            draft: None,
        })
    }

    pub(super) fn created(draft: native::editor::Draft) -> Option<Self> {
        let windows = native::list_windows();
        let mut c = Self::capture(&windows, std::process::id(), Instant::now())?;
        if draft.window() != c.original.id || !draft.matches(&c.original) {
            return None;
        }
        c.draft = Some(draft);
        Some(c)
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

/// Only local display metadata. The WebView cannot supply a replacement
/// process, title or handle when accepting a remembered window.
#[derive(Clone, serde::Serialize)]
pub struct WindowHint {
    pub(super) token: u64,
    app_name: String,
    title: String,
    remaining_ms: u64,
    created: bool,
}

impl Session {
    fn available_candidate(&self) -> Option<&Candidate> {
        let candidate = self.target.candidate.as_ref()?;
        let w = candidate.window();
        if self.scope().is_some()
            || self.target.last_observation.is_some()
            || self.execution.issuing
            || self.voice.live.is_some()
            || self.execution.assist.is_some()
            || (self.voice.handsfree.is_some()
                && !self
                    .visible_voice()
                    .is_some_and(|card| card.route == super::goal::Route::Ask))
            || self.execution.in_flight.is_some()
            || self.reviews.pending_action.is_some()
            || self.reviews.pending_tool.is_some()
            || self.target.capture.is_some()
            || self.reviews.copy.is_some()
            || self.reviews.image_answer.is_some()
            || self.execution.window_task.is_some()
            || self.execution.launch_task.is_some()
            || self.controller_status().0 != "idle"
            || w.title.trim().is_empty()
            || candidate.captured.elapsed() >= LIFETIME
            || w.title.chars().chain(w.app_name.chars()).any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        {
            return None;
        }
        Some(candidate)
    }

    pub(super) fn window_hint(&self) -> Option<WindowHint> {
        let c = self.available_candidate()?;
        Some(WindowHint {
            token: c.token,
            created: c.draft.is_some(),
            app_name: c.original.app_name.clone(),
            title: c.original.title.clone(),
            remaining_ms: LIFETIME.saturating_sub(c.captured.elapsed()).as_millis() as u64,
        })
    }

    pub(super) fn spoken_candidate(&self, turn: u64, token: u64) -> Answer<Candidate> {
        self.available_candidate()
            .filter(|c| self.voice.handsfree.is_some() && self.current(turn) && c.token == token)
            .cloned()
            .ok_or(EXPIRED)
    }

    // Focus loss clears the candidate even if an old planner reply is still pending.
    pub(super) fn check_spoken_target(&self, turn: u64, token: u64) -> Answer<()> {
        self.target
            .candidate
            .as_ref()
            .filter(|c| {
                self.current(turn)
                    && self.scope().is_none()
                    && c.token == token
                    && c.captured.elapsed() < LIFETIME
            })
            .map(|_| ())
            .ok_or(CHANGED)
    }

    fn hinted(&self, turn: u64, token: u64) -> Answer<&Candidate> {
        self.available_candidate()
            .filter(|c| self.voice.handsfree.is_none() && self.current(turn) && c.token == token)
            .ok_or(EXPIRED)
    }

    fn adopt_hint(&mut self, turn: u64, token: u64, obs: native::WindowObservation) -> Answer<()> {
        let candidate = self.hinted(turn, token)?.clone();
        check_identity(candidate.window(), &obs.window)?;
        if candidate.window().bounds != obs.window.bounds {
            return Err(CHANGED);
        }
        self.begin_turn()?;
        self.history.clear();
        self.reviews.undo = None;
        self.execution.revision = obs.revision;
        self.target.attached_draft = candidate.draft;
        self.target.selected_window = Some(candidate.scope());
        self.target.last_window_bounds = Some(obs.window.bounds);
        self.target.last_observation = Some(obs);
        self.target.candidate = Some(candidate);
        Ok(())
    }
}

pub(super) async fn select_previous(
    window: WebviewWindow,
    rt: &Runtime,
    turn: u64,
    token: u64,
) -> Answer<super::SessionStatus> {
    let (candidate, revision) = {
        let s = lock_session(rt);
        (s.hinted(turn, token)?.clone(), s.execution.revision + 1)
    };
    let observation = inspect_previous(window, candidate, revision).await?;
    let mut s = lock_session(rt);
    s.adopt_hint(turn, token, observation)?;
    Ok(s.status())
}

pub(super) async fn inspect_previous(
    window: WebviewWindow,
    candidate: Candidate,
    revision: u64,
) -> Answer<native::WindowObservation> {
    use native::SemanticSurface;
    tauri::async_runtime::spawn_blocking(move || -> Answer<_> {
        let validate = || -> Answer<()> {
            if !platform_ready()
                || candidate.revalidate(
                    &native::list_windows(),
                    window.is_focused().unwrap_or(false),
                    false,
                    Instant::now(),
                )? != Focus::Composer
            {
                return Err(CHANGED);
            }
            Ok(())
        };
        validate()?;
        let obs = native::Desktop.snapshot(candidate.scope(), revision)?;
        validate()?;
        check_identity(candidate.window(), &obs.window)?;
        if candidate.window().bounds != obs.window.bounds
            || candidate.draft.is_some_and(|d| !d.matches(&obs.window))
        {
            return Err(CHANGED);
        }
        obs.check_disclosure()?;
        validate()?;
        Ok(obs)
    })
    .await
    .map_err(|_| CHANGED)?
}

pub(super) struct Suggestion {
    candidate: Candidate,
    command: super::agent::WindowTool,
}

impl Session {
    fn matches_selection(&self, candidate: &Candidate) -> bool {
        match (self.scope(), self.target.last_observation.as_ref()) {
            (None, None) => true,
            (Some(scope), Some(obs)) => {
                scope == candidate.scope()
                    && !obs.window.title.trim().is_empty()
                    && check_identity(candidate.window(), &obs.window).is_ok()
                    && candidate.window().bounds == obs.window.bounds
            }
            _ => false,
        }
    }
    // A read-only guide may keep the original typed invocation through
    // the next correction. Never renew the deadline or carry speech tracking.
    pub(super) fn take_guide_return(&mut self) -> Option<Candidate> {
        self.target.candidate.take().filter(|c| {
            c.speech.is_none()
                && c.captured.elapsed() < LIFETIME
                && self.scope().is_some()
                && self.matches_selection(c)
        })
    }
    pub(super) fn clear_suggestion(&mut self) {
        self.target.candidate = None;
        // A focus loss must also revoke the reviewed action. Never silently
        // switch an approved return to a manual focus wait.
        if self.target.suggestion.take().is_some() {
            self.reviews.pending_tool = None;
            self.reviews.control_review = None;
            self.target.guided = None;
        }
    }

    #[cfg(test)]
    pub(super) fn suggest(&mut self, command: super::agent::WindowTool) -> Answer<(u64, String)> {
        let candidate = self.target.candidate.take().ok_or(CHANGED)?;
        if candidate.captured.elapsed() >= LIFETIME {
            return Err(EXPIRED);
        }
        let name = candidate.window().app_name.clone();
        let id = self.begin_turn()?;
        self.target.suggestion = Some(Suggestion { candidate, command });
        Ok((id, name))
    }

    pub(super) fn suggest_with_candidate(
        &mut self,
        candidate: Candidate,
        command: super::agent::WindowTool,
    ) -> Option<String> {
        if candidate.captured.elapsed() >= LIFETIME || !self.matches_selection(&candidate) {
            return None;
        }
        let name = candidate.window().app_name.clone();
        self.target.suggestion = Some(Suggestion { candidate, command });
        Some(name)
    }

    pub(super) fn accept_suggestion(
        &mut self,
        turn: u64,
        command: &super::agent::WindowTool,
    ) -> Answer<Candidate> {
        if !self.current(turn) {
            return Err(CHANGED);
        }
        let suggestion = self.target.suggestion.take().ok_or(CHANGED)?;
        if &suggestion.command != command
            || !self.matches_selection(&suggestion.candidate)
            || suggestion.candidate.captured.elapsed() >= LIFETIME
        {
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
            && s.reviews.pending_tool.is_none()
            && s.execution.assist.is_none()
            && s.voice.live.is_none()
            && s.voice.handsfree.is_none()
            && s.target.capture.is_none()
            && s.reviews.pending_action.is_none()
            && s.execution.in_flight.is_none()
            && s.target.suggestion.is_none()
            && !s.execution.issuing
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
        let mut candidate = candidate.filter(|c| s.matches_selection(c));
        if let (Some(last), Some(fresh)) = (&s.target.candidate, &mut candidate) {
            if last.draft.is_some()
                && last.captured.elapsed() < LIFETIME
                && last.scope() == fresh.scope()
                && check_identity(&last.original, &fresh.original).is_ok()
            {
                fresh.captured = last.captured;
                fresh.draft = last.draft;
            }
        }
        s.target.candidate = candidate;
        s.execution.feedback = None;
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

fn can_monitor(s: &Session) -> bool {
    s.voice
        .handsfree
        .as_ref()
        .is_some_and(|h| h.listening() && h.current())
        && s.scope().is_none()
        && s.target.last_observation.is_none()
        && s.target.capture.is_none()
        && s.execution.assist.is_none()
        && s.voice.live.is_none()
        && !s.execution.issuing
}

fn platform_ready() -> bool {
    let caps = native::capabilities();
    caps.window_listing
        && caps.global_stop
        && caps.overlay
        && (caps.platform == "windows" || (caps.platform == "macos" && caps.accessibility))
}

// One foreground identity only. Never query control trees or bring a window
// forward. A snapshot begun while idle cannot be installed after a new onset.
pub(super) fn watch_utterance(rt: &Runtime) {
    let (turn, tracked) = {
        let s = lock_session(rt);
        if !can_monitor(&s) {
            return;
        }
        let Some(run) = &s.voice.handsfree else {
            return;
        };
        let tracked = if run.awaiting_speech() {
            if run
                .foreground
                .as_ref()
                .is_some_and(|c| c.captured.elapsed() < SAMPLE_INTERVAL)
            {
                return;
            }
            None
        } else {
            let Some(candidate) = s.target.candidate.as_ref().filter(|c| c.speech.is_some()) else {
                return;
            };
            Some(candidate.clone())
        };
        (s.execution.active_id, tracked)
    };
    if let Some(candidate) = tracked {
        if let Some(proof) = &candidate.speech {
            let due = proof
                .last
                .lock()
                .is_ok_and(|last| last.is_some_and(|t| t.elapsed() >= SAMPLE_INTERVAL));
            if due {
                let _ = candidate.check_direct(proof.onset);
            }
        }
        return;
    }
    let then = Instant::now();
    let prior = if platform_ready() {
        Candidate::capture(&native::list_windows(), std::process::id(), then)
    } else {
        None
    };
    let mut s = lock_session(rt);
    if s.current(turn) && can_monitor(&s) {
        if let Some(run) = s
            .voice
            .handsfree
            .as_mut()
            .filter(|run| run.awaiting_speech())
        {
            run.foreground = prior;
        }
    }
}

pub(super) fn remember_utterance(rt: &Runtime, turn: u64, onset: Instant) {
    let eligible = |s: &Session| {
        s.current(turn)
            && can_monitor(s)
            && s.voice.handsfree.as_ref().and_then(|h| h.onset()) == Some(onset)
    };
    let (hint, prior) = {
        let mut s = lock_session(rt);
        if !eligible(&s) {
            return;
        }
        (
            s.target.candidate.clone(),
            s.voice
                .handsfree
                .as_mut()
                .and_then(|run| run.foreground.take()),
        )
    };
    if smoke_requested() || !platform_ready() {
        return;
    }
    let then = Instant::now();
    let windows = native::list_windows();
    // A first observation made after onset can support a named Use prompt,
    // never an automatic action. Keep any original invocation hint intact.
    let Some(mut candidate) = hint
        .or_else(|| prior.clone())
        .or_else(|| Candidate::capture(&windows, std::process::id(), then))
    else {
        return;
    };
    if let Some(prior) = prior {
        candidate.bind(
            &prior,
            onset,
            &windows,
            native::physical_input_age_ms(),
            Instant::now(),
        );
    }
    let mut s = lock_session(rt);
    if eligible(&s) {
        s.target.candidate = Some(candidate);
    }
}

impl Candidate {
    fn bind(
        &mut self,
        prior: &Candidate,
        onset: Instant,
        windows: &[WindowInfo],
        age: Option<u64>,
        now: Instant,
    ) {
        // A redacted title cannot prove that the same document remains
        // active inside a reused window. Keep the named Use path available.
        if self.original != prior.original
            || self.original.title.trim().is_empty()
            || self.original.app_name == "Unknown application"
            || prior.captured > onset
            || now < onset
        {
            return;
        }
        self.speech = Some(Arc::new(Tracking {
            onset,
            last: Mutex::new(Some(prior.captured)),
        }));
        let _ = self.observe_direct(onset, windows, age, now);
    }

    fn observe_direct(
        &self,
        onset: Instant,
        windows: &[WindowInfo],
        age: Option<u64>,
        now: Instant,
    ) -> Answer<()> {
        let tracking = self
            .speech
            .as_ref()
            .filter(|s| s.onset == onset)
            .ok_or(CHANGED)?;
        let mut last = tracking.last.lock().map_err(|_| CHANGED)?;
        let prior = last.take().ok_or(CHANGED)?;
        if !now
            .checked_duration_since(prior)
            .is_some_and(|gap| gap <= MAX_GAP)
        {
            return Err(EXPIRED);
        }
        let elapsed = now.checked_duration_since(onset).ok_or(CHANGED)?;
        let takeover = age.is_none_or(|age| u128::from(age) <= elapsed.as_millis() + 10);
        if self.revalidate(windows, false, takeover, now)? != Focus::Target {
            return Err(CHANGED);
        }
        *last = Some(now);
        Ok(())
    }

    pub(super) fn check_direct(&self, onset: Instant) -> Answer<()> {
        let windows = if platform_ready() {
            native::list_windows()
        } else {
            Vec::new()
        };
        self.observe_direct(
            onset,
            &windows,
            native::physical_input_age_ms(),
            Instant::now(),
        )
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
    fn only_a_recent_pre_onset_match_can_start_tracking() {
        let t = Instant::now();
        let onset = t + Duration::from_millis(100);
        let target = [window(2, 10, true)];
        let prior = Candidate::capture(&target, OWN, t).unwrap();
        let mut bound = prior.clone();
        bound.bind(&prior, onset, &target, Some(1000), onset);
        let check = |c: &Candidate| c.observe_direct(onset, &target, Some(1000), onset);
        assert_eq!(check(&bound), Ok(()));
        // An ordinary Use hint and a proof for a different utterance never work.
        assert_eq!(check(&prior), Err(CHANGED));
        let mut hidden = window(2, 10, true);
        hidden.title.clear();
        let hidden = [hidden];
        let redacted = Candidate::capture(&hidden, OWN, t).unwrap();
        let mut c = redacted.clone();
        c.bind(&redacted, onset, &hidden, Some(1000), onset);
        assert!(c.speech.is_none());
        assert_eq!(
            bound.observe_direct(t, &target, Some(1000), onset),
            Err(CHANGED)
        );
        for wrong in [
            Candidate::capture(&target, OWN, onset + Duration::from_millis(1)).unwrap(),
            Candidate::capture(&[window(3, 11, true)], OWN, t).unwrap(),
        ] {
            let mut c = prior.clone();
            c.bind(&wrong, onset, &target, Some(1000), onset);
            assert_eq!(check(&c), Err(CHANGED));
        }
        let mut delayed = prior.clone();
        delayed.bind(&prior, onset, &target, Some(1000), onset + MAX_GAP);
        assert!(check(&delayed).is_err());
    }

    #[test]
    fn direct_tracking_latches_bystanders_title_motion_input_and_sample_loss() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let w = window(2, 10, true);
        let target = std::slice::from_ref(&w);
        let mut moved = w.clone();
        moved.bounds.x += 1.;
        let mut help = w.clone();
        help.title = "Help".into();
        let prior = Candidate::capture(target, OWN, t).unwrap();
        for (windows, age, when) in [
            (
                vec![window(2, 10, false), window(3, 11, true)],
                Some(1000),
                200,
            ),
            (vec![window(2, 11, true)], Some(1000), 200),
            (vec![help], Some(1000), 200),
            (vec![moved], Some(1000), 200),
            (vec![w.clone(), w.clone()], Some(1000), 200),
            (vec![w.clone()], None, 200),
            (vec![w.clone()], Some(99), 200),
            (vec![w.clone()], Some(1000), 401),
        ] {
            let mut active = prior.clone();
            active.bind(&prior, at(100), target, Some(1000), at(100));
            let handoff = active.clone();
            assert!(active
                .observe_direct(at(100), &windows, age, at(when))
                .is_err());
            assert!(handoff
                .observe_direct(at(100), target, Some(1000), at(when + 1))
                .is_err());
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
    fn foreground_hint_is_local_until_chosen_and_retains_the_handoff() {
        let mut s = Session::new();
        let w = window(2, 10, true);
        let turn = s.begin_turn().unwrap();
        s.target.candidate = Candidate::capture(std::slice::from_ref(&w), OWN, Instant::now());
        let hint = s.window_hint().unwrap();
        assert!(s.scope().is_none() && s.history.is_empty() && s.execution.in_flight.is_none());
        let obs = native::WindowObservation {
            window: w.clone(),
            revision: 3,
            captured_at_ms: 0,
            elements: vec![],
            semantic_available: true,
            cursor: None,
        };
        assert!(s.adopt_hint(turn, hint.token + 1, obs.clone()).is_err());
        s.adopt_hint(turn, hint.token, obs.clone()).unwrap();
        assert_eq!(s.scope(), Some(Scope::from(&w)));
        assert!(s.window_hint().is_none() && s.history.is_empty());
        assert!(s.target.candidate.is_some());
        assert!(s.adopt_hint(turn, hint.token, obs).is_err());
    }

    #[test]
    fn stale_selection_never_attaches_a_bystander() {
        let w = window(2, 10, true);
        let candidate = || Candidate::capture(std::slice::from_ref(&w), OWN, Instant::now());
        for mode in 0..9 {
            let mut s = Session::new();
            let id = s.begin_turn().unwrap();
            s.target.candidate = candidate();
            let token = s.window_hint().unwrap().token;
            let mut result = w.clone();
            match mode {
                0 => s.stop_all(),
                1 => s.clear_suggestion(),
                2 => s.target.candidate = candidate(),
                3 => result.title.push('!'),
                4 => result.bounds.x += 1.,
                5 => result.pid += 1,
                6 => s.target.candidate.as_mut().unwrap().captured -= LIFETIME,
                7 => s.execution.issuing = true,
                _ => result.id += 1,
            }
            let obs = native::WindowObservation {
                window: result,
                revision: 3,
                captured_at_ms: 0,
                elements: vec![],
                semantic_available: true,
                cursor: None,
            };
            assert!(s.adopt_hint(id, token, obs).is_err());
            assert!(s.target.last_observation.is_none() && s.scope().is_none());
        }
    }

    #[test]
    fn selected_return_needs_the_exact_invocation_and_current_review() {
        use crate::agent::WindowTool;
        let original = window(2, 10, true);
        let candidate =
            || Candidate::capture(std::slice::from_ref(&original), OWN, Instant::now()).unwrap();
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        s.target.selected_window = Some(Scope::from(&original));
        let mut fresh = original.clone();
        fresh.is_focused = false;
        let observe = |window| native::WindowObservation {
            window,
            revision: 1,
            captured_at_ms: 0,
            elements: vec![],
            semantic_available: true,
            cursor: None,
        };
        s.target.last_observation = Some(observe(fresh.clone()));
        assert!(s
            .suggest_with_candidate(candidate(), WindowTool::Wider)
            .is_some());
        assert!(s.accept_suggestion(id, &WindowTool::Wider).is_ok());
        assert!(s.accept_suggestion(id, &WindowTool::Wider).is_err());
        for field in 0..5 {
            let mut changed = fresh.clone();
            match field {
                0 => changed.pid += 1,
                1 => changed.id += 1,
                2 => changed.app_name.push('X'),
                3 => changed.title.push('X'),
                _ => changed.bounds.x += 5.,
            }
            assert_eq!(check_identity(&original, &changed).is_ok(), field == 4);
            s.target.last_observation = Some(observe(changed));
            assert!(s
                .suggest_with_candidate(candidate(), WindowTool::Wider)
                .is_none());
        }
        s.target.last_observation = Some(observe(fresh));
        s.suggest_with_candidate(candidate(), WindowTool::Wider)
            .unwrap();
        s.reviews.pending_tool = Some(super::super::assist::PendingTool {
            tool: WindowTool::Wider,
            expires: Instant::now() + LIFETIME,
        });
        s.clear_suggestion();
        assert!(s.reviews.pending_tool.is_none());
        assert!(s.accept_suggestion(id, &WindowTool::Wider).is_err());
    }

    #[test]
    fn a_suggestion_is_one_use_local_and_bound_to_the_request() {
        let mut s = Session::new();
        for mode in 0..5 {
            s.target.candidate = Candidate::capture(&[window(2, 10, true)], OWN, Instant::now());
            let (id, label) = s.suggest(crate::agent::WindowTool::Wider).unwrap();
            assert_eq!(label, "Editor");
            assert!(s.scope().is_none() && s.target.last_observation.is_none());
            match mode {
                0 => s.stop_all(),
                1 => s.clear_suggestion(),
                2 => {
                    s.begin_turn().unwrap();
                }
                3 => assert!(s
                    .accept_suggestion(id, &crate::agent::WindowTool::Narrower)
                    .is_err()),
                _ => {
                    assert!(s
                        .accept_suggestion(id - 1, &crate::agent::WindowTool::Wider)
                        .is_err());
                    assert_eq!(
                        s.accept_suggestion(id, &crate::agent::WindowTool::Wider)
                            .unwrap()
                            .window()
                            .id,
                        2
                    );
                }
            }
            assert!(s
                .accept_suggestion(id, &crate::agent::WindowTool::Wider)
                .is_err());
            assert!(s.scope().is_none() && s.target.last_observation.is_none());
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
