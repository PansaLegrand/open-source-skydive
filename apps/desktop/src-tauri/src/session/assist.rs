//! Native execution of reviewed tools. Never interpret free-form requests here.
use super::*;
mod reference;
mod review;
use crate::agent::WindowTool;
use native::{control_kind, ControlKind, SemanticAction, SemanticDriver, SemanticOp, UiElement};
pub(super) use reference::Reference;
pub(super) use review::{ControlReview, ReviewHint};
use skydive_realtime_session::{Interrupt, InterruptGate};
use std::sync::atomic::{AtomicBool, Ordering};

const CHANGED: &str = "Target changed or lost focus. No further action.";
const STOPPED: &str = "Stopped before dispatch. Check the target.";
const FOCUS_TARGET: &str = "Focus the selected window, then repeat the command.";
const NO_MATCH: &str =
    "Try “select Blue Report”, “toggle Show details”, “switch to Compact”, “wider” or “undo”.";
const CONTROL_MISSING: &str = "The observed control is no longer available.";
const CONTROL_AMBIGUOUS: &str = "The control ID is ambiguous. Action refused.";
const MAX_ACTION_TIME: Duration = Duration::from_secs(90);
const WAIT_FOCUS: Duration = Duration::from_secs(20);
const PREVIEW: Duration = Duration::from_millis(750);

fn trace(phase: &str, token: u64) {
    if std::env::var_os("SKY_ASSIST_TRACE").as_deref() == Some(std::ffi::OsStr::new("1")) {
        eprintln!(
            "assist {} {} {}",
            skydive_realtime_session::now_ms(),
            token,
            phase
        );
    }
}
fn untouched(since: Instant, age: Option<u64>) -> bool {
    age.is_some_and(|a| a > since.elapsed().as_millis() as u64 + 10)
}

// The initial handoff may focus the chosen app. Never wait out a second input.
fn still_focused(first: Instant, bounds: Rect, w: &WindowInfo, age: u64) -> bool {
    w.is_focused && w.bounds == bounds && age >= first.elapsed().as_millis() as u64
}

#[derive(Clone)]
pub(super) enum Inverse {
    Text(native::buffer::Edit),
    Resize {
        before: WindowInfo,
        width: u32,
    },
    Toggle {
        before: WindowInfo,
        element_id: String,
        role: String,
        label: String,
        bounds: Rect,
        after_state: i64,
    },
}

/// Only explicit fixed controls may start without a planner review.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shortcut {
    Wider,
    Narrower,
    Undo,
    UndoResize,
}

pub(super) struct PendingTool {
    pub(super) tool: WindowTool,
    pub(super) expires: Instant,
}

impl Session {
    fn take_tool(&mut self, turn: u64, shortcut: Option<Shortcut>) -> Answer<WindowTool> {
        if !self.current(turn) || self.voice.handsfree.is_some() || self.target.capture.is_some() {
            return Err(STOPPED);
        }
        match (shortcut, self.reviews.pending_tool.take()) {
            (None, Some(tool)) if tool.expires > Instant::now() => Ok(tool.tool),
            (None, None) => self
                .reviews
                .control_review
                .as_ref()
                .map(ControlReview::tool)
                .ok_or(review::STALE),
            (Some(button), None)
                if self.scope().is_some() && self.reviews.control_review.is_none() =>
            {
                Ok(match button {
                    Shortcut::Wider => WindowTool::Wider,
                    Shortcut::Narrower => WindowTool::Narrower,
                    Shortcut::Undo => WindowTool::Undo,
                    Shortcut::UndoResize => WindowTool::UndoResize,
                })
            }
            _ => Err(review::STALE),
        }
    }
}

fn same_target(a: &WindowInfo, b: &WindowInfo) -> bool {
    Scope::from(a) == Scope::from(b) && a.title == b.title && a.app_name == b.app_name
}
fn resolve_control(
    expected_kind: ControlKind,
    query: &str,
    w: &WindowInfo,
    controls: &[(UiElement, i64)],
) -> Answer<(UiElement, i64)> {
    if !w.is_focused {
        return Err(CHANGED);
    }
    if query.trim().is_empty() || query.chars().any(char::is_control) {
        return Err(NO_MATCH);
    }
    let mut hits = controls.iter().filter(|(el, _)| {
        control_kind(&el.role) == Some(expected_kind)
            && native::has_binary_control_shape(el)
            && el.id == query
            && el.bounds.intersects(w.bounds)
    });
    let first = hits.next().ok_or(CONTROL_MISSING)?;
    if hits.next().is_some() {
        return Err(CONTROL_AMBIGUOUS);
    }
    if first.0.label.len() > 192
        || first.0.label.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err(CHANGED);
    }
    Ok(first.clone())
}

