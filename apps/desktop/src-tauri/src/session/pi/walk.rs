//! An activation timestamp and stable semantic transition advance a read-only
//! guide. The selected parent and its sharing grant never move to a child.
use super::*;
use native::Point;
const EXPIRED: &str = "Guide ended. The window, control or request changed.";
const LIMIT: usize = 4;

fn hit(rect: Rect, point: Point) -> bool {
    rect.is_valid()
        && point.x >= rect.x
        && point.y >= rect.y
        && point.x < rect.x + rect.width
        && point.y < rect.y + rect.height
}

fn same(before: &WindowObservation, after: &WindowObservation) -> Answer<()> {
    if before.window.pid != after.window.pid
        || !after.window.is_focused
        || !after.semantic_available
        || after.captured_at_ms < before.captured_at_ms
    {
        return Err(EXPIRED);
    }
    after.check_disclosure()
}

// A resize, cursor motion or reordered rectangles alone never count as activation.
// A new OS-proven child or an added/removed control is independent evidence.
fn transitioned(
    before: &WindowObservation,
    after: &WindowObservation,
    mark: &OverlayMark,
    pointer: Option<Point>,
) -> bool {
    if same(before, after).is_err() || after.elements.is_empty() {
        return false;
    }
    let child = before.window.id != after.window.id || before.window.title != after.window.title;
    let new_control = after.elements.iter().any(|e| {
        e.enabled
            && !before
                .elements
                .iter()
                .any(|old| old.role == e.role && old.label == e.label && old.enabled)
    });
    let retired = mark
        .element_id
        .as_ref()
        .is_some_and(|id| !after.elements.iter().any(|e| &e.id == id));
    child || (new_control && (retired || pointer.is_none_or(|p| hit(mark.bounds, p))))
}
async fn read(owner: &Arc<native::group::Walk>, rev: u64) -> Answer<Option<WindowObservation>> {
    let root = owner.clone();
    tauri::async_runtime::spawn_blocking(move || root.snapshot(rev))
        .await
        .map_err(|_| EXPIRED)?
}
fn recent_activation(age: u64, elapsed: Duration) -> bool {
    age <= 3000 && u128::from(age) <= elapsed.as_millis()
}
async fn transition(
    rt: &Runtime,
    app: &AppHandle,
    id: u64,
    owner: &Arc<native::group::Walk>,
    frame: &WindowObservation,
    mark: &OverlayMark,
    stream: &mut Option<native::Changes>,
) -> Answer<WindowObservation> {
    let scope = Scope::from(&owner.owner);
    let mut focused = frame.window.is_focused;
    let mut previous: Option<WindowObservation> = None;
    let start = Instant::now();
    let mut fallback = start;
    let mut activated = None;
    loop {
        tokio::time::sleep(Duration::from_millis(35)).await;
        {
            let s = lock_session(rt);
            if !s.current(id)
                || s.scope() != Some(scope)
                || s.target
                    .walk_root
                    .as_ref()
                    .is_none_or(|w| !Arc::ptr_eq(w, owner))
            {
                return Err(STALE);
            }
        }
        let wake = match stream.as_mut() {
            Some(w) => match w.changed() {
                Ok(changed) => changed,
                Err(_) => {
                    *stream = None;
                    true
                }
            },
            None => true,
        };
        let age = native::group::activation_age_ms().ok_or(EXPIRED)?;
        let event = recent_activation(age, start.elapsed());
        if !wake && !event && Instant::now() < fallback {
            continue;
        }
        fallback = Instant::now() + Duration::from_millis(240);
        let Some(now) = read(owner, frame.revision + 1).await? else {
            if focused {
                return Err(EXPIRED);
            }
            continue;
        };
        focused = true;
        same(frame, &now)?;
        if event && activated.is_none() {
            activated = Some(Instant::now());
        }
        let Some(at) = activated else { continue };
        if at.elapsed() > Duration::from_secs(3) {
            activated = None;
            previous = None;
            continue;
        }
        let pointer = if native::group::pointer_activation() {
            Desktop.cursor()
        } else {
            None
        };
        if !transitioned(frame, &now, mark, pointer) {
            previous = None;
            continue;
        }
        if previous
            .as_ref()
            .is_some_and(|old| old.window == now.window && old.elements == now.elements)
        {
            {
                let mut s = lock_session(rt);
                if !s.current(id) || s.scope() != Some(scope) {
                    return Err(STALE);
                }
                s.target.active_marks.clear();
                s.target.region = None;
            }
            overlay::hide(app);
            return Ok(now);
        }
        previous = Some(now);
    }
}

struct Walk {
    request: String,
    frame: WindowObservation,
    mark: OverlayMark,
    cfg: Arc<Settings>,
}

