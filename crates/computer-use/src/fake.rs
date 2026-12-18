//! Deterministic twin of SemanticDriver. The receipt is derived from a
//! second observation, independent of the operation and dispatch log.
use crate::{
    FakeBackend, InputActuator, Scope, SemanticAction, SemanticOp, SemanticSurface, UiElement,
    WindowObservation,
};
use skydive_controller::ActionPermit;
use std::collections::HashMap;

mod surface;

#[derive(Default)]
pub struct FakeDesktop {
    frame: Option<(WindowObservation, crate::CapturedFrame)>,
    pub backend: FakeBackend,
    pub state: HashMap<Scope, FakeWindow>,
    pub issued: Vec<u64>,
    pub lose_readback: bool,
}

/// Element and document IDs are local to a process and window.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct FakeWindow {
    pub buffers: HashMap<u64, (Vec<u16>, (usize, usize))>,
    pub values: HashMap<String, f64>,
    pub selected: Option<String>,
}

const STALE: &str = "Invalid fixture target.";
type Receipt = Result<Option<u64>, &'static str>;

fn unique(obs: &WindowObservation, matches: impl Fn(&UiElement) -> bool) -> Option<&UiElement> {
    let mut hits = obs.elements.iter().filter(|e| matches(e));
    let el = hits.next()?;
    let b = el.bounds;
    let w = obs.window.bounds;
    (el.enabled
        && b.is_valid()
        && b.x >= w.x
        && b.y >= w.y
        && b.x + b.width <= w.x + w.width
        && b.y + b.height <= w.y + w.height
        && hits.next().is_none())
    .then_some(el)
}

fn control<'a>(obs: &'a WindowObservation, id: &str) -> Option<&'a UiElement> {
    let mut labels = std::collections::HashSet::new();
    for el in &obs.elements {
        if crate::control_kind(&el.role).is_some() && !labels.insert(el.label.to_ascii_lowercase())
        {
            return None;
        }
    }
    unique(obs, |el| el.id == id)
}

// The fake uses decimal file and document identities, never coordinates as identity.
fn draft(obs: &WindowObservation) -> Option<(u64, crate::Rect)> {
    let el = unique(obs, |e| e.role == "DraftBuffer")?;
    let id = el.id.parse::<u64>().ok()?;
    (el.id == id.to_string() && unique(obs, |e| e.id == el.id).is_some()).then_some((id, el.bounds))
}

fn row<'a>(
    obs: &'a WindowObservation,
    name: &str,
    bounds: crate::Rect,
    binding: u64,
) -> Option<&'a UiElement> {
    let found = unique(obs, |e| {
        e.role == "AXRow" && e.label.eq_ignore_ascii_case(name)
    })?;
    (binding != 0
        && found.id == binding.to_string()
        && found.bounds == bounds
        && !name.trim().is_empty()
        && !name.chars().any(char::is_control)
        && unique(obs, |e| e.id == found.id).is_some())
    .then_some(found)
}

impl InputActuator for FakeDesktop {
    type Op = SemanticAction;
    type Receipt = Receipt;
    fn execute(&mut self, permit: ActionPermit<Self::Op>) -> Receipt {
        self.dispatch(permit, |_| {})
    }
}

