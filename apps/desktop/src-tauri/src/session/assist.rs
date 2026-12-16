//! Opt-in, local-only, bounded semantic operations. The host owns the exact
//! surface, generation, permitted verb and action. No text goes to a model.
use super::*;
mod reference;
mod review;
use crate::voice::{CommandEvent, LocalSpeech};
use native::{control_kind, ControlKind, SemanticAction, SemanticDriver, SemanticOp, UiElement};
pub(super) use reference::Reference;
pub(super) use review::{ControlReview, ReviewHint};
use skydive_realtime_session::{Interrupt, InterruptGate};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};

const CHANGED: &str = "Target changed or lost focus. No further action.";
const STOPPED: &str = "Stopped before dispatch. Check the target.";
const FOCUS_TARGET: &str = "Focus the selected window, then repeat the command.";
const RECENT_INPUT: &str =
    "Recent keyboard or mouse input detected. Hold still and repeat the command.";
const NO_MATCH: &str =
    "Try “select Blue Report”, “toggle Show details”, “switch to Compact”, “wider” or “undo”.";
const CONTROL_MISSING: &str =
    "No approved control with that exact name. Try Show details or Compact in Skydive Reports.";
const CONTROL_AMBIGUOUS: &str = "Several enabled controls share that label. Action refused.";
const MAX_LISTEN: Duration = Duration::from_secs(90);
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
fn recoverable_voice_error(msg: &str) -> bool {
    matches!(
        msg,
        NO_MATCH
            | FOCUS_TARGET
            | RECENT_INPUT
            | CONTROL_MISSING
            | CONTROL_AMBIGUOUS
            | reference::CLARIFY
            | reference::EXPIRED
            | reference::MISSING
    )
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

#[derive(Clone, Debug, PartialEq)]
enum Intent {
    Show(String),
    Select(String),
    Correct(String),
    SelectGuided,
    Toggle(String),
    SelectTab(String),
    Wider,
    Narrower,
    Undo,
    UndoResize,
    Wait,
    Stop,
}

impl Intent {
    fn guides_only(&self) -> bool {
        matches!(self, Self::Show(_) | Self::Correct(_))
    }
}

#[cfg(test)]
fn valid_target_name(name: &str) -> bool {
    !name.is_empty()
        && name.starts_with(char::is_alphanumeric)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._-".contains(c))
        && !name.split_whitespace().any(|w| {
            matches!(
                w.trim_matches('.'),
                "and" | "then" | "instead" | "or" | "except"
            )
        })
}

/// Build a read-only Local Assist command hint from a native reversible control
/// without ever executing an action from Guide.
pub(crate) fn hint_for_element(el: &UiElement) -> Option<String> {
    if !native::has_binary_control_shape(el) {
        return None;
    }
    let prefix = match control_kind(&el.role)? {
        ControlKind::Toggle => "toggle",
        ControlKind::Select => "switch to",
    };
    let label = &el.label;
    let candidate = format!("{prefix} {label}");
    if candidate.len() > 160
        || label.ends_with('.')
        || label.split_whitespace().any(super::goal::interrupt)
    {
        return None;
    }
    match (control_kind(&el.role)?, tool_command(&candidate).ok()?) {
        (ControlKind::Toggle, Intent::Toggle(name))
        | (ControlKind::Select, Intent::SelectTab(name))
            if name.eq_ignore_ascii_case(label) =>
        {
            Some(candidate)
        }
        _ => None,
    }
}

// The native boundary accepts a closed command vocabulary from tools and
// explicit buttons only. User utterances never enter this decoder.
fn tool_command(text: &str) -> Answer<Intent> {
    if text.len() > 160 || text.chars().any(char::is_control) {
        return Err(NO_MATCH);
    }
    match text {
        "wider" => Ok(Intent::Wider),
        "narrower" => Ok(Intent::Narrower),
        "undo" => Ok(Intent::Undo),
        "undo resize" => Ok(Intent::UndoResize),
        "select it" => Ok(Intent::SelectGuided),
        _ => {
            let (op, target) = text.split_once(' ').ok_or(NO_MATCH)?;
            let target = if op == "switch" {
                target.strip_prefix("to ").ok_or(NO_MATCH)?
            } else {
                target
            };
            if target.is_empty()
                || target.trim() != target
                || !target.starts_with(char::is_alphanumeric)
                || !target
                    .chars()
                    .all(|c| c.is_alphanumeric() || " ._-".contains(c))
            {
                return Err(NO_MATCH);
            }
            let target = target.to_ascii_lowercase();
            match op {
                "toggle" => Ok(Intent::Toggle(target)),
                "switch" => Ok(Intent::SelectTab(target)),
                "select" => Ok(Intent::Select(target)),
                "find" => Ok(Intent::Show(target)),
                "correct" => Ok(Intent::Correct(target)),
                _ => Err(NO_MATCH),
            }
        }
    }
}

#[test]
fn tool_commands_do_not_interpret_conversation() {
    for user_text in [
        "make it wider",
        "actually, select it",
        "please toggle Blue",
        "undo that!",
    ] {
        assert!(tool_command(user_text).is_err());
    }
    assert_eq!(tool_command("wider"), Ok(Intent::Wider));
}

#[cfg(test)]
pub(super) fn legacy_accepts(text: &str) -> bool {
    matches!(parse(text), Ok(intent) if !matches!(intent, Intent::Stop|Intent::Wait))
}

pub(crate) fn accepts(text: &str) -> bool {
    tool_command(text).is_ok()
}

// Only a complete, explicit width command can skip the named Use decision.
// In particular, bare Undo could refer to a previously verified toggle.
fn direct_resize(text: &str) -> bool {
    !text.contains('?')
        && matches!(
            tool_command(text),
            Ok(Intent::Wider | Intent::Narrower | Intent::UndoResize)
        )
}

#[cfg(test)]
fn parse(text: &str) -> Answer<Intent> {
    if text.len() > 192 || text.chars().any(char::is_control) {
        return Err(NO_MATCH);
    }
    let phrase = text
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .to_ascii_lowercase();
    let raw = phrase.strip_prefix("please ").unwrap_or(&phrase);
    if matches!(raw, "wait" | "hold on") {
        return Ok(Intent::Wait);
    }
    // A correction can only guide. Any other occurrence of "wait" cancels.
    let correction = raw
        .strip_prefix("wait, ")
        .or_else(|| raw.strip_prefix("wait "))
        .or_else(|| raw.strip_prefix("actually, "))
        .or_else(|| raw.strip_prefix("actually "))
        .unwrap_or(raw);
    if let Some(word) = correction
        .strip_prefix("the ")
        .and_then(|s| s.strip_suffix(" one"))
    {
        if (2..=32).contains(&word.len())
            && word.chars().all(|c| c.is_ascii_alphabetic())
            && !matches!(
                word,
                "stop"
                    | "cancel"
                    | "pause"
                    | "wait"
                    | "never"
                    | "not"
                    | "no"
                    | "don"
                    | "hold"
                    | "select"
                    | "other"
            )
        {
            return Ok(Intent::Correct(word.to_string()));
        }
    }
    let first = correction.split_whitespace().next().unwrap_or_default();
    if raw.split(|c: char| !c.is_alphanumeric()).any(|word| {
        matches!(word, "stop" | "cancel" | "pause" | "wait" | "never" | "don")
            || (matches!(word, "not" | "no")
                && (matches!(first, "no" | "not" | "do") || super::goal::action_verb(first)))
    }) {
        return Ok(Intent::Stop);
    }
    let raw = raw
        .strip_prefix("actually, ")
        .or_else(|| raw.strip_prefix("actually "))
        .unwrap_or(raw);
    match raw {
        "make the window wider" | "make it wider" | "wider" | "widen the window" => {
            Ok(Intent::Wider)
        }
        "make the window narrower" | "make it narrower" | "narrower" | "narrow the window" => {
            Ok(Intent::Narrower)
        }
        "undo" | "undo that" => Ok(Intent::Undo),
        "undo resize" => Ok(Intent::UndoResize),
        "select it" | "select that one" => Ok(Intent::SelectGuided),
        _ => {
            // Control names are literal. Stripping articles or a trailing "tab"
            // can silently redirect a requested action to another control.
            if let Some(name) = raw.strip_prefix("toggle ") {
                // An opposing pair can describe one control. Validate its
                // single object and pass the full literal label to resolution.
                let object = [
                    "show and hide ",
                    "hide and show ",
                    "expand and collapse ",
                    "collapse and expand ",
                ]
                .iter()
                .find_map(|prefix| name.strip_prefix(prefix));
                if !valid_target_name(object.unwrap_or(name))
                    || object.is_some_and(|s| s.split_whitespace().any(super::goal::action_verb))
                {
                    return Err(NO_MATCH);
                }
                return Ok(Intent::Toggle(name.into()));
            }
            if let Some(name) = raw
                .strip_prefix("switch to ")
                .or_else(|| raw.strip_prefix("select tab "))
            {
                if !valid_target_name(name) {
                    return Err(NO_MATCH);
                }
                return Ok(Intent::SelectTab(name.into()));
            }
            let (select, name) = if let Some(name) = raw.strip_prefix("select ") {
                (true, name)
            } else if let Some(name) = raw
                .strip_prefix("show me ")
                .or_else(|| raw.strip_prefix("find "))
            {
                (false, name)
            } else {
                return Err(NO_MATCH);
            };
            let name = name.strip_prefix("the ").unwrap_or(name);
            // Show resolves rows only. A request for a button or menu belongs
            // to Guide, never a row with the same text.
            if !select
                && matches!(
                    name.split_whitespace().next_back(),
                    Some("menu" | "button" | "checkbox" | "toolbar" | "tab")
                )
            {
                return Err(NO_MATCH);
            }
            if !valid_target_name(name) {
                return Err(NO_MATCH);
            }
            Ok(if select {
                Intent::Select(name.into())
            } else {
                Intent::Show(name.into())
            })
        }
    }
}

fn ordinal(name: &str) -> Option<usize> {
    match name {
        "first report" | "first row" => Some(0),
        "second report" | "second row" => Some(1),
        "third report" | "third row" => Some(2),
        "fourth report" | "fourth row" => Some(3),
        _ => None,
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
            && el.label.eq_ignore_ascii_case(query)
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

fn resize_target(w: &WindowInfo, intent: &Intent, undo: Option<&Inverse>) -> Answer<u32> {
    let width = w.bounds.width;
    if !width.is_finite() || width.fract() != 0.0 || !(320.0..=4096.0).contains(&width) {
        return Err("Unsupported window dimensions.");
    }
    let new = match intent {
        Intent::Wider => width as u32 + 80,
        Intent::Narrower => width as u32 - 80,
        Intent::Undo | Intent::UndoResize => {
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
    voice: bool,
}
impl Guard {
    fn active(&self) -> bool {
        self.alive.load(Ordering::Acquire) && self.started.elapsed() < MAX_LISTEN
    }
    fn cancel(&self) {
        self.alive.store(false, Ordering::Release);
        self.gate.interrupt(Interrupt::Stop);
    }
    fn valid(&self, g: u64) -> bool {
        self.active() && self.gate.generation() == g
    }

    // LocalSpeech serializes callbacks. A final Stop must revoke authority here,
    // before a later onset can supersede its queued event on a busy host.
    fn queue_speech(
        &self,
        tx: &mpsc::SyncSender<(u64, Instant, CommandEvent)>,
        event: CommandEvent,
    ) {
        if !self.active() {
            return;
        }
        let generation = match &event {
            CommandEvent::Onset | CommandEvent::Error(_) => self.gate.interrupt(Interrupt::Speech),
            CommandEvent::Final(text) if super::goal::interrupt(text) => {
                self.cancel();
                self.gate.generation()
            }
            _ => self.gate.generation(),
        };
        // Wake the receiver even for Stop. A full queue also fails closed.
        if tx.try_send((generation, Instant::now(), event)).is_err() {
            self.cancel();
        }
    }
}

#[derive(Default)]
struct VoiceTurns {
    onset: Option<(u64, Instant)>,
    guide_for: Option<u64>,
}
impl VoiceTurns {
    fn guided(&mut self, generation: u64) {
        self.guide_for = generation.checked_add(1);
    }

    // Only the utterance immediately after a completed guide may reuse its noun.
    // A missing or superseded correction consumes that opportunity too.
    fn begin(&mut self, generation: u64, when: Instant) -> bool {
        self.onset = Some((generation, when));
        self.guide_for.take() == Some(generation)
    }

    fn finish(&mut self, generation: u64) -> Answer<Instant> {
        self.onset
            .take()
            .filter(|(g, _)| *g == generation)
            .map(|(_, when)| when)
            .ok_or(STOPPED)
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
    target: WindowInfo,
    handoff: Option<(focus::Candidate, Option<WebviewWindow>)>,
    direct: Option<Instant>,
    spoken: Option<String>,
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
    fn check_direct(&self) -> Answer<()> {
        if let Some(onset) = self.direct {
            let Some((candidate, None)) = &self.handoff else {
                return Err(CHANGED);
            };
            candidate.check_direct(onset)?;
        }
        Ok(())
    }

    fn tell(&self, phase: &str, message: &str) {
        if self.guard.active() {
            tell(&self.app, self.token, phase, message)
        }
    }
    fn window(&self) -> Answer<WindowInfo> {
        Desktop
            .resolve_window(Scope::from(&self.target))
            .ok()
            .filter(|w| same_target(w, &self.target))
            .ok_or(CHANGED)
    }
    fn wait_focus(&self, g: u64) -> Answer<WindowInfo> {
        if self.direct.is_some() {
            // A spoken resize cannot wait for a lost window to return.
            self.check_direct()?;
            return Ok(self.target.clone());
        }
        if let Some((candidate, composer)) = &self.handoff {
            if !self.guard.valid(g) {
                return Err(STOPPED);
            }
            let valid = || self.guard.valid(g) && lock_session(&self.rt).current(self.token);
            let since = if let Some(composer) = composer {
                let since = candidate.yield_focus(composer, valid)?;
                let _ = self.app.emit_to("main", "symbol:yielded", self.token);
                since
            } else {
                // The native Use button never takes keyboard focus. Refuse
                // any mismatch instead of bringing a different window forward.
                candidate.confirm_foreground()?
            };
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
            if self.guard.voice {
                return Err(if w.is_focused {
                    RECENT_INPUT
                } else {
                    FOCUS_TARGET
                });
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    fn command(&self, intent: Intent, g: u64, onset: Option<Instant>) -> Answer<String> {
        let (previous, voice_lease) = {
            let mut s = lock_session(&self.rt);
            if !s.current(self.token) || !self.guard.valid(g) {
                return Err(STOPPED);
            }
            (
                s.guided.take(),
                s.handsfree.as_ref().map(handsfree::Run::lease),
            )
        };
        let w = self.wait_focus(g)?;
        let start = onset.unwrap_or_else(Instant::now);
        let safe = || {
            self.guard.valid(g)
                && if self.direct.is_some() {
                    voice_lease
                        .as_ref()
                        .is_some_and(handsfree::Lease::listening)
                } else {
                    voice_lease.as_ref().is_none_or(handsfree::Lease::current)
                }
                && self.review.as_ref().is_none_or(|r| r.fresh(Instant::now()))
                && (intent != Intent::SelectGuided
                    || previous
                        .as_ref()
                        .is_some_and(|r| r.is_fresh(Instant::now())))
                && untouched(start, native::physical_input_age_ms())
        };
        let mut undo_after = None;
        let mut hint = None;
        let (op, bounds, caption) = match &intent {
            Intent::Select(_) | Intent::Show(_) | Intent::Correct(_) | Intent::SelectGuided => {
                let rows = native::visible_rows(&w)?;
                let (name, bounds) =
                    reference::resolve(&intent, &w, &rows, previous.as_ref(), Instant::now())?;
                let (latest, binding) = native::row_target(&w, &name)?;
                if latest != bounds {
                    return Err(CHANGED);
                }
                if intent == Intent::SelectGuided
                    && !previous
                        .as_ref()
                        .is_some_and(|r| r.matches_item(binding, Instant::now()))
                {
                    return Err(reference::EXPIRED);
                }
                if intent.guides_only() {
                    hint = Some(Reference::new(&w, &name, &rows, binding, Instant::now()));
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
            Intent::Toggle(label) | Intent::SelectTab(label) => {
                let kind = if matches!(intent, Intent::Toggle(_)) {
                    ControlKind::Toggle
                } else {
                    ControlKind::Select
                };
                let controls = native::visible_controls(&w)?;
                let (el, state) = resolve_control(kind, label, &w, &controls)?;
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
                if let Some(review) = &self.review {
                    review.validate(&w, &el, state, after_state, Instant::now())?;
                }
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
            Intent::Undo => {
                let saved = lock_session(&self.rt).undo.clone();
                match saved {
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
            Intent::Wider | Intent::Narrower | Intent::UndoResize => {
                let width = resize_target(&w, &intent, lock_session(&self.rt).undo.as_ref())?;
                if self.direct.is_some() && (f64::from(width) - w.bounds.width).abs() != 80.0 {
                    return Err(CHANGED);
                }
                if !matches!(intent, Intent::UndoResize) {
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
            Intent::Stop | Intent::Wait => return Err(STOPPED),
        };
        let preview = intent.guides_only();
        if !safe() {
            return Err(STOPPED);
        }
        let mut mark = OverlayMark {
            revision: self.token,
            window_id: w.id,
            element_id: None,
            label: if preview {
                "Look here"
            } else {
                "Assist · move mouse to stop"
            }
            .into(),
            instruction: caption.clone(),
            bounds,
            color: self.color.clone(),
            badge: None,
        };
        overlay::show(&self.app, w.bounds, vec![mark.clone()])
            .map_err(|_| "Cannot show the target. Action cancelled.")?;
        trace("preview", self.token);
        let result = (|| {
            let delay = if preview {
                Duration::from_secs(2)
            } else {
                PREVIEW
            };
            let deadline = Instant::now() + delay;
            let mut refresh = Instant::now() + Duration::from_millis(60);
            while Instant::now() < deadline {
                if !safe() {
                    return Err(STOPPED);
                }
                if self.direct.is_some() && Instant::now() >= refresh {
                    self.check_direct()?;
                    refresh = Instant::now() + Duration::from_millis(60);
                } else if preview && Instant::now() >= refresh {
                    let fresh = self.window()?;
                    if !fresh.is_focused || fresh.bounds != w.bounds {
                        return Err(CHANGED);
                    }
                    let (updated, key) = native::row_target(&fresh, &caption)?;
                    if !hint
                        .as_ref()
                        .is_some_and(|r| r.matches_item(key, Instant::now()))
                    {
                        return Err(CHANGED);
                    }
                    if !safe() {
                        return Err(STOPPED);
                    }
                    if updated != mark.bounds {
                        mark.bounds = updated;
                        overlay::show(&self.app, w.bounds, vec![mark.clone()])
                            .map_err(|_| CHANGED)?;
                    }
                    refresh = Instant::now() + Duration::from_millis(60);
                }
                std::thread::sleep(Duration::from_millis(12));
            }
            if preview {
                let mut s = lock_session(&self.rt);
                if !safe() || !s.current(self.token) {
                    return Err(STOPPED);
                }
                s.guided = hint;
                return Ok(format!(
                    "Showing {caption}. Say or type “select it” within 30 seconds."
                ));
            }
            self.check_direct()?;
            let fresh = self.window()?;
            if !safe() || !fresh.is_focused || fresh.bounds != w.bounds {
                return Err(CHANGED);
            }
            match &op {
                SemanticOp::SelectRow { name, binding, .. } => {
                    if intent == Intent::SelectGuided {
                        let rows = native::visible_rows(&fresh)?;
                        if reference::resolve(
                            &intent,
                            &fresh,
                            &rows,
                            previous.as_ref(),
                            Instant::now(),
                        )?
                        .1 != bounds
                        {
                            return Err(CHANGED);
                        }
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
            let (id, view, permit) = {
                let mut s = lock_session(&self.rt);
                if !s.current(self.token) || s.issuing || !safe() || !self.guard.gate.resume(g) {
                    return Err(STOPPED);
                }
                let id = s.alloc_id();
                s.revision += 1;
                let view = View {
                    window: w.id,
                    revision: s.revision,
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
                s.issuing = true;
                (id, view, permit)
            };
            let _issue = IssuingGuard {
                rt: self.rt.clone(),
            };
            trace("permitted", self.token);
            let readback = SemanticDriver(|| {
                self.check_direct().is_ok() && safe() && self.guard.gate.can_dispatch(g)
            })
            .execute(permit);
            let mut s = lock_session(&self.rt);
            s.revision += 1;
            let after = View {
                revision: s.revision,
                ..view
            };
            let decision = s.controller.observe(id, after, readback.unwrap_or(Some(0)));
            trace(decision.as_str(), self.token);
            readback?;
            match decision {
                Decision::Verified => {
                    if matches!(
                        intent,
                        Intent::Wider
                            | Intent::Narrower
                            | Intent::Undo
                            | Intent::UndoResize
                            | Intent::Toggle(_)
                            | Intent::SelectTab(_)
                    ) {
                        s.undo = undo_after;
                    }
                    Ok(format!("Verified {caption}."))
                }
                Decision::Mismatch => Err("Readback did not match. Check the target."),
                _ => Err("Could not verify. Inspect the window and reconcile."),
            }
        })();
        overlay::hide(&self.app);
        result
    }
    fn clear_guide(&self) {
        let mut s = lock_session(&self.rt);
        if s.current(self.token) {
            s.guided = None;
        }
    }

    fn speech(&self) -> Answer<()> {
        let (tx, rx) = mpsc::sync_channel(24);
        let signals = self.guard.clone();
        let _handle = LocalSpeech::start(
            signals.alive.clone(),
            signals.started + MAX_LISTEN,
            move |event| signals.queue_speech(&tx, event),
        )?;
        self.tell(
            "listening",
            "On-device English active. Switch to the target window, then speak.",
        );
        let mut turns = VoiceTurns::default();
        while self.guard.active() {
            let (g, when, event) = match rx.recv_timeout(Duration::from_millis(150)) {
                Ok(value) => value,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Speech input closed."),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    self.window()?;
                    if !native::capabilities().accessibility
                        || native::physical_input_age_ms().is_none()
                    {
                        return Err("Required permission lost.");
                    }
                    continue;
                }
            };
            if !self.guard.valid(g) {
                continue;
            }
            match event {
                CommandEvent::Onset => {
                    if !turns.begin(g, when) {
                        self.clear_guide();
                    }
                    self.tell("listening", "Listening…")
                }
                CommandEvent::Transcribing => {
                    self.tell("listening", "Transcribing on this device…")
                }
                CommandEvent::Discarded => {
                    self.clear_guide();
                    self.tell(
                        "clarify",
                        "I couldn't make out a complete command. Please repeat.",
                    );
                }
                CommandEvent::Partial(text) => self.tell("listening", &text),
                CommandEvent::Error(err) => return Err(err),
                CommandEvent::Final(text) => {
                    if when.elapsed() > Duration::from_secs(2) {
                        return Err("Stale speech ignored.");
                    }
                    let since = turns.finish(g)?;
                    // This legacy scoped recognizer has no free-form command authority.
                    let intent = match tool_command(&text) {
                        Ok(intent) => intent,
                        Err(msg) => {
                            self.tell("clarify", msg);
                            continue;
                        }
                    };
                    if intent == Intent::Wait {
                        self.clear_guide();
                        self.tell("listening", "Paused. Say a fresh command or Stop.");
                        continue;
                    }
                    if intent == Intent::Stop {
                        return Ok(());
                    }
                    self.tell("preview", &text);
                    let guide = intent.guides_only();
                    match self.command(intent, g, Some(since)) {
                        Ok(message) => {
                            if guide {
                                turns.guided(g);
                            }
                            self.tell("verified", &message)
                        }
                        Err(_) if !self.guard.valid(g) => continue,
                        Err(msg) if recoverable_voice_error(msg) => self.tell("clarify", msg),
                        Err(msg) => return Err(msg),
                    }
                }
            }
        }
        Ok(())
    }
    fn run(self, typed: Option<Intent>) {
        let result = if let Some(intent) = typed {
            self.command(intent, self.guard.gate.generation(), self.direct)
        } else {
            self.speech().map(|()| "Local speech stopped.".to_string())
        };
        let mut s = lock_session(&self.rt);
        if !s.current(self.token) {
            return;
        }
        s.assist.take();
        if self.handoff.is_some() {
            s.feedback = Some((Instant::now(), result.is_ok()));
        }
        if result.is_err() || (self.guard.voice && self.spoken.is_none()) {
            s.guided = None;
        }
        drop(s);
        overlay::hide(&self.app);
        if let Some(text) = self.spoken {
            handsfree::result(&self.app, &self.rt, self.token, text, result);
            return;
        }
        match result {
            Ok(msg) => tell(&self.app, self.token, "done", &msg),
            Err(msg) => tell(&self.app, self.token, "error", msg),
        }
    }
}

#[tauri::command]
pub async fn local_voice_status(window: WebviewWindow) -> Answer<Option<&'static str>> {
    check_main(&window)?;
    Ok(LocalSpeech::unavailable())
}

fn check_platform(caps: &native::CapabilityReport, typed: Option<&Intent>) -> Answer<()> {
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
                Some(Intent::Wider | Intent::Narrower | Intent::Undo | Intent::UndoResize)
            ) =>
        {
            Ok(())
        }
        "windows" => Err("Windows Assist currently supports only Wider, Narrower and Undo resize."),
        _ => Err("Local Assist is unavailable on this platform."),
    }
}

#[tauri::command]
pub async fn start_assist(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    command: Option<String>,
    expected_turn: u64,
    review_turn: Option<u64>,
) -> Answer<u64> {
    check_main(&window)?;
    if command.is_none() {
        return Err("Use the main microphone to plan spoken tasks.");
    }
    start_local(
        &app,
        &state,
        Some(window),
        command,
        expected_turn,
        review_turn,
    )
}

pub(super) fn start_local(
    app: &AppHandle,
    state: &Runtime,
    window: Option<WebviewWindow>,
    command: Option<String>,
    expected_turn: u64,
    review_turn: Option<u64>,
) -> Answer<u64> {
    start(
        app,
        state,
        window,
        command,
        expected_turn,
        review_turn,
        None,
    )
}

fn start(
    app: &AppHandle,
    state: &Runtime,
    window: Option<WebviewWindow>,
    command: Option<String>,
    expected_turn: u64,
    review_turn: Option<u64>,
    direct: Option<Instant>,
) -> Answer<u64> {
    if smoke_requested() {
        return Err("Assist is disabled during smoke checks.");
    }
    let caps = native::capabilities();
    let typed = command.as_deref().map(tool_command).transpose();
    let native_voice = window.is_none();
    let mut s = lock_session(state);
    if native_voice && (s.handsfree.is_none() || command.is_none()) {
        return Err(STOPPED);
    }
    if !s.current(expected_turn) {
        return Err(STOPPED);
    }
    if let Some(onset) = direct {
        let text = command.as_deref().ok_or(STOPPED)?;
        if !native_voice
            || review_turn.is_some()
            || !direct_resize(text)
            || !s.bound_suggestion(expected_turn, text, onset)
        {
            return Err(STOPPED);
        }
    }
    let review = s.take_control_review(review_turn, command.as_deref())?;
    if !matches!(&typed, Ok(Some(Intent::SelectGuided))) {
        s.guided = None;
    }
    let typed = typed?;
    if matches!(typed, Some(Intent::Stop | Intent::Wait)) {
        return Err("Use Stop to cancel.");
    }
    check_platform(&caps, typed.as_ref())?;
    if (typed.is_none() && s.handsfree.is_some())
        || s.live.is_some()
        || s.assist.is_some()
        || s.capture.is_some()
    {
        return Err("End the other session and clear any captured image first.");
    }
    let (target, handoff) = if let Some(observation) = &s.last_observation {
        (observation.window.clone(), None)
    } else {
        let candidate = s.accept_suggestion(expected_turn, command.as_deref())?;
        (candidate.window().clone(), Some((candidate, window)))
    };
    let token = s.begin_assist_turn(expected_turn)?;
    let guard = Guard {
        alive: Arc::new(AtomicBool::new(true)),
        gate: InterruptGate::default(),
        started: Instant::now(),
        voice: typed.is_none() || native_voice,
    };
    let host = Host {
        app: app.clone(),
        rt: Arc::clone(state),
        token,
        target,
        handoff,
        direct,
        spoken: if native_voice { command } else { None },
        review,
        guard: guard.clone(),
        color: s.ink_color.clone(),
    };
    s.assist = Some(Run { guard, token });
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
            s.assist.take();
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
            voice: true,
        }
    }
    #[test]
    fn direct_resize_rejects_speech_and_accepts_only_canonical_operations() {
        assert_eq!(PREVIEW, Duration::from_millis(750));
        for text in ["wider", "narrower", "undo resize"] {
            assert!(direct_resize(text));
        }
        for text in [
            "Wider.",
            "Please make it narrower",
            "Widen the window",
            "Undo resize.",
        ] {
            assert!(!direct_resize(text), "{text}");
        }
        for text in [
            "Undo",
            "Undo that",
            "Wider?",
            "Make it wider and select it",
            "Don't make it wider",
            "Wait, narrower",
            "Open Pages",
            "Select it",
            "Show me the second report",
            "Toggle Show details",
            "Switch to Compact",
        ] {
            assert!(!direct_resize(text), "{text}");
        }
        assert!(resize_target(&target(), &Intent::UndoResize, None).is_err());
    }
    #[test]
    fn windows_assist_accepts_only_explicit_resize_with_stop() {
        let mut caps = native::CapabilityReport {
            platform: "windows",
            window_listing: true,
            accessibility: false,
            screen_capture: false,
            overlay: true,
            global_stop: true,
            input_post_allowed: false,
        };
        for command in ["Wider", "narrower", "undo resize"] {
            let intent = parse(command).unwrap();
            assert_eq!(check_platform(&caps, Some(&intent)), Ok(()));
        }
        for command in [
            "select it",
            "select Blue Report",
            "show me the second report",
            "the green one",
            "toggle Wrap to Page",
            "switch to General",
        ] {
            assert!(check_platform(&caps, Some(&parse(command).unwrap())).is_err());
        }
        assert!(check_platform(&caps, None).is_err());
        caps.global_stop = false;
        assert!(check_platform(&caps, Some(&Intent::Wider)).is_err());
        caps.platform = "macos";
        caps.global_stop = true;
        assert!(check_platform(&caps, Some(&Intent::Wider)).is_err());
        caps.accessibility = true;
        assert_eq!(check_platform(&caps, None), Ok(()));
    }
    #[test]
    fn distinct_guide_and_act_and_bounded_grammar() {
        assert_eq!(
            parse("Show me the second report."),
            Ok(Intent::Show("second report".into()))
        );
        assert_eq!(
            parse("Actually, select the Blue Report."),
            Ok(Intent::Select("blue report".into()))
        );
        assert_eq!(ordinal("second report"), Some(1));
        assert_eq!(parse("Undo that!"), Ok(Intent::Undo));
        assert_eq!(parse("Undo resize"), Ok(Intent::UndoResize));
        assert_eq!(
            parse("Toggle Wrap to Page."),
            Ok(Intent::Toggle("wrap to page".into()))
        );
        assert_eq!(
            parse("Switch to the General tab"),
            Ok(Intent::SelectTab("the general tab".into()))
        );
        assert_eq!(
            parse("Select tab Appearance"),
            Ok(Intent::SelectTab("appearance".into()))
        );
        for raw in [
            "send mail",
            "select ../files",
            "select A and B",
            "toggle A and B",
            "switch to ../etc",
            "wider then undo",
            "open payroll",
            "click 5 5",
            "resize 3500",
            "delete files",
            "select file\nrun",
        ] {
            assert!(parse(raw).is_err(), "{raw}")
        }
        assert_eq!(parse("Wait."), Ok(Intent::Wait));
        for raw in [
            "stop",
            "never select it",
            "select Blue Report, wait",
            "cancel",
            "do not make it wider",
            "don't make it wider",
        ] {
            assert_eq!(parse(raw), Ok(Intent::Stop))
        }
    }
    #[test]
    fn undo_requires_verified_size_and_matching_scope() {
        let mut w = target();
        assert_eq!(resize_target(&w, &Intent::Wider, None), Ok(660));
        let receipt = Inverse::Resize {
            before: w.clone(),
            width: 660,
        };
        assert!(resize_target(&w, &Intent::Undo, None).is_err());
        w.bounds.width = 660.;
        assert_eq!(resize_target(&w, &Intent::Undo, Some(&receipt)), Ok(580));
        assert_eq!(
            resize_target(&w, &Intent::UndoResize, Some(&receipt)),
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
        assert!(resize_target(&w, &Intent::UndoResize, Some(&toggle_receipt)).is_err());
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
            assert!(resize_target(&bad, &Intent::Undo, Some(&receipt)).is_err())
        }
        w.bounds.width = 4096.;
        assert!(resize_target(&w, &Intent::Wider, None).is_err())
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
            resolve_control(ControlKind::Toggle, "wrap to page", &w, &controls),
            Ok((checkbox.clone(), 0))
        );
        assert_eq!(
            resolve_control(ControlKind::Select, "general", &w, &controls),
            Ok((tab.clone(), 0))
        );
        assert_eq!(
            resolve_control(ControlKind::Toggle, "general", &w, &controls),
            Err(CONTROL_MISSING)
        );
        assert_eq!(
            resolve_control(ControlKind::Toggle, "delete", &w, &controls),
            Err(CONTROL_MISSING)
        );
        let duplicate = vec![
            (make("ax:1", "AXCheckBox", "Show", true), 0),
            (make("ax:4", "AXCheckBox", "show", true), 1),
        ];
        assert_eq!(
            resolve_control(ControlKind::Toggle, "show", &w, &duplicate),
            Err(CONTROL_AMBIGUOUS)
        );
        assert_eq!(
            hint_for_element(&checkbox).as_deref(),
            Some("toggle Wrap to Page")
        );
        assert_eq!(hint_for_element(&tab).as_deref(), Some("switch to General"));
        assert_eq!(
            parse("switch to General tab"),
            Ok(Intent::SelectTab("general tab".into()))
        );
        assert_eq!(
            parse("toggle The details"),
            Ok(Intent::Toggle("the details".into()))
        );
        assert_eq!(
            hint_for_element(&make("ax:5", "AXCheckBox", "Show details.", true)),
            None
        );
        assert_eq!(hint_for_element(&button), None);
        assert_eq!(
            hint_for_element(&make("ax:5", "AXCheckBox", "Stop now", true)),
            None
        );
    }
    #[test]
    fn final_stop_cannot_be_superseded_while_the_host_is_busy() {
        for capacity in [1, 8] {
            let g = guard();
            let (tx, rx) = mpsc::sync_channel(capacity);
            g.queue_speech(&tx, CommandEvent::Onset);
            let pending = g.gate.generation();
            assert!(g.gate.resume(pending));
            // Delay the receiver until after the next utterance. With capacity
            // one, even the Stop event itself cannot fit in the queue.
            g.queue_speech(&tx, CommandEvent::Final("Stop.".into()));
            assert!(!g.active());
            assert!(!g.gate.can_dispatch(pending));
            g.queue_speech(&tx, CommandEvent::Onset);
            g.queue_speech(&tx, CommandEvent::Final("wider".into()));
            assert!(rx.try_iter().all(|(generation, _, _)| !g.valid(generation)));
        }
    }

    #[test]
    fn a_skipped_correction_cannot_reuse_the_older_guide() {
        let g = guard();
        let (tx, rx) = mpsc::sync_channel(8);
        let mut turns = VoiceTurns::default();
        g.queue_speech(&tx, CommandEvent::Onset);
        let (blue, when, _) = rx.try_recv().unwrap();
        assert!(!turns.begin(blue, when));
        assert_eq!(turns.finish(blue), Ok(when));
        turns.guided(blue);

        // A partial "Wait" can still become a read-only correction.
        g.queue_speech(&tx, CommandEvent::Onset);
        g.queue_speech(&tx, CommandEvent::Partial("Wait".into()));
        g.queue_speech(&tx, CommandEvent::Final("Wait, the green one.".into()));
        assert!(g.active());
        g.queue_speech(&tx, CommandEvent::Onset);
        g.queue_speech(&tx, CommandEvent::Final("Select it.".into()));
        let mut current = rx
            .try_iter()
            .filter(|(generation, _, _)| g.valid(*generation));
        let (select, when, event) = current.next().unwrap();
        assert_eq!(event, CommandEvent::Onset);
        assert!(!turns.begin(select, when));
        assert_eq!(turns.finish(select), Ok(when));

        // A fresh guide is available to exactly one consecutive utterance.
        turns.guided(select);
        assert!(turns.begin(select + 1, when));
        assert!(!turns.begin(select + 2, when));
        assert_eq!(turns.finish(select + 1), Err(STOPPED));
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
    fn voice_recovery_distinguishes_clarifications_from_terminal_failures() {
        for recoverable in [
            NO_MATCH,
            FOCUS_TARGET,
            RECENT_INPUT,
            CONTROL_MISSING,
            CONTROL_AMBIGUOUS,
            reference::CLARIFY,
            reference::EXPIRED,
            reference::MISSING,
        ] {
            assert!(recoverable_voice_error(recoverable), "{recoverable}");
        }
        for fatal in [
            CHANGED,
            STOPPED,
            "Required permission lost.",
            "Could not verify. Inspect the window and reconcile.",
        ] {
            assert!(!recoverable_voice_error(fatal), "{fatal}");
        }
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
                .arm_action(id, Mode::Act, view, 1, "resize")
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
