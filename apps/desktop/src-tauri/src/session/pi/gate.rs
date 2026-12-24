//! Native evidence and staged-proposal state machine for a single Pi turn.
use super::*;

#[derive(Default)]
pub(super) struct Gate {
    pub(super) facts: agent::Evidence,
    pub(super) pending: Option<Plan>,
    zooms: Vec<[u16; 4]>,
}

impl Gate {
    pub(super) fn zoom_count(&self) -> usize {
        self.zooms.len()
    }

    pub(super) fn query(&self, task: &str, checks: &[agent::Fact]) -> Answer<String> {
        if self.pending.is_some() || !self.facts.matches(checks) {
            return Err(STALE);
        }
        Ok(if checks.is_empty() {
            task.to_owned()
        } else {
            self.facts.follow_up(task)
        })
    }

    pub(super) fn stage(
        &mut self,
        proposal: Plan,
        can_inspect: bool,
        can_zoom: bool,
    ) -> Answer<Reply> {
        let reply = match &proposal {
            Plan::InspectControl { element_id } => {
                if let Some(rect) = agent::parse_zoom_region(element_id) {
                    if !can_zoom || self.zooms.len() >= 2 {
                        return Err("No approval to zoom this window.");
                    }
                    Reply::ZoomRegion { rect }
                } else {
                    if !can_inspect {
                        return Err("No approval to inspect this control.");
                    }
                    self.facts.allow(element_id)?;
                    Reply::InspectControl {
                        element_id: element_id.clone(),
                    }
                }
            }
            _ => {
                self.facts.check(&proposal)?;
                if matches!(proposal, Plan::WindowStep { .. }) {
                    Reply::WindowStep
                } else {
                    Reply::Proposed {
                        decision: proposal.decision(),
                    }
                }
            }
        };
        self.pending = Some(proposal);
        Ok(reply)
    }

    pub(super) fn allow_read(&mut self, id: &str) -> Answer<()> {
        if agent::parse_zoom_region(id).is_some() {
            return Err(STALE);
        }
        match self.pending.take() {
            Some(Plan::InspectControl { element_id }) if element_id == id => Ok(()),
            _ => Err(STALE),
        }
    }

    pub(super) fn allow_zoom(&mut self, rect: [u16; 4]) -> Answer<()> {
        if self.zooms.len() >= 2 {
            return Err(STALE);
        }
        match self.pending.take() {
            Some(Plan::InspectControl { element_id })
                if agent::parse_zoom_region(&element_id) == Some(rect) =>
            {
                self.zooms.push(rect);
                Ok(())
            }
            _ => Err(STALE),
        }
    }