fn resize_target(w: &WindowInfo, intent: &WindowTool, undo: Option<&Inverse>) -> Answer<u32> {
    let width = w.bounds.width;
    if !width.is_finite() || width.fract() != 0.0 || !(320.0..=4096.0).contains(&width) {
        return Err("Unsupported window dimensions.");
    }
    let new = match intent {
        WindowTool::Wider => width as u32 + 80,
        WindowTool::Narrower => width as u32 - 80,
        WindowTool::Undo | WindowTool::UndoResize => {
            let Some(Inverse::Resize { before, width }) = undo else {
                return Err("No verified resize to undo for this window.");
            };
            if !same_target(w, before)
                || w.bounds
                    != (Rect {
                        width: f64::from(*width),
                        ..before.bounds
                    })
            {
                return Err("The window changed after the resize. Undo refused.");
            }
            before.bounds.width as u32
        }
        _ => return Err(NO_MATCH),
    };
    if !(320..=4096).contains(&new) {
        return Err("That width is outside the permitted range.");
    }
    Ok(new)
}

#[derive(Clone)]
struct Guard {
    alive: Arc<AtomicBool>,
    gate: InterruptGate,
    started: Instant,
}
impl Guard {
    fn active(&self) -> bool {
        self.alive.load(Ordering::Acquire) && self.started.elapsed() < MAX_ACTION_TIME
    }
    fn cancel(&self) {
        self.alive.store(false, Ordering::Release);
        self.gate.interrupt(Interrupt::Stop);
    }
    fn valid(&self, g: u64) -> bool {
        self.active() && self.gate.generation() == g
    }
}

pub(super) struct Run {
    guard: Guard,
    token: u64,
}
impl Drop for Run {
    fn drop(&mut self) {
        self.guard.cancel();
        trace("retired", self.token);
    }
}

struct Host {
    app: AppHandle,
    rt: Runtime,
    token: u64,
    proposal_turn: u64,
    follow_up: Option<window_task::Task>,
    target: WindowInfo,
    handoff: Option<(focus::Candidate, WebviewWindow)>,