impl Walk {
    fn take(s: &mut Session, id: u64) -> Answer<Self> {
        if !s.current(id)
            || s.execution.in_flight.is_some()
            || s.execution.issuing
            || s.execution.assist.is_some()
            || s.voice.live.is_some()
            || s.voice.handsfree.is_some()
            || s.target.capture.is_some()
            || s.target.guided.is_some()
            || s.reviews.pending_tool.is_some()
            || s.controller.state() != ControllerState::Idle
        {
            return Err(EXPIRED);
        }
        let (request, until) = s.target.guide_request.take().ok_or(EXPIRED)?;
        let frame = s.target.last_observation.clone().ok_or(EXPIRED)?;
        let [mark] = s.target.active_marks.as_slice() else {
            return Err(EXPIRED);
        };
        if Instant::now() >= until
            || s.scope() != Some(Scope::from(&frame.window))
            || (mark.element_id.is_none() && s.target.region.is_none())
        {
            return Err(EXPIRED);
        }
        s.reviews.control_review = None;

        Ok(Self {
            request,
            frame,
            mark: mark.clone(),
            cfg: s.settings.clone(),
        })
    }
    async fn run(mut self, rt: Runtime, app: AppHandle, id: u64, track: bool) -> Answer<String> {
        let mut bridge = Bridge::new(&rt, &app, id).scoped(agent::Profile::Guide);
        let owner = self.frame.window.clone();
        let scope = Scope::from(&owner);
        let owner = Arc::new(
            tauri::async_runtime::spawn_blocking(move || native::group::Walk::start(owner))
                .await
                .map_err(|_| EXPIRED)??,
        );
        {
            let mut s = lock_session(&rt);
            if !s.current(id) || s.scope() != Some(scope) {
                return Err(STALE);
            }
            s.target.walk_root = Some(owner.clone());
        }
        let mut stream = if track {
            Some(
                tauri::async_runtime::spawn_blocking(move || native::Changes::start(scope))
                    .await
                    .map_err(|_| EXPIRED)??,
            )
        } else {
            None
        };
        let mut clicked = Vec::new();
        let mut call = bridge.exchange(Some((&self.request, false)), None).await?;
        let mut requests = 0;
        for _ in 1..=LIMIT {
            let Call::Infer {
                checks,
                after: None,
                menu,
            } = call
            else {
                return Err(STALE);
            };
            if !checks.is_empty() {
                return Err(STALE);
            }
            menu.verify(agent::Profile::Guide, 0, false, false, false)?;
            let label = match &self.mark.element_id {
                Some(id) => self
                    .frame
                    .elements
                    .iter()
                    .find(|e| &e.id == id)
                    .ok_or(EXPIRED)?
                    .label
                    .clone(),
                None => self.mark.label.clone(),
            };
            clicked.push(label);
            self.frame =
                transition(&rt, &app, id, &owner, &self.frame, &self.mark, &mut stream).await?;
            let query=format!("GUIDE_PROGRESS {}. These marks preceded user inputs and verified changes in order. Never assume a particular click or action succeeded. Guide the next visible step or answer if finished or uncertain. Original request: {}",serde_json::json!(clicked),self.request);
            let mut mismatch = None;
            let plan = loop {
                if !lock_session(&rt).current(id) {
                    return Err(STALE);
                }
                let prompt = format!("{}{query}", mismatch.as_deref().unwrap_or(""));
                requests += 1;
                let inference = agent::plan_with_menu(
                    &self.cfg,
                    &prompt,
                    &[],
                    &agent::DesktopContext::default(),
                    Some(&self.frame),
                    None,
                    menu.clone(),
                    true,
                    |_| {},
                )
                .await?;
                let now = read(&owner, self.frame.revision + 1)
                    .await?
                    .ok_or(EXPIRED)?;
                same(&self.frame, &now)?;
                if !menu.contains(&inference) || !lock_session(&rt).current(id) {
                    return Err(STALE);
                }
                if self.frame.window == now.window
                    && continuation::unchanged(&self.frame, &now, &inference)?
                {
                    self.frame = now;
                    break inference;
                }
                if mismatch.is_some() || requests == LIMIT {
                    return Err(EXPIRED);
                }
                // This refresh consumes one of the four approved updates.
                mismatch = Some(format!(
                    "MISMATCH {}\n",
                    serde_json::json!({"reason":"controls_changed","old_count":self.frame.elements.len(),"current_count":now.elements.len(),"action_sent":false})
                ));
                self.frame = now;
            };
            let message = match &plan {
                Plan::Answer { text } => text.clone(),
                Plan::GuideElement {
                    label, instruction, ..
                } => {
                    let mut s = lock_session(&rt);
                    if !s.current(id) || s.scope() != Some(scope) {
                        return Err(STALE);
                    }
                    s.execution.revision += 1;
                    let (marks, _) =
                        build_marks(&plan, Some(&self.frame), s.execution.revision, &s.ink_color);
                    let [mark] = marks.as_slice() else {
                        return Err(EXPIRED);
                    };
                    self.mark = mark.clone();
                    // A child snapshot never becomes a future mutation scope.
                    s.target.active_marks = marks;
                    drop(s);
                    let _ = app.emit_to(
                        "main",
                        "session:guide",
                        serde_json::json!({"id":id,"label":label,"instruction":instruction}),
                    );
                    instruction.clone()
                }
                _ => return Err(STALE),
            };
            if requests == LIMIT || matches!(plan, Plan::Answer { .. }) {
                let decision = plan.decision();
                let end = bridge
                    .exchange(None, Some(Reply::Proposed { decision }))
                    .await?;
                if !matches!(end,Call::Finish{decision:ref d} if d==decision) {
                    return Err(STALE);
                }
                bridge
                    .reply
                    .take()
                    .ok_or(STALE)?
                    .send(Reply::Closed)
                    .map_err(|_| STALE)?;
                return Ok(message);
            }
            if !matches!(
                bridge.exchange(None, Some(Reply::NextGuide)).await?,
                Call::Observe {}
            ) {
                return Err(STALE);
            }
            call = bridge
                .exchange(None, Some(Reply::Observed { stable: false }))
                .await?;
        }
        Err(EXPIRED)
    }
}

