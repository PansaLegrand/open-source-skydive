//! Short, evidence-driven planning in one selected window. Only host observations
//! enter the working set. Reading a value cannot issue a desktop permit.
use super::{Answer, Plan, WindowTool};
use crate::native::{self, UiElement, WindowInfo, WindowObservation};
use serde_json::json;
use std::future::Future;

pub(super) const MAX_READS: usize = 3;
const CHANGED: &str = "A checked control changed. Ask again to use the current view.";
const STOPPED: &str = "The request was stopped or replaced.";
const INVALID: &str = "The planner exceeded the inspected controls’ scope. Nothing changed.";

#[derive(Clone, Debug, PartialEq)]
pub struct Inspection {
    element: UiElement,
    state: i64,
}
impl Inspection {
    pub fn read(
        obs: &WindowObservation,
        id: &str,
        lookup: impl FnOnce(&WindowInfo, &str) -> Answer<(UiElement, i64)>,
    ) -> Answer<Self> {
        let mut hits = obs.elements.iter().filter(|e| e.id == id);
        let el = hits.next().ok_or(CHANGED)?;
        if !obs.semantic_available
            || hits.next().is_some()
            || !native::has_binary_control_shape(el)
            || !el.bounds.intersects(obs.window.bounds)
            || el.label.len() > 192
            || el.label.chars().any(char::is_control)
        {
            return Err(CHANGED);
        }
        let (element, state) = lookup(&obs.window, id)?;
        if !matches!(state, 0 | 1) || element != *el {
            return Err(CHANGED);
        }
        Ok(Self { element, state })
    }

    pub fn check(&self, proposal: &Plan) -> Answer<()> {
        match proposal {
            Plan::Answer { .. } => Ok(()),
            Plan::WindowStep {
                tool: WindowTool::Toggle { element_id } | WindowTool::SelectTab { element_id },
            }
            | Plan::WindowAction {
                tool: WindowTool::Toggle { element_id } | WindowTool::SelectTab { element_id },
            } if element_id == &self.element.id => Ok(()),
            _ => Err(INVALID),
        }
    }
    pub fn unchanged(&self, id: &str, state: i64) -> bool {
        self.element.id == id && self.state == state
    }
}

#[derive(Debug, serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub element_id: String,
    pub on: bool,
}

#[derive(Default, Debug, Clone)]
pub struct Evidence(Vec<Inspection>);
impl From<Inspection> for Evidence {
    fn from(value: Inspection) -> Self {
        Self(vec![value])
    }
}
impl Evidence {
    pub fn matches(&self, checks: &[Fact]) -> bool {
        self.0.len() == checks.len()
            && self.0.iter().zip(checks).all(|(observed, claimed)| {
                observed.unchanged(&claimed.element_id, i64::from(claimed.on))
            })
    }
    pub fn allow(&self, id: &str) -> Answer<()> {
        if self.0.len() >= MAX_READS || self.0.iter().any(|r| r.element.id == id) {
            return Err(
                "I couldn’t resolve the request in three distinct checks. Nothing changed.",
            );
        }
        Ok(())
    }
    pub fn record(&mut self, id: &str, result: Inspection) -> Answer<bool> {
        self.allow(id)?;
        if result.element.id != id {
            return Err(CHANGED);
        }
        let on = result.state == 1;
        self.0.push(result);
        Ok(on)
    }
    pub fn check(&self, plan: &Plan) -> Answer<()> {
        self.0.last().map_or(Ok(()), |last| last.check(plan))
    }
    pub async fn verify<R: Future<Output = Answer<Inspection>>>(
        &self,
        mut read: impl FnMut(String) -> R,
        current: impl Fn() -> bool,
    ) -> Answer<()> {
        for prior in &self.0 {
            if !current() {
                return Err(STOPPED);
            }
            if read(prior.element.id.clone()).await? != *prior {
                return Err(CHANGED);
            }
            if !current() {
                return Err(STOPPED);
            }
        }
        Ok(())
    }

    pub fn labels(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|read| {
                let state = match (native::control_kind(&read.element.role), read.state) {
                    (Some(native::ControlKind::Select), 1) => "selected",
                    (Some(native::ControlKind::Select), _) => "not selected",
                    (_, 1) => "on",
                    _ => "off",
                };
                format!("{} · {state}", read.element.label)
            })
            .collect()
    }
    pub fn follow_up(&self, task: &str) -> String {
        let facts: Vec<_> = self
            .0
            .iter()
            .map(|r| json!({"element_id":r.element.id,"on":r.state==1}))
            .collect();
        format!("CONTROL_RESULTS {}\nOriginal request: {task}", json!(facts))
    }
    pub fn permits(&self, target: &UiElement, state: i64) -> bool {
        self.0
            .last()
            .is_none_or(|r| r.element == *target && r.unchanged(&target.id, state))
    }
    pub fn recheck(&self, mut lookup: impl FnMut(&str) -> Answer<(UiElement, i64)>) -> Answer<()> {
        for r in &self.0 {
            let (element, state) = lookup(&r.element.id)?;
            if element != r.element || state != r.state {
                return Err(CHANGED);
            }
        }
        Ok(())
    }
}

