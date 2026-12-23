//! A completed typed or stable-speech proposal can request a wider scope.
//! The launcher echoes only the original turn and request. No capability,
//! target or replacement payload comes back from the renderer.
use super::*;
use agent::WindowTool;
const STALE: &str = "This review changed or expired. No additional action was taken.";

#[derive(Clone, Copy, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Window,
    Create,
    Edit,
    Frame,
    Excerpt,
}

#[derive(Serialize, Clone)]
pub struct Card {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explanation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocker: Option<native::editor::Blocker>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_scope: Option<agent::Profile>,
    pub kind: Kind,
    pub target: String,
    pub detail: String,
}
pub(super) struct Pending {
    pub(super) launch_alternative: bool,
    pub(super) request_date: Option<time::Date>,
    pub(super) destination: Option<native::focus::Focus>,
    pub local_scope: Option<agent::Profile>,
    pub plan: Plan,
    pub kind: Kind,
    window: Option<WindowInfo>,
    task: String,
    turn: u64,
    pub(super) until: Instant,
    planner: std::sync::Weak<Settings>,
    binding: Option<native::UiElement>,
}

impl Pending {
    pub(super) fn matches(&self, session: &Session, id: u64, plan: &Plan) -> bool {
        self.turn == id
            && self.until > Instant::now()
            && &self.plan == plan
            && self.planner.ptr_eq(&Arc::downgrade(&session.settings))
    }

    pub fn check(&self, window: Option<&WindowInfo>) -> Answer<()> {
        if self.until <= Instant::now() {
            return Err(STALE);
        }
        match (&self.window, window) {
            (None, None) => Ok(()),
            (Some(original), Some(now)) if original.bounds == now.bounds => {
                focus::check_identity(original, now)
            }
            _ => Err(STALE),
        }
    }
    pub async fn resolve(&self, obs: Option<&mut WindowObservation>) -> Answer<Plan> {
        if self.kind == Kind::Window {
            return Err(STALE);
        }
        self.check(obs.as_deref().map(|v| &v.window))?;
        if let Plan::EditDraft { mode, text } = &self.plan {
            let frame = obs.ok_or(STALE)?;
            let w = frame.window.clone();
            let element = tauri::async_runtime::spawn_blocking(move || native::buffer::element(&w))
                .await
                .map_err(|_| STALE)??;
            if self.binding.as_ref() != Some(&element) {
                return Err(STALE);
            }
            let element_id = element.id.clone();
            frame.elements.push(element);
            return Ok(Plan::WindowAction {
                tool: WindowTool::EditText {
                    element_id,
                    mode: *mode,
                    text: text.clone(),
                },
            });
        }
        Ok(self.plan.clone())
    }
}

pub(super) fn stage(
    s: &mut Session,
    id: u64,
    task: &str,
    plan: &Plan,
    kind: Kind,
    binding: Option<native::UiElement>,
) -> Answer<Card> {
    if !s.current(id)
        || s.execution.issuing
        || s.target.capture.is_some()
        || s.reviews.consent.is_some()
    {
        return Err(STALE);
    }
    let window = if kind == Kind::Create {
        None
    } else {
        Some(
            s.target
                .last_observation
                .as_ref()
                .filter(|v| s.scope() == Some(Scope::from(&v.window)))
                .ok_or(STALE)?
                .window
                .clone(),
        )
    };
    let target = window
        .as_ref()
        .map(|w| format!("{} · {}", w.app_name, w.title))
        .unwrap_or_default();
    let card=match (kind,plan){
        (Kind::Create,Plan::CreateDocument{app,body})=>Card{explanation:None,blocker:None,local_scope:None,kind,target:app.clone(),detail:body.clone().unwrap_or_else(||"One blank, unsaved document".into())},
        (Kind::Edit,Plan::EditDraft{mode,text}) if binding.is_some()=>{
            let label=match mode{
                native::buffer::Mode::Append=>"Append to the draft",
                native::buffer::Mode::Prepend=>"Add at the beginning",
                native::buffer::Mode::ReviseLast=>"Replace only Skydive’s last verified edit",
                native::buffer::Mode::Insert=>"Insert at the caret",
                native::buffer::Mode::ReplaceSelection=>"Replace the selected text",
            };
            Card{explanation:None,blocker:None,local_scope:None,kind,target,detail:format!("{label} in the focused text field. This app may autosave or sync changes.\n\n{text}")}
        }
        (Kind::Frame,Plan::ReadWindow{source:agent::SourceKind::Frame}|Plan::Answer{..}|Plan::Clarify{..})=>
            Card{explanation:None,blocker:None,local_scope:None,kind,target,detail:format!("Share one marked image, control labels and your request with {}. Live marks are checked locally for up to 20 seconds.",s.settings.model)},
        (Kind::Excerpt,Plan::ReadWindow{source:agent::SourceKind::Excerpt})=>
            Card{explanation:None,blocker:None,local_scope:None,kind,target,detail:format!("Share up to 2,600 characters of visible page text, your request and the local task date with {} for a read-only answer. No image, audio or history.",s.settings.model)},
        _=>return Err(STALE),
    };
    s.reviews.consent = Some(Pending {
        launch_alternative: false,
        request_date: None,
        destination: None,
        local_scope: None,
        turn: id,
        window,
        kind,
        plan: plan.clone(),
        task: task.into(),
        until: Instant::now() + Duration::from_secs(60),
        planner: Arc::downgrade(&s.settings),
        binding,
    });
    Ok(card)
}

