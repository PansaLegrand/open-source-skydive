//! Generate the offered function set from the verified Pi menu. The function
//! name binds the executor, never a caller-supplied "kind" in the arguments.
use super::*;

const INVALID: &str = "Invalid desktop function or arguments. No action ran.";

fn object(props: Value) -> Value {
    let keys = props.as_object().unwrap().keys().collect::<Vec<_>>();
    json!({"type":"object","properties":props,"required":keys,"additionalProperties":false})
}

type Execute = fn(&str) -> Answer<Plan>;
pub(in crate::agent) type Tool = Registration<Execute>;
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

pub(in crate::agent) fn register(name: &str, definition: &str) -> Answer<Tool> {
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
        "zoom_region" => (0, |raw| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                rect: [u16; 4],
            }
            let Args { rect: [l, t, r, b] } = serde_json::from_str(raw).map_err(|_| INVALID)?;
            let id = format!("region:{l},{t},{r},{b}");
            if crate::agent::parse_zoom_region(&id).is_none() {
                return Err(INVALID);
            }
            Ok(Plan::InspectControl { element_id: id })
        }),
        "request_search_scope" => (1, |raw| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                host: String,
                query: String,
            }
            let Args { host, query } = serde_json::from_str(raw).map_err(|_| INVALID)?;
            Ok(Plan::WindowAction {
                tool: WindowTool::RequestSearchScope { host, query },
            })
        }),
        "read_folder" => (1, |raw| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                path: String,
                file: Option<String>,
            }
            let Args { path, file } = serde_json::from_str(raw).map_err(|_| INVALID)?;
            Ok(Plan::WindowAction {
                tool: WindowTool::ReadFolder { path, file },
            })
        }),
        "export_excel" => (1, |raw| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                folder: String,
                filename: String,
                sheets: Vec<crate::agent::ExcelSheet>,
            }
            let Args {
                folder,
                filename,
                sheets,
            } = serde_json::from_str(raw).map_err(|_| INVALID)?;
            Ok(Plan::WindowAction {
                tool: WindowTool::ExportExcel {
                    folder,
                    filename,
                    sheets,
                },
            })
        }),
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
        "request_search_scope" => json!({"host":string,"query":string}),
        "read_folder" => json!({"path":string,"file":nullable}),
        "export_excel" => json!({
            "folder": string,
            "filename": string,
            "sheets": {
                "type": "array",
                "minItems": 1,
                "maxItems": 16,
                "items": object(json!({
                    "name": string,
                    "rows": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 2000,
                        "items": {
                            "type": "array",
                            "items": string,
                            "maxItems": 64
                        }
                    }
                }))
            }
        }),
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
        "zoom_region" => {
            json!({"rect":{"description":"[left, top, right, bottom] normalized to 0..1000 of the full window image (each span >= 16).","type":"array","items":{"type":"integer","minimum":0,"maximum":1000},"minItems":4,"maxItems":4}})
        }
        "clarify" => {
            json!({"question":string,"candidates":{"type":"array","items":string,"minItems":2,"maxItems":4}})
        }
        "inspect_control" | "follow_link" => json!({"element_id":string}),
        "window_action" | "window_step" => {
            let mut resize = json!({"operation":{"type":"string","enum":["wider","narrower"]}});
            if name == "window_action" {
                resize["app"] = json!({
                    "type":["string","null"],
                    "description":"Use the exact installed name only if the current user names that application. For a pronoun or current window use null. Never copy the selected app name by default."
                });
            }
            json!({"tool":{"anyOf":[
                object(resize),
                object(json!({"operation":{"type":"string","enum":["undo","undo_resize"]}}))
            ]}})
        }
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

