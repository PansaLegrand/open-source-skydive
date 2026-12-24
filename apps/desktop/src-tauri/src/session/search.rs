//! The WebView echoes one current turn ID. It cannot send a URL,
//! choose a browser profile or replace the operation or query at dispatch.
use super::*;
use native::browser::search::Goal;
#[cfg(any(test, target_os = "macos"))]
use native::browser::search::{Driver, Observation, Phase, CHANGED, UNKNOWN};
#[cfg(target_os = "macos")]
use tauri::{Emitter, Manager};

const STALE: &str = "This search expired or changed. Ask again.";
const UNAVAILABLE: &str =
    "A separate search window needs Google Chrome installed in Applications on a Mac.";
pub(super) struct Pending {
    turn: u64,
    request: String,
    goal: Goal,
    expires: Instant,
    settings: std::sync::Weak<Settings>,
    scope: Option<Scope>,
}

impl Pending {
    fn current(&self, session: &Session, id: u64) -> bool {
        self.turn == id
            && self.expires > Instant::now()
            && self.scope == session.scope()
            && self.settings.ptr_eq(&Arc::downgrade(&session.settings))
    }

    pub(super) fn matches(&self, session: &Session, id: u64, host: &str, query: &str) -> bool {
        self.current(session, id) && self.goal.host() == host && self.goal.query() == query
    }
}

pub(super) fn stage(s: &mut Session, turn: u64, task: &str, host: &str, query: &str) -> Answer<()> {
    if native::privacy::sensitive(task) {
        return Err(native::browser::search::INVALID);
    }
    let goal = Goal::new(host, query)?;
    if !s.current(turn)
        || s.execution.issuing
        || s.target.capture.is_some()
        || s.controller.state() != ControllerState::Idle
        || s.reviews.search.is_some()
        || !s.execution.goal.initial()
    {
        return Err(STALE);
    }
    s.reviews.search = Some(Pending {
        turn,
        request: task.into(),
        goal,
        expires: Instant::now() + Duration::from_secs(60),
        settings: Arc::downgrade(&s.settings),
        scope: s.scope(),
    });
    Ok(())
}

fn take(s: &mut Session, id: u64, supplied: Option<&str>) -> Answer<(Goal, String)> {
    if !s.current(id)
        || s.execution.issuing
        || s.execution.in_flight.is_some()
        || s.execution.assist.is_some()
        || s.voice.handsfree.is_some()
        || s.voice.live.is_some()
        || s.target.capture.is_some()
        || s.controller.state() != ControllerState::Idle
    {
        return Err(STALE);
    }
    let pending = s.reviews.search.take().ok_or(STALE)?;
    if supplied.is_some() || !pending.current(s, id) || !s.execution.goal.initial() {
        return Err(STALE);
    }
    Ok((pending.goal, pending.request))
}

#[cfg(any(test, target_os = "macos"))]
mod conversation;
#[cfg(any(test, target_os = "macos"))]
mod interruption;
#[cfg(any(test, target_os = "macos"))]
use pi::tools::Channel;

pub(super) async fn apply(
    app: AppHandle,
    rt: Runtime,
    id: u64,
    task: Option<String>,
) -> Answer<pi::tools::Report> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        take(&mut lock_session(&rt), id, task.as_deref())?;
        Err(UNAVAILABLE)
    }
    #[cfg(target_os = "macos")]
    {
        // This owner must outlive the WebView request, including Stop during dispatch.
        tokio::spawn(async move {
            let mut worker = pi::Bridge::for_task(&rt, &app, id)?;
            execute_with_app(Some(&app), &rt, id, task, &mut worker).await
        })
        .await
        .map_err(|_| UNKNOWN)?
    }
}

#[cfg(all(test, target_os = "macos"))]
pub(super) async fn execute(
    rt: &Runtime,
    id: u64,
    task: Option<String>,
    worker: &mut impl Channel,
) -> Answer<pi::tools::Report> {
    execute_with_app(None, rt, id, task, worker).await
}

