//! Deterministic twin for the same permit and readback boundary as
//! SemanticDriver. Mutable state and the dispatch log remain independent.
use crate::{FakeBackend, InputActuator, Scope, SemanticAction, SemanticOp, SemanticSurface};
use skydive_controller::ActionPermit;
use std::collections::HashMap;

#[derive(Default)]
pub struct FakeDesktop {
    pub backend: FakeBackend,
    pub buffers: HashMap<u64, (Vec<u16>, (usize, usize))>,
    pub values: HashMap<String, f64>,
    pub issued: Vec<u64>,
    pub lose_readback: bool,
}

impl InputActuator for FakeDesktop {
    type Op = SemanticAction;
    type Receipt = Result<Option<u64>, &'static str>;

    fn execute(&mut self, permit: ActionPermit<Self::Op>) -> Self::Receipt {
        const STALE: &str = "Invalid fixture target.";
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
        {
            return Err(STALE);
        }
        let actual = match &op {
            SemanticOp::Edit(edit) => {
                let buffer = self.buffers.get_mut(&edit.before.document).ok_or(STALE)?;
                if buffer.0 != edit.before.text || buffer.1 != edit.before.selection {
                    return Err(STALE);
                }
                let after = edit.expected();
                *buffer = (after.text.clone(), after.selection);
                edit.verified(&after) == Some(1)
            }
            SemanticOp::Press(el) => {
                if self.backend.resolve(scope, &el.id).as_ref() != Some(el)
                    || self.values.get(&el.id) != Some(&0.)
                {
                    return Err(STALE);
                }
                self.values.insert(el.id.clone(), 1.);
                self.values.get(&el.id) == Some(&1.)
            }
            SemanticOp::InvokeElement {
                element_id,
                role,
                label,
                bounds,
                before_state,
            } => {
                let el = self.backend.resolve(scope, element_id).ok_or(STALE)?;
                if !el.enabled
                    || el.role != *role
                    || el.label != *label
                    || el.bounds != *bounds
                    || self.values.get(element_id) != Some(&(*before_state as f64))
                    || (*before_state == 1
                        && crate::control_kind(role) == Some(crate::ControlKind::Select))
                {
                    return Err(STALE);
                }
                let expected = (1 - before_state) as f64;
                self.values.insert(element_id.clone(), expected);
                self.values.get(element_id) == Some(&expected)
            }
            SemanticOp::Scroll(scroll) => {
                let key = &scroll.element.id;
                if self.backend.resolve(scope, key).as_ref() != Some(&scroll.element)
                    || self.values.get(key) != Some(&scroll.before)
                {
                    return Err(STALE);
                }
                self.values.insert(key.clone(), scroll.next().ok_or(STALE)?);
                let mut after = scroll.clone();
                after.before = self.values[key];
                scroll.verified(&after) == Some(1)
            }
            SemanticOp::Resize { width } => {
                if !(320..=4096).contains(width)
                    || (f64::from(*width) - window.bounds.width).abs() != 80.
                {
                    return Err(STALE);
                }
                self.backend
                    .observations
                    .iter_mut()
                    .find(|o| o.window == window)
                    .ok_or(STALE)?
                    .window
                    .bounds
                    .width = f64::from(*width);
                self.backend.snapshot(scope, 0)?.window.bounds.width == f64::from(*width)
            }
            SemanticOp::SelectRow {
                name,
                bounds,
                binding,
            } => {
                let mut hits = obs
                    .elements
                    .iter()
                    .filter(|e| e.label == *name && e.role == "AXRow");
                let row = hits.next().ok_or(STALE)?;
                if !row.enabled
                    || hits.next().is_some()
                    || row.bounds != *bounds
                    || *binding == 0
                    || row.id != binding.to_string()
                {
                    return Err(STALE);
                }
                self.backend.selected = Some(row.id.clone());
                self.backend.selected.as_ref() == Some(&row.id)
            }
        };
        self.issued.push(id);
        if let Some(frame) = self
            .backend
            .observations
            .iter_mut()
            .find(|o| Scope::from(&o.window) == scope)
        {
            frame.revision += 1;
        }
        Ok((!self.lose_readback).then_some(u64::from(actual)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Rect, Scroll, UiElement, WindowInfo, WindowObservation};
    use skydive_controller::{Controller, Decision, Mode, View};

    #[test]
    fn scroll_tab_press_and_edit_have_one_shot_cancellation_stale_and_unknown_semantics() {
        for kind in 0..4 {
            let tab = kind == 0;
            for mode in 0..6 {
                let bounds = Rect {
                    x: 0.,
                    y: 0.,
                    width: 720.,
                    height: 480.,
                };
                let window = WindowInfo {
                    id: 7,
                    pid: 8,
                    app_name: "Example".into(),
                    title: "Test".into(),
                    is_focused: true,
                    bounds,
                };
                let item = UiElement {
                    id: "item".into(),
                    role: match kind {
                        0 => "TabItem",
                        1 => "ScrollBar",
                        2 => "Button",
                        _ => "DraftBuffer",
                    }
                    .into(),
                    enabled: true,
                    bounds: Rect {
                        width: 16.,
                        ..bounds
                    },
                    value: None,
                    label: if kind == 2 { "View" } else { "General" }.into(),
                };
                let mut fake = FakeDesktop::default();
                fake.values.insert(item.id.clone(), 0.);
                fake.backend.observations.push(WindowObservation {
                    window: window.clone(),
                    revision: 1,
                    elements: vec![item.clone()],
                    cursor: None,
                    captured_at_ms: 1,
                    semantic_available: true,
                });
                let op = if kind == 3 {
                    let state = crate::buffer::Snapshot {
                        document: 9,
                        text: "old".encode_utf16().collect(),
                        selection: (0, 3),
                        bounds,
                    };
                    fake.buffers
                        .insert(9, (state.text.clone(), state.selection));
                    SemanticOp::Edit(
                        crate::buffer::Edit::bind(
                            &window,
                            state,
                            crate::buffer::Mode::ReplaceSelection,
                            "new",
                        )
                        .unwrap(),
                    )
                } else if kind == 2 {
                    SemanticOp::Press(item)
                } else if tab {
                    SemanticOp::InvokeElement {
                        element_id: item.id,
                        role: item.role,
                        label: item.label,
                        bounds: item.bounds,
                        before_state: 0,
                    }
                } else {
                    SemanticOp::Scroll(Scroll {
                        element: item,
                        down: true,
                        before: 0.,
                        min: 0.,
                        max: 100.,
                    })
                };
                let mut c = Controller::default();
                let view = View {
                    window: 7,
                    revision: 1,
                    target: 8,
                };
                let ticket = c
                    .arm_action(1, Mode::Act, view, 1, SemanticAction { window, op })
                    .unwrap();
                let permit = c.authorize(ticket, view).unwrap();
                match mode {
                    0 => fake.backend.escape = true,
                    1 => fake.backend.observations[0].window.pid += 1,
                    2 if kind == 3 => fake.buffers.get_mut(&9).unwrap().1 = (1, 2),
                    2 => fake.backend.observations[0].elements[0].id = "decoy".into(),
                    3 => fake.backend.observations[0].revision += 1,
                    4 => fake.lose_readback = true,
                    _ => {}
                }
                let read = fake.execute(permit);
                if mode < 4 {
                    assert!(read.is_err() && fake.issued.is_empty());
                    continue;
                }
                assert_eq!(fake.issued, [1]);
                let result = c.observe(
                    1,
                    View {
                        revision: 2,
                        ..view
                    },
                    read.unwrap(),
                );
                if mode == 4 {
                    assert_eq!(result, Decision::Unknown);
                    assert!(!c.arm(2, Mode::Act, view, 1));
                } else {
                    assert_eq!(result, Decision::Verified);
                }
            }
        }
    }
}
