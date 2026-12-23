//! Hand the original request back to the *same* worker only when both the
//! controller and the model agree that the current resource is finished.
use super::*;
use serde_json::{json, Value};

const MAX_SCOPES: usize = 12;
#[derive(Default)]
pub(in crate::session) struct Goal {
    completed: Vec<Value>,
    pending: Option<Return>,
}
struct Return {
    turn: u64,
    settings: std::sync::Weak<Settings>,
    until: Instant,
    paused: Paused,
}
impl Goal {
    #[cfg(all(test, debug_assertions))]
    pub(in crate::session) fn for_test(completed: Vec<Value>) -> Self {
        Self {
            completed,
            pending: None,
        }
    }

    pub(in crate::session) fn history(&self) -> Vec<Value> {
        self.completed.clone()
    }
    pub(in crate::session) fn initial(&self) -> bool {
        self.completed.is_empty() && self.pending.is_none()
    }
    pub(in crate::session) fn room(&self) -> bool {
        self.completed.len() + 1 < MAX_SCOPES && self.pending.is_none()
    }
    #[cfg(test)]
    pub(in crate::session) fn narrow(&self, menu: agent::Menu) -> agent::Menu {
        self.narrow_with_window(menu, false)
    }
    pub(in crate::session) fn narrow_with_window(
        &self,
        menu: agent::Menu,
        has_resource_window: bool,
    ) -> agent::Menu {
        if self.completed.is_empty() {
            return menu;
        }
        // An agent returning from a resource has no unrelated foreground grant.
        // If this turn just opened and verified a resource window (e.g. a search
        // results window), allow in-window actions on that window alongside
        // replies, local drafts, and explicit new reviews.
        menu.restrict_to(|name| {
            matches!(
                name,
                "answer"
                    | "draft_message"
                    | "create_document"
                    | "open_for_task"
                    | "write_document"
                    | "edit_document_copy"
                    | "read_folder"
                    | "export_excel"
                    | "move_files"
            ) || (has_resource_window
                && matches!(name, "window_action" | "window_step" | "guide_element"))
        })
    }
    pub(in crate::session) fn accepts(&self, plan: &Plan) -> bool {
        !self.completed.iter().any(|item| {
            let scope = &item["scope"];
            match plan {
                Plan::CreateDocument { app, .. } => scope["editor"] == *app,
                Plan::OpenForTask { app } | Plan::OpenApp { app } => {
                    scope["application"] == *app || scope["editor"] == *app
                }
                Plan::WindowAction {
                    tool: agent::WindowTool::RequestSearchScope { host, query },
                } => {
                    scope["host"].as_str().is_some_and(|site| {
                        site.trim_start_matches("www.")
                            .eq_ignore_ascii_case(host.trim_start_matches("www."))
                    }) && scope["approved_query"]
                        .as_str()
                        .is_some_and(|value| value.to_lowercase() == query.to_lowercase())
                }
                Plan::WindowAction {
                    tool: agent::WindowTool::ReadFolder { path, file },
                } => {
                    scope["workspace_op"] == "read_folder"
                        && scope["folder"].as_str() == Some(path.as_str())
                        && scope["file"].as_str() == file.as_deref()
                }
                Plan::WindowAction {
                    tool:
                        agent::WindowTool::ExportExcel {
                            folder, filename, ..
                        },
                } => {
                    scope["workspace_op"] == "export_excel"
                        && scope["filename"].as_str() == Some(filename.as_str())
                        && scope["folder"]
                            .as_str()
                            .is_some_and(|f| f == folder || f.ends_with(folder))
                }
                _ => false,
            }
        })
    }
}
pub(in crate::session) fn prompt(task: &str, completed: &[Value]) -> String {
    json!({"user_request":task,"verified_tool_results":completed,
        "instruction":"Assess the original goal against verified results and the currently attached window observation (if any). Respond in the user's language only when the ENTIRE user request is verified complete (or blocked by credentials, private data, or a consequential boundary). If in-window steps remain after `open_app` or an earlier step (for example, creating a new document/note/file in an attached app via `press` on an observed New / New Note control or `press_key` `cmd+n`/`ctrl+n` followed by `focus_field` and `type_text`, navigating an attached browser window to a requested website/URL via `press_key` `cmd+t`/`ctrl+t` or `cmd+l`/`ctrl+l` followed by `type_text` with `submit: true`, focusing an input/search field with `focus_field` before `type_text` when needed, or clicking an observed control), propose the next `window_action` step now rather than stopping after launch alone. A completed result is not permission to repeat it. Do not infer missing permissions or inspect private content."}).to_string()
}