#[cfg(target_os = "macos")]
async fn execute_with_app(
    app: Option<&AppHandle>,
    rt: &Runtime,
    id: u64,
    task: Option<String>,
    worker: &mut impl Channel,
) -> Answer<pi::tools::Report> {
    let (goal, task, cfg) = {
        let mut s = lock_session(rt);
        let (goal, task) = take(&mut s, id, task.as_deref())?;
        s.execution.issuing = true;
        (goal, task, s.settings.clone())
    };
    let _guard = IssuingGuard { rt: rt.clone() };
    if !native::browser::search::NormalChrome::installed() {
        return Err(UNAVAILABLE);
    }
    if !native::capabilities().global_stop || native::physical_input_age_ms().is_none() {
        return Err(interruption::ACCESS);
    }
    if let Some(app) = app {
        if let Some(composer) = app.get_webview_window("main") {
            if composer.is_focused().unwrap_or(false) {
                let _ = crate::symbol::yield_composer(&composer);
                let _ = app.emit_to("main", "symbol:yielded", id);
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        }
    }
    // Keep Stop, double-Escape, access and timeout active across the entire
    // search, while scoping physical pointer/key takeover to the short active
    // input-dispatch steps (after letting trailing trackpad motion settle) so
    // resting a hand on the trackpad during multi-second page loads never
    // false-cancels navigation.
    let start = Instant::now();
    let stop = interruption::Watch::default();
    let guard = stop.clone();
    let step_watch = stop.clone();
    let active_gesture: Arc<Mutex<Option<native::focus::Gesture>>> = Arc::new(Mutex::new(None));
    let step_guard = active_gesture.clone();
    let driver = Arc::new(Mutex::new(native::browser::search::NormalChrome::default()));
    let session = conversation::SessionRun {
        rt: rt.clone(),
        turn: id,
        goal,
        task,
        uninterrupted: move || {
            guard.clear(start.elapsed(), || {
                if !native::capabilities().global_stop {
                    return None;
                }
                match step_guard.lock().ok().and_then(|g| g.clone()) {
                    Some(gesture) => gesture.check_active_takeover(),
                    None => Some(true),
                }
            })
        },
    };
    let step_rt = rt.clone();
    let mut result = session
        .run_direct_scoped(driver.clone(), worker, &*cfg, move |arm| {
            if !arm {
                if let Ok(mut slot) = active_gesture.lock() {
                    *slot = None;
                }
                return Ok(());
            }
            let settle_deadline = Instant::now() + Duration::from_millis(1500);
            loop {
                if !lock_session(&step_rt).current(id) {
                    return Err(CHANGED);
                }
                let Some(age) = native::physical_input_age_ms() else {
                    step_watch.clear(start.elapsed(), || None);
                    return Err(CHANGED);
                };
                if age >= 250 {
                    break;
                }
                if Instant::now() >= settle_deadline {
                    step_watch.clear(start.elapsed(), || Some(false));
                    return Err(CHANGED);
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            let Some(fresh) = native::focus::Gesture::capture() else {
                step_watch.clear(start.elapsed(), || None);
                return Err(CHANGED);
            };
            if let Ok(mut slot) = active_gesture.lock() {
                *slot = Some(fresh);
            }
            Ok(())
        })
        .await;
    // Never sample input after an error and overwrite it with a later event.
    // An uncertain controller receipt always takes precedence.
    if result.is_err() && lock_session(rt).controller.state() == ControllerState::Idle {
        let opened = driver.lock().map_or(true, |tab| tab.has_window());
        result = result.map_err(|reason| stop.reason(reason, opened));
    }
    let chrome_pid = driver.lock().ok().and_then(|tab| tab.pid());
    // Keep the newly opened results window attached to the session so follow-up
    // commands (e.g. "open the first video" or "open the one of red bull")
    // observe and act directly on this page.
    let attached_obs = if result.as_ref().is_ok_and(|r| r.verified) {
        if let Some(pid) = chrome_pid {
            let rev = lock_session(rt).execution.revision + 1;
            tokio::task::spawn_blocking(move || {
                launch::observe_attached_window(pid, None, rev, Duration::from_millis(2500))
            })
            .await
            .ok()
            .flatten()
        } else {
            None
        }
    } else {
        None
    };
    let mut s = lock_session(rt);
    if !s.current(id) {
        return Err(CHANGED);
    }
    s.execution.pi = None;
    if let Some(obs) = attached_obs {
        launch::attach_window_observation(&mut s, obs);
    }
    s.record_tool_result(id, &result.as_ref().map(|r| r.text.clone()).map_err(|e| *e));
    result
}

#[cfg(test)]
mod agent_bench;
#[cfg(test)]
mod doc_bench;
#[cfg(test)]
mod everyday_bench;
#[cfg(test)]
mod follow_up_tests;
#[cfg(test)]
mod long_horizon_tests;
#[cfg(test)]
pub(super) mod tests;
#[cfg(test)]
mod unified_worker_bench;
#[cfg(test)]
mod workspace_bench;
