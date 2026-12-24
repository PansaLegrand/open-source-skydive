//! Carry the exact operation from the preview through a single permit and
//! independent readback. The session lock is never held during actuation.
use super::*;

/// A window selected for observation and a one-off invocation are different
/// grants. Dropping the selection must never turn one into the other.
#[derive(Clone)]
pub(super) struct Target {
    pub(super) window: WindowInfo,
    selected: bool,
}

pub(super) fn selected_window(s: &Session, window: &WindowInfo) -> bool {
    s.scope() == Some(Scope::from(window))
        && s.target
            .last_observation
            .as_ref()
            .is_some_and(|o| same_target(&o.window, window))
}

impl Target {
    pub(super) fn bind(
        s: &Session,
        window: WindowInfo,
        candidate: Option<&focus::Candidate>,
    ) -> Answer<Self> {
        let selected = s.scope().is_some();
        if !selected && !candidate.is_some_and(|c| c.window() == &window) {
            return Err(CHANGED);
        }
        let target = Self { window, selected };
        target.current(s).then_some(target).ok_or(CHANGED)
    }

    fn current(&self, s: &Session) -> bool {
        if self.selected {
            selected_window(s, &self.window)
        } else {
            s.scope().is_none() && s.target.last_observation.is_none()
        }
    }
}

pub(super) struct Step {
    pub(super) target: Target,
    pub(super) intent: WindowTool,
    pub(super) action: SemanticAction,
    pub(super) caption: String,
    pub(super) undo_after: Option<Inverse>,
    pub(super) follow_up: Option<window_task::Task>,
}

pub(super) struct Readback {
    result: Answer<Option<u64>>,
    position: Option<native::Scroll>,
}

impl Readback {
    /// Preserve the driver's independent outcome unchanged. The additional
    /// local observation is solely for deciding whether to allow a repeat.
    pub(super) fn collect(
        result: Answer<Option<u64>>,
        scroll: Option<&native::Scroll>,
        active: &dyn Fn() -> bool,
        read: impl FnOnce(&str, bool) -> Answer<native::Scroll>,
    ) -> Self {
        let position = scroll
            .filter(|_| result == Ok(Some(1)) && active())
            .and_then(|op| read(&op.element.id, op.down).ok());
        Self { result, position }
    }
}

