//! General AX/UIA activation for buttons, links, menus and disclosures with
//! independent readback. Consequential labels remain classified as Tier 2.
use crate::{Desktop, Scope, SemanticSurface, UiElement, WindowInfo};

pub const CHANGED: &str = "Control unavailable, ambiguous or changed.";
pub fn eligible(element: &UiElement) -> bool {
    element.enabled
        && !element.id.is_empty()
        && element.bounds.is_valid()
        && matches!(
            element.role.as_str(),
            "AXMenuButton"
                | "AXPopUpButton"
                | "AXMenuItem"
                | "AXMenuBarItem"
                | "AXButton"
                | "AXLink"
                | "AXToolbarButton"
                | "AXDisclosureTriangle"
                | "MenuItem"
                | "MenuBarItem"
                | "Button"
                | "Hyperlink"
                | "SplitButton"
        )
        && crate::semantic::safe_control_label(&element.label)
}
pub fn read(w: &WindowInfo, id: &str) -> Result<UiElement, &'static str> {
    read_target(w, id, true)
}

pub fn read_target(
    w: &WindowInfo,
    id: &str,
    require_focus: bool,
) -> Result<UiElement, &'static str> {
    let snapshot = Desktop.snapshot(Scope::from(w), 0)?;
    review_target(&snapshot, w, id, require_focus)
}

pub(crate) fn review(
    snapshot: &crate::WindowObservation,
    w: &WindowInfo,
    id: &str,
) -> Result<UiElement, &'static str> {
    review_target(snapshot, w, id, true)
}

pub(crate) fn review_target(
    snapshot: &crate::WindowObservation,
    w: &WindowInfo,
    id: &str,
    require_focus: bool,
) -> Result<UiElement, &'static str> {
    snapshot.check_disclosure()?;
    if (require_focus && !snapshot.window.is_focused)
        || !snapshot.window.same_surface(w)
        || !snapshot.semantic_available
    {
        return Err(CHANGED);
    }
    let mut candidates = snapshot.elements.iter().filter(|e| e.id == id);
    let el = candidates.next().filter(|el| eligible(el)).ok_or(CHANGED)?;
    if candidates.next().is_some() {
        return Err(CHANGED);
    }
    if !matches!(el.role.as_str(), "AXLink" | "Hyperlink") {
        let label = el.label.trim().to_lowercase();
        let overlapping_same_label = snapshot
            .elements
            .iter()
            .filter(|e| e.label.trim().to_lowercase() == label && e.bounds.intersects(el.bounds))
            .count();
        if overlapping_same_label != 1 {
            return Err(CHANGED);
        }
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
    el.label = "Red Bull Cliff Diving".into();
    assert!(eligible(&el));
    el.label = "Sign in".into();
    assert!(!eligible(&el));
    el.role = "AXTextField".into();
    el.label = "Search".into();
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

    // Distinct non-overlapping buttons with the same label (common on real web pages
    // and lists) can be pressed by unique ID, while overlapping duplicates are refused.
    let win = WindowInfo {
        id: 1,
        pid: 1,
        title: "Playlist".into(),
        app_name: "Browser".into(),
        bounds: crate::Rect {
            x: 0.,
            y: 0.,
            width: 800.,
            height: 600.,
        },
        is_focused: true,
    };
    let play1 = UiElement {
        id: "ax:play1".into(),
        label: "Play".into(),
        role: "AXButton".into(),
        enabled: true,
        bounds: crate::Rect {
            x: 40.,
            y: 100.,
            width: 60.,
            height: 28.,
        },
        value: None,
    };
    let play2 = UiElement {
        id: "ax:play2".into(),
        bounds: crate::Rect {
            x: 40.,
            y: 220.,
            width: 60.,
            height: 28.,
        },
        ..play1.clone()
    };
    let obs = crate::WindowObservation {
        window: win.clone(),
        revision: 1,
        captured_at_ms: 1,
        elements: vec![play1.clone(), play2.clone()],
        cursor: None,
        semantic_available: true,
    };
    assert_eq!(review(&obs, &win, "ax:play2").unwrap(), play2);
    let mut overlapping = obs;
    overlapping.elements.push(UiElement {
        id: "ax:play2_dup".into(),
        ..play2
    });
    assert!(review(&overlapping, &win, "ax:play2").is_err());
}
