//! Fast offline second-opinion observation decider.
//!
//! Inspired by Freefall's `decide/local.py`, this zero-latency, zero-network
//! decider tracks privacy-safe structural window digests across multi-step
//! tasks so the planner gets immediate deterministic feedback when:
//! 1. A newly opened transient top-layer (`dialog`, `sheet`, `popover`, `menu`)
//!    appears after an action (preventing blind clicks behind modals).
//! 2. An interactive action completes at the OS input layer without changing
//!    any visible window title, control set, or control state (preventing
//!    repeated dead clicks before hitting the 3-strike circuit breaker).
use crate::{
    agent::WindowTool,
    native::{top_layer_of_id, UiElement, WindowObservation},
};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[derive(Clone, Debug, Default)]
pub(crate) struct ObservationTracker {
    last_digest: Option<u64>,
    last_layers: Vec<String>,
    stagnant_streak: u8,
    latest_note: Option<String>,
}

fn is_binary_or_select_role(role: &str) -> bool {
    matches!(
        role,
        "AXCheckBox"
            | "AXRadioButton"
            | "AXTab"
            | "AXTabButton"
            | "AXPopUpButton"
            | "AXSlider"
            | "CheckBox"
            | "RadioButton"
            | "TabItem"
    )
}

fn structure_digest(obs: &WindowObservation) -> u64 {
    let mut h = DefaultHasher::new();
    obs.window.title.hash(&mut h);
    obs.window.bounds.width.to_bits().hash(&mut h);
    obs.window.bounds.height.to_bits().hash(&mut h);
    obs.elements.len().hash(&mut h);
    for el in obs.elements.iter().take(160) {
        el.id.hash(&mut h);
        el.role.hash(&mut h);
        el.label.hash(&mut h);
        el.enabled.hash(&mut h);
        if is_binary_or_select_role(&el.role) {
            el.value.as_deref().unwrap_or("").hash(&mut h);
        }
    }
    h.finish()
}

pub(crate) fn modal_signature(elements: &[UiElement]) -> Vec<String> {
    let mut sig: Vec<String> = elements
        .iter()
        .filter(|e| matches!(top_layer_of_id(&e.id), Some("dialog" | "sheet")))
        .take(24)
        .map(|e| format!("{}:{}", e.id, e.label))
        .collect();
    sig.sort();
    sig
}

