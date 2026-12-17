//! The WebView can accept exactly one native review. It cannot send a URL,
//! choose a browser profile or replace the operation or query at dispatch.
use super::*;
use native::browser::search::Goal;
#[cfg(any(test, target_os = "macos"))]
use native::browser::search::{Driver, Observation, Phase, CHANGED, UNKNOWN};

const STALE: &str = "This search expired or changed. Review the request again.";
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

pub(super) fn stage(s: &mut Session, turn: u64, task: &str, host: &str, query: &str) -> Answer<()> {
    let goal = Goal::new(host, query)?;
    goal.check_request(task)?;
    if !s.current(turn)
        || s.execution.issuing
        || s.target.capture.is_some()
        || s.controller.state() != ControllerState::Idle
        || s.reviews.search.is_some()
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

fn take(s: &mut Session, id: u64, task: Option<&str>) -> Answer<Goal> {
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
    let review = s.reviews.search.take().ok_or(STALE)?;
    if review.turn != id
        || Some(review.request.as_str()) != task
        || review.expires <= Instant::now()
        || s.scope() != review.scope
        || !review.settings.ptr_eq(&Arc::downgrade(&s.settings))
    {
        return Err(STALE);
    }
    Ok(review.goal)
}

#[cfg(any(test, target_os = "macos"))]
mod conversation;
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
    let (goal, cfg) = {
        let mut s = lock_session(rt);
        let goal = take(&mut s, id, task.as_deref())?;
        s.execution.issuing = true;
        (goal, s.settings.clone())
    };
    let _guard = IssuingGuard { rt: rt.clone() };
    if !native::browser::search::Chrome::installed() {
        return Err(UNAVAILABLE);
    }
    let priority = native::focus::Priority::capture().map_err(|_| {
        "I couldn’t verify global Stop. Recheck access under Ink & diagnostics. Nothing opened."
    })?;
    let start = Instant::now();
    tokio::time::sleep(Duration::from_millis(220)).await;
    let driver = Arc::new(Mutex::new(native::browser::search::Chrome::default()));
    let session = conversation::SessionRun {
        rt: rt.clone(),
        turn: id,
        goal,
        task: task.ok_or(STALE)?,
        uninterrupted: move || {
            start.elapsed() < Duration::from_secs(180) && priority.uninterrupted()
        },
    };
    let mut result = session.run(driver.clone(), worker, &*cfg).await;
    if result.is_err() && !priority.uninterrupted() {
        result = Err("Input detected. Search interrupted. Check the browser before retrying.");
    } else if result.is_err() && start.elapsed() >= Duration::from_secs(180) {
        result = Err("The search timed out. Check the browser before asking again.");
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