impl FakeDesktop {
    /// Read the synthetic surface in percentage units. As on device, reject
    /// a stale, ambiguous, non-vertical or already exhausted target.
    pub fn read_scroll(
        &self,
        window: &crate::WindowInfo,
        id: &str,
        down: bool,
    ) -> Result<crate::Scroll, &'static str> {
        let scope = Scope::from(window);
        let obs = self.snapshot(scope, 0)?;
        obs.check_disclosure()?;
        if !window.is_focused || !obs.semantic_available || &obs.window != window {
            return Err(STALE);
        }
        let op = crate::Scroll {
            element: unique(&obs, |el| el.id == id).ok_or(STALE)?.clone(),
            down,
            before: *self
                .state
                .get(&scope)
                .and_then(|s| s.values.get(id))
                .ok_or(STALE)?,
            min: 0.,
            max: 100.,
        };
        op.next().ok_or(STALE)?;
        Ok(op)
    }

    fn dispatch(
        &mut self,
        permit: ActionPermit<SemanticAction>,
        after_write: impl FnOnce(&mut Self),
    ) -> Receipt {
        let id = permit.id();
        let view = permit.view();
        let SemanticAction { window, op } = permit.into_operation();
        let scope = Scope::from(&window);
        let obs = self.backend.snapshot(scope, view.revision)?;
        if self.backend.escape
            || view.window != scope.id
            || obs.revision != view.revision
            || !window.is_focused
            || obs.window != window
            || self.issued.contains(&id)
            || (!obs.semantic_available
                && !matches!(
                    op,
                    SemanticOp::Resize { .. }
                        | SemanticOp::PressKey(_)
                        | SemanticOp::TypeText(_)
                        | SemanticOp::ClickPoint(_)
                        | SemanticOp::RightClickPoint(_)
                        | SemanticOp::DragPoint(_)
                ))
        {
            return Err(STALE);
        }
        obs.check_disclosure()?;
        let revision = view.revision.checked_add(1).ok_or(STALE)?;
        let frame = self
            .backend
            .observations
            .iter_mut()
            .find(|o| o.window == window)
            .ok_or(STALE)?;
        let state = self.state.entry(scope).or_default();
        match &op {
            SemanticOp::Edit(edit) => {
                let buffer = state.buffers.get_mut(&edit.before.document).ok_or(STALE)?;
                if !edit.allowed(&window)
                    || buffer.0 != edit.before.text
                    || buffer.1 != edit.before.selection
                    || draft(&obs) != Some((edit.before.document, edit.bounds()))
                {
                    return Err(STALE);
                }
                // Apply only the bound range. Verification computes the expected
                // whole document separately, including the UTF-16 caret.
                let (start, end) = edit.range;
                buffer
                    .0
                    .splice(start..end, edit.replacement.iter().copied());
                let caret = start + edit.replacement.len();
                buffer.1 = (caret, caret);
            }
            SemanticOp::Press(el) => {
                if crate::press::review(&obs, &window, &el.id)? != *el
                    || state.values.get(&el.id) != Some(&0.)
                {
                    return Err(STALE);
                }
                state.values.insert(el.id.clone(), 1.);
            }
            SemanticOp::FocusField(el) => {
                if crate::input::focus_review(&obs, &window, &el.id)? != *el {
                    return Err(STALE);
                }
                state.values.insert(format!("focus:{}", el.id), 1.);
            }
            SemanticOp::PressKey(chord) => {
                let parsed = crate::keys::KeyPress::parse(&chord.key, &chord.modifiers)
                    .map_err(|_| STALE)?;
                state
                    .values
                    .insert(format!("key:{}", parsed.display_chord()), 1.);
            }
            SemanticOp::TypeText(input) => {
                let parsed =
                    crate::input::TextInput::parse(&input.text, input.submit).map_err(|_| STALE)?;
                state.values.insert(
                    format!("typed:{}:{}", parsed.text, u8::from(parsed.submit)),
                    1.,
                );
            }
            SemanticOp::ClickPoint(click) => {
                let parsed = crate::input::PointClick::parse(click.x, click.y, click.double_click)
                    .map_err(|_| STALE)?;
                parsed.screen_point(window.bounds).ok_or(STALE)?;
                parsed.check_observation(&obs).map_err(|_| STALE)?;
                state.values.insert(
                    format!(
                        "click:{}:{}:{}",
                        parsed.x,
                        parsed.y,
                        u8::from(parsed.double_click)
                    ),
                    1.,
                );
            }
            SemanticOp::RightClickPoint(click) => {
                let parsed =
                    crate::input::RightClick::parse(click.x, click.y).map_err(|_| STALE)?;
                parsed.screen_point(window.bounds).ok_or(STALE)?;
                parsed.check_observation(&obs).map_err(|_| STALE)?;
                state
                    .values
                    .insert(format!("rclick:{}:{}", parsed.x, parsed.y), 1.);
            }
            SemanticOp::DragPoint(drag) => {
                let parsed =
                    crate::input::PointDrag::parse(drag.from_x, drag.from_y, drag.to_x, drag.to_y)
                        .map_err(|_| STALE)?;
                parsed.screen_points(window.bounds).ok_or(STALE)?;
                parsed.check_observation(&obs).map_err(|_| STALE)?;
                state.values.insert(
                    format!(
                        "drag:{}:{}:{}:{}",
                        parsed.from_x, parsed.from_y, parsed.to_x, parsed.to_y
                    ),
                    1.,
                );
            }
            SemanticOp::InvokeElement {
                element_id,
                role,
                label,
                bounds,
                before_state,
            } => {
                let el = control(&obs, element_id).ok_or(STALE)?;
                if el.role != *role
                    || el.label != *label
                    || el.bounds != *bounds
                    || state.values.get(element_id) != Some(&(*before_state as f64))
                    || (*before_state == 1
                        && crate::control_kind(role) == Some(crate::ControlKind::Select))
                {
                    return Err(STALE);
                }
                state
                    .values
                    .insert(element_id.clone(), (1 - before_state) as f64);
            }
            SemanticOp::Scroll(scroll) => {
                let key = &scroll.element.id;
                if unique(&obs, |e| e.id == *key) != Some(&scroll.element)
                    || state.values.get(key) != Some(&scroll.before)
                {
                    return Err(STALE);
                }
                state
                    .values
                    .insert(key.clone(), scroll.next().ok_or(STALE)?);
            }
            SemanticOp::Resize { width } => {
                if !crate::semantic::allowed_size(window.bounds, *width) {
                    return Err(STALE);
                }
                frame.window.bounds.width = f64::from(*width);
            }
            SemanticOp::SelectRow {
                name,
                bounds,
                binding,
            } => {
                let item = row(&obs, name, *bounds, *binding).ok_or(STALE)?;
                if state.selected.as_ref() == Some(&item.id) {
                    return Err(STALE);
                }
                state.selected = Some(item.id.clone());
            }
        }
        self.frame = None;
        frame.revision = revision;
        self.issued.push(id);
        after_write(self);
        if self.lose_readback {
            return Ok(None);
        }
        let Ok(after) = self.backend.snapshot(scope, revision) else {
            return Ok(None);
        };
        let mut expected = window;
        if let SemanticOp::Resize { width } = &op {
            expected.bounds.width = f64::from(*width);
        }
        if after.revision <= view.revision
            || after.check_disclosure().is_err()
            || after.window != expected
            || after.semantic_available != obs.semantic_available
        {
            return Ok(None);
        }
        Ok(self.readback(&after, &op))
    }

    fn readback(&self, after: &WindowObservation, op: &SemanticOp) -> Option<u64> {
        let state = self.state.get(&Scope::from(&after.window))?;
        let value = |id: &str| state.values.get(id).copied();
        match op {
            SemanticOp::Edit(edit) => {
                let (document, bounds) = draft(after)?;
                let (text, selection) = state.buffers.get(&document)?;
                edit.verified(&crate::buffer::Snapshot {
                    text: text.clone(),
                    selection: *selection,
                    document,
                    bounds,
                })
            }
            SemanticOp::Scroll(scroll) => {
                let mut observed = scroll.clone();
                observed.element = unique(after, |el| el.id == scroll.element.id)?.clone();
                observed.before = value(&observed.element.id)?;
                scroll.verified(&observed)
            }
            SemanticOp::InvokeElement {
                element_id,
                role,
                label,
                bounds,
                before_state,
            } => {
                let el = control(after, element_id)?;
                (el.role == *role && el.label == *label && el.bounds == *bounds).then_some(())?;
                (value(element_id)? == (1 - before_state) as f64).then_some(1)
            }
            SemanticOp::Press(el) => (crate::press::review(after, &after.window, &el.id).ok()?
                == *el
                && value(&el.id)? == 1.)
                .then_some(1),
            SemanticOp::FocusField(el) => {
                (crate::input::focus_review(after, &after.window, &el.id).ok()? == *el
                    && value(&format!("focus:{}", el.id))? == 1.)
                    .then_some(1)
            }
            SemanticOp::PressKey(chord) => {
                let parsed = crate::keys::KeyPress::parse(&chord.key, &chord.modifiers).ok()?;
                (value(&format!("key:{}", parsed.display_chord()))? == 1.).then_some(1)
            }
            SemanticOp::TypeText(input) => {
                let parsed = crate::input::TextInput::parse(&input.text, input.submit).ok()?;
                (value(&format!(
                    "typed:{}:{}",
                    parsed.text,
                    u8::from(parsed.submit)
                ))? == 1.)
                    .then_some(1)
            }
            SemanticOp::ClickPoint(click) => {
                let parsed =
                    crate::input::PointClick::parse(click.x, click.y, click.double_click).ok()?;
                (value(&format!(
                    "click:{}:{}:{}",
                    parsed.x,
                    parsed.y,
                    u8::from(parsed.double_click)
                ))? == 1.)
                    .then_some(1)
            }
            SemanticOp::RightClickPoint(click) => {
                let parsed = crate::input::RightClick::parse(click.x, click.y).ok()?;
                (value(&format!("rclick:{}:{}", parsed.x, parsed.y))? == 1.).then_some(1)
            }
            SemanticOp::DragPoint(drag) => {
                let parsed =
                    crate::input::PointDrag::parse(drag.from_x, drag.from_y, drag.to_x, drag.to_y)
                        .ok()?;
                (value(&format!(
                    "drag:{}:{}:{}:{}",
                    parsed.from_x, parsed.from_y, parsed.to_x, parsed.to_y
                ))? == 1.)
                    .then_some(1)
            }
            SemanticOp::SelectRow {
                name,
                bounds,
                binding,
            } => {
                let target = row(after, name, *bounds, *binding)?;
                let matched = state.selected.as_ref() == Some(&target.id);
                // Finder can report a definitive mismatch. Explorer treats a
                // different Shell selection as unresolved after Select.
                if cfg!(windows) {
                    matched.then_some(1)
                } else {
                    Some(u64::from(matched))
                }
            }
            SemanticOp::Resize { .. } => Some(1), // entire window compared above
        }
    }
}

#[cfg(test)]
mod tests;