fn active_top_layers(elements: &[UiElement]) -> Vec<(&'static str, Vec<String>)> {
    let mut out: Vec<(&'static str, Vec<String>)> = Vec::new();
    for kind in ["dialog", "sheet", "popover", "menu"] {
        let labels: Vec<String> = elements
            .iter()
            .filter(|e| top_layer_of_id(&e.id) == Some(kind) && !e.label.trim().is_empty())
            .take(6)
            .map(|e| {
                if e.enabled {
                    format!("{:?}", e.label)
                } else {
                    format!("{:?} (disabled)", e.label)
                }
            })
            .collect();
        if !labels.is_empty() {
            out.push((kind, labels));
        }
    }
    out
}

fn expects_visible_state_change(tool: &WindowTool) -> bool {
    matches!(
        tool,
        WindowTool::Press { .. }
            | WindowTool::ClickPoint { .. }
            | WindowTool::RightClickPoint { .. }
            | WindowTool::PressKey { .. }
            | WindowTool::SelectTab { .. }
            | WindowTool::Toggle { .. }
            | WindowTool::Batch { .. }
    )
}

impl ObservationTracker {
    /// Record the initial baseline observation before any step executes.
    pub(crate) fn seed(&mut self, obs: &WindowObservation) {
        if self.last_digest.is_none() {
            self.last_digest = Some(structure_digest(obs));
            self.last_layers = active_top_layers(&obs.elements)
                .into_iter()
                .map(|(k, v)| format!("{k}:{}", v.join(",")))
                .collect();
        }
    }

    /// Compare a fresh post-step observation against the prior structural digest
    /// and update `latest_note` with any actionable second-opinion guidance.
    pub(crate) fn observe(&mut self, obs: &WindowObservation, last_tool: Option<&WindowTool>) {
        let digest = structure_digest(obs);
        let layers = active_top_layers(&obs.elements);
        let layer_keys: Vec<String> = layers
            .iter()
            .map(|(k, v)| format!("{k}:{}", v.join(",")))
            .collect();

        let new_layer = layers
            .iter()
            .zip(layer_keys.iter())
            .find(|(_, key)| !self.last_layers.contains(key));

        let mut notes = Vec::new();
        if let Some(((kind, controls), _)) = new_layer {
            self.stagnant_streak = 0;
            notes.push(format!(
                "Observation check: a new open {kind} appeared with controls [{}]; address or dismiss it before acting on background controls.",
                controls.join(", ")
            ));
        } else if let (Some(prev), Some(tool)) = (self.last_digest, last_tool) {
            if digest == prev && expects_visible_state_change(tool) {
                self.stagnant_streak = self.stagnant_streak.saturating_add(1);
                notes.push(format!(
                    "Observation check: window title and controls appear unchanged after the last action (unchanged streak {}); avoid repeating the exact same target and consider an alternative control, keyboard key, or inspect/zoom.",
                    self.stagnant_streak
                ));
            } else {
                self.stagnant_streak = 0;
            }
        } else {
            self.stagnant_streak = 0;
        }

        self.last_digest = Some(digest);
        self.last_layers = layer_keys;
        self.latest_note = (!notes.is_empty()).then(|| notes.join(" "));
    }

    pub(crate) fn note(&self) -> Option<&str> {
        self.latest_note.as_deref()
    }
}

/// True when `after` contains at least one open `dialog` or `sheet` control
/// that was not present in `before_modals`.
pub(crate) fn unexpected_modal_opened(before_modals: &[String], after: &[UiElement]) -> bool {
    let current = modal_signature(after);
    current.iter().any(|entry| !before_modals.contains(entry))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::{Rect, WindowInfo};

    fn sample_obs(title: &str, elements: Vec<UiElement>) -> WindowObservation {
        WindowObservation {
            window: WindowInfo {
                id: 7,
                pid: 42,
                title: title.into(),
                app_name: "Fixture".into(),
                bounds: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 800.0,
                    height: 600.0,
                },
                is_focused: true,
            },
            revision: 1,
            captured_at_ms: 1,
            elements,
            cursor: None,
            semantic_available: true,
        }
    }

    fn btn(id: &str, label: &str, enabled: bool) -> UiElement {
        UiElement {
            id: id.into(),
            role: "AXButton".into(),
            label: label.into(),
            value: None,
            bounds: Rect {
                x: 10.0,
                y: 10.0,
                width: 80.0,
                height: 28.0,
            },
            enabled,
        }
    }

    #[test]
    fn tracker_flags_stagnant_press_and_clears_when_window_updates() {
        let mut tracker = ObservationTracker::default();
        let initial = sample_obs("Search", vec![btn("ax:1", "Submit", true)]);
        tracker.seed(&initial);
        assert!(tracker.note().is_none());

        let tool = WindowTool::Press {
            element_id: "ax:1".into(),
        };
        tracker.observe(&initial, Some(&tool));
        assert!(tracker
            .note()
            .unwrap()
            .contains("appear unchanged after the last action (unchanged streak 1)"));

        // FocusField alone does not falsely complain about unchanged controls.
        let changed = sample_obs("Search — Results", vec![btn("ax:2", "Open", true)]);
        tracker.observe(&changed, Some(&tool));
        assert!(tracker.note().is_none());
    }

    #[test]
    fn tracker_and_modal_guard_detect_newly_opened_dialogs() {
        let mut tracker = ObservationTracker::default();
        let base_els = vec![btn("ax:1", "Delete", true)];
        let before_modals = modal_signature(&base_els);
        let initial = sample_obs("Editor", base_els);
        tracker.seed(&initial);

        let after_els = vec![
            btn("ax:dialog_ok", "OK", false),
            btn("ax:dialog_cancel", "Cancel", true),
            btn("ax:1", "Delete", true),
        ];
        assert!(unexpected_modal_opened(&before_modals, &after_els));

        let with_modal = sample_obs("Editor", after_els);
        tracker.observe(
            &with_modal,
            Some(&WindowTool::Press {
                element_id: "ax:1".into(),
            }),
        );
        let note = tracker.note().unwrap();
        assert!(note.contains("new open dialog appeared"));
        assert!(note.contains("\"OK\" (disabled)"));
        assert!(note.contains("\"Cancel\""));
    }
}
