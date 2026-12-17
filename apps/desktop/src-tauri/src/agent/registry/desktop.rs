//! Generate the offered function set from the verified Pi menu. The function
//! name binds the executor, never a caller-supplied "kind" in the arguments.
use super::*;

const INVALID: &str = "Invalid desktop function or arguments. No action ran.";

fn object(props: Value) -> Value {
    let keys = props.as_object().unwrap().keys().collect::<Vec<_>>();
    json!({"type":"object","properties":props,"required":keys,"additionalProperties":false})
}

pub(crate) fn schema(name: &str, definition: &str) -> Answer<Value> {
    register(name, definition).map(|r| r.schema)
}

type Execute = fn(&str) -> Answer<Plan>;
fn risk(plan: &Plan) -> RiskTier {
    match plan {
        Plan::ReadWindow { .. }
        | Plan::EditDraft { .. }
        | Plan::Answer { .. }
        | Plan::DraftMessage { .. }
        | Plan::GuideElement { .. }
        | Plan::GuideRegion { .. }
        | Plan::Clarify { .. }
        | Plan::InspectControl { .. } => RiskTier::ReadOnly,
        Plan::MoveFiles { .. }
        | Plan::OpenApp { .. }
        | Plan::OpenForTask { .. }
        | Plan::CreateDocument { .. }
        | Plan::WriteDocument { .. }
        | Plan::EditDocumentCopy { .. }
        | Plan::WindowAction { .. }
        | Plan::WindowStep { .. }
        | Plan::FollowLink { .. } => RiskTier::Bounded,
    }
}

fn register(name: &str, definition: &str) -> Answer<Registration<Execute>> {
    // Decode the original argument string directly. No synthetic kind field
    // or map merge can hide duplicate keys, change an executor or elevate a read.
    macro_rules! typed {
        ($variant:ident, $($field:ident : $ty:ty),+ ) => {
            |raw:&str| {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args { $($field:$ty),+ }
                let Args{$($field),+}=serde_json::from_str(raw).map_err(|_|INVALID)?;
                Ok(Plan::$variant{$($field),+})
            }
        };
    }
    let (tier, executor): (u8, Execute) = match name {
        "move_files" => (1, typed!(MoveFiles,folder:Option<String>,count:Option<u8>)),
        "read_window" => (0, typed!(ReadWindow,source:crate::agent::SourceKind)),
        "edit_draft" => (
            0,
            typed!(EditDraft,mode:crate::native::buffer::Mode,text:String),
        ),
        "answer" => (0, typed!(Answer,text:String)),
        "draft_message" => (0, typed!(DraftMessage,text:String)),
        "guide_element" => (
            0,
            typed!(GuideElement,element_id:String,label:String,instruction:String),
        ),
        "guide_region" => (
            0,
            typed!(GuideRegion,label:String,instruction:String,rect:[u16;4]),
        ),
        "clarify" => (0, typed!(Clarify,question:String,candidates:Vec<String>)),
        "inspect_control" => (0, typed!(InspectControl,element_id:String)),
        "open_app" => (1, typed!(OpenApp,app:String)),
        "open_for_task" => (1, typed!(OpenForTask,app:String)),
        "create_document" => (1, typed!(CreateDocument,app:String,body:Option<String>)),
        "write_document" => (1, typed!(WriteDocument,title:Option<String>,body:String)),
        "edit_document_copy" => (1, |raw| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                from: String,
                to: String,
                file_type: Option<String>,
            }
            let Args {
                from,
                to,
                file_type,
            } = serde_json::from_str(raw).map_err(|_| INVALID)?;
            Ok(Plan::EditDocumentCopy {
                from,
                to,
                kind: file_type,
            })
        }),
        "window_action" => (1, typed!(WindowAction,tool:WindowTool)),
        "window_step" => (1, typed!(WindowStep,tool:WindowTool)),
        "follow_link" => (1, typed!(FollowLink,element_id:String)),
        _ => return Err(INVALID),
    };
    let string = json!({"type":"string"});
    let nullable = json!({"type":["string","null"]});
    let props = match name {
        "move_files" => {
            json!({"folder":nullable,"count":{"type":["integer","null"],"minimum":1,"maximum":32}})
        }
        "read_window" => json!({"source":{"type":"string","enum":["frame","excerpt"]}}),
        "edit_draft" => {
            json!({"mode":{"type":"string","enum":["insert","append","prepend","replace_selection"]},"text":string})
        }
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
    let entry = Registration {
        tier,
        executor,
        schema: json!({"type":"function","strict":true,"name":name,"parameters":object(props),"description":desc}),
    };
    entry.validate()?;
    Ok(entry)
}

