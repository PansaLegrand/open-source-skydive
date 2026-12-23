//! Arm direct and reviewed launches on their original turn. Finish the
//! controller receipt even if a request is interrupted or its caller leaves.
use super::*;
#[cfg(target_os = "macos")]
use tauri::{Emitter, Manager};

impl Session {
    pub(super) fn arm_launch(&mut self, id: u64, name: String) -> Answer<()> {
        let view = View {
            window: 0,
            revision: self.execution.revision,
            target: hash_str(&name),
        };
        let ticket = self
            .controller
            .arm_action(id, Mode::Act, view, 1, launcher::Launch(name))
            .ok_or("Controller busy. Reconcile before launching.")?;
        self.reviews.pending_action =
            Some((id, ticket, view, Instant::now() + Duration::from_secs(30)));
        Ok(())
    }
}

struct Launcher<'a> {
    session: &'a Runtime,
    id: u64,
}
impl InputActuator for Launcher<'_> {
    type Op = launcher::Launch;
    type Receipt = Answer<launcher::Receipt>;
    fn execute(&mut self, permit: ActionPermit<launcher::Launch>) -> Self::Receipt {
        launcher::execute(permit, || lock_session(self.session).current(self.id))
    }
}

pub(super) async fn execute_launch(
    app: &AppHandle,
    state: &Runtime,
    id: u64,
    reviewed_task: Option<String>,
) -> Answer<document::Applied> {
    overlay::hide(app);
    let rt = Arc::clone(state);
    let handle = app.clone();
    let task = {
        let mut s = lock_session(state);
        if !s.current(id) {
            return Err("Launch expired.");
        }
        if reviewed_task.is_none() {
            s.execution.agent.as_ref().map(|w| w.task.clone())
        } else {
            s.execution.agent = None;
            None
        }
    };
    tokio::spawn(async move {
        #[cfg(target_os = "macos")]
        if !smoke_requested() {
            if let Some(composer) = handle.get_webview_window("main") {
                if composer.is_focused().unwrap_or(false) {
                    let _ = crate::symbol::yield_composer(&composer);
                    let _ = handle.emit_to("main", "symbol:yielded", id);
                    tokio::time::sleep(Duration::from_millis(80)).await;
                }
            }
        }
        let dispatch = rt.clone();
        let receipt = tokio::task::spawn_blocking(move || {
            dispatch_launch(&dispatch, id, reviewed_task.as_deref())
        })
        .await
        .map_err(|_| "Launch interrupted. Check its outcome before retrying.")?;
        let Some(task) = task else {
            return receipt.map(|app| {
                document::Applied::Done(format!("{} · window verified", goal::display_name(&app)))
            });
        };
        let cfg = {
            let s = lock_session(&rt);
            if !s.current(id) || s.controller.state() != ControllerState::Idle {
                return receipt.map(|app| {
                    document::Applied::Done(format!(
                        "{} · window verified",
                        goal::display_name(&app)
                    ))
                });
            }
            s.settings.clone()
        };
        let mut bridge = pi::Bridge::for_task(&rt, &handle, id)?;
        let mut observation = pi::tools::Receipt::new(&rt, id, &receipt);
        let result = pi::tools::drive(
            &task,
            serde_json::json!({"operation":"open_app","application":receipt.as_ref().ok()}),
            &mut observation,
            &mut bridge,
            &*cfg,
        )
        .await;
        let mut s = lock_session(&rt);
        if !s.current(id) {
            return Err("Task stopped.");
        }
        s.execution.pi = None;
        result.map(document::Applied::Agent)
    })
    .await
    .map_err(|_| "Launch interrupted. Inspect the application.")?
}

