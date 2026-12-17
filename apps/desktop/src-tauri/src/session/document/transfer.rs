//! A local destination choice starts a new reviewed turn. Only native stored
//! text can reach the driver, never image content or renderer-supplied bytes.
use super::{Owner, STALE};
use crate::session::*;
const EXPIRED: &str = "Review the current text again before opening a draft.";

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    Mail,
    Note,
    Pages,
}

pub(in crate::session) struct Pending {
    turn: u64,
    until: Instant,
    text: String,
    message: bool,
}
impl Pending {
    pub(in crate::session) fn from_plan(id: u64, plan: &Plan, summary: bool) -> Option<Self> {
        let (text, message) = match plan {
            Plan::DraftMessage { text } => (text, true),
            Plan::Answer { text } if summary => (text, false),
            _ => return None,
        };
        native::editor::valid_text(text).then(|| Self {
            turn: id,
            until: Instant::now() + Duration::from_secs(120),
            text: text.clone(),
            message,
        })
    }
    fn consume(s: &mut Session, id: u64, destination: Destination) -> Answer<(u64, String)> {
        if !s.current(id)
            || s.execution.in_flight.is_some()
            || s.voice.handsfree.is_some()
            || s.controller.state() != ControllerState::Idle
            || s.execution.issuing
        {
            return Err(EXPIRED);
        }
        let pending = s
            .reviews
            .transfer
            .take()
            .filter(|p| {
                p.turn == id
                    && p.until > Instant::now()
                    && (!p.message || matches!(destination, Destination::Mail))
            })
            .ok_or(EXPIRED)?;
        let turn = s.begin_turn()?;
        s.target.capture = None;
        s.target.attached_draft = None;
        s.target.selected_window = None;
        s.target.last_observation = None;
        s.history.clear();
        s.execution.issuing = true;
        Ok((turn, pending.text))
    }
}

#[tauri::command]
pub async fn review_destination(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    id: u64,
    destination: Destination,
) -> Answer<String> {
    check_main(&window)?;
    if smoke_requested()
        || !native::capabilities().global_stop
        || native::physical_input_age_ms().is_none()
    {
        return Err("Enable local Stop and input monitoring before using another application.");
    }
    let rt = Arc::clone(&state);
    let (turn, body) = Pending::consume(&mut lock_session(&rt), id, destination)?;
    let guard = IssuingGuard { rt: rt.clone() };
    enum Accepted {
        Mail(String),
        Editor(super::Job, IssuingGuard),
    }
    let state_rt = rt.clone();
    let accepted=tauri::async_runtime::spawn_blocking(move ||{
        let _guard=guard;
        let current=||lock_session(&rt).current(turn);
        let until=Instant::now()+Duration::from_secs(60);
        let approve=|name:&str,details:&str,text:&str|current() &&
            rfd::MessageDialog::new().set_parent(&window).set_title(format!("Open a new draft in {name}?"))
            .set_description(format!("{details}\n\n{text}")).set_buttons(rfd::MessageButtons::OkCancel)
            .show()==rfd::MessageDialogResult::Ok && current() && Instant::now()<until;
        let owner=|| Owner{rt:rt.clone(),turn,start:Instant::now(),until};
        match destination {
            Destination::Mail=>{
                let op=native::compose::Draft::review(body,|name,text|approve(name,
                    "One unsent draft. No recipients or attachments. Your mail client may autosave and sync this text to your account.",text))
                    .ok_or("No draft requested. Open Mail or classic Outlook, check access and review again.")?;
                let owner=owner();
                let view=op.view(owner.revision());
                owner.issue(op,view,native::compose::Draft::create)
                    .map_err(|_|"Draft status uncertain. Inspect the client before retrying. No send operation is available.")?;
                Ok(Accepted::Mail("Verified unsent draft · no recipients or attachments".into()))
            }
            Destination::Pages|Destination::Note=>{
                let name=match destination{
                    Destination::Pages if cfg!(target_os="macos")=>"Pages",
                    Destination::Note if cfg!(windows)=>"Notepad",
                    Destination::Note=>"TextEdit",
                    _=>return Err(EXPIRED)
                };
                if !approve(name,"Create one unsaved document. The model receives the destination and operation states for each step. This review sends no draft text. No file will be saved.",&body){return Err(STALE);}
                let open=native::editor::Open::prepare(name).ok_or(STALE)?;
                Ok(Accepted::Editor(super::Job{turn,request:String::new(),app:name.into(),body:Some(body),open,until},_guard))
            }
        }
    }).await.map_err(|_|"Check the destination application before continuing.")??;
    match accepted {
        Accepted::Mail(text) => Ok(text),
        Accepted::Editor(job, guard) => {
            let result =
                tokio::spawn(
                    async move { super::device::execute(&app, &state_rt, job, guard).await },
                )
                .await
                .map_err(|_| STALE)??;
            match result {
                super::Applied::Agent(r) if r.verified => Ok(r.text),
                _ => Err(STALE),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_text_only_after_a_fresh_choice_and_stop_retires_it() {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        let plan = Plan::Answer {
            text: "Three synthetic issues".into(),
        };
        assert!(Pending::from_plan(id, &plan, false).is_none());
        s.reviews.transfer = Pending::from_plan(id, &plan, true);
        s.stop_all();
        assert!(Pending::consume(&mut s, id, Destination::Mail).is_err());
        let id = s.begin_turn().unwrap();
        s.reviews.transfer = Pending::from_plan(id, &plan, true);
        let (_, text) = Pending::consume(&mut s, id, Destination::Note).unwrap();
        assert_eq!(text, "Three synthetic issues");
        assert!(Pending::consume(&mut s, id, Destination::Mail).is_err());
    }
}
