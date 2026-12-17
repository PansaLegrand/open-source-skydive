//! Numbered options are local, read-only references. Only an index and its
//! originating turn cross back from the launcher. A choice cannot run a tool.
use super::*;
use native::UiElement;
const CHANGED: &str = "Those choices changed or expired. Ask for a fresh guide.";
type Rows = [(String, Rect)];
struct OptionTarget {
    element: UiElement,
    row: Option<assist::Reference>,
}
pub(super) struct Pending {
    turn: u64,
    window: WindowInfo,
    until: Instant,
    targets: Vec<OptionTarget>,
}
fn unique<'a>(obs: &'a WindowObservation, id: &str) -> Answer<&'a UiElement> {
    let mut candidates = obs.elements.iter().filter(|e| e.id == id);
    let el = candidates.next().ok_or(CHANGED)?;
    if !obs.semantic_available
        || candidates.next().is_some()
        || !el.enabled
        || el.id.is_empty()
        || !el.bounds.is_valid()
        || !el.bounds.intersects(obs.window.bounds)
        || el.label.trim().is_empty()
        || el.label.len() > 192
        || el.label.chars().any(char::is_control)
    {
        return Err(CHANGED);
    }
    Ok(el)
}
impl Pending {
    pub(super) fn capture(
        turn: u64,
        obs: &WindowObservation,
        ids: &[String],
        rows: &Rows,
        lookup: impl FnOnce(&WindowInfo, &[&str]) -> Answer<Vec<(Rect, u64)>>,
    ) -> Answer<Self> {
        obs.check_disclosure()?;
        if !(2..=4).contains(&ids.len()) {
            return Err(CHANGED);
        }
        let mut targets = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            if ids[..i].contains(id) {
                return Err(CHANGED);
            }
            let element = unique(obs, id)?.clone();
            targets.push(OptionTarget { element, row: None });
        }
        let names: Vec<_> = targets
            .iter()
            .filter(|t| t.element.role == "AXRow")
            .map(|t| t.element.label.as_str())
            .collect();
        if !names.is_empty() {
            let evidence = lookup(&obs.window, &names)?;
            if names.len() != evidence.len() {
                return Err(CHANGED);
            }
            for (target, proof) in targets
                .iter_mut()
                .filter(|t| t.element.role == "AXRow")
                .zip(evidence)
            {
                target.row = Some(assist::Reference::capture(
                    obs,
                    &target.element.id,
                    rows,
                    |_, _| Ok(proof),
                )?);
            }
        }
        Ok(Self {
            turn,
            window: obs.window.clone(),
            until: Instant::now() + Duration::from_secs(30),
            targets,
        })
    }
    fn pick(
        self,
        turn: u64,
        number: u8,
        scope: Option<Scope>,
    ) -> Answer<(WindowInfo, OptionTarget, Instant)> {
        if turn != self.turn
            || Some(Scope::from(&self.window)) != scope
            || self.until <= Instant::now()
            || number == 0
            || usize::from(number) > self.targets.len()
        {
            return Err(CHANGED);
        }
        let choice = self
            .targets
            .into_iter()
            .nth(usize::from(number) - 1)
            .ok_or(CHANGED)?;
        Ok((self.window, choice, self.until))
    }
}
impl OptionTarget {
    fn resolve(
        self,
        expected: &WindowInfo,
        obs: &WindowObservation,
        rows: &Rows,
        lookup: impl FnOnce(&WindowInfo, &str) -> Answer<(Rect, u64)>,
    ) -> Answer<(Plan, Option<assist::Reference>)> {
        focus::check_identity(expected, &obs.window)?;
        obs.check_disclosure()?;
        if expected.bounds != obs.window.bounds {
            return Err(CHANGED);
        }
        let (id, row) = if let Some(prior) = self.row {
            let (id, now) = prior.refresh(obs, rows, lookup).ok_or(CHANGED)?;
            (id, Some(now))
        } else {
            if unique(obs, &self.element.id)? != &self.element {
                return Err(CHANGED);
            }
            (self.element.id, None)
        };
        Ok((
            Plan::GuideElement {
                element_id: id,
                label: self.element.label,
                instruction: "Here’s the option you chose. No action was taken.".into(),
            },
            row,
        ))
    }
}