fn dispatch_launch(rt: &Runtime, id: u64, reviewed_task: Option<&str>) -> Answer<String> {
    let before = Desktop.windows();
    let (permit, view) = {
        let mut s = lock_session(rt);
        if s.reviews
            .consent
            .as_ref()
            .is_some_and(|p| p.launch_alternative)
        {
            document::accept_launch_only(&mut s, id, reviewed_task)?;
        } else {
            s.check_launch_review(id, reviewed_task)?;
        }
        let (issued, ticket, view, expires) =
            s.reviews.pending_action.take().ok_or("Proposal expired.")?;
        if issued != id || Instant::now() >= expires {
            s.controller.cancel_through(id);
            return Err("Proposal expired. Ask again.");
        }
        let current = View {
            revision: s.execution.revision,
            ..view
        };
        let permit = s
            .controller
            .authorize(ticket, current)
            .map_err(|d| d.as_str())?;
        s.execution.issuing = true;
        (permit, view)
    };
    let _guard = IssuingGuard { rt: rt.clone() };
    let name = permit.operation().0.clone();
    let requested = Launcher { session: rt, id }.execute(permit);
    let (evidence, observed_target, fallback_pid) = match &requested {
        Ok(receipt) => {
            let (ev, target) = receipt.observe(&before, || lock_session(rt).current(id));
            let pid = target
                .as_ref()
                .map(|w| w.pid)
                .or_else(|| receipt.matched_pid());
            (ev, target, pid)
        }
        // Rejection before the platform launcher attempted any action.
        Err(_) => (Some(0), None, None),
    };
    let mut s = lock_session(rt);
    s.execution.revision += 1;
    let after = View {
        revision: s.execution.revision,
        ..view
    };
    let outcome = s.controller.observe(id, after, evidence);
    let has_continuation = s.execution.launch_task.is_some();
    let attach_target = if outcome == Decision::Verified
        && !has_continuation
        && name != launcher::REPORTS_REQUEST
        && !smoke_requested()
    {
        observed_target
            .as_ref()
            .map(|w| (w.pid, Some(w.id)))
            .or_else(|| fallback_pid.map(|pid| (pid, None)))
    } else {
        None
    };
    s.settle_launch_task(id, outcome, observed_target);
    let attach_rev = s.execution.revision + 1;
    if !s.current(id) {
        return Err("Launch interrupted. Check whether the application opened.");
    }
    let result = match requested {
        Err(reason) => Err(reason),
        Ok(_) if outcome == Decision::Verified => Ok(name),
        Ok(_) => Err("Launch outcome unknown. Check the app before continuing."),
    };
    s.record_tool_result(
        id,
        &result
            .as_ref()
            .map(|name| format!("Window verified · {name}"))
            .map_err(|e| *e),
    );
    drop(s);
    // For a direct launch/focus (without an explicit launch-continuation review),
    // attach or switch to the newly verified foreground window so follow-up
    // commands observe and act on it immediately.
    if result.is_ok() {
        if let Some((pid, win_id)) = attach_target {
            native::focus_pid(pid);
            if let Some(obs) =
                observe_attached_window(pid, win_id, attach_rev, Duration::from_millis(1800))
            {
                let mut s = lock_session(rt);
                if s.current(id) {
                    attach_window_observation(&mut s, obs);
                }
            }
        }
    }
    result
}