impl Goal {
    pub(super) fn resume(
        &mut self,
        id: u64,
        task: &str,
        settings: &Arc<Settings>,
    ) -> Answer<Paused> {
        let next = self.pending.take().ok_or(STALE)?;
        if next.turn != id
            || next.paused.task != task
            || Instant::now() >= next.until
            || !next.settings.ptr_eq(&Arc::downgrade(settings))
        {
            return Err(STALE);
        }
        Ok(next.paused)
    }
}
impl Session {
    pub(in crate::session) fn take_goal(&mut self, id: u64, task: &str) -> Answer<(Goal, Paused)> {
        if !self.current(id)
            || self.execution.issuing
            || self.execution.in_flight.is_some()
            || self.voice.live.is_some()
            || self.voice.handsfree.is_some()
            || self.target.capture.is_some()
            || self.controller.state() != ControllerState::Idle
        {
            return Err(STALE);
        }
        let mut goal = std::mem::take(&mut self.execution.goal);
        let paused = goal.resume(id, task, &self.settings)?;
        Ok((goal, paused))
    }
}
impl Bridge<'_> {
    pub(super) fn prior(&self) -> Vec<Value> {
        lock_session(self.rt).execution.goal.history()
    }
    pub(super) fn can_return(&self) -> bool {
        self.nested && lock_session(self.rt).execution.goal.room()
    }
    pub(super) async fn suspend(
        &mut self,
        task: &str,
        scope: Value,
        evidence: Value,
        id: String,
    ) -> Answer<()> {
        if !self.can_return() {
            return Err(STALE);
        }
        let next = self
            .exchange(None, Some(Reply::ReturnTask { id: id.clone() }))
            .await?;
        if !matches!(next,Call::AwaitGoal{id:received} if received==id) {
            return Err(STALE);
        }
        let mut s = lock_session(self.rt);
        if !s.current(self.turn)
            || !s.execution.goal.room()
            || s.controller.state() != ControllerState::Idle
        {
            return Err(STALE);
        }
        let paused = Paused {
            task: task.into(),
            note: None,
            ticket: self.ticket,
            seq: self.seq,
            reply: self.reply.take().ok_or(LOST)?,
        };
        s.execution
            .goal
            .completed
            .push(json!({"scope":scope,"verified":evidence}));
        s.execution.goal.pending = Some(Return {
            paused,
            turn: self.turn,
            settings: Arc::downgrade(&s.settings),
            until: Instant::now() + Duration::from_secs(30),
        });
        self.parked = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn continuation_is_single_use_and_cannot_repeat_a_resource_or_inherit_authority() {
        for case in 0..5 {
            let mut s = Session::new();
            let turn = s.begin_turn().unwrap();
            let (mut paused, _rx) = test_pause();
            paused.task = "original".into();
            s.execution
                .goal
                .completed
                .push(json!({"scope":{"editor":"Example"}}));
            s.execution.goal.pending = Some(Return {
                turn,
                settings: Arc::downgrade(&s.settings),
                paused,
                until: Instant::now() + Duration::from_secs(30),
            });
            match case {
                1 => s.stop_all(),
                2 => s.settings = Arc::new(Settings::default()),
                3 => s.execution.goal.pending.as_mut().unwrap().until = Instant::now(),
                4 => assert!(s.take_goal(turn, "edited").is_err()),
                _ => {}
            }
            let result = s.take_goal(turn, "original");
            assert_eq!(result.is_ok(), case == 0);
            if let Ok((goal, _)) = result {
                assert!(!goal.accepts(&Plan::CreateDocument {
                    app: "Example".into(),
                    body: None
                }));
                let menu = goal.narrow(agent::Menu::reference(agent::Profile::Task));
                assert!(!menu.contains(&Plan::OpenApp {
                    app: "Elsewhere".into()
                }));
                assert!(!menu.contains(&Plan::WindowAction {
                    tool: agent::WindowTool::Press {
                        element_id: "ax:link".into(),
                    }
                }));
                assert!(menu.contains(&Plan::DraftMessage {
                    text: "next".into()
                }));
                let with_win =
                    goal.narrow_with_window(agent::Menu::reference(agent::Profile::Task), true);
                assert!(!with_win.contains(&Plan::OpenApp {
                    app: "Elsewhere".into()
                }));
                assert!(with_win.contains(&Plan::WindowAction {
                    tool: agent::WindowTool::Press {
                        element_id: "ax:link".into(),
                    }
                }));
            }
            assert!(s.take_goal(turn, "original").is_err());
        }
    }
}
