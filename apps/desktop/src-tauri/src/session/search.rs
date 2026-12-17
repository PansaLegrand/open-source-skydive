//! The WebView echoes one current turn ID. It cannot send a URL,
//! choose a browser profile or replace the operation or query at dispatch.
use super::*;
use native::browser::search::Goal;
#[cfg(any(test, target_os = "macos"))]
use native::browser::search::{Driver, Observation, Phase, CHANGED, UNKNOWN};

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
            execute(&rt, id, task, &mut worker).await
        })
        .await
        .map_err(|_| UNKNOWN)?
    }
}

#[cfg(target_os = "macos")]
pub(super) async fn execute(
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
    if !native::browser::search::Chrome::installed() {
        return Err(UNAVAILABLE);
    }
    // There is no approval click to wait for. Monitor actual input from
    // the start of the operation, including every wait for the planner.
    let priority = native::focus::Gesture::capture().ok_or(interruption::ACCESS)?;
    let start = Instant::now();
    let stop = interruption::Watch::default();
    let guard = stop.clone();
    let driver = Arc::new(Mutex::new(native::browser::search::Chrome::default()));
    let session = conversation::SessionRun {
        rt: rt.clone(),
        turn: id,
        goal,
        task,
        uninterrupted: move || guard.clear(start.elapsed(), || priority.check_input()),
    };
    let mut result = session.run(driver.clone(), worker, &*cfg).await;
    // Never sample input after an error and overwrite it with a later event.
    // An uncertain controller receipt always takes precedence.
    if result.is_err() && lock_session(rt).controller.state() == ControllerState::Idle {
        let opened = driver.lock().map_or(true, |tab| tab.has_window());
        result = result.map_err(|reason| stop.reason(reason, opened));
    }
    #[cfg(not(test))]
    if let Some(tab) = Arc::into_inner(driver) {
        tab.into_inner()
            .unwrap_or_else(|e| e.into_inner())
            .hand_back();
    }
    let mut s = lock_session(rt);
    if !s.current(id) {
        return Err(CHANGED);
    }
    s.execution.pi = None;
    s.record_tool_result(id, &result.as_ref().map(|r| r.text.clone()).map_err(|e| *e));
    result
}

#[cfg(test)]
pub(super) mod tests;
