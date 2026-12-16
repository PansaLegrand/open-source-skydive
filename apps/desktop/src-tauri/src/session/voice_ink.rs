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
    fn current(&self, rt: &Runtime) -> bool {
        Self::from_session(&lock_session(rt)).as_ref() == Some(self)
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
    fn observe(&self, rt: &Runtime) -> Option<OverlayMark> {
        let scope = Scope::from(&self.window);
        if !self.current(rt) || !self.matches(&Desktop.resolve_window(scope).ok()?) {
            return None;
        }
        let obs = Desktop.snapshot(scope, self.turn).ok()?;
        self.mark(&obs)
    }
}

const INK_LIFETIME: Duration = Duration::from_millis(220);
struct Observation {
    query: Query,
    mark: Option<OverlayMark>,
    started: Instant,
}

// One observation at a time. A new transcript replaces the old one, with no
// queue of accessibility work. Invalidation does not wait for observation.
pub(super) fn track(app: AppHandle, rt: Runtime) {
    tauri::async_runtime::spawn(async move {
        let mut active: Option<(Query, OverlayMark, u64)> = None;
        let mut last_verified = Instant::now();
        let mut task: Option<tauri::async_runtime::JoinHandle<Observation>> = None;
        let mut timer = tokio::time::interval(Duration::from_millis(60));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            let current = Query::from_session(&lock_session(&rt));
            if active.as_ref().is_some_and(|(q, _, _)| {
                Some(q) != current.as_ref() || last_verified.elapsed() >= INK_LIFETIME
            }) {
                if let Some((_, _, stamp)) = active.take() {
                    overlay::retire(&app, stamp);
                }
            }
            if let Some(worker) = task.as_mut() {
                let Ok(completed) = tokio::time::timeout(Duration::from_millis(1), worker).await
                else {
                    continue;
                };
                task = None;
                let mark = completed
                    .ok()
                    .filter(|o| o.started.elapsed() < INK_LIFETIME && o.query.current(&rt))
                    .and_then(|o| {
                        last_verified = o.started;
                        o.mark.map(|m| (o.query, m))
                    });
                if active.as_ref().map(|(q, m, _)| (q, m)) != mark.as_ref().map(|(q, m)| (q, m)) {
                    if let Some((_, _, stamp)) = active.take() {
                        overlay::retire(&app, stamp);
                    }
                    if let Some((query, mark)) = mark {
                        if let Ok(stamp) = overlay::show_while(
                            &app,
                            query.window.bounds,
                            vec![mark.clone()],
                            || last_verified.elapsed() < INK_LIFETIME && query.current(&rt),
                        ) {
                            active = Some((query, mark, stamp));
                        }
                    }
                }
            }
            if let Some(query) = current {
                let rt = rt.clone();
                task = Some(tauri::async_runtime::spawn_blocking(move || {
                    let started = Instant::now();
                    let mark = query.observe(&rt);
                    Observation {
                        query,
                        mark,
                        started,
                    }
                }));
            }
        }
    });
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
