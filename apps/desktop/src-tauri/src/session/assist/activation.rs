//! An approved change of window gets a separate one-use focus permit.
//! The requested control or resize always needs a separate permit.
use super::*;
use native::focus::Focus;

#[derive(Clone, Copy)]
pub(in crate::session) enum Priority {
    Device(native::focus::Priority),
    #[cfg(test)]
    Synthetic(bool),
}
impl Priority {
    pub(in crate::session) fn current(self) -> bool {
        match self {
            Self::Device(monitor) => monitor.uninterrupted(),
            #[cfg(test)]
            Self::Synthetic(current) => current,
        }
    }
}

pub(super) fn issue(
    rt: &Runtime,
    turn: u64,
    destination: &Focus,
    guard: &Guard,
    generation: u64,
    uninterrupted: impl Fn() -> bool + Sync,
    activate: impl FnOnce(ActionPermit<Focus>, &(dyn Fn() -> bool + Sync)) -> Answer<Option<u64>>,
) -> Answer<()> {
    let scope = Scope::from(destination.window());
    let (id, view, permit) = {
        let mut s = lock_session(rt);
        if !s.current(turn)
            || s.execution.issuing
            || !dispatch::selected_window(&s, destination.window())
            || !guard.valid(generation)
            || !uninterrupted()
            || !guard.gate.resume(generation)
        {
            return Err(STOPPED);
        }
        let id = s.alloc_id();
        s.execution.revision += 1;
        let view = View {
            window: scope.id,
            revision: s.execution.revision,
            target: hash_str(&format!("focus:{}:{}", scope.pid, scope.id)),
        };
        let ticket = s
            .controller
            .arm_action(id, Mode::Act, view, 1, destination.clone())
            .ok_or(CHANGED)?;
        let permit = s
            .controller
            .authorize(ticket, view)
            .map_err(|d| d.as_str())?;
        s.execution.issuing = true;
        (id, view, permit)
    };
    let _issue = IssuingGuard { rt: rt.clone() };
    let active =
        || guard.valid(generation) && guard.gate.can_dispatch(generation) && uninterrupted();
    let result = activate(permit, &active);
    // A late receipt belongs to the original controller view, even on Stop.
    let mut s = lock_session(rt);
    s.execution.revision += 1;
    let after = View {
        revision: s.execution.revision,
        ..view
    };
    let decision = s.controller.observe(id, after, result.unwrap_or(Some(0)));
    result?;
    if decision != Decision::Verified {
        return Err(
            "Could not verify focus. Inspect the window before continuing. No window action sent.",
        );
    }
    if !s.current(turn) || !dispatch::selected_window(&s, destination.window()) || !active() {
        return Err(STOPPED);
    }
    Ok(())
}

impl Host {
    pub(super) fn activate_reviewed(
        &self,
        dest: &Focus,
        priority: Priority,
        g: u64,
    ) -> Answer<WindowInfo> {
        let active = || priority.current();
        let windows = native::list_windows();
        dest.recheck(&windows)?;
        if !same_target(dest.window(), &self.target.window)
            || self.target.window.bounds != dest.window().bounds
            || !self.guard.valid(g)
            || !active()
        {
            return Err(CHANGED);
        }
        if let Some(front) = windows.iter().find(|w| w.is_focused) {
            return if same_target(front, dest.window()) {
                Ok(front.clone())
            } else {
                Err(CHANGED)
            };
        }
        let caption = format!("Bring {} forward", dest.window().app_name);
        tell(&self.app, self.token, "preview", &caption);
        let mark = OverlayMark {
            revision: self.token,
            window_id: self.target.window.id,
            element_id: None,
            label: "Move the pointer to stop".into(),
            instruction: caption,
            bounds: self.target.window.bounds,
            color: self.color.clone(),
            badge: None,
        };
        let owner = overlay::show_while(&self.app, self.target.window.bounds, vec![mark], || {
            self.guard.valid(g)
        })
        .map_err(|_| "Cannot preview window focus.")?;
        let deadline = Instant::now() + PREVIEW;
        while Instant::now() < deadline && self.guard.valid(g) && active() {
            std::thread::sleep(Duration::from_millis(12));
        }
        overlay::retire(&self.app, owner);
        if Instant::now() < deadline {
            return Err(STOPPED);
        }
        issue(
            &self.rt,
            self.token,
            dest,
            &self.guard,
            g,
            active,
            native::focus::activate,
        )?;
        let w = self.window()?;
        if !w.is_focused || w.bounds != dest.window().bounds || !active() || !self.guard.valid(g) {
            return Err(CHANGED);
        }
        Ok(w)
    }
}
