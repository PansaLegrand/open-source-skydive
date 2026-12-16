//! Bounded OS actions. The planner and the renderer never hold a permit.
use crate::{InputActuator, Rect, UiElement, WindowInfo};
use skydive_controller::ActionPermit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKind {
    /// A boolean toggle candidate.
    Toggle,
    /// A single-selection candidate.
    Select,
}

/// Classifies UI shape only. The native driver separately authorizes specific effects.
/// Arbitrary push buttons, links, menu items, and text inputs are excluded.
pub fn control_kind(role: &str) -> Option<ControlKind> {
    match role {
        "AXCheckBox" | "AXDisclosureTriangle" | "CheckBox" => Some(ControlKind::Toggle),
        "AXRadioButton" | "AXTab" | "AXTabButton" | "RadioButton" | "TabItem" => {
            Some(ControlKind::Select)
        }
        _ => None,
    }
}

/// Preliminary shape check only. This must never authorize an operation.
pub fn has_binary_control_shape(el: &UiElement) -> bool {
    el.enabled
        && el.bounds.is_valid()
        && !el.id.is_empty()
        && !el.label.trim().is_empty()
        && control_kind(&el.role).is_some()
}

#[derive(Clone, Debug, PartialEq)]
pub enum SemanticOp {
    SelectRow {
        name: String,
        bounds: Rect,
        binding: u64,
    },
    Resize {
        width: u32,
    },
    InvokeElement {
        element_id: String,
        role: String,
        label: String,
        bounds: Rect,
        before_state: i64,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticAction {
    pub window: WindowInfo,
    pub op: SemanticOp,
}
impl skydive_controller::ActionPolicy for SemanticAction {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        match &self.op {
            SemanticOp::SelectRow { .. }
            | SemanticOp::Resize { .. }
            | SemanticOp::InvokeElement { .. } => skydive_controller::RiskTier::Bounded,
        }
    }
}

pub struct SemanticDriver<F>(pub F);
impl<F: Fn() -> bool> InputActuator for SemanticDriver<F> {
    type Op = SemanticAction;
    type Receipt = Result<Option<u64>, &'static str>;
    fn execute(&mut self, permit: ActionPermit<Self::Op>) -> Self::Receipt {
        #[cfg(target_os = "macos")]
        {
            crate::macos::execute_semantic(permit, &self.0)
        }
        #[cfg(target_os = "windows")]
        {
            crate::windows::execute_semantic(permit, &self.0)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = permit;
            Err("Native Assist is unavailable on this platform.")
        }
    }
}

pub fn review_row(window: &WindowInfo, name: &str) -> Result<(Rect, u64), &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::review_row(window, name)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, name);
        Err("Row selection unavailable.")
    }
}
pub fn review_rows(window: &WindowInfo) -> Result<Vec<(String, Rect)>, &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::review_rows(window)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        Err("Row lookup unavailable.")
    }
}
/// One native scan for a local row guide. File identity never enters a mark or prompt.
pub struct TrackedRow {
    pub visible: Vec<(String, Rect)>,
    pub bounds: Rect,
    pub binding: u64,
}

pub fn tracked_row(window: &WindowInfo, name: &str) -> Result<TrackedRow, &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::tracked_row(window, name)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, name);
        Err("Row tracking unavailable.")
    }
}

pub fn row_target(window: &WindowInfo, name: &str) -> Result<(Rect, u64), &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::row_target(window, name)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, name);
        Err("Row selection unavailable.")
    }
}
pub fn visible_rows(window: &WindowInfo) -> Result<Vec<(String, Rect)>, &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::visible_rows(window)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        Err("Row lookup unavailable.")
    }
}
pub fn visible_controls(window: &WindowInfo) -> Result<Vec<(UiElement, i64)>, &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::visible_controls(window)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        Err("Control lookup unavailable.")
    }
}
/// Read-only preflight for a Guide hint. Reuse the same identity and complete
/// scan rules as Assist, without requiring the user to leave the launcher.
pub fn review_control(
    window: &WindowInfo,
    element_id: &str,
) -> Result<(UiElement, i64), &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::review_control(window, element_id)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, element_id);
        Err("Control lookup unavailable.")
    }
}

pub fn control_target(
    window: &WindowInfo,
    element_id: &str,
) -> Result<(UiElement, i64), &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::control_target(window, element_id)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, element_id);
        Err("Control lookup unavailable.")
    }
}
pub fn physical_input_age_ms() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::physical_input_age_ms()
    }
    #[cfg(target_os = "windows")]
    {
        crate::windows::physical_input_age_ms()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(role: &str, enabled: bool) -> UiElement {
        UiElement {
            id: "ax:0123456789abcdef".into(),
            role: role.into(),
            label: "Wrap to Page".into(),
            value: None,
            bounds: Rect {
                x: 20.0,
                y: 30.0,
                width: 120.0,
                height: 24.0,
            },
            enabled,
        }
    }

    #[test]
    fn candidate_roles_exclude_arbitrary_buttons_and_inputs() {
        for role in ["AXCheckBox", "AXDisclosureTriangle", "CheckBox"] {
            assert_eq!(control_kind(role), Some(ControlKind::Toggle));
            assert!(has_binary_control_shape(&sample(role, true)));
            assert!(!has_binary_control_shape(&sample(role, false)));
        }
        for role in [
            "AXRadioButton",
            "AXTab",
            "AXTabButton",
            "RadioButton",
            "TabItem",
        ] {
            assert_eq!(control_kind(role), Some(ControlKind::Select));
            assert!(has_binary_control_shape(&sample(role, true)));
        }
        for blocked in [
            "AXButton",
            "AXMenuItem",
            "AXLink",
            "AXTextField",
            "AXSecureTextField",
            "AXRow",
            "Button",
            "MenuItem",
        ] {
            assert_eq!(control_kind(blocked), None);
            assert!(!has_binary_control_shape(&sample(blocked, true)));
        }
    }
}