#[tauri::command]
pub async fn resolve_choice(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, Runtime>,
    turn: u64,
    number: u8,
) -> Answer<ProposalReply> {
    check_main(&window)?;
    let (id, rev, expected, option, until, draft) = {
        let mut s = lock_session(&state);
        if !s.current(turn)
            || s.execution.in_flight.is_some()
            || s.voice.handsfree.is_some()
            || s.target.capture.is_some()
            || s.history_turn != Some(turn)
            || s.controller.state() != ControllerState::Idle
        {
            return Err(CHANGED);
        }
        let (expected, option, until) =
            s.reviews
                .choices
                .take()
                .ok_or(CHANGED)?
                .pick(turn, number, s.scope())?;
        let candidate = s.take_guide_return();
        let id = s.begin_turn()?;
        s.target.candidate = candidate;
        s.execution.revision += 1;
        (
            id,
            s.execution.revision,
            expected,
            option,
            until,
            s.target.attached_draft,
        )
    };
    overlay::hide(&app);
    let scope = Scope::from(&expected);
    let result = tauri::async_runtime::spawn_blocking(move || -> Answer<_> {
        let mut obs = Desktop.snapshot(scope, rev)?;
        if draft.is_some_and(|d| !d.matches(&obs.window)) {
            return Err(CHANGED);
        }
        let rows = if option.row.is_some() {
            let rows = native::review_rows(&obs.window)?;
            attach_row_labels(&mut obs, &rows);
            rows
        } else {
            vec![]
        };
        let (plan, row) = option.resolve(&expected, &obs, &rows, native::review_row)?;
        Ok((obs, plan, row))
    })
    .await
    .map_err(|_| CHANGED)?;
    let mut s = lock_session(&state);
    if !s.current(id) || s.scope() != Some(scope) || Instant::now() >= until {
        return Err(CHANGED);
    }
    let (obs, plan, row) = match result {
        Err(native::privacy::PRIVATE) => {
            s.enter_private();
            return Err(native::privacy::PRIVATE);
        }
        other => other?,
    };
    let (marks, _) = build_marks(&plan, Some(&obs), rev, &s.ink_color);
    if marks.len() != 1 {
        return Err(CHANGED);
    }
    if let Some(last) = s.history.last_mut().filter(|t| t.role == "assistant") {
        last.content = summarize_plan(&plan);
    }
    s.history_turn = Some(id);
    s.target.last_observation = Some(obs);
    s.target.guided = row;
    s.target.active_marks = marks.clone();
    s.voice.reply_turn = Some(id);
    Ok(ProposalReply {
        source_evidence: None,
        launch_review: false,
        local_choices: false,
        review: None,
        id,
        plan,
        marks,
        overlay_shown: !smoke_requested(),
        can_follow: false,
        excerpt_answer: false,
        assist_hint: None,
        target_app: None,
        action_label: None,
        checks: vec![],
        more_steps: false,
        automatic: None,
    })
}

