//! Local-only document work. Only the host can select a path. A renderer can
//! request a native picker for an existing turn, never send a path or bytes.
use super::*;
use std::path::PathBuf;
mod storage;

pub(super) use skydive_office_copies::Request;
use storage::{Outcome, Output, Review, WriteCopy, STOPPED};

const EXPIRES: Duration = Duration::from_secs(300);
const CANCELLED: &str = "Cancelled. No file was saved.";
const UNCERTAIN: &str =
    "The new file could not be verified. Check the selected folder before continuing.";

// A completed image answer is inert text, never a pending file operation.
// Only the explicit local draft choice starts a fresh review turn.
pub(super) struct ImageAnswer {
    turn: u64,
    expires: Instant,
    text: String,
}

#[derive(Serialize)]
pub struct Draft {
    id: u64,
    title: String,
    body: String,
}

impl Session {
    pub(super) fn remember_image_answer(&mut self, id: u64, plan: &Plan) {
        self.reviews.image_answer = match plan {
            Plan::Answer { text } if self.current(id) => Some(ImageAnswer {
                turn: id,
                expires: Instant::now() + EXPIRES,
                text: text.clone(),
            }),
            _ => None,
        };
    }

    pub(super) fn draft_image_answer(&mut self, id: u64, title: String) -> Answer<Draft> {
        if !self.current(id)
            || self.execution.issuing
            || self.execution.in_flight.is_some()
            || self.reviews.copy.is_some()
            || self.voice.handsfree.is_some()
            || self.voice.live.is_some()
            || self.execution.assist.is_some()
            || self.controller.state() != ControllerState::Idle
        {
            return Err(STOPPED);
        }
        let answer = self
            .reviews
            .image_answer
            .as_ref()
            .filter(|a| a.turn == id && a.expires > Instant::now())
            .ok_or("This answer expired. Review a fresh summary.")?;
        if title.trim().is_empty() {
            return Err("Enter a document title.");
        }
        // Validate literal fields only. No provider call and no executable interpretation.
        let Plan::WriteDocument {
            title: Some(title),
            body,
        } = agent::validate_with_context(
            Plan::WriteDocument {
                title: Some(title),
                body: answer.text.clone(),
            },
            None,
            None,
            false,
        )?
        else {
            return Err(STOPPED);
        };
        let id = self.begin_turn()?;
        self.target.capture = None;
        self.arm_copy_for_turn(
            id,
            Request::Create {
                title: Some(title.clone()),
                body: body.clone(),
            },
        );
        Ok(Draft { id, title, body })
    }
}

#[tauri::command]
pub fn review_answer_draft(
    window: WebviewWindow,
    state: State<'_, Runtime>,
    id: u64,
    title: String,
) -> Answer<Draft> {
    check_main(&window)?;
    lock_session(&state).draft_image_answer(id, title)
}

enum Stage {
    Request(Request),
    Reviewed(Output),
}

pub(super) struct Pending {
    turn: u64,
    deadline: Instant,
    stage: Stage,
}

impl Session {
    pub(super) fn copy_waiting(&mut self) -> bool {
        if self
            .reviews
            .copy
            .as_ref()
            .is_some_and(|pending| Instant::now() >= pending.deadline)
        {
            self.reviews.copy.take();
        }
        self.reviews.copy.is_some()
    }

    pub(super) fn arm_copy_for_turn(&mut self, id: u64, request: Request) {
        self.reviews.copy = Some(Pending {
            turn: id,
            deadline: Instant::now() + EXPIRES,
            stage: Stage::Request(request),
        });
    }
}

// One picker at a time. Even if the WebView disappears, the worker owns
// cleanup and settlement. Stop invalidates our id while the OS sheet is open.
fn claim(rt: &Runtime, id: u64, source: bool) -> Answer<(IssuingGuard, Stage, Instant)> {
    let mut s = lock_session(rt);
    if !s.current(id)
        || s.execution.issuing
        || s.target.capture.is_some()
        || s.voice.live.is_some()
        || s.execution.assist.is_some()
        || s.controller.state() != ControllerState::Idle
    {
        return Err(STOPPED);
    }
    let pending = s.reviews.copy.as_ref().ok_or(STOPPED)?;
    if pending.turn != id
        || matches!(&pending.stage, Stage::Request(Request::Replace { .. })) != source
    {
        return Err("Review the current document request first.");
    }
    let pending = s.reviews.copy.take().ok_or(STOPPED)?;
    if Instant::now() >= pending.deadline {
        return Err(STOPPED);
    }
    if let Some(run) = s.voice.handsfree.take() {
        if !run.current() {
            s.stop_all();
            return Err(STOPPED);
        }
    }
    s.voice.speech_card = None;
    s.execution.issuing = true;
    Ok((
        IssuingGuard { rt: rt.clone() },
        pending.stage,
        pending.deadline,
    ))
}

fn valid(rt: &Runtime, id: u64, deadline: Instant) -> bool {
    Instant::now() < deadline && lock_session(rt).current(id)
}

fn prepare(
    rt: &Runtime,
    id: u64,
    request: Request,
    path: PathBuf,
    deadline: Instant,
) -> Answer<Review> {
    if !valid(rt, id, deadline) {
        return Err(STOPPED);
    }
    let (output, review) = Output::prepare(request, path)?;
    let mut s = lock_session(rt);
    if !s.current(id) || Instant::now() >= deadline {
        return Err(STOPPED);
    }
    s.reviews.copy = Some(Pending {
        turn: id,
        deadline: Instant::now() + EXPIRES,
        stage: Stage::Reviewed(output),
    });
    Ok(review)
}