/// Poll up to `timeout` for a non-private, semantically populated observation
/// of the window belonging to `pid` (preferring `preferred_id` when present).
/// Returns `None` immediately if the surface triggers a privacy/disclosure veto.
pub(super) fn observe_attached_window(
    pid: u32,
    preferred_id: Option<u64>,
    rev: u64,
    timeout: Duration,
) -> Option<WindowObservation> {
    let deadline = Instant::now() + timeout;
    let mut fallback: Option<WindowObservation> = None;
    let is_main_frame = |w: &WindowInfo| w.bounds.width >= 360.0 && w.bounds.height >= 240.0;
    while Instant::now() < deadline {
        let windows = native::list_windows();
        let target = preferred_id
            .and_then(|wid| {
                windows
                    .iter()
                    .find(|w| w.id == wid && w.pid == pid && w.bounds.is_valid())
            })
            .or_else(|| {
                windows
                    .iter()
                    .find(|w| w.pid == pid && w.is_focused && is_main_frame(w))
            })
            .or_else(|| {
                windows
                    .iter()
                    .find(|w| w.pid == pid && w.is_focused && w.bounds.is_valid())
            })
            .or_else(|| windows.iter().find(|w| w.pid == pid && is_main_frame(w)))
            .or_else(|| windows.iter().find(|w| w.pid == pid && w.bounds.is_valid()));
        if let Some(win) = target {
            match Desktop.snapshot(Scope::from(win), rev) {
                Ok(obs) => {
                    if obs.check_disclosure().is_err() {
                        return None;
                    }
                    let has_title = !obs.window.title.trim().is_empty();
                    if has_title && obs.semantic_available && !obs.elements.is_empty() {
                        return Some(obs);
                    }
                    if has_title || fallback.is_none() {
                        fallback = Some(obs);
                    }
                }
                Err(_) => {
                    // Dynamic pages or animating windows can update their title while
                    // AX warms up; keep retrying and retain a verified fallback.
                    if let Ok(obs) = native::observe_window(win.id, rev) {
                        if obs.check_disclosure().is_err() {
                            return None;
                        }
                        if !obs.window.title.trim().is_empty() || fallback.is_none() {
                            fallback = Some(obs);
                        }
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    fallback.filter(|obs| !obs.window.title.trim().is_empty())
}

/// Attach or switch the session's active window scope to `obs`, clearing prior
/// window history and undo state when moving to a different window.
pub(super) fn attach_window_observation(s: &mut Session, obs: WindowObservation) {
    if obs.check_disclosure().is_err() {
        return;
    }
    let next_scope = Scope::from(&obs.window);
    if s.target.selected_window != Some(next_scope) {
        s.history.clear();
        s.reviews.undo = None;
        s.target = Default::default();
    }
    s.execution.revision = s.execution.revision.max(obs.revision);
    s.target.selected_window = Some(next_scope);
    s.target.last_window_bounds = Some(obs.window.bounds);
    s.target.last_observation = Some(obs);
    s.target.resource_window = true;
    s.target.session_owned_window = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_obs(id: u64, pid: u32, app: &str, title: &str) -> WindowObservation {
        WindowObservation {
            window: WindowInfo {
                id,
                pid,
                app_name: app.into(),
                title: title.into(),
                bounds: Rect {
                    x: 40.,
                    y: 40.,
                    width: 900.,
                    height: 600.,
                },
                is_focused: true,
            },
            revision: 3,
            captured_at_ms: 100,
            elements: vec![],
            cursor: None,
            semantic_available: true,
        }
    }

    #[test]
    fn switching_apps_replaces_selected_window_and_refuses_private_surfaces() {
        let mut s = Session::new();
        let first = sample_obs(10, 100, "Google Chrome", "Docs - Google Chrome");
        attach_window_observation(&mut s, first.clone());
        assert_eq!(s.scope(), Some(Scope::from(&first.window)));
        assert!(s.target.resource_window);
        assert!(s.target.session_owned_window);
        s.history.push(Turn {
            role: "user".into(),
            content: "click first link".into(),
        });

        // Switching to a different app replaces scope and clears stale window history.
        let second = sample_obs(20, 200, "Notes", "Meeting Notes");
        attach_window_observation(&mut s, second.clone());
        assert_eq!(s.scope(), Some(Scope::from(&second.window)));
        assert!(s.history.is_empty());
        assert_eq!(
            s.target
                .last_observation
                .as_ref()
                .map(|o| o.window.app_name.as_str()),
            Some("Notes")
        );

        // Private window title is never attached and leaves the existing scope intact.
        let private = sample_obs(30, 300, "1Password", "Password Vault");
        attach_window_observation(&mut s, private);
        assert_eq!(s.scope(), Some(Scope::from(&second.window)));
    }
}
