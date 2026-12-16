//! One explicit grant to follow clicks in the same foreground window.
//! This RPC can only produce marks. No action, screenshot or history tools.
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
    focus::check_identity(&before.window, &after.window)?;
    if !after.window.is_focused
        || before.window.bounds != after.window.bounds
        || !after.semantic_available
        || after.captured_at_ms < before.captured_at_ms
    {
        return Err(EXPIRED);
    }
    Ok(())
}

async fn read(scope: Scope, rev: u64) -> Answer<WindowObservation> {
    tauri::async_runtime::spawn_blocking(move || Desktop.snapshot(scope, rev))
        .await
        .map_err(|_| EXPIRED)?
}

async fn transition(
    rt: &Runtime,
    app: &AppHandle,
    id: u64,
    frame: &WindowObservation,
    mark: &OverlayMark,
    stream: &mut Option<native::Changes>,
) -> Answer<WindowObservation> {
    let scope = Scope::from(&frame.window);
    let mut focused = false;
    let mut old_down = native::primary_button_down();
    let mut armed = false;
    loop {
        tokio::time::sleep(Duration::from_millis(18)).await;
        let down = native::primary_button_down();
        let point = Desktop.cursor();
        let w = Desktop.resolve_window(scope)?;
        focus::check_identity(&frame.window, &w)?;
        let mut s = lock_session(rt);
        if !s.current(id)
            || s.scope() != Some(scope)
            || s.target.active_marks.as_slice() != std::slice::from_ref(mark)
            || w.bounds != frame.window.bounds
        {
            return Err(EXPIRED);
        }
        if !w.is_focused {
            if focused {
                return Err(EXPIRED);
            }
            old_down = down;
            continue;
        }
        if !focused {
            focused = true;
            old_down = down;
            continue;
        }
        if down && !old_down {
            if !point.is_some_and(|p| hit(mark.bounds, p)) {
                return Err(EXPIRED);
            }
            armed = true;
        }
        if armed && !down {
            if !point.is_some_and(|p| hit(mark.bounds, p)) {
                return Err(EXPIRED);
            }
            s.target.active_marks.clear();
            s.target.region = None;
            break;
        }
        old_down = down;
    }
    overlay::hide(app);
    // Ignore animations, hover and unchanged clicks. Require two settled
    // matching observations, then share only the new control surface.
    let mut previous = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut fallback = Instant::now() + Duration::from_millis(250);
    while Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(if stream.is_some() {
            22
        } else {
            90
        }))
        .await;
        if let Some(watch) = stream.as_mut() {
            let changed = watch.changed()?;
            if !changed && previous.is_none() && Instant::now() < fallback {
                continue;
            }
            fallback = Instant::now() + Duration::from_millis(250);
        }
        let now = read(scope, frame.revision + 1).await?;
        same(frame, &now)?;
        if !lock_session(rt).current(id) {
            return Err(STALE);
        }
        if !now.elements.is_empty()
            && now.elements != frame.elements
            && previous.as_ref() == Some(&now.elements)
        {
            return Ok(now);
        }
        previous = Some(now.elements);
    }
    Err("No stable new controls appeared. Nothing else was shared.")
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
        let scope = Scope::from(&self.frame.window);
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
            self.frame = transition(&rt, &app, id, &self.frame, &self.mark, &mut stream).await?;
            let query=format!("GUIDE_PROGRESS {}. The user clicked these controls in order. Guide the next visible step or answer if finished or uncertain. Original request: {}",serde_json::json!(clicked),self.request);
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
                let now = read(scope, self.frame.revision + 1).await?;
                same(&self.frame, &now)?;
                if !menu.contains(&inference) || !lock_session(&rt).current(id) {
                    return Err(STALE);
                }
                if continuation::unchanged(&self.frame, &now, &inference)? {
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
                    s.target.last_observation = Some(self.frame.clone());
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
    if result.is_err() {
        s.target.active_marks.clear();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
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