// Offer only unread binary controls. A checked turn can change at most
// the last inspected ID, even when the original window had many controls.
// Native evidence and role checks still run independently after decoding.
pub(crate) fn restrict(
    tools: &mut Vec<Value>,
    obs: Option<&WindowObservation>,
    checked: &[String],
    revise: bool,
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
        Some("read_window")=>obs.is_some(),
        Some("edit_draft")=>{
            if revise {
                schema["parameters"]["properties"]["mode"]["enum"].as_array_mut().expect("static edit schema").push(json!("revise_last"));
            }
            obs.is_some()
        },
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
        Some("window_action"|"window_step")=>{
            let final_step=schema["name"]=="window_action";
            let options=schema["parameters"]["properties"]["tool"]["anyOf"].as_array_mut().expect("static tool schema");
            // Separate row selection from unrelated element operations.
            // Never offer an obsolete ID after the list reorders.
            options[1]["properties"]["operation"]["enum"]=json!(["select_tab","toggle","scroll_down","scroll_up"]);
            let rows:Vec<_>=elements.iter().filter(|e| e.enabled && e.role=="AXRow" && !e.id.is_empty()).map(|e|&e.id).take(128).collect();
            if !rows.is_empty(){
                options.push(object(json!({"operation":{"type":"string","enum":["select_row"]},"element_id":{"type":"string","enum":rows}})));
            }
            let menus:Vec<_>=elements.iter().filter(|e|crate::native::press::eligible(e)).map(|e|&e.id).collect();
            if !menus.is_empty(){
                options.push(object(json!({"operation":{"type":"string","enum":["press"]},"element_id":{"type":"string","enum":menus}})));
            }
            if let Some(buffer)=elements.iter().find(|e|final_step && e.role=="DraftBuffer" && e.enabled){
                options.push(object(json!({
                    "operation":{"type":"string","enum":["edit_text"]},"element_id":{"type":"string","enum":[buffer.id]},
                    "mode":{"type":"string","enum":["insert","append","prepend","replace_selection"]},"text":{"type":"string"}
                })));
            }
            true
        }
        _ => true,
    });
}

pub(crate) fn bind(name: &str, raw: &str) -> Answer<(Value, Plan)> {
    let entry = register(name, "Typed desktop operation")?;
    if !raw.trim_start().starts_with('{') {
        return Err(INVALID);
    }
    let plan = (entry.executor)(raw)?;
    if plan.decision() != name || !entry.allows(risk(&plan)) {
        return Err(INVALID);
    }
    Ok((serde_json::from_str(raw).map_err(|_| INVALID)?, plan))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Fact, Menu, Profile};
    #[test]
    fn revision_is_only_offered_for_a_verified_scope() {
        let obs = crate::agent::tests::checkbox();
        for (profile, allowed, observed, expected) in [
            (Profile::Task, false, true, Some(false)),
            (Profile::Task, true, true, Some(true)),
            (Profile::Task, true, false, None),
            (Profile::Guide, true, true, None),
        ] {
            let menu = Menu::reference(profile).allow_revision(allowed);
            let tools = menu.offered(observed.then_some(&obs)).unwrap();
            let offered = tools.iter().find(|t| t["name"] == "edit_draft").map(|t| {
                let modes = t["parameters"]["properties"]["mode"]["enum"]
                    .as_array()
                    .unwrap();
                assert!(modes.contains(&json!("prepend")));
                modes.contains(&json!("revise_last"))
            });
            assert_eq!(offered, expected);
        }
        assert!(serde_json::from_value::<Menu>(json!({
            "profile":"task", "decisions":["edit_draft"], "revise":true
        }))
        .is_err());
    }

    #[test]
    fn last_checked_id_and_role_narrow_the_wire_schema() {
        let mut obs = crate::agent::tests::checkbox();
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

#[cfg(test)]
#[test]
fn the_draft_function_requires_an_observed_opaque_buffer() {
    use crate::agent::{Menu, Profile};
    let mut obs = crate::agent::tests::checkbox();
    let menu = Menu::reference(Profile::Task);
    assert!(!json!(menu.offered(Some(&obs)).unwrap())
        .to_string()
        .contains("\"edit_text\""));
    obs.elements[0].role = "DraftBuffer".into();
    obs.elements[0].id = "draft:1".into();
    let tools = menu.offered(Some(&obs)).unwrap();
    let action = tools.iter().find(|s| s["name"] == "window_action").unwrap();
    assert!(action.to_string().contains("\"edit_text\""));
    let (_,plan)=bind("window_action",r#"{"tool":{"operation":"edit_text","element_id":"draft:1","text":"Report","mode":"replace_selection"}}"#).unwrap();
    assert!(crate::agent::validate(plan.clone(), Some(&obs), false).is_ok());
    assert!(crate::agent::validate(plan.clone(), Some(&obs), true).is_err());
    obs.elements[0].id = "draft:2".into();
    assert!(crate::agent::validate(plan, Some(&obs), false).is_err());
}
