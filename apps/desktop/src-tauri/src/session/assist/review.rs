//! A finalized text-only Guide can offer a one-shot local review. It has no
//! controller permit. Keep the selected control and original state in Rust.
use super::*;

const LIFETIME: Duration = Duration::from_secs(30);
pub(super) const STALE: &str = "Review changed or expired. Request a new guide.";

#[derive(Clone, Serialize)]
pub struct ReviewHint {
    element_id: String,
    pub(crate) effect: String,
}

pub(crate) struct ControlReview {
    turn: u64,
    window: WindowInfo,
    control: UiElement,
    before: i64,
    after: i64,
    expires: Instant,
    hint: ReviewHint,
    evidence: agent::Evidence,
}

impl ControlReview {
    pub(crate) fn capture(
        turn: u64,
        plan: &Plan,
        observation: Option<&WindowObservation>,
        has_image: bool,
        lookup: impl FnOnce(&WindowInfo, &str) -> Answer<(UiElement, i64)>,
    ) -> Option<Self> {
        if has_image {
            return None;
        }
        let element_id = match plan {
            Plan::GuideElement { element_id, .. } => element_id,
            Plan::WindowAction {
                tool: WindowTool::Toggle { element_id } | WindowTool::SelectTab { element_id },
            } => element_id,
            _ => return None,
        };
        let obs = observation.filter(|o| o.semantic_available)?;
        let mut hits = obs.elements.iter().filter(|e| e.id == *element_id);
        let original = hits.next()?;
        if hits.next().is_some() {
            return None;
        }
        if !native::has_binary_control_shape(original) {
            return None;
        }
        // The activation policy, full identity and readable state come from
        // the local driver. Ignore the provider's suggested label and prose.
        let (control, before) = lookup(&obs.window, element_id).ok()?;
        if control != *original {
            return None;
        }
        let (after, effect) = match (control_kind(&control.role)?, before) {
            (ControlKind::Toggle, 0) => (1, "Off → On"),
            (ControlKind::Toggle, 1) => (0, "On → Off"),
            (ControlKind::Select, 0) => (1, "Not selected → Selected"),
            _ => return None,
        };
        let effect = format!("{} · {effect}", control.label);
        Some(Self {
            turn,
            window: obs.window.clone(),
            control,
            before,
            after,
            expires: Instant::now() + LIFETIME,
            evidence: agent::Evidence::default(),
            hint: ReviewHint {
                element_id: element_id.clone(),
                effect,
            },
        })
    }

    pub(crate) fn bind(mut self, evidence: agent::Evidence) -> Option<Self> {
        if !evidence.permits(&self.control, self.before) {
            return None;
        }
        self.evidence = evidence;
        Some(self)
    }

    pub(super) fn recheck(&self, window: &WindowInfo) -> Answer<()> {
        self.evidence
            .recheck(|id| native::control_target(window, id))
    }

    pub(super) fn tool(&self) -> WindowTool {
        let element_id = self.control.id.clone();
        match control_kind(&self.control.role) {
            Some(ControlKind::Toggle) => WindowTool::Toggle { element_id },
            _ => WindowTool::SelectTab { element_id },
        }
    }

    pub(crate) fn hint(&self) -> ReviewHint {
        self.hint.clone()
    }

    pub(super) fn fresh(&self, now: Instant) -> bool {
        now < self.expires
    }

    pub(super) fn validate(
        &self,
        window: &WindowInfo,
        element: &UiElement,
        before: i64,
        after: i64,
        now: Instant,
    ) -> Answer<()> {
        if !self.fresh(now)
            || !window.is_focused
            || !same_target(&self.window, window)
            || window.bounds != self.window.bounds
            || self.control != *element
            || self.before != before
            || self.after != after
        {
            return Err(STALE);
        }
        Ok(())
    }
}

