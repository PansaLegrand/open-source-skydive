//! Table and row-name helpers for the bundled AppKit list fixture.
//! Control discovery and toggling use general AX roles, never fixture allowlists.
use super::*;

pub(super) fn is_table(el: &CfOwned, identifier: &str) -> bool {
    identifier == "reports" || text(el, "AXDescription").as_deref() == Some("Reports")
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
