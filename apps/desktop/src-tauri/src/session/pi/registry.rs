//! One private registration per native browser tool. No executor identifiers
//! or tier metadata are sent to the model. The controller checks risk again.
use super::*;
use native::browser::{ListTool, Page};
use serde_json::{json, Value};
use skydive_controller::ActionPolicy;
use std::{collections::HashSet, sync::OnceLock};

const INVALID: &str = "Invalid or unavailable scoped tool.";
const DEFINITIONS: &str = include_str!("../../../../pi/functions.json");

type Registration = crate::agent::registry::Registration<Executor>;

#[derive(Clone, Copy, Deserialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Executor {
    Filter,
    ScrollDown,
    FollowLink,
}

#[derive(Debug)]
pub(super) enum Operation {
    List(ListTool),
    Link(String),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Text {
    element_id: String,
    text: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Click {
    element_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scroll {}

impl Executor {
    fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Filter => &["element_id", "text"],
            Self::ScrollDown => &[],
            Self::FollowLink => &["element_id"],
        }
    }
    fn available(self, page: &Page) -> bool {
        match self {
            Self::Filter => page.viewport.as_ref().is_some_and(|v| v.query.is_empty()),
            Self::ScrollDown => ListTool::ScrollDown.available(page),
            Self::FollowLink => page
                .links
                .first()
                .is_some_and(|l| page.resolve(&l.id).is_some()),
        }
    }
}

fn parse(data: &str) -> Answer<Vec<Registration>> {
    let entries: Vec<Registration> = serde_json::from_str(data).map_err(|_| INVALID)?;
    let mut names = HashSet::new();
    let mut executors = HashSet::new();
    if entries.is_empty() {
        return Err(INVALID);
    }
    for entry in &entries {
        entry.validate()?;
        let schema = &entry.schema;
        let name = schema["name"].as_str().ok_or(INVALID)?;
        let fields = entry.executor.fields();
        let properties = schema["parameters"]["properties"]
            .as_object()
            .ok_or(INVALID)?;
        let required = schema["parameters"]["required"].as_array().ok_or(INVALID)?;
        if schema.as_object().is_none_or(|s| s.len() != 5)
            || schema["description"]
                .as_str()
                .is_none_or(|d| d.trim().is_empty())
            || entry.tier != 1
            || !matches!(
                (entry.executor, name),
                (Executor::Filter, "type_text")
                    | (Executor::ScrollDown, "scroll")
                    | (Executor::FollowLink, "click_element")
            )
            || name.is_empty()
            || !names.insert(name)
            || !executors.insert(entry.executor)
            || schema["type"] != "function"
            || schema["strict"] != true
            || schema["parameters"]["type"] != "object"
            || schema["parameters"]["additionalProperties"] != false
            || properties.len() != fields.len()
            || required.len() != fields.len()
            || fields.iter().any(|&key| {
                !required.iter().any(|r| r == key)
                    || !properties.get(key).is_some_and(|p| p["type"] == "string")
            })
        {
            return Err(INVALID);
        }
    }
    Ok(entries)
}

fn registry() -> Answer<&'static [Registration]> {
    static TOOLS: OnceLock<Answer<Vec<Registration>>> = OnceLock::new();
    TOOLS
        .get_or_init(|| parse(DEFINITIONS))
        .as_deref()
        .map_err(|e| *e)
}

pub(super) fn offer(page: &Page) -> Answer<Vec<Value>> {
    Ok(registry()?
        .iter()
        .filter(|r| r.executor.available(page))
        .map(|r| r.schema.clone())
        .collect())
}

pub(super) fn bind(page: &Page, name: &str, raw: &str) -> Answer<(Value, Operation)> {
    let entry = registry()?
        .iter()
        .find(|r| r.schema["name"] == name && r.executor.available(page))
        .ok_or(INVALID)?;
    if !raw.trim_start().starts_with('{') {
        return Err(INVALID);
    }
    let (args, op) = match entry.executor {
        Executor::Filter => {
            let a: Text = serde_json::from_str(raw).map_err(|_| INVALID)?;
            (
                json!(a),
                Operation::List(ListTool::Filter {
                    element_id: a.element_id,
                    text: a.text,
                }),
            )
        }
        Executor::ScrollDown => {
            serde_json::from_str::<Scroll>(raw).map_err(|_| INVALID)?;
            (json!({}), Operation::List(ListTool::ScrollDown))
        }
        Executor::FollowLink => {
            let a: Click = serde_json::from_str(raw).map_err(|_| INVALID)?;
            (json!(a), Operation::Link(a.element_id))
        }
    };
    let tier = match &op {
        Operation::List(tool) if tool.available(page) => tool.risk_tier(),
        Operation::Link(id) => page.resolve(id).ok_or(INVALID)?.risk_tier(),
        _ => return Err(INVALID),
    };
    if !entry.allows(tier) || !tier.permits_action() {
        return Err(INVALID);
    }
    Ok((args, op))
}

