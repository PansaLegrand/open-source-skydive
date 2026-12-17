//! Carry the exact operation from the preview through a single permit and
//! independent readback. The session lock is never held during actuation.
use super::*;

pub(super) struct Step {
    pub(super) intent: WindowTool,
    pub(super) action: SemanticAction,
    pub(super) caption: String,
    pub(super) undo_after: Option<Inverse>,
    pub(super) follow_up: Option<window_task::Task>,
}

impl Step {
    pub(super) fn dispatch(
        self,
        rt: &Runtime,
        token: u64,
        guard: &Guard,
        g: u64,
        safe: impl Fn() -> bool,
        actuate: impl FnOnce(ActionPermit<SemanticAction>, &dyn Fn() -> bool) -> Answer<Option<u64>>,
    ) -> Answer<String> {
        let Self {
            intent,
            action,
            caption,
            undo_after,
            follow_up,
        } = self;
        let scope = Scope::from(&action.window);
        let editor = matches!(action.op, SemanticOp::Edit(_)).then(|| action.window.clone());
        let (id, view, permit) = {
            let mut s = lock_session(rt);
            if !action.window.is_focused || s.scope().is_some_and(|selected| selected != scope) {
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
        let readback = actuate(permit, &|| safe() && guard.gate.can_dispatch(g));
        let editor_window =
            if let Some(w) = editor.filter(|_| matches!(readback, Ok(Some(1))) && safe()) {
                Desktop
                    .resolve_window(Scope::from(&w))
                    .ok()
                    .filter(|v| v.is_focused && v.app_name == w.app_name && v.bounds == w.bounds)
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
        readback?;
        match decision {
            Decision::Verified => {
                if !s.current(token) {
                    return Err(STOPPED);
                }
                if let Some(fresh) = editor_window {
                    if let Some(obs) = s
                        .target
                        .last_observation
                        .as_mut()
                        .filter(|o| Scope::from(&o.window) == Scope::from(&fresh))
                    {
                        obs.window = fresh;
                        obs.elements.clear();
                    }
                }
                if matches!(
                    intent,
                    WindowTool::Press { .. }
                        | WindowTool::EditText { .. }
                        | WindowTool::ScrollDown { .. }
                        | WindowTool::ScrollUp { .. }
                        | WindowTool::Wider { app: None }
                        | WindowTool::Narrower { app: None }
                        | WindowTool::Undo
                        | WindowTool::UndoResize
                        | WindowTool::Toggle { .. }
                        | WindowTool::SelectTab { .. }
                ) {
                    s.reviews.file_undo = None;
                    s.reviews.undo = undo_after;
                }
                let receipt = format!("Verified {caption}.");
                if let Some(task) = follow_up.filter(|_| safe()) {
                    s.advance_verified(token, task, intent, decision, &receipt);
                }
                Ok(receipt)
            }
            Decision::Mismatch => Err("Readback did not match. Check the target."),
            _ => Err("Could not verify. Inspect the window and reconcile."),
        }
    }
}
