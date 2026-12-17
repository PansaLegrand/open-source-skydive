//! An app handoff cannot by itself fulfill a public search. Before presenting
//! that partial goal, let the model reconsider once within the original menu.
//! The second response can never grant an automatic launch or a new mutation.
use super::{
    desktop_tools, functions, request_body, validate_with_context, Answer, DesktopContext, Menu,
    Plan, Settings, WindowTool,
};
use crate::native;

const INVALID: &str = "I couldn’t verify the full request. Nothing was opened.";

fn candidate<'a>(plan: &'a Plan, menu: &Menu, context: &DesktopContext) -> Option<&'a str> {
    if !cfg!(target_os = "macos")
        || context.platform != "macos"
        || context.browser.is_some()
        || !menu.permits_search_review()
        || !menu.contains(plan)
    {
        return None;
    }
    match plan {
        Plan::OpenForTask { app } => Some(app),
        Plan::CreateDocument { app, body: None } if !native::editor::Open::supports(app) => {
            Some(app)
        }
        _ => None,
    }
}

fn accept(task: &str, original: &Plan, next: Plan) -> Answer<Plan> {
    match &next {
        Plan::Answer { .. } => {}
        Plan::WindowAction {
            tool: WindowTool::RequestSearchScope { host, query },
        } => {
            native::browser::search::Goal::new(host, query)?.check_request(task)?;
        }
        _ if &next == original => {}
        _ => return Err(INVALID),
    }
    Ok(next)
}

pub(crate) async fn resolve(
    cfg: &Settings,
    task: &str,
    context: &DesktopContext,
    menu: &Menu,
    original: Plan,
) -> Answer<Plan> {
    let Some(app) = candidate(&original, menu, context) else {
        return Ok(original);
    };
    let mut tools = menu.offered(None)?;
    tools.retain(|t| {
        matches!(t["name"].as_str(), Some("answer" | "request_search_scope"))
            || t["name"] == original.decision()
    });
    for schema in &mut tools {
        if schema["name"] == original.decision() {
            schema["parameters"]["properties"]["app"]["enum"] = serde_json::json!([app]);
        }
    }
    // Send only the already submitted words and the previously proposed
    // exact app. Window context, history and other app names are unnecessary.
    let system = format!("{}\nCheck whether the proposed handoff would lose the goal. Nothing has opened. If the request is a direct public site search, use request_search_scope for the website and literal query. This includes opening its browser. Questions, negation, missing details, or unsupported combinations require an answer. Otherwise repeat the original proposal only if it fits the request.", menu.tool_instructions());
    let prompt = serde_json::json!({
        "request": task,
        "proposed": { "operation": original.decision(), "app": app }
    });
    let body = request_body(cfg, &[], &prompt.to_string(), None, &system);
    let next = functions::desktop(cfg, body, &tools, desktop_tools::bind, |_, _| {}).await?;
    let next = validate_with_context(next, None, Some(context), false)?;
    if !menu.contains(&next) {
        return Err(INVALID);
    }
    accept(task, &original, next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Profile;

    #[test]
    fn only_the_original_handoff_or_a_read_only_decision_survives() {
        let original = Plan::OpenForTask {
            app: "Browser".into(),
        };
        let task = "Find red kites on example.org";
        let search = |host: &str, query: &str| Plan::WindowAction {
            tool: WindowTool::RequestSearchScope {
                host: host.into(),
                query: query.into(),
            },
        };
        for replacement in [
            Plan::OpenApp {
                app: "Browser".into(),
            },
            Plan::OpenForTask {
                app: "Another".into(),
            },
            Plan::CreateDocument {
                app: "Browser".into(),
                body: None,
            },
            search("other.org", "red kites"),
            search("example.org", "unrelated"),
        ] {
            assert!(accept(task, &original, replacement).is_err());
        }
        assert_eq!(
            accept(task, &original, original.clone()),
            Ok(original.clone())
        );
        assert!(accept(task, &original, search("example.org", "red kites")).is_ok());
        assert!(accept(
            task,
            &original,
            Plan::Answer {
                text: "Which site?".into()
            }
        )
        .is_ok());
    }

    #[test]
    fn routine_launch_and_narrow_scopes_never_request_a_second_decision() {
        let ctx = DesktopContext {
            platform: "macos",
            ..Default::default()
        };
        let menu = Menu::reference(Profile::Task);
        for plan in [
            Plan::OpenApp {
                app: "Browser".into(),
            },
            Plan::Answer {
                text: "Use the Dock".into(),
            },
            Plan::CreateDocument {
                app: "Other".into(),
                body: Some("Draft".into()),
            },
        ] {
            assert!(candidate(&plan, &menu, &ctx).is_none());
        }
        let handoff = Plan::OpenForTask {
            app: "Browser".into(),
        };
        for scope in [
            Profile::Text,
            Profile::Vision,
            Profile::Guide,
            Profile::Launch,
            Profile::Progress,
        ] {
            assert!(candidate(&handoff, &Menu::reference(scope), &ctx).is_none());
        }
        assert_eq!(
            candidate(&handoff, &menu, &ctx).is_some(),
            cfg!(target_os = "macos")
        );
        assert!(candidate(&handoff, &menu, &DesktopContext::default()).is_none());
    }
}
