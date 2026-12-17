use super::*;

impl Session {
    pub(super) fn enter_private(&mut self) {
        self.stop_all();
        self.private = true;
        self.target.attached_draft = None;
        self.target.selected_window = None;
        self.target.last_observation = None;
        self.target.last_window_bounds = None;
        self.reviews.undo = None;
        self.history.clear();
        self.history_turn = None;
    }
}

#[tauri::command]
pub fn private_handoff(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    expected: u64,
    resume: bool,
) -> Answer<SessionStatus> {
    check_main(&window)?;
    let status = {
        let mut s = lock_session(&state);
        if resume {
            if !s.private || s.execution.active_id != expected || s.execution.issuing {
                return Err("Private mode changed. Review the current task.");
            }
            s.stop_all();
            s.private = false;
        } else {
            s.enter_private();
        }
        s.status()
    };
    overlay::hide(&app);
    Ok(status)
}

#[cfg(test)]
#[test]
fn handoff_revokes_cached_scope_and_blocks_late_work_even_after_stop() {
    let mut s = Session::new();
    let id = s.begin_turn().unwrap();
    s.target.selected_window = Some(Scope { id: 1, pid: 2 });
    s.push_history("draft", "old".into());
    s.enter_private();
    assert!(s.history.is_empty() && s.scope().is_none() && !s.current(id));
    s.stop_all();
    assert!(s.begin_turn().is_err());
    assert!(s.private);
}