#[cfg(test)]
mod tests {
    use super::*;
    use native::browser::{Link, Viewport};

    #[test]
    fn registry_rejects_duplicate_names_unreviewed_risks_and_changed_schemas() {
        let entries: Value = serde_json::from_str(DEFINITIONS).unwrap();
        assert_eq!(parse(DEFINITIONS).unwrap().len(), 3);
        for mode in 0..10 {
            let mut changed = entries.clone();
            match mode {
                0 => changed[0]["tier"] = json!(0),
                1 => changed[0]["tier"] = json!(2),
                2 => changed[0]["executor"] = json!("shell"),
                3 => changed[1]["schema"]["name"] = entries[0]["schema"]["name"].clone(),
                4 => changed[0]["executor"] = entries[1]["executor"].clone(),
                5 => changed[0]["schema"]["parameters"]["additionalProperties"] = json!(true),
                6 => changed[0]["schema"]["parameters"]["required"] = json!(["element_id"]),
                7 => {
                    changed[0]["schema"]["parameters"]["properties"]["text"]["type"] =
                        json!("integer")
                }
                8 => changed[0]["schema"]["tier"] = json!(1),
                _ => changed[0]["schema"]["strict"] = json!(false),
            }
            assert!(
                parse(&changed.to_string()).is_err(),
                "accepted invalid registration {mode}"
            );
        }
    }

    #[test]
    fn browser_offer_and_binding_use_the_same_scoped_registration() {
        let mut page = Page {
            tab: 1,
            revision: 1,
            document: 1,
            links: vec![],
            viewport: Some(Viewport {
                filter_id: "filter".into(),
                query: String::new(),
                offset: 0,
                next: None,
            }),
        };
        let only = |page: &Page, name: &str| {
            let offered = offer(page).unwrap();
            assert_eq!(offered.len(), 1);
            assert_eq!(offered[0]["name"], name);
            assert!(offered[0].get("tier").is_none() && offered[0].get("executor").is_none());
        };
        only(&page, "type_text");
        let filter = r#"{"element_id":"filter","text":"Sales"}"#;
        assert!(matches!(
            bind(&page, "type_text", filter),
            Ok((_, Operation::List(ListTool::Filter { .. })))
        ));
        assert!(bind(&page, "scroll", "{}").is_err());
        for invalid in [
            r#"{"element_id":"wrong","text":"Sales"}"#,
            r#"{"element_id":"filter","text":"Sales","submit":true}"#,
            r#"{"element_id":"filter","text":"Sales","text":"Other"}"#,
            r#"["filter","Sales"]"#,
        ] {
            assert!(bind(&page, "type_text", invalid).is_err());
        }
        page.viewport.as_mut().unwrap().query = "Sales".into();
        page.viewport.as_mut().unwrap().next = Some(400);
        only(&page, "scroll");
        assert!(bind(&page, "type_text", filter).is_err());
        assert!(matches!(
            bind(&page, "scroll", "{}"),
            Ok((_, Operation::List(ListTool::ScrollDown)))
        ));
        assert!(bind(&page, "scroll", r#"{"amount":1000}"#).is_err());
        page.viewport = None;
        page.links.push(Link {
            id: "r3".into(),
            label: "Report".into(),
            destination: 7,
        });
        only(&page, "click_element");
        let click = r#"{"element_id":"r3"}"#;
        assert!(matches!(
            bind(&page, "click_element", click),
            Ok((_, Operation::Link(_)))
        ));
        assert!(bind(
            &page,
            "click_element",
            r#"{"element_id":"r3","url":"other"}"#
        )
        .is_err());
        page.links[0].id = "r4".into();
        assert!(bind(&page, "click_element", click).is_err());
        page.links.clear();
        assert!(offer(&page).unwrap().is_empty());
    }
}
