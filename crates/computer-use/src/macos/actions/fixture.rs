//! Identity checks specific to the bundled AppKit sample. Keep labels out
//! of real window discovery, where roles and live AX relationships matter.
use super::*;

unsafe extern "C" {
    fn skydive_display_controls_owner(pid: i32) -> bool;
}

pub(super) fn is_table(el: &CfOwned, identifier: &str) -> bool {
    identifier == "reports" || text(el, "AXDescription").as_deref() == Some("Reports")
}

pub(crate) fn sample_setting(window: &WindowInfo, role: &str, label: &str) -> bool {
    window.title == "Skydive Reports" && display_setting(role, label).is_some()
}

pub(super) fn display_control(window: &WindowInfo, node: &CfOwned, el: &UiElement) -> bool {
    window.title == "Skydive Reports"
        && approved_identity(
            el,
            text(node, "AXIdentifier").as_deref(),
            text(node, "AXTitle").as_deref(),
        )
        && unsafe { skydive_display_controls_owner(window.pid as i32) }
}

// Bind a capability to a known display setting. Roles alone only classify
// shape. A checkbox in an unrelated app can publish data or change billing.
pub(super) fn display_setting(role: &str, title: &str) -> Option<&'static str> {
    match (role, title) {
        ("AXCheckBox", "Show details") => Some("skydive.show-details"),
        ("AXRadioButton", "Compact") => Some("skydive.compact"),
        ("AXRadioButton", "Comfortable") => Some("skydive.comfortable"),
        _ => None,
    }
}

fn approved_identity(el: &UiElement, identifier: Option<&str>, title: Option<&str>) -> bool {
    display_setting(&el.role, &el.label)
        .is_some_and(|expected| identifier == Some(expected) && title == Some(el.label.as_str()))
}

pub(super) fn row_name(row: &CfOwned) -> Option<String> {
    if text(row, "AXRole").as_deref() != Some("AXRow") {
        return None;
    }
    if let Some(name) = text(row, "AXFilename") {
        return Some(name);
    }
    let mut node = children(row, "AXChildren", 32).and_then(|a| a.into_iter().next());
    for _ in 0..4 {
        let Some(el) = node.take() else { break };
        match text(&el, "AXRole").as_deref() {
            Some("AXCell" | "AXGroup") => {
                node = children(&el, "AXChildren", 16).and_then(|a| {
                    a.into_iter().find(|child| {
                        matches!(
                            text(child, "AXRole").as_deref(),
                            Some("AXStaticText" | "AXTextField" | "AXGroup")
                        )
                    })
                });
            }
            Some("AXStaticText" | "AXTextField") => {
                if text(&el, "AXSubrole").as_deref() == Some("AXSecureTextField") {
                    return None;
                }
                if let Some(name) = text(&el, "AXValue").or_else(|| text(&el, "AXTitle")) {
                    return Some(name);
                }
                break;
            }
            _ => break,
        }
    }
    text(row, "AXTitle").or_else(|| text(row, "AXDescription"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_control_identifiers_and_real_titles_authorize_discovery() {
        let mut el = UiElement {
            id: "ax:1".into(),
            role: "AXCheckBox".into(),
            label: "Show details".into(),
            bounds: Rect {
                x: 0.,
                y: 0.,
                width: 100.,
                height: 20.,
            },
            enabled: true,
            value: None,
        };
        let id = Some("skydive.show-details");
        assert!(approved_identity(&el, id, Some("Show details")));
        assert!(!approved_identity(&el, None, Some("Show details")));
        assert!(!approved_identity(&el, Some("decoy"), Some("Show details")));
        assert!(!approved_identity(&el, id, None)); // Help or AXRoleDescription alone.
        assert!(!approved_identity(&el, id, Some("Show details and share")));
        el.label = "Share publicly".into();
        assert!(!approved_identity(&el, id, Some("Share publicly")));
        assert_eq!(
            display_setting("AXRadioButton", "Compact"),
            Some("skydive.compact")
        );
        assert_eq!(
            display_setting("AXRadioButton", "Comfortable"),
            Some("skydive.comfortable")
        );
        assert_eq!(display_setting("AXCheckBox", "Compact"), None);
        assert_eq!(display_setting("AXButton", "Show details"), None);
        assert_eq!(display_setting("AXTab", "General"), None);
    }
}
