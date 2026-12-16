//! Read-only matching within one host-validated observation. The caller owns
//! scope, focus and generation checks and retires ink on any changed partial.
use crate::native::UiElement;

// A spoken suffix is meaningful only for a matching native accessibility role.
// Never inspect field values, editable text, static prose or unknown roles.
fn role_name(role: &str) -> Option<&'static str> {
    Some(match role {
        "AXButton" | "AXPopUpButton" | "AXToolbarButton" | "AXMenuButton" | "Button"
        | "SplitButton" => "button",
        "AXCheckBox" | "CheckBox" => "checkbox",
        "AXRadioButton" | "RadioButton" => "radio button",
        "AXMenuItem" | "MenuItem" => "menu item",
        "AXTab" | "AXTabButton" | "TabItem" => "tab",
        "AXLink" => "link",
        "AXRow" => "row",
        _ => return None,
    })
}

fn matches_label(text: &str, label: &str, role: &str) -> bool {
    text.eq_ignore_ascii_case(label)
        || text
            .strip_suffix(role)
            .and_then(|s| s.strip_suffix(' '))
            .is_some_and(|name| name.eq_ignore_ascii_case(label))
}

pub(super) fn query(heard: &str) -> Option<String> {
    if heard.len() > 256 || heard.chars().any(char::is_control) {
        return None;
    }
    let phrase = heard
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let phrase = phrase.trim_end_matches(['.', '!', '?', ',', '…', ' ']);
    let phrase = phrase
        .strip_prefix("please ")
        .or_else(|| phrase.strip_prefix("please, "))
        .unwrap_or(phrase);
    let object = ["show me ", "find ", "point to ", "where is "]
        .iter()
        .find_map(|prefix| phrase.strip_prefix(prefix))?;
    let object = object.strip_suffix(", please").unwrap_or(object);
    let uncertain = [
        "no", "not", "never", "wait", "stop", "cancel", "actually", "instead", "except", "but",
        "then", "or", "and",
    ];
    if !object
        .chars()
        .all(|c| c.is_alphanumeric() || " ._-".contains(c))
        || object
            .split_whitespace()
            .any(|w| uncertain.contains(&w.trim_matches('.')))
    {
        return None;
    }
    Some(object.to_owned())
}

pub(super) fn find<'a>(heard: &str, elements: &'a [UiElement]) -> Option<&'a UiElement> {
    // Never search only a prefix of a large observation and infer uniqueness.
    if elements.len() > 64 {
        return None;
    }
    let spoken = query(heard)?;
    let object = spoken.as_str();
    let mut hits = elements.iter().filter(|el| {
        let Some(role) = role_name(&el.role) else {
            return false;
        };
        // Consider literal articles and polite endings too. If both readings
        // identify controls, do not silently prefer the shorter label.
        [Some(object), object.strip_suffix(" please")]
            .into_iter()
            .flatten()
            .any(|name| {
                matches_label(name, &el.label, role)
                    || name
                        .strip_prefix("the ")
                        .is_some_and(|bare| matches_label(bare, &el.label, role))
            })
    });
    let hit = hits.next()?;
    if hits.next().is_some()
        || !hit.enabled
        || !hit.bounds.is_valid()
        || hit.value.is_some()
        || hit.id.len() > 128
        || hit.id.trim().is_empty()
        || hit.id.chars().any(char::is_control)
        || hit.label.trim().is_empty()
        // Mac observations may truncate longer labels at this boundary.
        || hit.label.chars().count() >= 120
        || hit.label.eq_ignore_ascii_case(role_name(&hit.role)?)
        || elements.iter().filter(|el| el.id == hit.id).count() != 1
    {
        return None;
    }
    Some(hit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::Rect;

    fn element(id: &str, role: &str, label: &str) -> UiElement {
        UiElement {
            id: id.into(),
            role: role.into(),
            label: label.into(),
            value: None,
            enabled: true,
            bounds: Rect {
                x: -30.,
                y: 50.,
                width: 18.,
                height: 20.,
            },
        }
    }

    #[test]
    fn exact_control_and_row_guides_require_the_right_role() {
        let elements = [
            element("1", "AXButton", "Save"),
            element("2", "Button", "Save As"),
            element("3", "AXRow", "Blue Report"),
            element("4", "TabItem", "Details"),
        ];
        for (heard, id) in [
            ("Show me the Save button", "1"),
            ("Please, show me the SAVE button …", "1"),
            ("Where is Save As?", "2"),
            ("Find the Blue Report ...", "3"),
            ("Find Blue Report, please.", "3"),
            ("Point to the Details tab please!", "4"),
        ] {
            assert_eq!(
                find(heard, &elements).map(|el| el.id.as_str()),
                Some(id),
                "{heard}"
            );
        }
        for heard in [
            "Find Blue",
            "Find Report",
            "Find Blue Report button",
            "Show me the Save tab",
            "Click Save",
            "Toggle Details",
            "Do not show me Save",
            "Wait, find Blue Report",
            "Find Blue Report instead",
            "Show me Save and then Save As",
            "Show me Save, no Details",
        ] {
            assert!(find(heard, &elements).is_none(), "{heard}");
        }
        assert!(find("Show me the Save button", &elements[1..]).is_none());
    }

    #[test]
    fn ambiguous_unsafe_and_oversized_observations_fail_closed() {
        let button = element("1", "AXButton", "Save");
        for other in [
            element("2", "Button", "SAVE"),
            element("2", "Button", "Save Button"),
            element("2", "Button", "The Save"),
            element("1", "Button", "Other"),
        ] {
            assert!(find("Show me the Save button", &[button.clone(), other]).is_none());
        }
        for invalid in [
            element("1", "AXSecureTextField", "Save"),
            element("1", "AXTextArea", "Save"),
            element("1", "Text", "Save"),
            UiElement {
                enabled: false,
                ..button.clone()
            },
            UiElement {
                value: Some("private".into()),
                ..button.clone()
            },
            UiElement {
                bounds: Rect {
                    width: f64::NAN,
                    ..button.bounds
                },
                ..button.clone()
            },
        ] {
            assert!(find("Find Save", &[invalid]).is_none());
        }
        let mut many = vec![element("2", "Button", "Other"); 65];
        many[0] = button;
        assert!(find("Find Save", &many).is_none());
        assert!(find(&format!("Find {}Save", " ".repeat(256)), &many[..1]).is_none());
    }
}
