//! Opaque native observations. Each capability consumes its original object.
//! The model cannot supply an editor, replace the text, or replay New.
use super::*;
use crate::{
    agent::toolbox::{Snapshot, Verb},
    native::editor::{Empty, Insert, Open, Ready, Shortcut},
    session::{lock_session, AppHandle, Duration, Instant, IssuingGuard, Runtime},
};
use pi::tools::Device;
use serde_json::json;

enum Resource {
    Editor(Open),
    Observed(Ready),
    Written,
    Refused,
}
struct Editor {
    owner: Owner,
    resource: Option<Resource>,
    body: Option<String>,
}
impl Owner {
    fn use_tool(&self, resource: Resource, verb: Verb, body: Option<String>) -> Answer<Resource> {
        match (resource, verb) {
            (Resource::Editor(op), Verb::OpenWindow) => {
                let view = op.view(self.revision());
                self.issue(op, view, Open::execute).map(Resource::Observed)
            }
            #[cfg(target_os = "macos")]
            (Resource::Observed(Ready::Startup(op)), Verb::ResolvePanel) => {
                let view = op.view(self.revision());
                self.issue(op, view, crate::native::editor::Startup::proceed)
                    .map(Resource::Observed)
            }
            (Resource::Observed(Ready::Document(op)), Verb::NewDocument) => {
                let view = op.view();
                self.issue(op, view, Empty::create_document)
                    .map(|e| Resource::Observed(Ready::Blank(e)))
            }
            (Resource::Observed(Ready::New(op)), Verb::NewDocument) => {
                let view = op.view(self.revision());
                self.issue(op, view, Shortcut::press_shortcut)
                    .map(|e| Resource::Observed(Ready::Blank(e)))
            }
            (Resource::Observed(Ready::Blank(empty)), Verb::FillField) => {
                let draft = empty.draft();
                let op = empty.bind(body.ok_or(STALE)?)?;
                let view = op.view(self.revision());
                self.issue(op, view, Insert::type_text)?;
                self.remember(draft);
                Ok(Resource::Written)
            }
            _ => Err(STALE),
        }
    }
}
impl Device for Editor {
    fn current(&self) -> bool {
        if matches!(&self.resource, Some(Resource::Written))
            || (matches!(&self.resource, Some(Resource::Observed(Ready::Blank(_))))
                && self.body.is_none())
        {
            return lock_session(&self.owner.rt).current(self.owner.turn);
        }
        self.owner.active()
    }
    fn snapshot(&self) -> Snapshot {
        match &self.resource {
            Some(Resource::Editor(_)) => Snapshot::working(
                json!({"editor":"approved","activation":"not yet verified"}),
                vec![Verb::OpenWindow],
            ),
            #[cfg(target_os = "macos")]
            Some(Resource::Observed(Ready::Startup(_))) => Snapshot::working(
                json!({"editor":"active","startup_panel":"verified safe to continue"}),
                vec![Verb::ResolvePanel],
            ),
            #[cfg(target_os = "macos")]
            Some(Resource::Observed(Ready::NeedsAccess)) => Snapshot::blocked(
                json!({"editor":"active","missing":"automation access","created":false}),
            ),
            Some(Resource::Observed(Ready::New(_) | Ready::Document(_))) => Snapshot::working(
                json!({"editor":"active","new_document_available":true,"created":false}),
                vec![Verb::NewDocument],
            ),
            Some(Resource::Observed(Ready::Blank(_))) => {
                let facts = json!({"new_document":"blank, editable, unsaved","verified":true});
                if self.body.is_some() {
                    Snapshot::working(facts, vec![Verb::FillField])
                } else {
                    Snapshot::verified(facts)
                }
            }
            Some(Resource::Written) => Snapshot::verified(
                json!({"new_document":"editable, unsaved","contents_match_approved_text":true}),
            ),
            _ => Snapshot::blocked(
                json!({"operation":"refused before verified completion","retry":false}),
            ),
        }
    }
    async fn perform(&mut self, verb: Verb) -> Answer<()> {
        let owner = self.owner.clone();
        let resource = self.resource.take().ok_or(STALE)?;
        let body = self.body.clone();
        let result = tokio::task::spawn_blocking(move || {
            let after = owner.use_tool(resource, verb, body.clone())?;
            if let (Resource::Observed(Ready::Blank(empty)), None) = (&after, body) {
                owner.remember(empty.draft());
            }
            Ok::<_, &'static str>(after)
        })
        .await
        .map_err(|_| UNKNOWN)?;
        self.resource = Some(match result {
            Ok(after) => after,
            Err(reason) => {
                let s = lock_session(&self.owner.rt);
                if !s.current(self.owner.turn)
                    || s.controller.state() != skydive_controller::ControllerState::Idle
                {
                    return Err(reason);
                }
                Resource::Refused
            }
        });
        Ok(())
    }
}

impl Editor {
    /// Execute deterministic single-option native sub-steps (activate, dismiss
    /// safe startup panel, create blank, fill approved body) without wasting
    /// sequential 1-option LLM turns. Every step still mints its own single-use
    /// controller permit, checks physical takeover/Stop, and verifies readback.
    async fn run_deterministic(&mut self) -> Answer<()> {
        for _ in 0..5 {
            if !self.current() {
                return Err(STALE);
            }
            let snap = self.snapshot();
            if snap.state != crate::agent::toolbox::State::Working || snap.tools.len() != 1 {
                break;
            }
            self.perform(snap.tools[0]).await?;
        }
        Ok(())
    }
}

pub(super) async fn execute(
    app: &AppHandle,
    rt: &Runtime,
    job: Job,
    guard: IssuingGuard,
) -> Answer<Applied> {
    let Job {
        turn,
        request,
        app: name,
        open,
        body,
        ..
    } = job;
    let cfg = lock_session(rt).settings.clone();
    let mut worker = pi::Bridge::for_task(rt, app, turn)?;
    let start = Instant::now();
    let owner = Owner {
        rt: rt.clone(),
        turn,
        start,
        until: start + Duration::from_secs(180),
    };
    let mut editor = Editor {
        owner,
        resource: Some(Resource::Editor(open)),
        body: body.clone(),
    };
    tokio::time::sleep(Duration::from_millis(250)).await;
    let scope = json!({"editor":name,"create":"one new unsaved editable document","insert_approved_text":body.is_some()});
    let result = match editor.run_deterministic().await {
        Ok(()) => pi::tools::drive(&request, scope, &mut editor, &mut worker, &*cfg).await,
        Err(reason) => Err(reason),
    };
    drop(guard);
    let mut s = lock_session(rt);
    if !s.current(turn) {
        return Err(STALE);
    }
    s.execution.pi = None;
    #[cfg(target_os = "macos")]
    if matches!(
        editor.resource,
        Some(Resource::Observed(Ready::NeedsAccess))
    ) {
        if request.is_empty() {
            return Err("Editor access required. Review Automation in Settings.");
        }
        let mut access = automation_review(&mut s, turn, &request, name, body)?;
        if let Applied::Access { review, .. } = &mut access {
            review.explanation = result.ok().map(|r| r.text);
        }
        return Ok(access);
    }
    s.record_tool_result(
        turn,
        &result.as_ref().map(|r| r.text.clone()).map_err(|e| *e),
    );
    result.map(Applied::Agent)
}
