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
            "AXMenuButton" | "AXPopUpButton" | "AXMenuItem" | "AXButton" | "MenuItem" | "Button"
        )
        && matches!(
            element.label.trim().to_lowercase().as_str(),
            "file"
                | "view"
                | "format"
                | "layout"
                | "sort"
                | "sort by"
                | "arrange"
                | "zoom"
                | "tools"
                | "help"
                | "menu"
                | "options"
                | "more options"
                | "more"
                | "show sidebar"
                | "fichier"
                | "affichage"
                | "outils"
                | "aide"
                | "trier par"
                | "文件"
                | "视图"
                | "工具"
                | "排序方式"
                | "更多选项"
        )
}
pub fn read(w: &WindowInfo, id: &str) -> Result<UiElement, &'static str> {
    let snapshot = Desktop.snapshot(Scope::from(w), 0)?;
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
fn no_general_button_or_critical_control_is_eligible() {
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
        "Blank",
        "View\u{200b}",
    ] {
        el.label = name.into();
        assert!(!eligible(&el));
    }
}