impl Session {
    // Called while holding the session lock, before begin_assist_turn. Never
    // let a stale or changed review retry as an ordinary label-based command.
    pub(super) fn take_control_review(
        &mut self,
        review_turn: Option<u64>,
        element_id: Option<&str>,
    ) -> Answer<Option<ControlReview>> {
        let review = match (review_turn, self.reviews.control_review.take()) {
            (None, None) => return Ok(None),
            (Some(turn), Some(r)) if self.current(turn) && r.turn == turn => r,
            _ => return Err(STALE),
        };
        if self.target.capture.is_some()
            || self.scope() != Some(Scope::from(&review.window))
            || element_id != Some(review.hint.element_id.as_str())
            || !review.fresh(Instant::now())
        {
            return Err(STALE);
        }
        Ok(Some(review))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::assist::tests::target;

    fn element() -> UiElement {
        UiElement {
            id: "ax:original".into(),
            role: "AXCheckBox".into(),
            label: "Show details".into(),
            value: None,
            bounds: Rect {
                x: -730.,
                y: 100.,
                width: 80.,
                height: 20.,
            },
            enabled: true,
        }
    }

    fn capture(
        image: bool,
        lookup: impl FnOnce(&WindowInfo, &str) -> Answer<(UiElement, i64)>,
    ) -> Option<ControlReview> {
        ControlReview::capture(
            7,
            &Plan::GuideElement {
                element_id: element().id,
                label: "A different suggestion".into(),
                instruction: "Do something else".into(),
            },
            Some(&WindowObservation {
                window: target(),
                revision: 1,
                captured_at_ms: 0,
                elements: vec![element()],
                cursor: None,
                semantic_available: true,
            }),
            image,
            lookup,
        )
    }

    fn review() -> ControlReview {
        capture(false, |_, _| Ok((element(), 0))).unwrap()
    }

    #[test]
    fn image_and_unapproved_or_changed_elements_never_offer_assist() {
        assert!(capture(true, |_, _| panic!("image proposal consulted driver")).is_none());
        assert!(capture(false, |_, _| Err("guide only")).is_none());
        assert!(capture(false, |_, _| Ok((element(), 2))).is_none());
        assert!(capture(false, |_, _| Ok((
            UiElement {
                id: "other".into(),
                ..element()
            },
            0
        )))
        .is_none());
        let hint = review().hint();
        assert_eq!(hint.element_id, "ax:original");
        assert_eq!(hint.effect, "Show details · Off → On");
    }

    #[test]
    fn only_exact_scoped_one_shot_review_can_be_consumed() {
        let mut s = Session::new();
        s.execution.active_id = 7;
        s.target.selected_window = Some(Scope::from(&target()));
        let run = Some("ax:original");
        for (turn, cmd) in [
            (None, run),
            (Some(6), run),
            (Some(7), None),
            (Some(7), Some("toggle Other")),
            (Some(7), Some("wider")),
        ] {
            s.reviews.control_review = Some(review());
            assert!(s.take_control_review(turn, cmd).is_err());
            assert!(s.take_control_review(Some(7), run).is_err());
        }
        s.reviews.control_review = Some(review());
        assert!(s.take_control_review(Some(7), run).unwrap().is_some());
        assert!(s.take_control_review(Some(7), run).is_err());
        s.reviews.control_review = Some(review());
        s.target.selected_window = None;
        assert!(s.take_control_review(Some(7), run).is_err());
        s.reviews.control_review = Some(review());
        s.begin_turn().unwrap();
        assert!(s.reviews.control_review.is_none());
        s.reviews.control_review = Some(review());
        s.stop_all();
        assert!(s.reviews.control_review.is_none());
    }

    #[test]
    fn changed_control_or_window_and_delayed_dispatch_are_rejected() {
        let r = review();
        let now = Instant::now();
        let w = target();
        assert!(r.validate(&w, &element(), 0, 1, now).is_ok());
        for changed in [
            UiElement {
                id: "ax:replacement".into(),
                ..element()
            },
            UiElement {
                role: "AXRadioButton".into(),
                ..element()
            },
            UiElement {
                label: "Show details tab".into(),
                ..element()
            },
            UiElement {
                bounds: Rect {
                    x: -710.,
                    ..element().bounds
                },
                ..element()
            },
        ] {
            assert!(r.validate(&w, &changed, 0, 1, now).is_err());
        }
        assert!(r
            .validate(
                &WindowInfo {
                    pid: 42,
                    ..w.clone()
                },
                &element(),
                0,
                1,
                now
            )
            .is_err());
        assert!(r.validate(&w, &element(), 1, 0, now).is_err());
        assert!(r.validate(&w, &element(), 0, 0, now).is_err());
        assert!(r.validate(&w, &element(), 0, 1, r.expires).is_err());
    }
}