    review: Option<ControlReview>,
    guard: Guard,
    color: String,
}
fn tell(app: &AppHandle, token: u64, phase: &str, message: &str) {
    let _ = app.emit_to(
        "main",
        "assist:update",
        serde_json::json!({"token":token,"phase":phase,"message":message}),
    );
}
impl Host {
    fn window(&self) -> Answer<WindowInfo> {
        Desktop
            .resolve_window(Scope::from(&self.target))
            .ok()
            .filter(|w| same_target(w, &self.target))
            .ok_or(CHANGED)
    }
    fn wait_focus(&self, g: u64) -> Answer<WindowInfo> {
        if let Some((candidate, composer)) = &self.handoff {
            if !self.guard.valid(g) {
                return Err(STOPPED);
            }
            let valid = || self.guard.valid(g) && lock_session(&self.rt).current(self.token);
            let since = candidate.yield_focus(composer, valid)?;
            let _ = self.app.emit_to("main", "symbol:yielded", self.token);
            return candidate.returned(since, valid);
        }
        let deadline = Instant::now() + WAIT_FOCUS;
        let mut first_focus = None;
        loop {
            if !self.guard.valid(g) {
                return Err(STOPPED);
            }
            let w = self.window()?;
            let age = native::physical_input_age_ms().ok_or("Input monitoring unavailable.")?;
            if !self.guard.valid(g) {
                return Err(STOPPED);
            }
            if self
                .review
                .as_ref()
                .is_some_and(|r| !r.fresh(Instant::now()))
            {
                return Err(review::STALE);
            }
            if Instant::now() >= deadline {
                return Err(FOCUS_TARGET);
            }
            if let Some((when, bounds)) = first_focus {
                if !still_focused(when, bounds, &w, age) {
                    return Err(CHANGED);
                }
            } else if w.is_focused {
                first_focus = Some((Instant::now(), w.bounds));
            }
            if w.is_focused && age >= 350 {
                return Ok(w);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    fn execute_tool(&mut self, intent: WindowTool, g: u64) -> Answer<String> {
        let previous = {
            let mut s = lock_session(&self.rt);
            if !s.current(self.token) || !self.guard.valid(g) {
                return Err(STOPPED);
            }
            s.target.guided.take()
        };
        let w = self.wait_focus(g)?;
        let start = Instant::now();
        let follow_up = self.follow_up.take();
        let safe = || {
            self.guard.valid(g)
                && self.review.as_ref().is_none_or(|r| r.fresh(Instant::now()))
                && previous.as_ref().is_none_or(|r| r.is_fresh(Instant::now()))
                && untouched(start, native::physical_input_age_ms())
        };
        let mut undo_after = None;

        let (op, bounds, caption) = match &intent {
            WindowTool::Press { element_id } => {
                let menu = native::press::read(&w, element_id)?;
                let caption = format!("Open {} menu", menu.label);
                let bounds = menu.bounds;
                (SemanticOp::Press(menu), bounds, caption)
            }
            WindowTool::EditText {
                element_id,
                mode,
                text,
            } => {
                let edit = if *mode == native::buffer::Mode::ReviseLast {
                    let Some(Inverse::Text(last)) = lock_session(&self.rt).reviews.undo.clone()
                    else {
                        return Err(CHANGED);
                    };
                    last.revise(&w, element_id, text)?
                } else {
                    native::buffer::Edit::prepare(&w, element_id, *mode, text)?
                };
                let bounds = edit.bounds();
                undo_after = Some(Inverse::Text(edit.inverse()));
                let action = match mode {
                    native::buffer::Mode::Insert => "Insert",
                    native::buffer::Mode::Append => "Append",
                    native::buffer::Mode::Prepend => "Add at the beginning",
                    native::buffer::Mode::ReviseLast => "Replace the last edit with",
                    native::buffer::Mode::ReplaceSelection => "Replace selection with",
                };
                (
                    SemanticOp::Edit(edit),
                    bounds,
                    format!("{action} {} characters", text.chars().count()),
                )
            }
            WindowTool::ScrollDown { element_id } | WindowTool::ScrollUp { element_id } => {
                let down = matches!(intent, WindowTool::ScrollDown { .. });
                let scroll = native::Scroll::read(&w, element_id, down)?;
                let bounds = scroll.element.bounds;
                let caption = if down {
                    "Scroll down 10%"
                } else {
                    "Scroll up 10%"
                };
                (SemanticOp::Scroll(scroll), bounds, caption.to_owned())
            }
            WindowTool::SelectRow { element_id } => {
                let rows = native::visible_rows(&w)?;
                let proof = previous.as_ref().ok_or(reference::EXPIRED)?;
                let (name, bounds) = proof.resolve(element_id, &w, &rows, Instant::now())?;
                let (latest, binding) = native::row_target(&w, &name)?;
                if latest != bounds || !proof.matches_item(binding, Instant::now()) {
                    return Err(CHANGED);
                }
                (
                    SemanticOp::SelectRow {
                        name: name.clone(),
                        bounds,
                        binding,
                    },
                    bounds,
                    name,
                )
            }
            WindowTool::Toggle { element_id } | WindowTool::SelectTab { element_id } => {
                let kind = if matches!(intent, WindowTool::Toggle { .. }) {
                    ControlKind::Toggle
                } else {
                    ControlKind::Select
                };
                let controls = native::visible_controls(&w)?;
                let (el, state) = resolve_control(kind, element_id, &w, &controls)?;
                let (latest, latest_state) = native::control_target(&w, &el.id)?;
                if latest != el || latest_state != state {
                    return Err(CHANGED);
                }
                if kind == ControlKind::Select && state != 0 {
                    return Err("That control is already selected. No action sent.");
                }
                let after_state = match (kind, state) {
                    (ControlKind::Toggle, 1) => 0,
                    (_, 0) => 1,
                    _ => return Err(CHANGED),
                };
                self.review.as_ref().ok_or(review::STALE)?.validate(
                    &w,
                    &el,
                    state,
                    after_state,
                    Instant::now(),
                )?;
                if kind == ControlKind::Toggle {
                    undo_after = Some(Inverse::Toggle {
                        before: w.clone(),
                        element_id: el.id.clone(),
                        role: el.role.clone(),
                        label: el.label.clone(),
                        bounds: el.bounds,
                        after_state,
                    });
                }
                let caption = format!(
                    "{} {}",
                    if kind == ControlKind::Toggle {
                        if after_state == 1 {
                            "Turn on"
                        } else {
                            "Turn off"
                        }
                    } else {
                        "Switch to"
                    },
                    el.label
                );
                (
                    SemanticOp::InvokeElement {
                        element_id: el.id,
                        role: el.role,
                        label: el.label,
                        bounds: el.bounds,
                        before_state: state,
                    },
                    el.bounds,
                    caption,
                )
            }
            WindowTool::Undo => {
                let saved = lock_session(&self.rt).reviews.undo.clone();
                match saved {
                    Some(Inverse::Text(edit)) => {
                        edit.check(&w)?;
                        let bounds = edit.bounds();
                        (
                            SemanticOp::Edit(edit),
                            bounds,
                            "Undo verified editor change".to_owned(),
                        )
                    }
                    Some(Inverse::Toggle {
                        before,
                        element_id,
                        role,
                        label,
                        bounds,
                        after_state,
                    }) => {
                        if !same_target(&w, &before) {
                            return Err("The window changed after the toggle. Undo refused.");
                        }
                        let (latest, latest_state) = native::control_target(&w, &element_id)?;
                        if latest.role != role
                            || latest.label != label
                            || latest.bounds != bounds
                            || latest_state != after_state
                        {
                            return Err("The control changed after the toggle. Undo refused.");
                        }
                        let caption = format!("Undo toggle {label}");
                        (
                            SemanticOp::InvokeElement {
                                element_id,
                                role,
                                label,
                                bounds,
                                before_state: after_state,
                            },
                            bounds,
                            caption,
                        )
                    }
                    other => {
                        let width = resize_target(&w, &intent, other.as_ref())?;
                        let bounds = Rect {
                            x: w.bounds.x + w.bounds.width - 30.,
                            y: w.bounds.y + w.bounds.height / 2. - 24.,
                            width: 24.,
                            height: 48.,
                        };
                        (
                            SemanticOp::Resize { width },
                            bounds,
                            format!(
                                "{} → {width} {}",
                                w.bounds.width,
                                if cfg!(target_os = "windows") {
                                    "px"
                                } else {
                                    "pt"
                                }
                            ),
                        )
                    }
                }
            }
            WindowTool::Wider | WindowTool::Narrower | WindowTool::UndoResize => {
                let width =
                    resize_target(&w, &intent, lock_session(&self.rt).reviews.undo.as_ref())?;
                if !matches!(intent, WindowTool::UndoResize) {
                    undo_after = Some(Inverse::Resize {
                        before: w.clone(),
                        width,
                    });
                }
                let bounds = Rect {
                    x: w.bounds.x + w.bounds.width - 30.,
                    y: w.bounds.y + w.bounds.height / 2. - 24.,
                    width: 24.,
                    height: 48.,
                };
                (
                    SemanticOp::Resize { width },
                    bounds,
                    format!(
                        "{} → {width} {}",
                        w.bounds.width,
                        if cfg!(target_os = "windows") {
                            "px"
                        } else {
                            "pt"
                        }
                    ),
                )
            }
        };
        if !safe() {
            return Err(STOPPED);
        }
        let mark = OverlayMark {
            revision: self.token,
            window_id: w.id,
            element_id: None,
            label: "Assist · move mouse to stop".into(),
            instruction: caption.clone(),
            bounds,
            color: self.color.clone(),
            badge: None,
        };
        overlay::show(&self.app, w.bounds, vec![mark])
            .map_err(|_| "Cannot show the target. Action cancelled.")?;
        trace("preview", self.token);
        let result = (|| {
            let deadline = Instant::now() + PREVIEW;
            while Instant::now() < deadline {
                if !safe() {
                    return Err(STOPPED);
                }
                std::thread::sleep(Duration::from_millis(12));
            }
            let fresh = self.window()?;
            if !safe() || !fresh.is_focused || fresh.bounds != w.bounds {
                return Err(CHANGED);
            }
            match &op {
                SemanticOp::Edit(edit) => edit.check(&fresh)?,
                SemanticOp::Press(el) => {
                    if native::press::read(&fresh, &el.id)? != *el {
                        return Err(CHANGED);
                    }
                }
                SemanticOp::Scroll(scroll) => {
                    if native::Scroll::read(&fresh, &scroll.element.id, scroll.down)? != *scroll {
                        return Err(CHANGED);
                    }
                }
                SemanticOp::SelectRow { name, binding, .. } => {
                    let WindowTool::SelectRow { element_id } = &intent else {
                        return Err(CHANGED);
                    };
                    let rows = native::visible_rows(&fresh)?;
                    if previous
                        .as_ref()
                        .ok_or(reference::EXPIRED)?
                        .resolve(element_id, &fresh, &rows, Instant::now())?
                        .1
                        != bounds
                    {
                        return Err(CHANGED);
                    }
                    if native::row_target(&fresh, name)? != (bounds, *binding) {
                        return Err("Row moved. Repeat the command.");
                    }
                }
                SemanticOp::InvokeElement {
                    element_id,
                    role,
                    label,
                    before_state,
                    ..
                } => {
                    if let Some(review) = &self.review {
                        review.recheck(&fresh)?;
                    }
                    let (latest, latest_state) = native::control_target(&fresh, element_id)?;
                    if latest.role != *role
                        || latest.label != *label
                        || latest.bounds != bounds
                        || latest_state != *before_state
                    {
                        return Err("Control changed. Repeat the command.");
                    }
                }
                SemanticOp::Resize { .. } => {}
            }
            let text_change = matches!(op, SemanticOp::Edit(_));
            let (id, view, permit) = {
                let mut s = lock_session(&self.rt);
                if !s.current(self.token)
                    || s.execution.issuing
                    || !safe()
                    || !self.guard.gate.resume(g)
                {
                    return Err(STOPPED);
                }
                let id = s.alloc_id();
                s.execution.revision += 1;
                let view = View {
                    window: w.id,
                    revision: s.execution.revision,
                    target: hash_str(&caption),
                };
                let action = SemanticAction { window: fresh, op };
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
            let _issue = IssuingGuard {
                rt: self.rt.clone(),
            };
            trace("permitted", self.token);
            let readback =
                SemanticDriver(|| safe() && self.guard.gate.can_dispatch(g)).execute(permit);
            let editor_window = if text_change && matches!(readback, Ok(Some(1))) && safe() {
                Desktop
                    .resolve_window(Scope::from(&w))
                    .ok()
                    .filter(|v| v.is_focused && v.app_name == w.app_name && v.bounds == w.bounds)
            } else {
                None
            };
            let mut s = lock_session(&self.rt);
            s.execution.revision += 1;
            let after = View {
                revision: s.execution.revision,
                ..view
            };
            let decision = s.controller.observe(id, after, readback.unwrap_or(Some(0)));
            trace(decision.as_str(), self.token);
            readback?;
            match decision {
                Decision::Verified => {
                    if !s.current(self.token) {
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
                            | WindowTool::Wider
                            | WindowTool::Narrower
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
                        s.advance_verified(self.token, task, intent, decision, &receipt);
                    }
                    Ok(receipt)
                }
                Decision::Mismatch => Err("Readback did not match. Check the target."),
                _ => Err("Could not verify. Inspect the window and reconcile."),
            }
        })();
        overlay::hide(&self.app);
        result
    }
    fn run(mut self, typed: WindowTool) {
        let result = self.execute_tool(typed, self.guard.gate.generation());
        let mut s = lock_session(&self.rt);
        if !s.current(self.token) {
            return;
        }
        s.execution.assist.take();
        if self.handoff.is_some() {
            s.execution.feedback = Some((Instant::now(), result.is_ok()));
        }
        s.record_tool_result(self.proposal_turn, &result);
        drop(s);
        overlay::hide(&self.app);
        match result {
            Ok(msg) => tell(&self.app, self.token, "done", &msg),
            Err(msg) => tell(&self.app, self.token, "error", msg),
        }
    }
}

fn check_platform(caps: &native::CapabilityReport, typed: Option<&WindowTool>) -> Answer<()> {
    match caps.platform {
        "macos" if !caps.accessibility || !caps.global_stop => {
            Err("Check Accessibility and global Stop access before acting.")
        }
        "macos" => Ok(()),
        "windows" if !caps.global_stop => {
            Err("Return to an accessible desktop with global Stop available.")
        }
        "windows"
            if matches!(
                typed,
                Some(
                    WindowTool::Wider
                        | WindowTool::Narrower
                        | WindowTool::Undo
                        | WindowTool::UndoResize
                )
            ) =>
        {
            Ok(())
        }
        "windows"
            if caps.accessibility
                && matches!(
                    typed,
                    Some(
                        WindowTool::Press { .. }
                            | WindowTool::SelectRow { .. }
                            | WindowTool::EditText { .. }
                            | WindowTool::SelectTab { .. }
                            | WindowTool::ScrollUp { .. }
                            | WindowTool::ScrollDown { .. }
                    )
                ) =>
        {
            Ok(())
        }
        "windows" => Err("Use a verified file row, tab, editable field or resize on Windows."),
        _ => Err("Local Assist is unavailable on this platform."),
    }
}

#[tauri::command]
pub async fn start_assist(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    shortcut: Option<Shortcut>,
    expected_turn: u64,
) -> Answer<u64> {
    check_main(&window)?;
    let state = &*state;
    let app = &app;
    if smoke_requested() {
        return Err("Assist is disabled during smoke checks.");
    }
    let caps = native::capabilities();
    let mut s = lock_session(state);
    if s.execution.window_task.is_some() && shortcut.is_some() {
        return Err(STOPPED);
    }
    let typed = s.take_tool(expected_turn, shortcut)?;
    let review = match &typed {
        WindowTool::Toggle { element_id } | WindowTool::SelectTab { element_id } => {
            s.take_control_review(Some(expected_turn), Some(element_id))?
        }
        _ => None,
    };
    if !matches!(typed, WindowTool::SelectRow { .. }) {
        s.target.guided = None;
    }
    check_platform(&caps, Some(&typed))?;
    if s.voice.live.is_some() || s.execution.assist.is_some() {
        return Err(STOPPED);
    }
    let (target, handoff) = if s.target.suggestion.is_some() {
        let candidate = s.accept_suggestion(expected_turn, &typed)?;
        (candidate.window().clone(), Some((candidate, window)))
    } else {
        (
            s.target
                .last_observation
                .as_ref()
                .ok_or(CHANGED)?
                .window
                .clone(),
            None,
        )
    };
    let follow_up = if s.execution.window_task.is_some() {
        Some(s.take_step(expected_turn, &typed, &target)?)
    } else {
        None
    };
    let token = s.begin_assist_turn(expected_turn)?;
    let guard = Guard {
        alive: Arc::new(AtomicBool::new(true)),
        gate: InterruptGate::default(),
        started: Instant::now(),
    };
    let host = Host {
        app: app.clone(),
        rt: Arc::clone(state),
        token,
        proposal_turn: expected_turn,
        follow_up,
        target,
        handoff,

        review,
        guard: guard.clone(),
        color: s.ink_color.clone(),
    };
    s.execution.assist = Some(Run { guard, token });
    trace("started", token);
    drop(s);
    overlay::hide(app);
    if std::thread::Builder::new()
        .name("local-assist".into())
        .spawn(move || host.run(typed))
        .is_err()
    {
        let mut s = lock_session(state);
        if s.current(token) {
            s.execution.assist.take();
        }
        return Err("Could not start local Assist.");
    }
    Ok(token)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    pub(in crate::session) fn target() -> WindowInfo {
        WindowInfo {
            id: 5,
            pid: 9,
            title: "Trial".into(),
            app_name: "Reports".into(),
            bounds: Rect {
                x: -760.,
                y: 50.,
                width: 580.,
                height: 440.,
            },
            is_focused: true,
        }
    }
    fn guard() -> Guard {
        Guard {
            alive: Arc::new(AtomicBool::new(true)),
            gate: InterruptGate::default(),
            started: Instant::now(),
        }
    }
    #[test]
    fn only_the_pending_tool_can_be_accepted_once() {
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        let proposal = || PendingTool {
            tool: WindowTool::Wider,
            expires: Instant::now() + Duration::from_secs(2),
        };
        s.reviews.pending_tool = Some(proposal());
        assert!(s.take_tool(id + 1, None).is_err());
        assert_eq!(s.take_tool(id, None), Ok(WindowTool::Wider));
        assert!(s.take_tool(id, None).is_err());
        s.reviews.pending_tool = Some(proposal());
        assert!(s.take_tool(id, Some(Shortcut::Narrower)).is_err());
        s.reviews.pending_tool = Some(PendingTool {
            expires: Instant::now(),
            ..proposal()
        });
        assert!(s.take_tool(id, None).is_err());
        s.reviews.pending_tool = Some(proposal());
        s.stop_all();
        assert!(s.reviews.pending_tool.is_none());
        assert!(s.take_tool(id, None).is_err());
    }
    #[test]
    fn windows_rows_require_accessibility_and_global_stop() {
        let mut caps = native::CapabilityReport {
            platform: "windows",
            window_listing: true,
            accessibility: false,
            screen_capture: false,
            overlay: true,
            global_stop: true,
            input_post_allowed: false,
        };
        for intent in [
            WindowTool::Wider,
            WindowTool::Narrower,
            WindowTool::UndoResize,
        ] {
            assert_eq!(check_platform(&caps, Some(&intent)), Ok(()));
        }
        for intent in [
            WindowTool::SelectRow {
                element_id: "ax:1".into(),
            },
            WindowTool::Toggle {
                element_id: "ax:2".into(),
            },
            WindowTool::SelectTab {
                element_id: "ax:3".into(),
            },
        ] {
            assert!(check_platform(&caps, Some(&intent)).is_err());
        }
        assert!(check_platform(&caps, None).is_err());
        let row = WindowTool::SelectRow {
            element_id: "file:opaque".into(),
        };
        caps.accessibility = true;
        assert!(check_platform(&caps, Some(&row)).is_ok());
        caps.global_stop = false;
        assert!(check_platform(&caps, Some(&row)).is_err());
        caps.accessibility = false;
        assert!(check_platform(&caps, Some(&WindowTool::Wider)).is_err());
        caps.platform = "macos";
        caps.global_stop = true;
        assert!(check_platform(&caps, Some(&WindowTool::Wider)).is_err());
        caps.accessibility = true;
        assert_eq!(check_platform(&caps, None), Ok(()));
    }
    #[test]
    fn undo_requires_verified_size_and_matching_scope() {
        let mut w = target();
        assert_eq!(resize_target(&w, &WindowTool::Wider, None), Ok(660));
        let receipt = Inverse::Resize {
            before: w.clone(),
            width: 660,
        };
        assert!(resize_target(&w, &WindowTool::Undo, None).is_err());
        w.bounds.width = 660.;
        assert_eq!(
            resize_target(&w, &WindowTool::Undo, Some(&receipt)),
            Ok(580)
        );
        assert_eq!(
            resize_target(&w, &WindowTool::UndoResize, Some(&receipt)),
            Ok(580)
        );
        let toggle_receipt = Inverse::Toggle {
            before: w.clone(),
            element_id: "ax:1".into(),
            role: "AXCheckBox".into(),
            label: "Wrap".into(),
            bounds: w.bounds,
            after_state: 1,
        };
        assert!(resize_target(&w, &WindowTool::UndoResize, Some(&toggle_receipt)).is_err());
        for bad in [
            WindowInfo {
                pid: 29,
                ..w.clone()
            },
            WindowInfo {
                id: 24,
                ..w.clone()
            },
            WindowInfo {
                title: "Other".into(),
                ..w.clone()
            },
            WindowInfo {
                bounds: Rect { x: 80., ..w.bounds },
                ..w.clone()
            },
        ] {
            assert!(resize_target(&bad, &WindowTool::Undo, Some(&receipt)).is_err())
        }
        w.bounds.width = 4096.;
        assert!(resize_target(&w, &WindowTool::Wider, None).is_err())
    }
    #[test]
    fn reversible_control_resolution_and_guide_hints_stay_strict() {
        let w = target();
        let make = |id: &str, role: &str, label: &str, enabled: bool| UiElement {
            id: id.into(),
            role: role.into(),
            label: label.into(),
            value: None,
            bounds: Rect {
                x: w.bounds.x + 10.,
                y: w.bounds.y + 10.,
                width: 90.,
                height: 24.,
            },
            enabled,
        };
        let checkbox = make("ax:1", "AXCheckBox", "Wrap to Page", true);
        let tab = make("ax:2", "AXTabButton", "General", true);
        let button = make("ax:3", "AXButton", "Delete", true);
        let controls = vec![(checkbox.clone(), 0), (tab.clone(), 0), (button.clone(), 0)];
        assert_eq!(
            resolve_control(ControlKind::Toggle, "ax:1", &w, &controls),
            Ok((checkbox.clone(), 0))
        );
        assert_eq!(
            resolve_control(ControlKind::Select, "ax:2", &w, &controls),
            Ok((tab.clone(), 0))
        );
        assert_eq!(
            resolve_control(ControlKind::Toggle, "ax:2", &w, &controls),
            Err(CONTROL_MISSING)
        );
        assert_eq!(
            resolve_control(ControlKind::Toggle, "ax:3", &w, &controls),
            Err(CONTROL_MISSING)
        );
        let duplicate = vec![
            (make("ax:1", "AXCheckBox", "Show", true), 0),
            (make("ax:1", "AXCheckBox", "show", true), 1),
        ];
        assert_eq!(
            resolve_control(ControlKind::Toggle, "ax:1", &w, &duplicate),
            Err(CONTROL_AMBIGUOUS)
        );
        assert!(resolve_control(ControlKind::Toggle, "Wrap to Page", &w, &controls).is_err());
    }
    #[test]
    fn new_speech_revokes_an_already_resumed_generation() {
        let g = guard();
        let first = g.gate.interrupt(Interrupt::Speech);
        assert!(g.gate.resume(first));
        let next = g.gate.interrupt(Interrupt::Speech);
        assert!(!g.valid(first));
        assert!(!g.gate.can_dispatch(next));
        assert!(!g.gate.resume(first));
        g.cancel();
        assert!(!g.valid(next));
    }
    #[test]
    fn focusing_once_cannot_be_rearmed_by_an_idle_pause() {
        let mut w = target();
        let bounds = w.bounds;
        let first = Instant::now() - Duration::from_millis(200);
        assert!(still_focused(first, bounds, &w, 1000));
        assert!(!still_focused(first, bounds, &w, 10));
        w.is_focused = false;
        assert!(!still_focused(first, bounds, &w, 1000));
        w.is_focused = true;
        w.bounds.x += 1.;
        assert!(!still_focused(first, bounds, &w, 1000));
    }
    #[test]
    fn input_and_missing_monitor_block_the_effect() {
        let t = Instant::now() - Duration::from_millis(150);
        assert!(!untouched(t, None));
        assert!(!untouched(t, Some(140)));
        assert!(untouched(t, Some(60_000)));
    }
    #[test]
    fn cancellation_precedes_a_delayed_worker_for_100_trials() {
        let mut controller = Controller::default();
        for id in 1..=100 {
            let g = guard();
            let gate = g.gate.generation();
            let view = View {
                window: 5,
                target: 1,
                revision: id,
            };
            let ticket = controller
                .arm_action(id, Mode::Act, view, 1, window_task::SimulatedResize)
                .unwrap();
            let session = Run {
                guard: g.clone(),
                token: id,
            };
            let paused = std::sync::Barrier::new(2);
            std::thread::scope(|s| {
                s.spawn(|| {
                    drop(session);
                    paused.wait();
                });
                paused.wait();
                assert!(!g.valid(gate));
            });
            controller.cancel_through(id);
            assert_eq!(
                controller.authorize(ticket, view).unwrap_err(),
                Decision::Cancelled
            );
        }
    }
}
