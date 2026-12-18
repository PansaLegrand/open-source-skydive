//! A scope supplies facts and usable operations. The provider chooses a
//! single invocation. Neither tool arguments nor prose confer authority.
use super::{
    functions::{self, Function},
    registry::Registration,
    Answer, Settings,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use skydive_controller::RiskTier;
use std::{collections::HashSet, sync::OnceLock};

pub const INVALID: &str = "Action unavailable in the current view.";
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Verb {
    Observe,
    OpenWindow,
    Navigate,
    FocusField,
    FillField,
    SubmitForm,
    ResolvePanel,
    NewDocument,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    instruction: String,
    tools: Vec<Registration<Verb>>,
}
fn catalog() -> Answer<&'static Catalog> {
    static CATALOG: OnceLock<Answer<Catalog>> = OnceLock::new();
    CATALOG
        .get_or_init(|| {
            let c: Catalog = serde_json::from_str(include_str!("../../../pi/tools.json"))
                .map_err(|_| INVALID)?;
            let mut seen = HashSet::new();
            for r in &c.tools {
                r.validate()?;
                let tier = if r.executor == Verb::Observe {
                    RiskTier::ReadOnly
                } else {
                    RiskTier::Bounded
                };
                if !seen.insert(r.executor)
                    || !r.allows(tier)
                    || json!(r.executor) != r.schema["name"]
                    || r.schema["parameters"]["required"] != json!(["target", "activity"])
                {
                    return Err(INVALID);
                }
            }
            Ok(c)
        })
        .as_ref()
        .map_err(|e| *e)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Working,
    Verified,
    Blocked,
}
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub state: State,
    pub facts: Value,
    pub tools: Vec<Verb>,
}
impl Snapshot {
    pub fn working(facts: Value, tools: Vec<Verb>) -> Self {
        Self {
            state: State::Working,
            facts,
            tools,
        }
    }
    pub fn verified(facts: Value) -> Self {
        Self {
            state: State::Verified,
            facts,
            tools: vec![],
        }
    }
    pub fn blocked(facts: Value) -> Self {
        Self {
            state: State::Blocked,
            facts,
            tools: vec![],
        }
    }
}
#[derive(Debug)]
pub enum Choice {
    Use(Verb),
    Answer(String),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    target: String,
    activity: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    text: String,
    outcome: String,
}

pub struct View<'a> {
    pub task: &'a str,
    pub scope: &'a Value,
    pub snapshot: &'a Snapshot,
    pub receipts: &'a [Value],
    pub prior: &'a [Value],
    pub earlier_summary: Option<&'a Value>,
}
impl View<'_> {
    fn target(&self) -> String {
        format!("control-{}", self.receipts.len() + 1)
    }
    fn outcome(&self) -> &'static str {
        if self.snapshot.state == State::Verified {
            "verified"
        } else {
            "incomplete"
        }
    }
    fn prompt(&self) -> String {
        let mut payload = json!({
            "user_request": self.task,
            "authorized_scope": self.scope,
            "tool_results": self.receipts,
            "completed_scopes": self.prior,
            "observed": self.snapshot.facts,
            "state": self.snapshot.state,
            "current_target": self.target(),
        });
        if let Some(summary) = self.earlier_summary {
            payload["earlier_tool_results_summary"] = summary.clone();
        }
        payload.to_string()
    }
    fn bind(&self, name: &str, raw: &str) -> Answer<(Value, Choice)> {
        if name == "answer" {
            let Response { text, outcome } = serde_json::from_str(raw).map_err(|_| INVALID)?;
            if outcome != self.outcome()
                || text.trim().is_empty()
                || text.len() > 4000
                || text
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
            {
                return Err(INVALID);
            }
            return Ok((json!({}), Choice::Answer(text)));
        }
        let Target { target, activity } = serde_json::from_str(raw).map_err(|_| INVALID)?;
        if activity.trim().is_empty()
            || activity.chars().count() > 100
            || activity.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        {
            return Err(INVALID);
        }
        let entry = catalog()?
            .tools
            .iter()
            .find(|r| r.schema["name"] == name)
            .ok_or(INVALID)?;
        if self.snapshot.state != State::Working
            || !self.snapshot.tools.contains(&entry.executor)
            || target != self.target()
        {
            return Err(INVALID);
        }
        Ok((
            json!({"target":target,"activity":activity}),
            Choice::Use(entry.executor),
        ))
    }
    fn offer(&self) -> Answer<Vec<Value>> {
        let mut tools = vec![];
        if self.snapshot.state == State::Working {
            for r in &catalog()?.tools {
                if self.snapshot.tools.contains(&r.executor) {
                    let mut schema = r.schema.clone();
                    schema["parameters"]["properties"]["target"]["enum"] = json!([self.target()]);
                    tools.push(schema);
                }
            }
        }
        tools.push(json!({"type":"function","name":"answer","strict":true,
            "description":"Respond to the user when verified, blocked or in need of clarification. Match the observed outcome. Never imply an incomplete task succeeded.",
            "parameters":{"type":"object","properties":{"text":{"type":"string"},"outcome":{"type":"string","enum":[self.outcome()]}},"required":["text","outcome"],"additionalProperties":false}}));
        Ok(tools)
    }
    pub async fn decide(&self, cfg: &Settings) -> Answer<Function<Choice>> {
        let body = super::request_body(cfg, &[], &self.prompt(), None, &catalog()?.instruction);
        functions::select(
            cfg,
            body,
            &self.offer()?,
            |name, raw| self.bind(name, raw),
            |_, _| {},
        )
        .await
    }

    #[cfg(any(test, debug_assertions))]
    pub fn synthetic(&self, name: &str, id: usize) -> Answer<Function<Choice>> {
        let args = if name == "answer" {
            json!({"text":"Response from test model","outcome":self.outcome()})
        } else {
            json!({"target":self.target(),"activity":"Checking the current view"})
        };
        let (args, operation) = self.bind(name, &args.to_string())?;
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
    fn only_current_capabilities_and_truthful_outcomes_can_be_bound() {
        let scope = json!({"test":true});
        let snap = Snapshot::working(
            json!({"field":"empty"}),
            vec![Verb::FocusField, Verb::FillField, Verb::Observe],
        );
        let view = View {
            task: "ask",
            scope: &scope,
            snapshot: &snap,
            receipts: &[],
            prior: &[],
            earlier_summary: None,
        };
        let tools = view.offer().unwrap();
        assert_eq!(tools.len(), 4);
        for r in &tools {
            assert!(view.synthetic(r["name"].as_str().unwrap(), 0).is_ok());
        }
        for raw in [
            r#"{"target":"control-2"}"#,
            r#"{"target":"control-1","text":"other"}"#,
            r#"{"target":"control-1","target":"control-1"}"#,
        ] {
            assert!(view.bind("fill_field", raw).is_err());
        }
        assert!(view.synthetic("submit_form", 1).is_err());
        assert!(view
            .bind("answer", r#"{"outcome":"verified","text":"done"}"#)
            .is_err());
        for state in [State::Verified, State::Blocked] {
            let s = Snapshot {
                state,
                ..snap.clone()
            };
            let final_view = View {
                snapshot: &s,
                ..view
            };
            assert_eq!(final_view.offer().unwrap().len(), 1);
            assert!(final_view.synthetic("fill_field", 0).is_err());
        }
    }
}
