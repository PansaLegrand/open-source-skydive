//! A navigation press is limited to *opening* one native disclosure or
//! menu with independently readable state. Creation has its own receipt.
use crate::{Desktop, Scope, SemanticSurface, UiElement, WindowInfo};

pub const CHANGED: &str = "Menu unavailable, already open, ambiguous or changed.";
pub fn eligible(element: &UiElement) -> bool {
    element.enabled
        && !element.id.is_empty()
        && element.bounds.is_valid()
        && matches!(
            element.role.as_str(),
            "AXMenuButton"
                | "AXPopUpButton"
                | "AXMenuItem"
                | "AXButton"
                | "AXDisclosureTriangle"
                | "MenuItem"
                | "Button"
                | "SplitButton"
        )
        && crate::semantic::safe_control_label(&element.label)
}
pub fn read(w: &WindowInfo, id: &str) -> Result<UiElement, &'static str> {
    let snapshot = Desktop.snapshot(Scope::from(w), 0)?;
    review(&snapshot, w, id)
}

pub(crate) fn review(
    snapshot: &crate::WindowObservation,
    w: &WindowInfo,
    id: &str,
) -> Result<UiElement, &'static str> {
    snapshot.check_disclosure()?;
    if !snapshot.window.is_focused || &snapshot.window != w || !snapshot.semantic_available {
        return Err(CHANGED);
    }
    let mut candidates = snapshot.elements.iter().filter(|e| e.id == id);
    let el = candidates.next().filter(|el| eligible(el)).ok_or(CHANGED)?;
    let label = el.label.trim().to_lowercase();
    if candidates.next().is_some()
        || snapshot
            .elements
            .iter()
            .filter(|e| e.label.trim().to_lowercase() == label)
            .count()
            != 1
    {
        return Err(CHANGED);
    }
    Ok(el.clone())
}

#[cfg(test)]
#[test]
fn expansion_is_role_based_and_consequential_controls_are_vetoed() {
    let mut el = UiElement {
        id: "a".into(),
        label: "View".into(),
        role: "Button".into(),
        enabled: true,
        bounds: crate::Rect {
            x: 1.,
            y: 1.,
            width: 75.,
            height: 19.,
        },
        value: None,
    };
    assert!(eligible(&el));
    for name in [
        "Typography",
        "Blank",
        "Accessibility",
        "Sort Order",
        "Saved Searches",
        "Auswahl",
        "浏览历史",
        "Table styles",
        "Taille de police",
    ] {
        el.label = name.into();
        assert!(eligible(&el));
    }
    el.role = "AXLink".into();
    assert!(!eligible(&el));
    el.role = "AXButton".into();
    el.enabled = false;
    assert!(!eligible(&el));
    el.enabled = true;
    for name in [
        "Send",
        "Delete",
        "Send File",
        "Pay",
        "Publish",
        "New payment",
        "Share",
        "Submit",
        "Log in",
        "Place Order",
        "View\u{200b}",
        "S E N D",
        "删除联系人",
        "提交",
        "Envoyer le message",
        "Payer maintenant",
    ] {
        el.label = name.into();
        assert!(!eligible(&el));
        use skydive_controller::{ActionPolicy, RiskTier};
        let action = crate::SemanticAction {
            window: WindowInfo {
                id: 1,
                pid: 1,
                title: "Document".into(),
                app_name: "Test".into(),
                bounds: el.bounds,
                is_focused: true,
            },
            op: crate::SemanticOp::Press(el.clone()),
        };
        assert_eq!(action.risk_tier(), RiskTier::Consequential);
    }
}
