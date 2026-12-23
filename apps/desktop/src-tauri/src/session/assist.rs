//! Native execution of reviewed tools. Never interpret free-form requests here.
use super::*;
mod activation;
pub(super) use activation::Priority;
mod dispatch;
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
const NO_MATCH: &str = "No unique supported target in this window.";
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
    pub(super) activation: Option<(native::focus::Focus, Priority)>,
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
                    Shortcut::Wider => WindowTool::Wider { app: None },
                    Shortcut::Narrower => WindowTool::Narrower { app: None },
                    Shortcut::Undo => WindowTool::Undo,
                    Shortcut::UndoResize => WindowTool::UndoResize,
                })
            }
            _ => Err(review::STALE),
        }
    }
}

fn same_target(a: &WindowInfo, b: &WindowInfo) -> bool {
    Scope::from(a) == Scope::from(b) && a.same_title(b) && a.app_name == b.app_name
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

pub(super) fn resize_target(
    w: &WindowInfo,
    intent: &WindowTool,
    undo: Option<&Inverse>,
) -> Answer<u32> {
    let width = w.bounds.width;
    if !width.is_finite() || width.fract() != 0.0 || !(320.0..=4096.0).contains(&width) {
        return Err("Unsupported window dimensions.");
    }
    let new = match intent {
        WindowTool::Wider { app: None } => width as u32 + 80,
        WindowTool::Narrower { app: None } => width as u32 - 80,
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

fn prepare_resize(
    w: &WindowInfo,
    intent: &WindowTool,
    undo: Option<&Inverse>,
    undo_after: &mut Option<Inverse>,
) -> Answer<(SemanticOp, Rect, String)> {
    let width = resize_target(w, intent, undo)?;
    if matches!(
        intent,
        WindowTool::Wider { app: None } | WindowTool::Narrower { app: None }
    ) {
        *undo_after = Some(Inverse::Resize {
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
    Ok((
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
    ))
}

fn prepare_row(
    w: &WindowInfo,
    previous: Option<&Reference>,
    element_id: &str,
    rows: &[(String, Rect)],
    lookup: impl FnOnce(&WindowInfo, &str) -> Answer<(Rect, u64)>,
) -> Answer<(SemanticOp, Rect, String)> {
    let proof = previous.ok_or(reference::EXPIRED)?;
    let (name, bounds) = proof.resolve(element_id, w, rows, Instant::now())?;
    let (latest, binding) = lookup(w, &name)?;
    if latest != bounds || !proof.matches_item(binding, Instant::now()) {
        return Err(CHANGED);
    }
    Ok((
        SemanticOp::SelectRow {
            name: name.clone(),
            bounds,
            binding,
        },
        bounds,
        name,
    ))
}

fn scroll_preview(scroll: native::Scroll) -> (SemanticOp, Rect, String) {
    let direction = if scroll.down { "down" } else { "up" };
    let bounds = scroll.element.bounds;
    (
        SemanticOp::Scroll(scroll),
        bounds,
        format!("Scroll {direction} by up to 10%"),
    )
}

#[derive(Clone)]
struct Guard {
    alive: Arc<AtomicBool>,
    gate: InterruptGate,
    expires: Instant,
}
impl Guard {
    fn new(pending: Option<&PendingTool>) -> Self {
        // Taking the pending tool consumes its slot. A slow handoff or
        // preview must not give the underlying approval a new lifetime.
        let limit = Instant::now() + MAX_ACTION_TIME;
        let expires = pending.map_or(limit, |pending| {
            let deadline = limit.min(pending.expires);
            pending
                .activation
                .as_ref()
                .map_or(deadline, |(dest, _)| deadline.min(dest.expires_at()))
        });
        Self {
            alive: Arc::new(AtomicBool::new(true)),
            gate: InterruptGate::default(),
            expires,
        }
    }

    fn active(&self) -> bool {
        self.alive.load(Ordering::Acquire) && Instant::now() < self.expires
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
    target: dispatch::Target,
    session_owned: bool,
    handoff: Option<(focus::Candidate, WebviewWindow)>,
    composer: Option<WebviewWindow>,
    activation: Option<(native::focus::Focus, Priority)>,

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
            .resolve_window(Scope::from(&self.target.window))
            .ok()
            .filter(|w| same_target(w, &self.target.window))
            .ok_or(CHANGED)
    }
    fn wait_focus(&self, g: u64) -> Answer<WindowInfo> {
        if let Some((activation, priority)) = self.activation.as_ref() {
            return self.activate_reviewed(activation, *priority, g);
        }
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
        let mut yielded = false;
        loop {
            if !self.guard.valid(g) {
                return Err(STOPPED);
            }
            let w = self.window()?;
            if !w.is_focused && !yielded {
                if let Some(composer) = &self.composer {
                    if composer.is_focused().unwrap_or(false) {
                        yielded = true;
                        let _ = crate::symbol::yield_composer(composer);
                        let _ = self.app.emit_to("main", "symbol:yielded", self.token);
                        if self.session_owned {
                            native::focus_pid(w.pid);
                        }
                        std::thread::sleep(Duration::from_millis(80));
                        continue;
                    }
                }
                if self.session_owned {
                    yielded = true;
                    native::focus_pid(w.pid);
                    std::thread::sleep(Duration::from_millis(80));
                    continue;
                }
            }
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
        let follow_up = self.follow_up.take();
        if let Some(run) = &follow_up {
            run.check_takeover(native::physical_input_age_ms())?;
        }
        let w = self.wait_focus(g)?;
        // Waiting for the next model response or for focus must not reset
        // a task's takeover interval.
        let start = follow_up
            .as_ref()
            .and_then(window_task::Task::last_effect)
            .unwrap_or_else(Instant::now);
        let safe = || {
            self.guard.valid(g)
                && self.review.as_ref().is_none_or(|r| r.fresh(Instant::now()))
                && previous.as_ref().is_none_or(|r| r.is_fresh(Instant::now()))
                && self.activation.as_ref().is_none_or(|(_, p)| p.current())
                && untouched(start, native::physical_input_age_ms())
        };
        let mut undo_after = None;

        let prepared: Answer<(SemanticOp, Rect, String)> = match &intent {
            WindowTool::RequestSearchScope { .. }
            | WindowTool::ReadFolder { .. }
            | WindowTool::ExportExcel { .. } => {
                Err("This request requires a separate scoped review.")
            }
            WindowTool::Press { element_id } => native::press::read(&w, element_id).map(|el| {
                let caption = format!("Click {}", el.label);
                let bounds = el.bounds;
                (SemanticOp::Press(el), bounds, caption)
            }),
            WindowTool::FocusField { element_id } => {
                native::input::read_field(&w, element_id).map(|el| {
                    let caption = format!("Focus {}", el.label);
                    let bounds = el.bounds;
                    (SemanticOp::FocusField(el), bounds, caption)
                })
            }
            WindowTool::PressKey { key, modifiers } => {
                native::keys::KeyPress::parse(key, modifiers).map(|chord| {
                    let caption = format!("Press {}", chord.display_chord());
                    let bounds = Rect {
                        x: w.bounds.x + w.bounds.width / 2. - 48.,
                        y: w.bounds.y + 36.,
                        width: 96.,
                        height: 36.,
                    };
                    (SemanticOp::PressKey(chord), bounds, caption)
                })
            }
            WindowTool::TypeText { text, submit } => native::input::TextInput::parse(text, *submit)
                .map(|input| {
                    let caption = input.summary();
                    let bounds = Rect {
                        x: w.bounds.x + w.bounds.width / 2. - 64.,
                        y: w.bounds.y + 36.,
                        width: 128.,
                        height: 36.,
                    };
                    (SemanticOp::TypeText(input), bounds, caption)
                }),
            WindowTool::ClickPoint { x, y, double_click } => {
                native::input::PointClick::parse(*x, *y, *double_click).map(|click| {
                    let caption = click.summary();
                    let bounds = click.preview_bounds(w.bounds);
                    (SemanticOp::ClickPoint(click), bounds, caption)
                })
            }
            WindowTool::RightClickPoint { x, y } => {
                native::input::RightClick::parse(*x, *y).map(|click| {
                    let caption = click.summary();
                    let bounds = click.preview_bounds(w.bounds);
                    (SemanticOp::RightClickPoint(click), bounds, caption)
                })
            }
            WindowTool::DragPoint {
                from_x,
                from_y,
                to_x,
                to_y,
            } => native::input::PointDrag::parse(*from_x, *from_y, *to_x, *to_y).map(|drag| {
                let caption = drag.summary();
                let bounds = drag.preview_bounds(w.bounds);
                (SemanticOp::DragPoint(drag), bounds, caption)
            }),
            WindowTool::EditText {
                element_id,
                mode,
                text,
            } => (|| {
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
                Ok((
                    SemanticOp::Edit(edit),
                    bounds,
                    format!("{action} {} characters", text.chars().count()),
                ))
            })(),
            WindowTool::ScrollDown { element_id } | WindowTool::ScrollUp { element_id } => {
                let down = matches!(intent, WindowTool::ScrollDown { .. });
                native::Scroll::read(&w, element_id, down).map(scroll_preview)
            }
            WindowTool::SelectRow { element_id } => (|| {
                prepare_row(
                    &w,
                    previous.as_ref(),
                    element_id,
                    &native::visible_rows(&w)?,
                    native::row_target,
                )
            })(),
            WindowTool::Toggle { element_id } | WindowTool::SelectTab { element_id } => (|| {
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
                Ok((
                    SemanticOp::InvokeElement {
                        element_id: el.id,
                        role: el.role,
                        label: el.label,
                        bounds: el.bounds,
                        before_state: state,
                    },
                    el.bounds,
                    caption,
                ))
            })(
            ),
            WindowTool::Undo => (|| {
                let saved = lock_session(&self.rt).reviews.undo.clone();
                match saved {
                    Some(Inverse::Text(edit)) => {
                        edit.check(&w)?;
                        let bounds = edit.bounds();
                        Ok((
                            SemanticOp::Edit(edit),
                            bounds,
                            "Undo verified editor change".to_owned(),
                        ))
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
                        Ok((
                            SemanticOp::InvokeElement {
                                element_id,
                                role,
                                label,
                                bounds,
                                before_state: after_state,
                            },
                            bounds,
                            caption,
                        ))
                    }
                    other => prepare_resize(&w, &intent, other.as_ref(), &mut undo_after),
                }
            })(),
            WindowTool::Wider { .. } | WindowTool::Narrower { .. } | WindowTool::UndoResize => {
                prepare_resize(
                    &w,
                    &intent,
                    lock_session(&self.rt).reviews.undo.as_ref(),
                    &mut undo_after,
                )
            }
        };
        let (op, bounds, caption) = match prepared {
            Ok(ready) => ready,
            Err(reason)
                if matches!(reason, CONTROL_MISSING | NO_MATCH)
                    && safe()
                    && follow_up.is_some() =>
            {
                if let Some(task) = follow_up {
                    let mut s = lock_session(&self.rt);
                    if s.advance_recoverable(self.token, task, &intent, reason) {
                        return Ok(
                            "Control changed before action; re-checking updated window.".into()
                        );
                    }
                }
                return Err(reason);
            }
            Err(reason) => return Err(reason),
        };
        if !safe() {
            return Err(STOPPED);
        }
        if let Some(run) = &follow_up {
            run.check_dispatch(&intent, &w, &op)?;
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
            if let Some((change, _)) = &self.activation {
                change.recheck(&native::list_windows())?;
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
                SemanticOp::FocusField(el) => {
                    if native::input::read_field(&fresh, &el.id)? != *el {
                        return Err(CHANGED);
                    }
                }
                SemanticOp::Scroll(scroll) => {
                    if native::Scroll::read(&fresh, &scroll.element.id, scroll.down)? != *scroll {
                        return Err(CHANGED);
                    }
                }
                SemanticOp::SelectRow { .. } => {
                    let WindowTool::SelectRow { element_id } = &intent else {
                        return Err(CHANGED);
                    };
                    let (checked, _, _) = prepare_row(
                        &fresh,
                        previous.as_ref(),
                        element_id,
                        &native::visible_rows(&fresh)?,
                        native::row_target,
                    )?;
                    if checked != op {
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
                SemanticOp::Resize { .. }
                | SemanticOp::PressKey(_)
                | SemanticOp::TypeText(_)
                | SemanticOp::ClickPoint(_)
                | SemanticOp::RightClickPoint(_)
                | SemanticOp::DragPoint(_) => {}
            }
            dispatch::Step {
                target: self.target.clone(),
                intent,
                action: SemanticAction { window: fresh, op },
                caption,
                undo_after,
                follow_up,
            }
            .dispatch(
                &self.rt,
                self.token,
                &self.guard,
                g,
                safe,
                |permit, active, scroll| {
                    let result = SemanticDriver(active).execute(permit);
                    dispatch::Readback::collect(result, scroll, active, |id, down| {
                        native::Scroll::read(&w, id, down)
                    })
                },
            )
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
                    WindowTool::Wider { app: None }
                        | WindowTool::Narrower { app: None }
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
                            | WindowTool::FocusField { .. }
                            | WindowTool::PressKey { .. }
                            | WindowTool::TypeText { .. }
                            | WindowTool::ClickPoint { .. }
                            | WindowTool::RightClickPoint { .. }
                            | WindowTool::DragPoint { .. }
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
    let pending = s.reviews.pending_tool.as_ref();
    let guard = Guard::new(pending);
    let activation = pending.and_then(|p| p.activation.clone());
    let typed = s.take_tool(expected_turn, shortcut)?;
    if typed.width_app().is_some() {
        return Err(CHANGED);
    }
    if activation.is_some() {
        let supported = match typed {
            WindowTool::Wider { .. } | WindowTool::Narrower { .. } => true,
            WindowTool::Press { .. }
            | WindowTool::FocusField { .. }
            | WindowTool::PressKey { .. }
            | WindowTool::TypeText { .. }
            | WindowTool::ClickPoint { .. }
            | WindowTool::RightClickPoint { .. }
            | WindowTool::DragPoint { .. }
            | WindowTool::ScrollDown { .. }
            | WindowTool::ScrollUp { .. }
            | WindowTool::Toggle { .. }
            | WindowTool::SelectTab { .. }
            | WindowTool::SelectRow { .. } => s.execution.window_task.is_some(),
            _ => false,
        };
        if !supported || s.target.suggestion.is_some() {
            return Err(CHANGED);
        }
    }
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
    let (target, handoff, composer) = if s.target.suggestion.is_some() {
        let candidate = s.accept_suggestion(expected_turn, &typed)?;
        (candidate.window().clone(), Some((candidate, window)), None)
    } else {
        (
            s.target
                .last_observation
                .as_ref()
                .ok_or(CHANGED)?
                .window
                .clone(),
            None,
            activation.is_none().then_some(window),
        )
    };
    let follow_up = if s.execution.window_task.is_some() {
        Some(s.take_step(expected_turn, &typed, &target)?)
    } else {
        None
    };
    let session_owned = s.target.session_owned_window && handoff.is_none();
    let target =
        dispatch::Target::bind(&s, target, handoff.as_ref().map(|(candidate, _)| candidate))?;
    let token = s.begin_assist_turn(expected_turn)?;
    let host = Host {
        app: app.clone(),
        rt: Arc::clone(state),
        token,
        proposal_turn: expected_turn,
        follow_up,
        target,
        session_owned,
        activation,
        handoff,
        composer,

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
pub(super) mod tests;
#[cfg(test)]
mod typed_replay;
