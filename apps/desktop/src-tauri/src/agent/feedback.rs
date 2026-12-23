//! Pre-dispatch feedback for Pi. Reconsider a partial or unavailable
//! proposal without activating an app or increasing the original authority.
use super::{catalog::registration, Answer, Menu, Plan, WindowTool};
use serde_json::json;
use skydive_controller::RiskTier;
const INVALID: &str = "A revised proposal exceeded the original scope.";
pub(crate) struct Feedback {
    original: Plan,
    reason: &'static str,
    preserve: bool,
}
impl Feedback {
    pub(crate) fn partial(plan: &Plan) -> Option<Self> {
        let reason = match plan {
            Plan::OpenForTask { .. } => {
                "Only application activation can be verified before a new window grant. Is this necessary to the full goal?"
            }
            Plan::CreateDocument { app, body: None }
                if !crate::native::editor::Open::supports(app) => {
                "The requested application has no dedicated creation adapter. Use `open_app` for that same application to attach its window and create the document via UI controls or `cmd+n`/`ctrl+n`, or retain `create_document` only to offer a reviewed launch."
            }
            _=>return None,
        };
        Some(Self {
            original: plan.clone(),
            reason,
            preserve: true,
        })
    }
    pub(crate) fn unavailable(plan: &Plan, reason: &'static str) -> Self {
        Self {
            original: plan.clone(),
            reason,
            preserve: false,
        }
    }
    fn allowed(&self, name: &str) -> bool {
        if name == self.original.decision() {
            return self.preserve;
        }
        // Only a partial launch can recover the same explicitly requested
        // public search. A refused permission cannot expose another site.
        if name == "request_search_scope" {
            return self.preserve && matches!(self.original, Plan::OpenForTask { .. });
        }
        // An unregistered editor `create_document` can switch to `open_app` for
        // the exact same application so the general attached-window ReAct loop
        // (`cmd+n`/`ctrl+n` or `New` button + `type_text`) can create the doc.
        if name == "open_app" {
            return self.preserve
                && matches!(
                    &self.original,
                    Plan::CreateDocument { app, body: None }
                        if !crate::native::editor::Open::supports(app)
                );
        }
        name != "inspect_control"
            && registration(name).is_ok_and(|tool| tool.allows(RiskTier::ReadOnly))
    }
    pub(crate) fn menu(&self, menu: &Menu) -> Menu {
        menu.restrict_to(|name| self.allowed(name))
    }
    pub(crate) fn query(&self, task: &str) -> String {
        // Never resend a draft, raw diagnostic, path or window value.
        let app = match &self.original {
            Plan::OpenApp { app }
            | Plan::OpenForTask { app }
            | Plan::CreateDocument { app, .. } => Some(app),
            _ => None,
        };
        json!({"original_user_request":task,"proposal_check":{"decision":self.original.decision(),
            "application":app,"issued":false,"evidence":self.reason,"can_keep_original":self.preserve},
            "instruction":"Reconsider the whole request. Choose a better available capability, ask for missing input or explain the blocker. Retain the original proposal unchanged only if still appropriate. No action has run."}).to_string()
    }
    pub(crate) fn accept(&self, task: &str, next: Plan) -> Answer<Plan> {
        if !self.allowed(next.decision())
            || (next.decision() == self.original.decision() && next != self.original)
        {
            return Err(INVALID);
        }
        if let (
            Plan::CreateDocument {
                app: original_app, ..
            },
            Plan::OpenApp { app: next_app },
        ) = (&self.original, &next)
        {
            if next_app != original_app {
                return Err(INVALID);
            }
        }
        if let Plan::WindowAction {
            tool: WindowTool::RequestSearchScope { host, query },
        } = &next
        {
            if crate::native::privacy::sensitive(task) {
                return Err(INVALID);
            }
            crate::native::browser::search::Goal::new(host, query)?;
        }
        Ok(next)
    }
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) async fn replay(
    cfg: &super::Settings,
    task: &str,
    context: &super::DesktopContext,
    menu: &Menu,
    plan: Plan,
) -> Answer<Plan> {
    let Some(f) = Feedback::partial(&plan) else {
        return Ok(plan);
    };
    let next = super::plan_with_menu(
        cfg,
        &f.query(task),
        &[],
        context,
        None,
        None,
        f.menu(menu),
        true,
        |_| {},
    )
    .await?;
    f.accept(task, next)
}

#[cfg(test)]
mod tests {
    use super::super::WindowTool;
    use super::*;
    use crate::agent::Profile;

    #[test]
    fn handoff_recovery_cannot_change_apps_or_invent_a_site_or_query() {
        let original = Plan::OpenForTask {
            app: "Browser".into(),
        };
        let task = "Find red kites on example.org";
        let feedback = Feedback::partial(&original).unwrap();
        let accept = |task: &str, _: &Plan, next: Plan| feedback.accept(task, next);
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
            search("localhost", "red kites"),
            search("example.org", "credit card"),
        ] {
            assert!(accept(task, &original, replacement).is_err());
        }
        assert!(accept(
            "Find my password on example.org",
            &original,
            search("example.org", "red kites")
        )
        .is_err());
        assert_eq!(
            accept(task, &original, original.clone()),
            Ok(original.clone())
        );
        assert!(accept(task, &original, search("example.org", "red kites")).is_ok());
        assert!(accept(
            "Look up rust async on YT",
            &original,
            search("www.youtube.com", "rust async")
        )
        .is_ok());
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
    fn a_rejected_read_cannot_ask_again_or_switch_to_an_effect() {
        let rejected = Plan::ReadWindow {
            source: super::super::SourceKind::Frame,
        };
        let check = Feedback::unavailable(&rejected, "scope denied");
        let menu = check.menu(&Menu::reference(Profile::Task));
        assert!(!menu.contains(&rejected));
        assert!(!check.allowed("request_search_scope"));
        assert!(!menu.contains(&Plan::OpenApp {
            app: "other".into()
        }));
        assert!(menu.contains(&Plan::Answer {
            text: "clarify".into()
        }));
    }
    #[test]
    fn routine_launch_and_narrow_scopes_never_request_a_second_decision() {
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
            assert!(Feedback::partial(&plan).is_none());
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
            assert!(!Menu::reference(scope).contains(&handoff));
        }
        assert!(Feedback::partial(&handoff).is_some());

        let unregistered = Plan::CreateDocument {
            app: "Obsidian".into(),
            body: None,
        };
        let fb = Feedback::partial(&unregistered).unwrap();
        assert!(fb
            .accept(
                "open a new note in Obsidian",
                Plan::OpenApp {
                    app: "Obsidian".into()
                }
            )
            .is_ok());
        assert!(fb
            .accept(
                "open a new note in Obsidian",
                Plan::OpenApp {
                    app: "Notes".into()
                }
            )
            .is_err());
    }
}