fn save(rt: &Runtime, id: u64, stage: Stage, folder: PathBuf, deadline: Instant) -> Answer<String> {
    let output = match stage {
        Stage::Reviewed(output) => output,
        Stage::Request(Request::Create { title, body }) => Output::create(title.as_deref(), &body)?,
        _ => return Err("Review the matches before saving."),
    };
    if !valid(rt, id, deadline) {
        return Err(STOPPED);
    }
    let operation = output.bind(folder)?;
    let target = operation.target();
    let permit = {
        let mut s = lock_session(rt);
        if !s.current(id) || !s.execution.issuing || Instant::now() >= deadline {
            return Err(STOPPED);
        }
        let action = s.alloc_id();
        s.execution.revision += 1;
        let view = View {
            window: 0,
            revision: s.execution.revision,
            target,
        };
        let ticket = s
            .controller
            .arm_action(action, Mode::Act, view, 1, operation)
            .ok_or(STOPPED)?;
        s.controller.authorize(ticket, view).map_err(|_| STOPPED)?
    };
    let (action, source) = (permit.id(), permit.view());
    let outcome = WriteCopy::publish(permit, || valid(rt, id, deadline));
    settle(&mut lock_session(rt), action, source, outcome)
}

fn settle(s: &mut Session, action: u64, source: View, outcome: Outcome) -> Answer<String> {
    let evidence = match &outcome {
        Outcome::Saved(_) => Some(1),
        Outcome::Refused(_) => Some(0),
        Outcome::Unknown => None,
    };
    s.execution.revision += 1;
    let decision = s.controller.observe(
        action,
        View {
            revision: s.execution.revision,
            ..source
        },
        evidence,
    );
    match (decision, outcome) {
        (Decision::Verified, Outcome::Saved(name)) => Ok(name),
        (Decision::Mismatch, Outcome::Refused(reason)) => Err(reason),
        _ => Err(UNCERTAIN),
    }
}

#[cfg(any(target_os = "macos", windows))]
fn picker(window: &WebviewWindow, stage: &Stage) -> Answer<PathBuf> {
    let dialog = rfd::FileDialog::new().set_parent(window);
    let selected = match stage {
        Stage::Request(Request::Replace { kind, .. }) => {
            let extensions = match kind {
                Some("docx") => &["docx"][..],
                Some("pptx") => &["pptx"][..],
                _ => &["pptx", "docx"][..],
            };
            dialog
                .set_title("Choose an original to read locally")
                .add_filter("Office documents", extensions)
                .pick_file()
        }
        _ => {
            let name = match stage {
                Stage::Reviewed(o) => o.name.clone(),
                Stage::Request(Request::Create { title, .. }) => {
                    format!("{}.docx", title.as_deref().unwrap_or("Untitled"))
                }
                _ => return Err(STOPPED),
            };
            dialog
                .set_title(format!("Choose a folder for {name}"))
                .pick_folder()
        }
    };
    selected.ok_or(CANCELLED)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn picker(_: &WebviewWindow, _: &Stage) -> Answer<PathBuf> {
    Err("File selection is available on Mac and Windows.")
}

#[tauri::command]
pub async fn prepare_document_copy(
    window: WebviewWindow,
    state: State<'_, Runtime>,
    id: u64,
) -> Answer<Review> {
    check_main(&window)?;
    if smoke_requested() {
        return Err(CANCELLED);
    }
    let rt = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, stage, deadline) = claim(&rt, id, true)?;
        let path = picker(&window, &stage)?;
        let Stage::Request(request) = stage else {
            return Err(STOPPED);
        };
        prepare(&rt, id, request, path, deadline)
    })
    .await
    .map_err(|_| "File review interrupted. No file was saved.")?
}

#[tauri::command]
pub async fn save_document_copy(
    window: WebviewWindow,
    state: State<'_, Runtime>,
    id: u64,
) -> Answer<String> {
    check_main(&window)?;
    if smoke_requested() {
        return Err(CANCELLED);
    }
    let rt = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, stage, deadline) = claim(&rt, id, false)?;
        let folder = picker(&window, &stage)?;
        save(&rt, id, stage, folder, deadline)
    })
    .await
    .map_err(|_| UNCERTAIN)?
}

#[cfg(debug_assertions)]
pub(super) fn demo_document(text: &str, folder: PathBuf) -> Answer<String> {
    if !smoke_requested() {
        return Err(STOPPED);
    }
    let rt = build_runtime();
    let turn = {
        let mut s = lock_session(&rt);
        let id = s.begin_turn()?;
        s.remember_image_answer(id, &Plan::Answer { text: text.into() });
        let draft = s.draft_image_answer(id, "North Pier daily sales".into())?;
        if draft.body != text {
            return Err(STOPPED);
        }
        draft.id
    };
    benchmark_save(&rt, turn, folder)
}

#[cfg(any(test, debug_assertions))]
pub(super) fn benchmark_save(rt: &Runtime, id: u64, folder: PathBuf) -> Answer<String> {
    let (_guard, stage, deadline) = claim(rt, id, false)?;
    save(rt, id, stage, folder, deadline)
}

#[cfg(test)]
mod tests;
