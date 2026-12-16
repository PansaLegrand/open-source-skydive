//! Generate the offered function set from the verified Pi menu. The function
//! name binds the executor, never a caller-supplied "kind" in the arguments.
use super::*;
use serde_json::Value;
const INVALID: &str = "Invalid desktop function or arguments. No action ran.";

fn object(props: Value) -> Value {
    let keys = props.as_object().unwrap().keys().collect::<Vec<_>>();
    json!({"type":"object","properties":props,"required":keys,"additionalProperties":false})
}

pub(super) fn schema(name: &str, definition: &str) -> Answer<Value> {
    let string = json!({"type":"string"});
    let nullable = json!({"type":["string","null"]});
    let props = match name {
        "answer" | "draft_message" => json!({"text":string}),
        "open_app" | "open_for_task" => json!({"app":string}),
        "create_document" => json!({"app":string,"body":nullable}),
        "write_document" => json!({"title":nullable,"body":string}),
        "edit_document_copy" => json!({"from":string,"to":string,"file_type":nullable}),
        "guide_element" => json!({"element_id":string,"label":string,"instruction":string}),
        "guide_region" => {
            json!({"label":string,"instruction":string,"rect":{"description":"[left, top, right, bottom]. Scale horizontal coordinates to 0..1000 using image width. Scale vertical coordinates separately to 0..1000 using image height. The image center is [500,500] at every aspect ratio.","type":"array","items":{"type":"integer","minimum":0,"maximum":1000},"minItems":4,"maxItems":4}})
        }
        "clarify" => {
            json!({"question":string,"candidates":{"type":"array","items":string,"minItems":2,"maxItems":4}})
        }
        "inspect_control" | "follow_link" => json!({"element_id":string}),
        "window_action" | "window_step" => json!({"tool":{"anyOf":[
            object(json!({"operation":{"type":"string","enum":["wider","narrower","undo","undo_resize"]}})),
            object(json!({"operation":{"type":"string","enum":["select_row","select_tab","toggle","scroll_down","scroll_up"]},"element_id":string}))
        ]}}),
        _ => return Err(INVALID),
    };
    let desc = definition
        .split_once('\n')
        .map(|(_, d)| d.trim())
        .unwrap_or(definition);
    Ok(
        json!({"type":"function","strict":true,"name":name,"parameters":object(props),"description":desc}),
    )
}

// Offer only unread binary controls. A checked turn can change at most
// the last inspected ID, even when the original window had many controls.
// Native evidence and role checks still run independently after decoding.
pub(super) fn restrict(
    tools: &mut Vec<Value>,
    obs: Option<&WindowObservation>,
    checked: &[String],
) {
    use crate::native::{control_kind, has_binary_control_shape, ControlKind};
    let elements = obs
        .filter(|o| o.semantic_available)
        .map_or(&[][..], |o| o.elements.as_slice());
    let unread: Vec<_> = elements
        .iter()
        .filter(|e| has_binary_control_shape(e) && !checked.contains(&e.id))
        .map(|e| &e.id)
        .collect();
    tools.retain_mut(|schema| match schema["name"].as_str() {
        Some("inspect_control") => {
            schema["parameters"]["properties"]["element_id"]["enum"] = json!(unread);
            !unread.is_empty()
        }
        Some("window_action" | "window_step") if !checked.is_empty() => {
            let id = checked.last().unwrap();
            let Some(el) = elements.iter().find(|e| &e.id == id && has_binary_control_shape(e)) else {
                return false;
            };
            let op = match control_kind(&el.role) {
                Some(ControlKind::Select) => "select_tab",
                Some(ControlKind::Toggle) => "toggle",
                None => return false,
            };
            let description = if schema["name"] == "window_step" {
                "Apply the checked change only if another requested change remains."
            } else {
                "Apply the last checked change only if the verified conditions require it. Use answer if the goal is already met."
            };
            schema["description"] = json!(description);
            schema["parameters"]["properties"]["tool"] = object(json!({
                "operation": {"type":"string", "enum":[op]},
                "element_id": {"type":"string", "enum":[id]}
            }));
            true
        }
        _ => true,
    });
}

pub(super) fn bind(name: &str, raw: &str) -> Answer<(Value, Plan)> {
    // Keep duplicate keys visible to serde's deny_unknown_fields and enum
    // decoder. Do not merge untrusted maps into a nominally trusted call.
    let fields = raw.trim().strip_prefix('{').ok_or(INVALID)?;
    let tagged = format!("{{\"kind\":{},{}", json!(name), fields);
    let plan: Plan = serde_json::from_str(&tagged).map_err(|_| INVALID)?;
    if plan.decision() != name {
        return Err(INVALID);
    }
    Ok((serde_json::from_str(raw).map_err(|_| INVALID)?, plan))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn last_checked_id_and_role_narrow_the_wire_schema() {
        let mut obs = super::super::tests::checkbox();
        obs.elements.truncate(1);
        let id = obs.elements[0].id.clone();
        let mut menu = Menu::reference(Profile::Checked).with_checks(&[Fact {
            element_id: id.clone(),
            on: false,
        }]);
        menu.verify(Profile::Task, 1, false, true, true).unwrap();
        let tools = menu.offered(Some(&obs)).unwrap();
        assert!(!tools.iter().any(|t| t["name"] == "inspect_control"));
        let change = tools.iter().find(|t| t["name"] == "window_action").unwrap();
        let props = &change["parameters"]["properties"]["tool"]["properties"];
        assert_eq!(props["operation"]["enum"], json!(["toggle"]));
        assert_eq!(props["element_id"]["enum"], json!([id]));
        menu = menu.with_checks(&[Fact {
            element_id: "other".into(),
            on: false,
        }]);
        assert!(!menu
            .offered(Some(&obs))
            .unwrap()
            .iter()
            .any(|t| t["name"] == "window_step"));
    }
    #[test]
    fn every_menu_is_strict_and_closed_over_its_scope() {
        for profile in [
            Profile::Task,
            Profile::Vision,
            Profile::Guide,
            Profile::Text,
            Profile::Progress,
            Profile::Checked,
            Profile::Launch,
            Profile::Links,
        ] {
            for schema in Menu::reference(profile).tools().unwrap() {
                assert_eq!(schema["parameters"]["additionalProperties"], false);
                assert_eq!(schema["strict"], true);
                if matches!(
                    profile,
                    Profile::Guide | Profile::Text | Profile::Vision | Profile::Launch
                ) {
                    assert!(matches!(
                        schema["name"].as_str().unwrap(),
                        "guide_element" | "answer" | "clarify" | "guide_region"
                    ));
                }
            }
        }
        assert!(bind("window_step", r#"{"tool":{"operation":"wider"}}"#).is_ok());
        for raw in [
            r#"{"kind":"open_app","app":"Other"}"#,
            r#"{"tool":{"operation":"send"}}"#,
            r#"{"tool":{"operation":"wider","operation":"undo"}}"#,
            r#"{"tool":{"operation":"wider"},"tier":1}"#,
        ] {
            assert!(bind("window_step", raw).is_err());
        }
    }
}
