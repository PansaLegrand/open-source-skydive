//! Ephemeral local speech hints. No planner or action permits on this path.
//! Neither a preview nor a matched element becomes a selection or a reference.
use super::*;

#[derive(Clone, PartialEq)]
pub(super) struct Query {
    turn: u64,
    heard: String,
    at: Instant,
    window: WindowInfo,
    color: String,
}

impl Query {
    pub(super) fn from_session(s: &Session) -> Option<Self> {
        let turn = s.active_id;
        let (at, heard) = s.handsfree.as_ref()?.partial(turn)?;
        preview::query(heard)?;
        if s.issuing
            || s.assist.is_some()
            || s.live.is_some()
            || s.capture.is_some()
            || s.in_flight.is_some()
            || !s.active_marks.is_empty()
            || s.pending_action.is_some()
            || s.controller_status().1.is_some()
        {
            return None;
        }
        let window = match s.scope() {
            Some(scope) => {
                &s.last_observation
                    .as_ref()
                    .filter(|obs| Scope::from(&obs.window) == scope)?
                    .window
            }
            None => s.candidate.as_ref()?.window(),
        };
        Some(Self {
            turn,
            heard: heard.to_owned(),
            at,
            window: window.clone(),
            color: s.ink_color.clone(),
        })
    }
    fn matches(&self, window: &WindowInfo) -> bool {
        window.is_focused
            && Scope::from(window) == Scope::from(&self.window)
            && window.bounds == self.window.bounds
            && window.title == self.window.title
            && window.app_name == self.window.app_name
    }
    pub(super) fn mark(&self, obs: &WindowObservation) -> Option<OverlayMark> {
        if !obs.semantic_available
            || !self.matches(&obs.window)
            || obs.revision != self.turn
            || native::now_ms().checked_sub(obs.captured_at_ms)? > 200
            || self.at.elapsed() >= Duration::from_secs(1)
        {
            return None;
        }
        let hit = preview::find(&self.heard, &obs.elements)?;
        let frame = obs.window.bounds;
        let rect = hit.bounds;
        if rect.x < frame.x
            || rect.y < frame.y
            || rect.x + rect.width > frame.x + frame.width
            || rect.y + rect.height > frame.y + frame.height
        {
            return None;
        }
        Some(OverlayMark {
            revision: self.turn,
            window_id: self.window.id,
            element_id: Some(hit.id.clone()),
            label: "Preview".into(),
            instruction: String::new(),
            bounds: rect,
            color: self.color.clone(),
            badge: None,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::UiElement;
    #[test]
    fn only_a_fresh_focused_semantic_hit_can_draw() {
        let w = assist::tests::target();
        let q = Query {
            turn: 5,
            heard: "Show me the Save button".into(),
            at: Instant::now(),
            window: w.clone(),
            color: DEFAULT_INK.into(),
        };
        let mut rect = w.bounds;
        rect.width = 40.;
        rect.height = 20.;
        let el = UiElement {
            id: "local".into(),
            role: "AXButton".into(),
            label: "Save".into(),
            enabled: true,
            value: None,
            bounds: rect,
        };
        let obs = WindowObservation {
            window: w,
            captured_at_ms: native::now_ms(),
            elements: vec![el],
            semantic_available: true,
            revision: 5,
            cursor: None,
        };
        assert_eq!(q.mark(&obs).unwrap().bounds, rect);
        for fault in 0..9 {
            let mut changed = obs.clone();
            match fault {
                0 => changed.window.is_focused = false,
                1 => changed.window.pid += 1,
                2 => changed.window.id += 1,
                3 => changed.window.title.push('!'),
                4 => changed.elements[0].bounds.x -= 40.,
                5 => changed.captured_at_ms = u64::MAX,
                6 => changed.revision += 1,
                7 => changed.semantic_available = false,
                _ => changed.elements.push(changed.elements[0].clone()),
            }
            assert!(q.mark(&changed).is_none());
        }
    }
}
