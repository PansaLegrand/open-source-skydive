//! The model chooses a primitive. No raw page content, selectors, site paths,
//! renderer-supplied tools or local control identities enter the prompt.
use super::{
    functions::{self, Function},
    registry::Registration,
    Answer, Settings,
};
use crate::native::browser::search::{Action, Goal, Observation, Operation, Phase};
use serde::Deserialize;
use serde_json::{json, Value};
use skydive_controller::{ActionPolicy, RiskTier};

const INVALID: &str = "The browser action did not match the current view. I stopped here.";
#[derive(Deserialize, serde::Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Executor {
    Observe,
    Stop,
    #[serde(untagged)]
    Change(Action),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    instruction: String,
    tools: Vec<Registration<Executor>>,
}
#[derive(Debug)]
pub(crate) enum Choice {
    Observe,
    Stop,
    Change(Operation),
}
impl Executor {
    fn bind(self, goal: &Goal, obs: &Observation) -> Option<Choice> {
        match self {
            Self::Observe => Some(Choice::Observe),
            Self::Stop => Some(Choice::Stop),
            Self::Change(action) => action.bind(obs, goal).map(Choice::Change),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    target: String,
}

pub(crate) struct View<'a> {
    pub task: &'a str,
    pub goal: &'a Goal,
    pub obs: &'a Observation,
    pub verified: &'a [String],
}
impl View<'_> {
    fn target(&self) -> String {
        format!("control-{}", self.verified.len() + 1)
    }
    fn prompt(&self) -> String {
        let state = match self.obs.state {
            Phase::Start => "No private window yet",
            Phase::Blank => "Blank tab in the approved window",
            Phase::Home => "Reviewed site, one visible empty search field",
            Phase::Focus => "Reviewed site, the empty search field is focused",
            Phase::Fill => "The search field contains the exact approved query",
            Phase::Results => "Verified results",
        };
        json!({"user_request":self.task,"approved_host":self.goal.host(),"approved_text":self.goal.query(),
          "verified_actions":self.verified,"current_observation":state,"target":self.target()}).to_string()
    }
    fn bind(&self, catalog: &Catalog, name: &str, raw: &str) -> Answer<(Value, Choice)> {
        let Args { target } = serde_json::from_str(raw).map_err(|_| INVALID)?;
        if target != self.target() {
            return Err(INVALID);
        }
        let registration = catalog
            .tools
            .iter()
            .find(|entry| entry.schema["name"] == name)
            .ok_or(INVALID)?;
        let choice = registration
            .executor
            .bind(self.goal, self.obs)
            .ok_or(INVALID)?;
        let risk = match &choice {
            Choice::Change(op) => op.risk_tier(),
            _ => RiskTier::ReadOnly,
        };
        if !registration.allows(risk) {
            return Err(INVALID);
        }
        Ok((json!({"target":target}), choice))
    }
    fn offer(&self, catalog: &Catalog) -> Answer<Vec<Value>> {
        let mut tools = vec![];
        let mut names = std::collections::HashSet::new();
        for entry in &catalog.tools {
            entry.validate()?;
            let name = entry.schema["name"].as_str().ok_or(INVALID)?;
            if !names.insert(name)
                || json!(entry.executor) != name
                || entry.schema["parameters"]["required"] != json!(["target"])
            {
                return Err(INVALID);
            }
            if entry.executor.bind(self.goal, self.obs).is_some() {
                let mut schema = entry.schema.clone();
                schema["parameters"]["properties"]["target"]["enum"] = json!([self.target()]);
                tools.push(schema);
            }
        }
        Ok(tools)
    }
    pub(crate) async fn decide(&self, cfg: &Settings) -> Answer<Function<Choice>> {
        let catalog: Catalog =
            serde_json::from_str(include_str!("../../../pi/browser.json")).map_err(|_| INVALID)?;
        let tools = self.offer(&catalog)?;
        let body = super::request_body(cfg, &[], &self.prompt(), None, &catalog.instruction);
        functions::select(
            cfg,
            body,
            &tools,
            |name, raw| self.bind(&catalog, name, raw),
            |_, _| {},
        )
        .await
    }
}

#[cfg(test)]
impl View<'_> {
    pub(crate) fn synthetic(&self, name: &str, id: usize) -> Answer<Function<Choice>> {
        let catalog: Catalog =
            serde_json::from_str(include_str!("../../../pi/browser.json")).unwrap();
        let (args, operation) =
            self.bind(&catalog, name, &json!({"target":self.target()}).to_string())?;
        Ok(Function {
            name: name.to_owned(),
            id: format!("call-{id}"),
            operation,
            args,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capability_filter_does_not_choose_the_action_or_leak_page_data() {
        let catalog: Catalog =
            serde_json::from_str(include_str!("../../../pi/browser.json")).unwrap();
        let goal = Goal::new("www.example.com", "test").unwrap();
        let obs = Observation {
            tab: 134567,
            document: 523458,
            field: 37845,
            state: Phase::Home,
        };
        let view = View {
            task: "find test on example",
            goal: &goal,
            obs: &obs,
            verified: &[],
        };
        let offer = view.offer(&catalog).unwrap();
        let names = offer
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(names, ["focus_field", "fill_field", "observe", "stop"]);
        for name in names {
            assert!(view
                .bind(&catalog, name, r#"{"target":"control-1"}"#)
                .is_ok());
            for args in [
                r#"{"target":"control-2"}"#,
                r#"{"target":"control-1","text":"other"}"#,
                r#"{"target":"control-1","target":"control-1"}"#,
            ] {
                assert!(view.bind(&catalog, name, args).is_err());
            }
        }
        assert!(view
            .bind(&catalog, "submit_form", r#"{"target":"control-1"}"#)
            .is_err());
        for value in ["134567", "523458", "37845"] {
            assert!(!view.prompt().contains(value));
        }
    }
}