#[cfg(all(target_os = "macos", test))]
impl Pending {
    pub(super) fn verify_report_choice(self, obs: &WindowObservation, rows: &Rows) -> Rect {
        let (w, target, _) = self.pick(1, 2, Some(Scope::from(&obs.window))).unwrap();
        let (plan, proof) = target.resolve(&w, obs, rows, native::review_row).unwrap();
        assert!(proof.is_some());
        let (marks, _) = build_marks(&plan, Some(obs), 2, DEFAULT_INK);
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].label, "Blue Report");
        marks[0].bounds
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> WindowObservation {
        let w = assist::tests::target();
        let elements = ["Alpha", "Blue"]
            .into_iter()
            .enumerate()
            .map(|(i, label)| UiElement {
                id: format!("row{i}"),
                role: "AXRow".into(),
                enabled: true,
                label: label.into(),
                value: None,
                bounds: Rect {
                    x: w.bounds.x + 20.,
                    y: w.bounds.y + 20. + i as f64 * 25.,
                    width: 80.,
                    height: 22.,
                },
            })
            .collect();
        WindowObservation {
            window: w,
            elements,
            revision: 1,
            captured_at_ms: 1,
            semantic_available: true,
            cursor: None,
        }
    }
    fn rows(o: &WindowObservation) -> Vec<(String, Rect)> {
        o.elements
            .iter()
            .map(|e| (e.label.clone(), e.bounds))
            .collect()
    }
    fn pending(o: &WindowObservation) -> Pending {
        Pending::capture(
            5,
            o,
            &["row0".into(), "row1".into()],
            &rows(o),
            |_, names| {
                assert_eq!(names, ["Alpha", "Blue"]);
                Ok(names
                    .iter()
                    .map(|&name| {
                        (
                            o.elements.iter().find(|e| e.label == name).unwrap().bounds,
                            if name == "Blue" { 2 } else { 1 },
                        )
                    })
                    .collect())
            },
        )
        .unwrap()
    }
    #[test]
    fn incomplete_or_reversed_native_results_cannot_bind_the_choices() {
        let obs = sample();
        let blue = (obs.elements[1].bounds, 2);
        let alpha = (obs.elements[0].bounds, 1);
        for proofs in [vec![alpha], vec![blue, alpha], vec![alpha, blue, alpha]] {
            assert!(Pending::capture(
                5,
                &obs,
                &["row0".into(), "row1".into()],
                &rows(&obs),
                |_, names| {
                    assert_eq!(names, ["Alpha", "Blue"]);
                    Ok(proofs)
                }
            )
            .is_err());
        }
    }
    #[test]
    fn the_chosen_file_follows_reorder_but_never_a_replacement() {
        let old = sample();
        let mut new = old.clone();
        new.elements[0].label = "Blue".into();
        new.elements[1].label = "Alpha".into();
        for binding in [2, 3] {
            let (window, option, _) = pending(&old)
                .pick(5, 2, Some(Scope::from(&old.window)))
                .unwrap();
            let resolved = option.resolve(&window, &new, &rows(&new), |_, _| {
                Ok((new.elements[0].bounds, binding))
            });
            if binding == 2 {
                let (plan, proof) = resolved.unwrap();
                assert!(matches!(plan,Plan::GuideElement{element_id,..} if element_id=="row0"));
                assert!(proof.is_some());
            } else {
                assert!(resolved.is_err());
            }
        }
    }
    #[test]
    fn a_correction_or_stop_retires_choices_before_the_next_lookup() {
        for stop in [true, false] {
            let mut s = Session::new();
            s.begin_turn().unwrap();
            s.reviews.choices = Some(pending(&sample()));
            if stop {
                s.stop_all();
            } else {
                s.begin_turn().unwrap();
            }
            assert!(s.reviews.choices.is_none());
        }
    }
    #[test]
    fn scope_expiry_and_ambiguous_controls_cannot_retarget_a_choice() {
        let mut obs = sample();
        for e in &mut obs.elements {
            e.role = "AXButton".into();
        }
        let scope = Some(Scope::from(&obs.window));
        for (turn, i, w) in [(4, 1, scope), (5, 0, scope), (5, 3, scope), (5, 1, None)] {
            assert!(pending(&obs).pick(turn, i, w).is_err());
        }
        let mut old = pending(&obs);
        old.until = Instant::now();
        assert!(old.pick(5, 1, scope).is_err());
        let (w, option, _) = pending(&obs).pick(5, 1, scope).unwrap();
        obs.elements[0].label = "Send".into();
        assert!(option
            .resolve(&w, &obs, &[], |_, _| unreachable!())
            .is_err());
        obs.elements.push(obs.elements[0].clone());
        assert!(unique(&obs, "row0").is_err());
    }
}
