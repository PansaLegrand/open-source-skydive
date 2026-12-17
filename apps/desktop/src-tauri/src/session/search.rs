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
fn run(
    rt: &Runtime,
    id: u64,
    goal: &Goal,
    driver: &mut impl Driver,
    uninterrupted: impl Fn() -> bool,
) -> Answer<String> {
    let current = || uninterrupted() && lock_session(rt).current(id);
    let mut before = Observation::start();
    while let Some(op) = before.next(goal) {
        if !current() {
            return Err(CHANGED);
        }
        let fresh = driver.observe(goal)?;
        if fresh != before || !current() {
            return Err(CHANGED);
        }
        let (permit, view, action) = {
            let mut s = lock_session(rt);
            if !s.current(id) || !uninterrupted() || !s.execution.issuing {
                return Err(CHANGED);
            }
            let action = s.alloc_id();
            s.execution.revision += 1;
            let view = View {
                window: before.tab,
                revision: s.execution.revision,
                target: before.field,
            };
            let ticket = s
                .controller
                .arm_action(action, Mode::Act, view, 1, op.clone())
                .ok_or(STALE)?;
            (
                s.controller
                    .authorize(ticket, view)
                    .map_err(|d| d.as_str())?,
                view,
                action,
            )
        };
        // After an uncertain dispatch, observe only. No retry and no further
        // action after a Stop, even if a valid late receipt finally arrives.
        let sent = driver.perform(permit, &current);
        let observed = driver.readback(&op, &current);
        let mut s = lock_session(rt);
        s.execution.revision += 1;
        let after = View {
            revision: s.execution.revision,
            ..view
        };
        let proof = observed.as_ref().ok().map(|o| u64::from(op.verified(o)));
        let decision = s.controller.observe(action, after, proof);
        if !s.current(id) || !uninterrupted() {
            return Err(CHANGED);
        }
        if decision != Decision::Verified {
            return Err(sent.err().or_else(|| observed.err()).unwrap_or(UNKNOWN));
        }
        before = observed?;
    }
    if before.state != Phase::Results {
        return Err(UNKNOWN);
    }
    Ok(format!(
        "Search results for “{}” are open on {}.",
        goal.query(),
        goal.host()
    ))
}

pub(super) async fn apply(rt: Runtime, id: u64, task: Option<String>) -> Answer<String> {
    let goal = {
        let mut s = lock_session(&rt);
        let goal = take(&mut s, id, task.as_deref())?;
        s.execution.issuing = true;
        goal
    };
    let guard = IssuingGuard { rt: rt.clone() };
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (guard, goal);
        Err(UNAVAILABLE)
    }
    #[cfg(target_os = "macos")]
    {
        if !native::browser::search::Chrome::installed() {
            return Err(UNAVAILABLE);
        }
        let priority = native::focus::Priority::capture().map_err(|_| {
            "Enable Input Monitoring in Settings so you can interrupt the search. Nothing opened."
        })?;
        tauri::async_runtime::spawn_blocking(move || {
            let _guard = guard;
            let mut driver = native::browser::search::Chrome::default();
            let start = Instant::now();
            std::thread::sleep(Duration::from_millis(220));
            let result = run(&rt, id, &goal, &mut driver, || {
                start.elapsed() < Duration::from_secs(45) && priority.uninterrupted()
            });
            #[cfg(not(test))]
            driver.hand_back();
            let mut s = lock_session(&rt);
            if !s.current(id) {
                return Err(CHANGED);
            }
            s.record_tool_result(id, &result);
            result
        })
        .await
        .map_err(|_| UNKNOWN)?
    }
}

#[cfg(test)]
mod tests;