#[tauri::command]
pub async fn follow_guide(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    id: u64,
    track: Option<bool>,
) -> Answer<String> {
    check_main(&window)?;
    let handle = {
        let mut s = lock_session(&state);
        let walk = Walk::take(&mut s, id)?;
        let rt = Arc::clone(&state);
        let handle = tokio::spawn(async move {
            tokio::time::timeout(
                Duration::from_secs(120),
                walk.run(rt, app, id, track.unwrap_or(false)),
            )
            .await
            .map_err(|_| EXPIRED)?
        });
        s.execution.in_flight = Some((id, handle.abort_handle()));
        handle
    };
    let result = handle.await.unwrap_or(Err(EXPIRED));
    let mut s = lock_session(&state);
    if !s.current(id) {
        return Err(STALE);
    }
    s.execution.pi = None;
    s.execution.in_flight = None;
    if result.is_err() || s.target.active_marks.is_empty() {
        s.target.walk_root = None;
        s.target.active_marks.clear();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_taps_and_keyboard_transitions_need_fresh_semantic_evidence() {
        let window = assist::tests::target();
        let mut before = WindowObservation {
            window: window.clone(),
            cursor: None,
            captured_at_ms: 1,
            revision: 1,
            semantic_available: true,
            elements: vec![],
        };
        before.elements.push(native::UiElement {
            id: "menu".into(),
            role: "AXMenuButton".into(),
            label: "Options".into(),
            enabled: true,
            bounds: window.bounds,
            value: None,
        });
        let plan = Plan::GuideElement {
            element_id: "menu".into(),
            label: "Options".into(),
            instruction: "Open".into(),
        };
        let mark = build_marks(&plan, Some(&before), 1, DEFAULT_INK)
            .0
            .remove(0);
        assert!(recent_activation(14, Duration::from_millis(35)));
        assert!(!recent_activation(99, Duration::from_millis(35)));
        assert!(!transitioned(&before, &before, &mark, None));
        let mut after = before.clone();
        after.window.bounds.width += 16.;
        assert!(!transitioned(&before, &after, &mark, None));
        after.elements[0].id = "new".into();
        after.elements[0].label = "Export".into();
        assert!(transitioned(&before, &after, &mark, None));
        after.window.id += 1;
        assert!(transitioned(&before, &after, &mark, None));
        after.window.pid += 1;
        assert!(!transitioned(&before, &after, &mark, None));
    }
    #[test]
    fn clicks_require_inside_edges_and_an_unexpired_native_offer() {
        let r = Rect {
            x: -100.,
            y: 2.,
            width: 80.,
            height: 20.,
        };
        assert!(hit(r, Point { x: -100., y: 2. }));
        assert!(!hit(r, Point { x: -20., y: 2. }));
        assert!(!hit(r, Point { x: -30., y: 22. }));
        let mut s = Session::new();
        let id = s.begin_turn().unwrap();
        assert!(Walk::take(&mut s, id).is_err());
        s.target.guide_request = Some(("where".into(), Instant::now() + Duration::from_secs(30)));
        s.stop_all();
        assert!(s.target.guide_request.is_none());
        assert!(Walk::take(&mut s, id).is_err());
    }
}