/// Store the source and destination separately. The WebView returns only
/// the original request and turn ID, never a window handle or operation.
pub(super) fn stage_window(
    s: &mut Session,
    turn: u64,
    task: &str,
    plan: &Plan,
    destination: native::focus::Focus,
) -> Answer<Card> {
    let Plan::WindowAction { tool } = plan else {
        return Err(STALE);
    };
    let target = destination.window();
    if !s.current(turn)
        || s.execution.issuing
        || s.target.capture.is_some()
        || s.reviews.consent.is_some()
        || s.controller.state() != ControllerState::Idle
        || !tool
            .width_app()
            .is_some_and(|app| app.eq_ignore_ascii_case(&target.app_name))
    {
        return Err(STALE);
    }
    let window = s.target.last_observation.as_ref().map(|o| o.window.clone());
    if window.as_ref().map(Scope::from) != s.scope() || s.scope() == Some(Scope::from(target)) {
        return Err(STALE);
    }
    let card=Card {explanation:None,blocker:None,local_scope:None,kind:Kind::Window,
        target:format!("{} · {}",target.app_name,target.title),
        detail:format!("Bring this window forward. {}. Move the pointer or press Stop during preview to cancel.",tool.describe(None)?)};
    s.reviews.consent = Some(Pending {
        launch_alternative: false,
        local_scope: None,
        plan: plan.clone(),
        kind: Kind::Window,
        window,
        task: task.into(),
        turn,
        until: Instant::now() + Duration::from_secs(30),
        planner: Arc::downgrade(&s.settings),
        binding: None,
        request_date: None,
        destination: Some(destination),
    });
    Ok(card)
}

pub(super) fn take(s: &mut Session, id: u64, task: &str) -> Answer<Pending> {
    if !s.current(id)
        || s.execution.issuing
        || s.execution.in_flight.is_some()
        || s.voice.handsfree.is_some()
        || s.target.capture.is_some()
        || s.voice.live.is_some()
        || s.controller.state() != ControllerState::Idle
    {
        return Err(STALE);
    }
    let pending = s.reviews.consent.take().ok_or(STALE)?;
    if pending.until <= Instant::now()
        || pending.turn != id
        || pending.task != task
        || !pending.planner.ptr_eq(&Arc::downgrade(&s.settings))
    {
        return Err(STALE);
    }
    if pending.kind != Kind::Create {
        pending.check(s.target.last_observation.as_ref().map(|o| &o.window))?;
        if s.scope() != pending.window.as_ref().map(Scope::from) {
            return Err(STALE);
        }
    }
    Ok(pending)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_reviewed_payload_survives_and_stop_edit_expiry_or_retarget_revoke_it() {
        for case in 0..6 {
            let mut s = Session::new();
            let id = s.begin_turn().unwrap();
            let plan = Plan::CreateDocument {
                app: "Pages".into(),
                body: Some("Agenda".into()),
            };
            stage(&mut s, id, "write", &plan, Kind::Create, None).unwrap();
            assert!(s.reviews.blank.is_none() && s.reviews.pending_action.is_none());
            match case {
                0 => s.stop_all(),
                1 => s.reviews.consent.as_mut().unwrap().until = Instant::now(),
                2 => s.settings = Arc::new(Settings::default()),
                3 => {
                    assert!(take(&mut s, id, "other").is_err());
                }
                4 => {
                    s.begin_turn().unwrap();
                }
                _ => assert_eq!(take(&mut s, id, "write").unwrap().plan, plan),
            }
            assert!(take(&mut s, id, "write").is_err());
        }
    }
    #[test]
    fn visual_card_cannot_change_window_or_upgrade_to_an_editor() {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        let w = assist::tests::target();
        s.target.selected_window = Some(Scope::from(&w));
        s.target.last_observation = Some(WindowObservation {
            window: w,
            revision: 3,
            captured_at_ms: 1,
            elements: vec![],
            cursor: None,
            semantic_available: true,
        });
        let plan = Plan::ReadWindow {
            source: agent::SourceKind::Frame,
        };
        assert!(stage(&mut s, id, "where", &plan, Kind::Edit, None).is_err());
        stage(&mut s, id, "where", &plan, Kind::Frame, None).unwrap();
        s.target.last_observation.as_mut().unwrap().window.pid += 1;
        assert!(take(&mut s, id, "where").is_err());
    }
}
