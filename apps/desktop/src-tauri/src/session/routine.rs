//! Automatic dispatch is a native decision about a *completed* task proposal.
//! The renderer echoes only the current turn. The actuator still consumes
//! a one-use permit after fresh identity, focus and interruption checks.
use super::*;
use agent::WindowTool;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Automatic {
    FileReview,
    Blank,
    Launch,
    Search,
    Workspace,
    Handoff,
    Window,
    Consent,
}

impl Session {
    pub(super) fn automatic(&self, id: u64, plan: &Plan, read_only: bool) -> Option<Automatic> {
        if read_only
            || !self.current(id)
            || self.target.capture.is_some()
            || self.execution.issuing
            || self.voice.live.is_some()
            || self.voice.handsfree.is_some()
            || self.execution.assist.is_some()
            || self.controller_status().1.is_some()
        {
            return None;
        }
        if matches!(
            plan,
            Plan::WindowAction {
                tool: WindowTool::Undo
            }
        ) && self
            .reviews
            .files
            .as_ref()
            .is_some_and(|r| r.turn == id && r.until>Instant::now() && matches!(r.intent, organize::Intent::Undo(key) if self.reviews.file_undo==Some(key)))
        {
            return Some(Automatic::FileReview);
        }
        match plan {
            Plan::CreateDocument { .. }
                if self
                    .reviews
                    .blank
                    .as_ref()
                    .is_some_and(|job| job.turn == id && Instant::now() < job.until) =>
            {
                Some(Automatic::Blank)
            }
            Plan::OpenApp { .. }
                if self
                    .reviews
                    .pending_action
                    .as_ref()
                    .is_some_and(|(turn, _, _, expires)| {
                        *turn == id && Instant::now() < *expires
                    }) =>
            {
                Some(Automatic::Launch)
            }
            Plan::OpenForTask { app } if self.launch_matches(id, app) => Some(Automatic::Handoff),
            Plan::WindowAction {
                tool: WindowTool::RequestSearchScope { host, query },
            } if self
                .reviews
                .search
                .as_ref()
                .is_some_and(|pending| pending.matches(self, id, host, query))
                && self.execution.goal.initial() =>
            {
                Some(Automatic::Search)
            }
            Plan::WindowAction {
                tool: tool @ (WindowTool::ReadFolder { .. } | WindowTool::ExportExcel { .. }),
            } if self
                .reviews
                .workspace
                .as_ref()
                .is_some_and(|pending| pending.matches(self, id, tool))
                && self.execution.goal.room() =>
            {
                Some(Automatic::Workspace)
            }
            Plan::WindowAction { tool }
                if tool.width_app().is_none()
                    && self.reviews.pending_tool.as_ref().is_some_and(|pending| {
                        &pending.tool == tool && pending.expires > Instant::now()
                    }) =>
            {
                let bound = match tool {
                    WindowTool::RequestSearchScope { .. }
                    | WindowTool::ReadFolder { .. }
                    | WindowTool::ExportExcel { .. } => false,
                    WindowTool::Wider { .. }
                    | WindowTool::Narrower { .. }
                    | WindowTool::Undo
                    | WindowTool::UndoResize => {
                        self.scope().is_some() || self.target.suggestion.is_some()
                    }
                    WindowTool::Press { .. }
                    | WindowTool::FocusField { .. }
                    | WindowTool::PressKey { .. }
                    | WindowTool::TypeText { .. }
                    | WindowTool::ClickPoint { .. }
                    | WindowTool::RightClickPoint { .. }
                    | WindowTool::DragPoint { .. }
                    | WindowTool::EditText { .. }
                    | WindowTool::ScrollDown { .. }
                    | WindowTool::ScrollUp { .. }
                    | WindowTool::Batch { .. } => self.scope().is_some(),
                    WindowTool::SelectRow { .. } => {
                        self.scope().is_some() && self.target.guided.is_some()
                    }
                    WindowTool::Toggle { .. } | WindowTool::SelectTab { .. } => {
                        self.scope().is_some() && self.reviews.control_review.is_some()
                    }
                };
                bound.then_some(Automatic::Window)
            }
            // File pickers resolve missing locations. A launch-only fallback
            // changes the goal. Guidance and observations never become actions.
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_undo_is_one_fresh_review_and_never_an_unbound_window_mutation() {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        let plan = Plan::WindowAction {
            tool: WindowTool::Undo,
        };
        s.reviews.file_undo = Some(9);
        assert_eq!(s.automatic(id, &plan, false), None);
        s.reviews.files = Some(organize::Request {
            turn: id,
            until: Instant::now() + Duration::from_secs(10),
            intent: organize::Intent::Undo(9),
        });
        assert_eq!(s.automatic(id, &plan, false), Some(Automatic::FileReview));
        assert_eq!(s.automatic(id, &plan, true), None);
        s.reviews.file_undo = Some(10);
        assert_eq!(s.automatic(id, &plan, false), None);
        s.stop_all();
        assert!(s.reviews.files.is_none());
    }
    #[test]
    fn ordinary_launch_is_automatic_but_partial_fulfilment_is_not() {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        let app = "Pages".to_owned();
        s.arm_launch(id, app.clone()).unwrap();
        let launch = Plan::OpenApp { app: app.clone() };
        assert_eq!(s.automatic(id, &launch, false), Some(Automatic::Launch));
        assert_eq!(s.automatic(id, &launch, true), None);
        assert_eq!(
            s.automatic(id, &Plan::OpenForTask { app: app.clone() }, false),
            None
        );
        s.stop_all();
        assert_eq!(s.automatic(id, &launch, false), None);
        let turn = s.begin_turn().unwrap();
        document::arm_offer(&mut s, turn, app.clone()).unwrap();
        assert_eq!(
            s.automatic(turn, &Plan::CreateDocument { app, body: None }, false),
            None
        );
    }

    #[test]
    fn only_current_bound_tools_run_without_a_prompt() {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        s.target.selected_window = Some(Scope::from(&assist::tests::target()));
        for tool in [
            WindowTool::Wider { app: None },
            WindowTool::Narrower { app: None },
            WindowTool::Undo,
            WindowTool::UndoResize,
            WindowTool::Toggle {
                element_id: "unapproved".into(),
            },
            WindowTool::SelectRow {
                element_id: "stale".into(),
            },
        ] {
            let plan = Plan::WindowAction { tool: tool.clone() };
            s.reviews.pending_tool = Some(assist::PendingTool {
                activation: None,
                tool: tool.clone(),
                expires: Instant::now() + Duration::from_secs(1),
            });
            assert_eq!(
                s.automatic(id, &plan, false),
                tool.element_id().is_none().then_some(Automatic::Window)
            );
            assert_eq!(s.automatic(id, &plan, true), None);
            assert_eq!(s.automatic(id + 1, &plan, false), None);
            s.reviews.pending_tool.as_mut().unwrap().expires = Instant::now();
            assert_eq!(s.automatic(id, &plan, false), None);
        }
    }

    #[test]
    fn no_provider_grant_for_critical_actions_or_draft_text() {
        for raw in [
            r#"{"kind":"send_mail","confirmed":true}"#,
            r#"{"kind":"delete_folder","path":"example"}"#,
            r#"{"kind":"window_action","tool":{"operation":"send"}}"#,
            r#"{"kind":"open_app","app":"Pages","automatic":"launch"}"#,
            r#"{"kind":"edit_document_copy","from":"A","to":"B","overwrite":true}"#,
        ] {
            assert!(serde_json::from_str::<Plan>(raw).is_err());
        }
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        let answer = Plan::Answer {
            text: "Send the draft. Delete the folder.".into(),
        };
        assert_eq!(s.automatic(id, &answer, false), None);
        let draft = Plan::DraftMessage {
            text: "Send this message".into(),
        };
        assert_eq!(s.automatic(id, &draft, false), None);
        assert!(s.reviews.pending_action.is_none() && s.reviews.pending_tool.is_none());
    }
}