// Use the same exact, role-compatible ID sets for terminal and
// intermediate actions. No subsequent step inherits this inventory.
fn element_actions(
    available: &[&crate::native::UiElement],
    scroll_scope: &crate::agent::ScrollScope,
) -> Vec<Value> {
    use crate::agent::ScrollScope;
    use crate::native::{control_kind, has_binary_control_shape, ControlKind};
    let mut out = Vec::new();
    // Give every semantic action a single-element `"operation"` enum and its
    // own distinct ID key alphabetically after `"operation"` (`> "o"`), so
    // strict JSON-schema `anyOf` CFG compilers never merge branches or emit an
    // ID token before the `"operation"` discriminator.
    let mut add = |op: &str, key: &str, ids: Vec<&String>, desc: &str| {
        if !ids.is_empty() {
            let mut props = serde_json::Map::new();
            props.insert("operation".into(), json!({"type":"string","enum":[op]}));
            props.insert(key.into(), json!({"type":"string","enum":ids}));
            let mut item = object(Value::Object(props));
            item["description"] = json!(desc);
            out.push(item);
        }
    };
    add(
        "select_row",
        "row_id",
        available
            .iter()
            .filter(|e| e.role == "AXRow")
            .map(|e| &e.id)
            .take(128)
            .collect(),
        "Select an observed list or table row.",
    );
    add(
        "press",
        "press_id",
        available
            .iter()
            .filter(|e| crate::native::press::eligible(e))
            .map(|e| &e.id)
            .collect(),
        "Click/activate an observed button, link, menu item, toolbar button, tab button, or checklist item button.",
    );
    add(
        "focus_field",
        "target_field_id",
        available
            .iter()
            .filter(|e| crate::native::input::focusable_field(e))
            .map(|e| &e.id)
            .collect(),
        "Focus an observed editable text input, search field, combobox, or textarea before typing.",
    );
    let scrollbars = |only: Option<&str>| -> Vec<&String> {
        available
            .iter()
            .filter(|e| {
                only.is_none_or(|b| e.id == b)
                    && matches!(e.role.as_str(), "AXScrollBar" | "ScrollBar")
                    && e.bounds.height > e.bounds.width
            })
            .map(|e| &e.id)
            .collect()
    };
    match scroll_scope {
        ScrollScope::Any => {
            add(
                "scroll_down",
                "scroll_down_id",
                scrollbars(None),
                "Scroll a vertical scrollbar downward ONLY after all visible target controls in the current view are handled.",
            );
            add(
                "scroll_up",
                "scroll_up_id",
                scrollbars(None),
                "Scroll a vertical scrollbar upward ONLY when an unhandled target control is above the current view.",
            );
        }
        ScrollScope::Continue { bar, down } => {
            if *down {
                add(
                    "scroll_down",
                    "scroll_down_id",
                    scrollbars(Some(bar)),
                    "Continue scrolling the active vertical scrollbar downward ONLY if the next target control is still off-screen.",
                );
            } else {
                add(
                    "scroll_up",
                    "scroll_up_id",
                    scrollbars(Some(bar)),
                    "Continue scrolling the active vertical scrollbar upward ONLY if the next target control is still off-screen.",
                );
            }
        }
        ScrollScope::BlockedUntilAction => {}
    }
    for (kind, op, key, desc) in [
        (
            ControlKind::Toggle,
            "toggle",
            "toggle_id",
            "Toggle an observed native checkbox or disclosure control.",
        ),
        (
            ControlKind::Select,
            "select_tab",
            "tab_id",
            "Select an observed native tab or radio button.",
        ),
    ] {
        add(
            op,
            key,
            available
                .iter()
                .filter(|e| has_binary_control_shape(e) && control_kind(&e.role) == Some(kind))
                .map(|e| &e.id)
                .collect(),
            desc,
        );
    }
    out
}