impl Step {
    pub(super) fn dispatch(
        self,
        rt: &Runtime,
        token: u64,
        guard: &Guard,
        g: u64,
        safe: impl Fn() -> bool,
        actuate: impl FnOnce(
            ActionPermit<SemanticAction>,
            &dyn Fn() -> bool,
            Option<&native::Scroll>,
        ) -> Readback,
    ) -> Answer<String> {
        let Self {
            target,
            intent,
            action,
            caption,
            undo_after,
            follow_up,
        } = self;
        if let Some(run) = &follow_up {
            run.check_dispatch(&intent, &action.window, &action.op)?;
        }
        let scroll = match &action.op {
            SemanticOp::Scroll(op)
                if follow_up
                    .as_ref()
                    .is_some_and(window_task::Task::more_steps) =>
            {
                Some((action.window.clone(), op.clone()))
            }
            _ => None,
        };
        let scope = Scope::from(&action.window);
        let refresh_after = matches!(
            action.op,
            SemanticOp::Edit(_)
                | SemanticOp::Press(_)
                | SemanticOp::FocusField(_)
                | SemanticOp::PressKey(_)
                | SemanticOp::TypeText(_)
                | SemanticOp::ClickPoint(_)
                | SemanticOp::RightClickPoint(_)
                | SemanticOp::DragPoint(_)
        )
        .then(|| action.window.clone());
        let (id, view, permit) = {
            let mut s = lock_session(rt);
            let allow_background = cfg!(target_os = "macos") && s.background_mode;
            if (!allow_background && !action.window.is_focused)
                || !same_target(&target.window, &action.window)
                || !target.current(&s)
            {
                return Err(CHANGED);
            }
            if !s.current(token) || s.execution.issuing || !safe() || !guard.gate.resume(g) {
                return Err(STOPPED);
            }
            let id = s.alloc_id();
            s.execution.revision += 1;
            let view = View {
                window: scope.id,
                revision: s.execution.revision,
                target: hash_str(&caption),
            };

            let ticket = s
                .controller
                .arm_action(id, Mode::Act, view, 1, action)
                .ok_or("Reconcile the previous action before continuing.")?;
            let permit = s
                .controller
                .authorize(ticket, view)
                .map_err(|d| d.as_str())?;
            s.execution.issuing = true;
            (id, view, permit)
        };
        let _issue = IssuingGuard { rt: rt.clone() };
        trace("permitted", token);
        let prior_same_pid_ids: Vec<u64> = if let Some(ref w) = refresh_after {
            Desktop
                .windows()
                .into_iter()
                .filter(|win| win.pid == w.pid)
                .map(|win| win.id)
                .collect()
        } else {
            Vec::new()
        };
        let active = || guard.gate.can_dispatch(g) && safe();
        let Readback {
            result: readback,
            position,
        } = actuate(permit, &active, scroll.as_ref().map(|(_, op)| op));
        let refreshed_window =
            if let Some(w) = refresh_after.filter(|_| matches!(readback, Ok(Some(1))) && safe()) {
                window_task::resolve_post_action_window_mode(
                    &w,
                    &prior_same_pid_ids,
                    &Desktop.windows(),
                    !w.is_focused,
                )
            } else {
                None
            };
        let mut s = lock_session(rt);
        s.execution.revision += 1;
        let after = View {
            revision: s.execution.revision,
            ..view
        };
        let decision = s.controller.observe(id, after, readback.unwrap_or(Some(0)));
        trace(decision.as_str(), token);
        // Err means the driver did not attempt an effect. Any attempted
        // write supersedes the prior inverse, even if this receipt is lost.
        readback?;
        s.reviews.file_undo = None;
        s.reviews.undo = None;
        match decision {
            Decision::Verified => {
                // A valid late receipt settles the old controller ticket,
                // but cannot revive the task, publish success or install Undo.
                if !s.current(token) || !target.current(&s) || !active() {
                    return Err("Interrupted after dispatch. Inspect the original window before continuing.");
                }
                if let Some(fresh) = refreshed_window
                    .as_ref()
                    .filter(|w| !native::privacy::sensitive(&w.title))
                {
                    if target.selected
                        && fresh.pid == target.window.pid
                        && fresh.app_name == target.window.app_name
                    {
                        s.target.selected_window = Some(Scope::from(fresh));
                    }
                    s.target.last_window_bounds = Some(fresh.bounds);
                    if let Some(obs) = s.target.last_observation.as_mut().filter(|o| {
                        o.window.pid == fresh.pid && o.window.app_name == fresh.app_name
                    }) {
                        obs.window = fresh.clone();
                        obs.elements.clear();
                    }
                }
                s.reviews.undo = undo_after;
                let receipt = match intent {
                    WindowTool::ScrollDown { .. } => "Verified downward movement.".to_owned(),
                    WindowTool::ScrollUp { .. } => "Verified upward movement.".to_owned(),
                    _ => format!("Verified {caption}."),
                };
                // A terminal scroll cannot prove that any larger goal was
                // reached. The host does not infer another step from the text.
                if matches!(
                    intent,
                    WindowTool::ScrollDown { .. } | WindowTool::ScrollUp { .. }
                ) && follow_up.as_ref().is_some_and(|run| !run.more_steps())
                {
                    return Ok(format!(
                        "{receipt} Scroll limit reached. Check the new view."
                    ));
                }
                if let Some(mut task) = follow_up.filter(|task| task.more_steps() && safe()) {
                    if matches!(
                        intent,
                        WindowTool::Press { .. }
                            | WindowTool::FocusField { .. }
                            | WindowTool::PressKey { .. }
                            | WindowTool::TypeText { .. }
                            | WindowTool::ClickPoint { .. }
                            | WindowTool::RightClickPoint { .. }
                            | WindowTool::DragPoint { .. }
                    ) {
                        if let Some(fresh) = refreshed_window {
                            task.update_window(fresh);
                        }
                    }
                    task.remember_scroll(scroll, position);
                    s.advance_verified(token, task, intent, decision, &receipt);
                }
                Ok(receipt)
            }
            Decision::Mismatch => Err("Readback did not match. Check the target."),
            _ => Err("Could not verify. Inspect the window and reconcile."),
        }
    }
}