/// Pre-Pi reference for matched tests and the isolated comparison smoke trial.
/// A model may stop early, ask for another distinct state, or propose one
/// reviewed operation on its last observation. Never retry failed reads.
#[cfg(any(test, debug_assertions))]
pub async fn reason<R, P>(
    mut step: Plan,
    task: &str,
    current: impl Fn() -> bool,
    mut read: impl FnMut(String) -> R,
    mut plan: impl FnMut(String) -> P,
    mut progress: impl FnMut(&[String]),
) -> Answer<(Plan, Evidence)>
where
    R: Future<Output = Answer<Inspection>>,
    P: Future<Output = Answer<Plan>>,
{
    let mut facts = Evidence::default();
    loop {
        if !current() {
            return Err(STOPPED);
        }
        // Earlier conditions must still hold after every provider round.
        for prior in &facts.0 {
            if read(prior.element.id.clone()).await? != *prior {
                return Err(CHANGED);
            }
            if !current() {
                return Err(STOPPED);
            }
        }
        let Plan::InspectControl { element_id } = step else {
            facts.0.last().ok_or(INVALID)?.check(&step)?;
            return Ok((step, facts));
        };
        if facts.0.len() >= MAX_READS || facts.0.iter().any(|r| r.element.id == element_id) {
            return Err(
                "I couldn’t resolve the request in three distinct checks. Nothing changed.",
            );
        }
        let result = read(element_id.clone()).await?;
        if !current() {
            return Err(STOPPED);
        }
        if result.element.id != element_id {
            return Err(CHANGED);
        }
        facts.0.push(result);
        progress(&facts.labels());
        if !current() {
            return Err(STOPPED);
        }
        step = plan(facts.follow_up(task)).await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, future::ready};

    fn inspect(id: &str) -> Plan {
        Plan::InspectControl {
            element_id: id.into(),
        }
    }
    fn toggle(id: &str) -> Plan {
        Plan::WindowAction {
            tool: WindowTool::Toggle {
                element_id: id.into(),
            },
        }
    }
    fn sample(id: &str, state: i64) -> Inspection {
        let mut element = super::super::tests::checkbox().elements.remove(0);
        element.id = id.into();
        element.label = id.into();
        Inspection { element, state }
    }
    #[tokio::test]
    async fn evidence_directs_the_next_step_and_rechecks_all_conditions() {
        let mut calls = 0;
        let (action, checks) = reason(
            inspect("a"),
            "test",
            || true,
            |id| ready(Ok(sample(&id, 0))),
            |prompt| {
                calls += 1;
                assert!(prompt.contains(r#""element_id":"a""#));
                if calls == 2 {
                    assert!(prompt.contains(r#""element_id":"b""#));
                }
                ready(Ok(if calls == 1 {
                    inspect("b")
                } else {
                    toggle("b")
                }))
            },
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(action, toggle("b"));
        assert_eq!(checks.labels(), ["a · off", "b · off"]);
        assert!(!checks.permits(&sample("a", 0).element, 0));
        assert!(checks.permits(&sample("b", 0).element, 0));
        assert!(checks
            .recheck(|id| Ok((sample(id, 0).element, i64::from(id == "a"))))
            .is_err());
    }

    #[tokio::test]
    async fn an_unmet_condition_ends_planning_without_reading_the_target() {
        let mut calls = 0;
        let (answer, checks) = reason(
            inspect("prerequisite"),
            "test",
            || true,
            |id| {
                assert_eq!(id, "prerequisite");
                ready(Ok(sample(&id, 0)))
            },
            |_| {
                calls += 1;
                ready(Ok(Plan::Answer {
                    text: "Leave unchanged".into(),
                }))
            },
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(checks.labels(), ["prerequisite · off"]);
        assert!(matches!(answer, Plan::Answer { .. }));
    }

    #[tokio::test]
    async fn missing_changed_repeated_or_excess_checks_and_stop_cannot_act() {
        for case in 0..7 {
            let current = Cell::new(true);
            let mut calls = 0;
            let mut reads = 0;
            let result = reason(
                inspect("a"),
                "test",
                || current.get(),
                |id| {
                    reads += 1;
                    if case == 0 {
                        current.set(false);
                    }
                    ready(if case == 1 {
                        Err(CHANGED)
                    } else {
                        Ok(sample(&id, i64::from(case == 2 && reads > 1)))
                    })
                },
                |_| {
                    calls += 1;
                    ready(Ok(match case {
                        3 => inspect("a"),
                        4 => inspect(["b", "c", "d"][calls - 1]),
                        5 => toggle("other"),
                        6 => {
                            current.set(false);
                            toggle("a")
                        }
                        _ => toggle("a"),
                    }))
                },
                |_| {},
            )
            .await;
            assert!(result.is_err());
            assert_eq!(
                calls,
                match case {
                    0 | 1 => 0,
                    4 => 3,
                    _ => 1,
                }
            );
        }
    }
}