// Offer only unread binary controls. A checked turn can change at most
// the last inspected ID, even when the original window had many controls.
// Native evidence and role checks still run independently after decoding.
pub(crate) fn restrict(
    tools: &mut Vec<Value>,
    obs: Option<&WindowObservation>,
    checked: &[String],
    revise: bool,
    allow_named_width: bool,
    scroll_scope: &crate::agent::ScrollScope,
) {
    use crate::native::{control_kind, has_binary_control_shape, ControlKind};
    let elements = obs
        .filter(|o| o.semantic_available)
        .map_or(&[][..], |o| o.elements.as_slice());
    let mut seen = std::collections::HashSet::new();
    let duplicates = elements
        .iter()
        .filter_map(|e| (!seen.insert(&e.id)).then_some(&e.id))
        .collect::<std::collections::HashSet<_>>();
    let available = elements
        .iter()
        .filter(|e| {
            e.enabled
                && !e.id.trim().is_empty()
                && !duplicates.contains(&e.id)
                && e.bounds.is_valid()
                && obs.is_some_and(|o| e.bounds.intersects(o.window.bounds))
        })
        .collect::<Vec<_>>();
    let unread: Vec<_> = available
        .iter()
        .filter(|e| has_binary_control_shape(e) && !checked.contains(&e.id))
        .map(|e| &e.id)
        .collect();
    // Only the native consent path may materialize an EditText operation.
    // The model can request review with edit_draft, including on sparse editors.
    let actions = std::cell::OnceCell::new();
    tools.retain_mut(|schema| match schema["name"].as_str() {
        Some("open_for_task") => false,
        Some("request_search_scope")=>cfg!(target_os="macos"),
        Some("read_window")=>obs.is_some(),
        Some("zoom_region")=>obs.is_some(),
        Some("guide_element")=> !available.is_empty(),
        Some("clarify")=> available.len()>=2,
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
            let Some(el) = available.iter().find(|e| &e.id == id && has_binary_control_shape(e)) else {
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
            if final_step && !allow_named_width {
                options[0]["properties"]["app"] = json!({"type":"null"});
            }
            let scoped=actions.get_or_init(|| element_actions(&available, scroll_scope));
            if !final_step {
                // Undo is a terminal, separate request.
                options.truncate(1);
            }
            options.extend(scoped.iter().cloned());
            if obs.is_some() && cfg!(any(target_os = "macos", target_os = "windows")) {
                options.push(object(json!({
                    "operation": {"type": "string", "enum": ["press_key"]},
                    "key": {"type": "string", "enum": crate::native::keys::ALLOWED_KEYS},
                    "modifiers": {
                        "type": "array",
                        "items": {"type": "string", "enum": ["cmd", "shift", "alt", "ctrl"]},
                        "maxItems": 2
                    }
                })));
                options.push(object(json!({
                    "operation": {"type": "string", "enum": ["type_text"]},
                    "text": {"type": "string", "minLength": 1, "maxLength": crate::native::input::MAX_TEXT_LEN},
                    "submit": {"type": "boolean"}
                })));
                let mut left_click = object(json!({
                    "operation": {"type": "string", "enum": ["click_point"]},
                    "x": {"type": "integer", "minimum": 1, "maximum": 999},
                    "y": {"type": "integer", "minimum": 1, "maximum": 999},
                    "double_click": {"type": "boolean"}
                }));
                left_click["description"] = json!("Primary left-click (or double-click) at normalized 1..999 window coordinates. Use this for 'click ...', 'click right in the center', or 'click right here'.");
                options.push(left_click);
                let mut right_click = object(json!({
                    "operation": {"type": "string", "enum": ["right_click_point"]},
                    "x": {"type": "integer", "minimum": 1, "maximum": 999},
                    "y": {"type": "integer", "minimum": 1, "maximum": 999}
                }));
                right_click["description"] = json!("Secondary context-menu right-click ONLY when the user explicitly requests right-clicking ('right-click ...') or opening a context menu.");
                options.push(right_click);
                options.push(object(json!({
                    "operation": {"type": "string", "enum": ["drag_point"]},
                    "from_x": {"type": "integer", "minimum": 1, "maximum": 999},
                    "from_y": {"type": "integer", "minimum": 1, "maximum": 999},
                    "to_x": {"type": "integer", "minimum": 1, "maximum": 999},
                    "to_y": {"type": "integer", "minimum": 1, "maximum": 999}
                })));
                let batch_items: Vec<Value> = options
                    .iter()
                    .filter(|item| {
                        item["properties"]["operation"]["enum"]
                            .as_array()
                            .and_then(|arr| arr.first())
                            .and_then(Value::as_str)
                            .is_some_and(|op| {
                                matches!(
                                    op,
                                    "press"
                                        | "focus_field"
                                        | "press_key"
                                        | "type_text"
                                        | "click_point"
                                        | "right_click_point"
                                        | "drag_point"
                                )
                            })
                    })
                    .cloned()
                    .collect();
                if batch_items.len() >= 2 {
                    let mut batch_schema = object(json!({
                        "operation": {"type": "string", "enum": ["batch"]},
                        "steps": {
                            "type": "array",
                            "minItems": 2,
                            "maxItems": 5,
                            "items": {"anyOf": batch_items}
                        }
                    }));
                    batch_schema["description"] = json!(
                        "Execute 2 to 5 sequential in-window primitives in one pipelined batch (for example `focus_field` + `type_text`, or `press_key` `cmd+l`/`cmd+t` + `type_text` with `submit: true`), stopping immediately if any step diverges or the user interrupts."
                    );
                    options.push(batch_schema);
                }
            }
            true
        }
        _ => true,
    });
}