    pub(super) fn finish(self) -> Answer<(Plan, agent::Evidence)> {
        match self.pending {
            None
            | Some(
                Plan::InspectControl { .. } | Plan::WindowStep { .. } | Plan::OpenForTask { .. },
            ) => Err(STALE),
            Some(plan) => Ok((plan, self.facts)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn pi_requests_are_one_shot_and_stop_retires_the_waiter() {
        let mut s = Session::new();
        let turn = s.begin_turn().unwrap();
        let (send, receive) = oneshot::channel();
        s.execution.pi = Some(Waiting {
            turn,
            ticket: 9,
            seq: 3,
            send,
        });
        for (id, key, seq) in [(turn + 1, 9, 3), (turn, 8, 3), (turn, 9, 2), (turn, 9, 4)] {
            assert!(s
                .receive_pi(
                    id,
                    key,
                    seq,
                    Call::Finish {
                        decision: "answer".into()
                    }
                )
                .is_err());
        }
        let response = s
            .receive_pi(
                turn,
                9,
                3,
                Call::Infer {
                    checks: vec![],
                    after: None,
                    menu: serde_json::from_value(json!({"profile":"text","decisions":["answer"]}))
                        .unwrap(),
                },
            )
            .unwrap();
        assert!(s
            .receive_pi(
                turn,
                9,
                3,
                Call::Finish {
                    decision: "answer".into()
                }
            )
            .is_err());
        let (_, respond) = receive.await.unwrap();
        respond
            .send(Reply::Proposed { decision: "answer" })
            .unwrap();
        assert_eq!(
            response.await.unwrap(),
            Reply::Proposed { decision: "answer" }
        );
        let (send, receive) = oneshot::channel();
        s.execution.pi = Some(Waiting {
            turn,
            ticket: 9,
            seq: 4,
            send,
        });
        s.stop_all();
        assert!(receive.await.is_err());
        assert!(s
            .receive_pi(
                turn,
                9,
                4,
                Call::Finish {
                    decision: "answer".into()
                }
            )
            .is_err());
        assert!(s.reviews.pending_tool.is_none() && s.reviews.pending_action.is_none());
    }

    #[tokio::test]
    async fn paused_step_needs_verification_and_cannot_survive_stop() {
        let mut gate = Gate::default();
        let wider = agent::WindowTool::Wider { app: None };
        let plan = Plan::WindowStep {
            tool: wider.clone(),
        };
        assert_eq!(gate.stage(plan, true, false).unwrap(), Reply::WindowStep);
        assert!(gate.finish().is_err());

        for mode in 0..3 {
            let mut s = Session::new();
            let w = assist::tests::target();
            s.target.selected_window = Some(Scope::from(&w));
            let turn = s.begin_turn().unwrap();
            let mut task = window_task::Task::new("resize then check", &w, None).unwrap();
            let (reply, receiver) = oneshot::channel();
            task.paused = Some(Paused {
                task: String::new(),
                note: None,
                ticket: 17,
                seq: 2,
                reply,
            });
            s.execution.window_task = Some(window_task::Progress::Pending {
                turn,
                task,
                tool: wider.clone(),
            });
            assert!(!s.next_ready());
            if mode == 0 {
                s.stop_all();
            } else {
                let task = s.take_step(turn, &wider, &w).unwrap();
                let token = s.begin_assist_turn(turn).unwrap();
                let decision = if mode == 1 {
                    Decision::Unknown
                } else {
                    Decision::Verified
                };
                s.advance_verified(token, task, wider.clone(), decision, "width");
                assert_eq!(s.next_ready(), mode == 2);
                if mode == 2 {
                    s.stop_all();
                }
                assert!(s.take_next(token, "resize then check").is_err());
            }
            assert!(receiver.await.is_err());
        }
    }

    #[test]
    fn pi_cannot_replace_a_model_proposal_or_invent_tool_results() {
        for invalid in [
            json!({"op":"execute","tool":"toggle"}),
            json!({"op":"finish","plan":{"kind":"open_app","app":"Pages"}}),
            json!({"op":"infer","checks":[],"task":"different"}),
            json!({"op":"inspect","element_id":"x","on":true}),
            json!({"op":"infer","checks":[{"element_id":"x","on":true,"extra":true}]}),
        ] {
            assert!(serde_json::from_value::<Call>(invalid).is_err());
        }
        let inspect = || Plan::InspectControl {
            element_id: "x".into(),
        };
        assert!(Gate::default().finish().is_err());
        let mut gate = Gate::default();
        assert!(gate.stage(inspect(), false, false).is_err());
        assert!(gate.allow_read("x").is_err());
        gate.stage(inspect(), true, false).unwrap();
        assert!(gate.query("task", &[]).is_err());
        assert!(gate.allow_read("y").is_err());
        assert!(gate.finish().is_err());

        let mut gate = Gate::default();
        let fact = |on| agent::Fact {
            element_id: "x".into(),
            on,
        };
        assert!(gate.query("task", &[fact(true)]).is_err());
        gate.stage(inspect(), true, false).unwrap();
        gate.allow_read("x").unwrap();
        let element = native::UiElement {
            id: "x".into(),
            role: "AXCheckBox".into(),
            label: "Checked".into(),
            enabled: true,
            value: None,
            bounds: assist::tests::target().bounds,
        };
        let obs = WindowObservation {
            window: assist::tests::target(),
            elements: vec![element.clone()],
            revision: 1,
            captured_at_ms: 0,
            cursor: None,
            semantic_available: true,
        };
        let result = agent::Inspection::read(&obs, "x", |_, _| Ok((element, 1))).unwrap();
        gate.facts.record("x", result).unwrap();
        assert!(gate.query("task", &[]).is_err());
        assert!(gate.query("task", &[fact(false)]).is_err());
        assert!(gate.query("task", &[fact(true), fact(true)]).is_err());
        assert!(gate
            .query("task", &[fact(true)])
            .unwrap()
            .contains("CONTROL_RESULTS"));
        assert!(gate.stage(inspect(), true, false).is_err());
        assert!(gate
            .stage(
                Plan::OpenApp {
                    app: "Pages".into()
                },
                true,
                false
            )
            .is_err());
        let answer = Plan::Answer {
            text: "Unchanged".into(),
        };
        gate.stage(answer.clone(), true, false).unwrap();
        assert_eq!(gate.finish().unwrap().0, answer);
    }

    #[test]
    fn gate_bounds_zoom_region_to_two_verified_visual_task_requests() {
        let zoom1 = Plan::InspectControl {
            element_id: "region:100,100,300,300".into(),
        };
        let zoom2 = Plan::InspectControl {
            element_id: "region:120,120,240,240".into(),
        };
        let mut gate = Gate::default();
        assert!(gate.stage(zoom1.clone(), true, false).is_err());
        assert_eq!(
            gate.stage(zoom1, false, true).unwrap(),
            Reply::ZoomRegion {
                rect: [100, 100, 300, 300]
            }
        );
        assert!(gate.allow_zoom([100, 100, 250, 250]).is_err());
        assert!(gate.stage(zoom2.clone(), false, true).is_ok());
        gate.allow_zoom([120, 120, 240, 240]).unwrap();
        assert_eq!(gate.zoom_count(), 1);
        gate.stage(zoom2, false, true).unwrap();
        gate.allow_zoom([120, 120, 240, 240]).unwrap();
        assert_eq!(gate.zoom_count(), 2);
        assert!(gate
            .stage(
                Plan::InspectControl {
                    element_id: "region:200,200,400,400".into()
                },
                false,
                true
            )
            .is_err());
    }
}