pub(crate) fn bind(name: &str, raw: &str) -> Answer<(Value, Plan)> {
    let entry = crate::agent::catalog::registration(name)?;
    if !raw.trim_start().starts_with('{') {
        return Err(INVALID);
    }
    let plan = (entry.executor)(raw)?;
    if matches!(
        plan,
        Plan::WindowAction {
            tool: WindowTool::EditText { .. }
        } | Plan::WindowStep {
            tool: WindowTool::EditText { .. }
        }
    ) {
        return Err(INVALID);
    }
    if plan.decision() != name || !entry.allows(risk(&plan)) {
        return Err(INVALID);
    }
    let args: Value = serde_json::from_str(raw).map_err(|_| INVALID)?;
    // A missing target from a provider is not evidence that the user
    // meant the current window. Local legacy fixtures decode separately.
    let resize = matches!(
        &plan,
        Plan::WindowAction {
            tool: WindowTool::Wider { .. } | WindowTool::Narrower { .. }
        }
    );
    if resize != args["tool"].get("app").is_some() {
        return Err(INVALID);
    }
    Ok((args, plan))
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
            Profile::VisualTask,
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
        let visual_task_tools = Menu::reference(Profile::VisualTask)
            .offered(Some(&crate::agent::tests::checkbox()))
            .unwrap();
        assert!(visual_task_tools
            .iter()
            .any(|t| t["name"] == "window_action"));
        assert!(!visual_task_tools
            .iter()
            .any(|t| matches!(t["name"].as_str(), Some("open_app" | "move_files"))));
        assert!(bind("window_step", r#"{"tool":{"operation":"wider"}}"#).is_ok());
        for raw in [
            r#"{"kind":"open_app","app":"Other"}"#,
            r#"{"tool":{"operation":"send"}}"#,
            r#"{"tool":{"operation":"wider","operation":"undo"}}"#,
            r#"{"tool":{"operation":"wider"},"tier":1}"#,
        ] {
            assert!(bind("window_step", raw).is_err());
        }
        let obs = crate::agent::tests::checkbox();
        for raw in [
            r#"{"tool":{"operation":"press_key","key":"space","modifiers":[]}}"#,
            r#"{"tool":{"operation":"press_key","key":"[","modifiers":["cmd"]}}"#,
            r#"{"tool":{"operation":"press_key","key":"l","modifiers":["ctrl"]}}"#,
            r#"{"tool":{"operation":"press_key","key":"left","modifiers":["alt"]}}"#,
            r#"{"tool":{"operation":"press_key","key":"page_down","modifiers":[]}}"#,
            r#"{"tool":{"operation":"type_text","text":"open source skydive","submit":true}}"#,
            r#"{"tool":{"operation":"type_text","text":"Hi Team,\n\nQ4 Summary","submit":false}}"#,
            r#"{"tool":{"operation":"click_point","x":500,"y":300,"double_click":false}}"#,
            r#"{"tool":{"operation":"right_click_point","x":500,"y":300}}"#,
            r#"{"tool":{"operation":"drag_point","from_x":250,"from_y":300,"to_x":750,"to_y":300}}"#,
            r#"{"tool":{"operation":"batch","steps":[{"operation":"press_key","key":"l","modifiers":["cmd"]},{"operation":"type_text","text":"github.com","submit":true}]}}"#,
        ] {
            let (_, plan) = bind("window_action", raw).unwrap();
            assert!(crate::agent::validate(plan, Some(&obs), false).is_ok());
        }
        for raw in [
            r#"{"tool":{"operation":"press_key","key":"q","modifiers":["cmd"]}}"#,
            r#"{"tool":{"operation":"press_key","key":"w","modifiers":["cmd"]}}"#,
            r#"{"tool":{"operation":"press_key","key":"return","modifiers":["cmd"]}}"#,
            r#"{"tool":{"operation":"type_text","text":"my password is 123","submit":false}}"#,
            r#"{"tool":{"operation":"type_text","text":"tab\there","submit":false}}"#,
            r#"{"tool":{"operation":"click_point","x":0,"y":500,"double_click":false}}"#,
            r#"{"tool":{"operation":"click_point","x":500,"y":1000,"double_click":true}}"#,
            r#"{"tool":{"operation":"right_click_point","x":0,"y":500}}"#,
            r#"{"tool":{"operation":"drag_point","from_x":400,"from_y":400,"to_x":400,"to_y":400}}"#,
            r#"{"tool":{"operation":"drag_point","from_x":400,"from_y":400,"to_x":1000,"to_y":400}}"#,
            r#"{"tool":{"operation":"batch","steps":[{"operation":"press_key","key":"l","modifiers":["cmd"]}]}}"#,
            r#"{"tool":{"operation":"batch","steps":[{"operation":"undo"},{"operation":"press_key","key":"l","modifiers":["cmd"]}]}}"#,
        ] {
            let (_, plan) = bind("window_action", raw).unwrap();
            assert!(crate::agent::validate(plan, Some(&obs), false).is_err());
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
    assert!(!action.to_string().contains("\"edit_text\""));
    assert!(tools.iter().any(|s| s["name"] == "edit_draft"));
    let raw = r#"{"tool":{"operation":"edit_text","element_id":"draft:1","text":"Report","mode":"replace_selection"}}"#;
    assert!(bind("window_action", raw).is_err());
    assert!(bind("window_step", raw).is_err());
    // Locally materialized edits still bind to the exact observed draft.
    let plan = Plan::WindowAction {
        tool: serde_json::from_value(serde_json::from_str::<Value>(raw).unwrap()["tool"].clone())
            .unwrap(),
    };
    assert!(crate::agent::validate(plan.clone(), Some(&obs), false).is_ok());
    assert!(crate::agent::validate(plan.clone(), Some(&obs), true).is_err());
    obs.elements[0].id = "draft:2".into();
    assert!(crate::agent::validate(plan, Some(&obs), false).is_err());
}

#[cfg(test)]
#[test]
fn only_an_ordinary_resize_can_name_an_app_and_the_provider_must_include_the_field() {
    use crate::agent::{Menu, Profile};
    for operation in ["wider", "narrower"] {
        let legacy = json!({"tool":{"operation":operation}});
        let current = json!({"tool":{"operation":operation,"app":null}});
        let explicit = json!({"tool":{"operation":operation,"app":"Editor"}});
        let (_, plan) = bind("window_action", &current.to_string()).unwrap();
        let internal: Plan = serde_json::from_value(json!({
            "kind":"window_action","tool":legacy["tool"]
        }))
        .unwrap();
        assert_eq!(plan, internal);
        assert!(bind("window_action", &legacy.to_string()).is_err());
        assert!(bind("window_action", &explicit.to_string()).is_ok());
        assert!(bind("window_step", &legacy.to_string()).is_ok());
        assert!(bind("window_step", &explicit.to_string()).is_err());
        assert!(bind("window_step", &current.to_string()).is_err());
    }
    for raw in [
        r#"{"tool":{"operation":"wider","app":null,"app":"Editor"}}"#,
        r#"{"tool":{"operation":"narrower","app":true}}"#,
        r#"{"tool":{"operation":"wider","app":"Editor","id":7}}"#,
        r#"{"tool":{"operation":"undo","app":"Editor"}}"#,
        r#"{"tool":{"operation":"select_tab","element_id":"a","app":"Editor"}}"#,
    ] {
        assert!(bind("window_action", raw).is_err());
    }
    for profile in [Profile::Task, Profile::Progress, Profile::Task] {
        let tools = Menu::reference(profile).offered(None).unwrap();
        for name in ["window_action", "window_step"] {
            let tool = tools.iter().find(|s| s["name"] == name).unwrap();
            let options = tool["parameters"]["properties"]["tool"]["anyOf"]
                .as_array()
                .unwrap();
            for option in options {
                let fields = &option["properties"];
                if name == "window_action"
                    && fields["operation"]["enum"] == json!(["wider", "narrower"])
                {
                    assert!(option["required"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("app")));
                    let ty = if profile == Profile::Task {
                        json!(["string", "null"])
                    } else {
                        json!("null")
                    };
                    assert_eq!(fields["app"]["type"], ty);
                } else {
                    assert!(fields.get("app").is_none());
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn scoped_actions_never_offer_an_ambiguous_disabled_or_offscreen_id() {
    use crate::agent::{Menu, Profile};
    let mut obs = crate::agent::tests::checkbox();
    let base = obs.elements[0].clone();
    obs.elements.clear();
    for (i, role) in [
        "AXRow",
        "AXButton",
        "TabItem",
        "AXDisclosureTriangle",
        "AXScrollBar",
    ]
    .into_iter()
    .enumerate()
    {
        let mut el = base.clone();
        el.id = format!("current-{i}");
        el.label = format!("Layout {i}");
        el.role = role.into();
        el.bounds.width = 10.;
        el.bounds.height = 24.;
        obs.elements.push(el.clone());
        for bad in ["duplicate", "disabled", "offscreen"] {
            let mut decoy = el.clone();
            decoy.id = format!("stale-{i}-{bad}");
            match bad {
                "duplicate" => obs.elements.push(decoy.clone()),
                "disabled" => decoy.enabled = false,
                _ => decoy.bounds.x = 10000.,
            }
            obs.elements.push(decoy);
        }
    }
    let menu = Menu::reference(Profile::Task);
    for schema in menu.offered(Some(&obs)).unwrap() {
        assert!(!schema.to_string().contains("stale-"));
        if !matches!(
            schema["name"].as_str(),
            Some("window_action" | "window_step")
        ) {
            continue;
        }
        let options = schema["parameters"]["properties"]["tool"]["anyOf"]
            .as_array()
            .unwrap();
        for (i, (verb, id_key)) in [
            ("select_row", "row_id"),
            ("press", "press_id"),
            ("select_tab", "tab_id"),
            ("toggle", "toggle_id"),
            ("scroll_down", "scroll_down_id"),
        ]
        .into_iter()
        .enumerate()
        {
            let action = options
                .iter()
                .find(|op| op["properties"]["operation"]["enum"] == json!([verb]))
                .unwrap();
            // Disclosure triangles support opening or a verified toggle.
            let ids = if verb == "press" {
                json!(["current-1", "current-3"])
            } else {
                json!([format!("current-{i}")])
            };
            assert_eq!(action["properties"][id_key]["enum"], ids);
            let encoded = action["properties"].to_string();
            assert!(
                encoded.find("\"operation\"").unwrap() < encoded.find(id_key).unwrap(),
                "operation discriminator must precede {id_key} in serialized strict schema: {encoded}"
            );
        }
    }
    let (_, via_wire) = bind(
        "window_step",
        r#"{"tool":{"operation":"press","press_id":"current-1"}}"#,
    )
    .unwrap();
    let (_, via_legacy) = bind(
        "window_step",
        r#"{"tool":{"operation":"press","element_id":"current-1"}}"#,
    )
    .unwrap();
    assert_eq!(via_wire, via_legacy);
    obs.semantic_available = false;
    let tools = menu.offered(Some(&obs)).unwrap();
    assert!(!tools.iter().any(|s| matches!(
        s["name"].as_str(),
        Some("inspect_control" | "guide_element" | "clarify")
    )));
    assert!(!tools.iter().any(|s| s.to_string().contains("current-")));
}

#[test]
fn site_search_has_one_binding_and_no_ambient_scope() {
    use crate::agent::{Menu, Profile};
    let raw = r#"{"host":"www.example.org","query":"test"}"#;
    let (_, plan) = bind("request_search_scope", raw).unwrap();
    assert!(Menu::reference(Profile::Task).contains(&plan));
    for p in [
        Profile::Launch,
        Profile::Progress,
        Profile::Text,
        Profile::Checked,
        Profile::Vision,
        Profile::Guide,
        Profile::Links,
        Profile::Source,
    ] {
        assert!(!Menu::reference(p).contains(&plan));
    }
    for invalid in [
        r#"{"host":"www.example.org","host":"other.com","query":"test"}"#,
        r#"{"host":"www.example.org","query":"test","url":"https://example.org"}"#,
        r#"{"host":"www.example.org","query":"test","approved":true}"#,
    ] {
        assert!(bind("request_search_scope", invalid).is_err());
    }
    assert!(bind(
        "window_action",
        r#"{"tool":{"operation":"request_search_scope","host":"www.example.org","query":"test"}}"#
    )
    .is_err());
    let ctx = crate::agent::DesktopContext {
        platform: "macos",
        ..Default::default()
    };
    assert!(crate::agent::validate_with_context(plan, None, Some(&ctx), true).is_err());
}
