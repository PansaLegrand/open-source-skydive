//! A one-use, local, read-only preview. The launcher cannot replace the
//! excerpt with other text or attach it to an action-bearing Pi profile.
use super::*;
const CHANGED: &str = "The excerpt expired or the request changed. Preview it again.";
pub(super) struct Preview {
    date: Option<time::Date>,
    planner: std::sync::Weak<Settings>,
    window: Option<WindowInfo>,
    until: Instant,
    task: String,
    text: String,
}

impl Preview {
    pub(super) fn check(&self, window: Option<&WindowInfo>) -> Answer<()> {
        if Instant::now() >= self.until {
            return Err(CHANGED);
        }
        match (&self.window, window) {
            (Some(old), Some(now)) if old.bounds == now.bounds => focus::check_identity(old, now),
            (None, None) => Ok(()),
            _ => Err(CHANGED),
        }
    }
    pub(super) async fn answer(
        &self,
        rt: &Runtime,
        app: &AppHandle,
        id: u64,
        settings: &Arc<Settings>,
        task: &str,
    ) -> Answer<(Plan, agent::source::Evidence)> {
        if smoke_requested() || task != self.task || !self.planner.ptr_eq(&Arc::downgrade(settings))
        {
            return Err(CHANGED);
        }
        let evidence = std::sync::OnceLock::new();
        let mut sent = false;
        let (plan, _, _) = pi::Bridge::new(rt, app, id)
            .scoped(agent::Profile::Source)
            .run(
                task,
                false,
                |query, menu, _| {
                    let duplicate = std::mem::replace(&mut sent, true);
                    let slot = &evidence;
                    async move {
                        if duplicate
                            || query != self.task
                            || !lock_session(rt).current(id)
                            || Instant::now() >= self.until
                        {
                            return Err(CHANGED);
                        }
                        let (plan, proof) =
                            agent::source::answer(settings, menu, &query, &self.text, self.date)
                                .await?;
                        slot.set(proof).map_err(|_| CHANGED)?;
                        Ok(plan)
                    }
                },
                pi::no_read,
                |_| {},
            )
            .await?;
        if !lock_session(rt).current(id) {
            return Err(CHANGED);
        }
        Ok((plan, evidence.into_inner().ok_or(CHANGED)?))
    }
}

pub(super) fn take(s: &mut Session, id: u64, task: &str) -> Answer<Preview> {
    if !s.current(id) || s.target.capture.is_some() || s.execution.in_flight.is_some() {
        return Err(CHANGED);
    }
    let preview = s.target.excerpt.take().ok_or(CHANGED)?;
    if s.scope() != preview.window.as_ref().map(Scope::from)
        || preview.task != task
        || !preview.planner.ptr_eq(&Arc::downgrade(&s.settings))
    {
        return Err(CHANGED);
    }
    preview.check(s.target.last_observation.as_ref().map(|obs| &obs.window))?;
    Ok(preview)
}

pub(super) async fn approved(
    frame: &WindowObservation,
    task: &str,
    grant: &consent::Pending,
    settings: &Arc<Settings>,
) -> Answer<Preview> {
    let window = frame.window.clone();
    let source = window.clone();
    let text = tauri::async_runtime::spawn_blocking(move || {
        let scope = Scope::from(&source);
        Desktop.snapshot(scope, 0)?.check_disclosure()?;
        let text = native::document_excerpt(&source)?;
        let after = Desktop.snapshot(scope, 1)?;
        after.check_disclosure()?;
        focus::check_identity(&source, &after.window)?;
        if source.bounds != after.window.bounds {
            return Err(CHANGED);
        }
        Ok(text)
    })
    .await
    .map_err(|_| CHANGED)??;
    // Observing a slow source must never extend the original review.
    grant.check(Some(&window))?;
    let p = Preview {
        date: grant.request_date,
        planner: Arc::downgrade(settings),
        window: Some(window),
        until: grant.until,
        task: task.into(),
        text: agent::source::bounded(&text)?,
    };
    Ok(p)
}

#[derive(Serialize)]
pub struct Reply {
    id: u64,
    text: String,
}

pub(super) fn external(
    s: &mut Session,
    id: u64,
    task: String,
    text: String,
    date: Option<time::Date>,
) -> Answer<Reply> {
    if !s.current(id) || s.scope().is_some() || s.target.last_observation.is_some() {
        return Err(CHANGED);
    }
    let text = agent::source::bounded(&text)?;
    s.target.excerpt = Some(Preview {
        date,
        planner: Arc::downgrade(&s.settings),
        window: None,
        until: Instant::now() + Duration::from_secs(60),
        task,
        text: text.clone(),
    });
    Ok(Reply { id, text })
}

#[tauri::command]
pub async fn preview_text(
    window: WebviewWindow,
    state: State<'_, Runtime>,
    expected_turn: u64,
    task: String,
) -> Answer<Reply> {
    check_main(&window)?;
    let date = time::OffsetDateTime::now_local().ok().map(|d| d.date());
    let (id, target) = {
        let mut s = lock_session(&state);
        let target = s
            .target
            .last_observation
            .as_ref()
            .ok_or(CHANGED)?
            .window
            .clone();
        if !s.current(expected_turn)
            || s.scope() != Some(Scope::from(&target))
            || s.execution.in_flight.is_some()
            || s.target.capture.is_some()
            || s.voice.handsfree.is_some()
            || task.trim().is_empty()
            || task.len() > 900
            || smoke_requested()
        {
            return Err(CHANGED);
        }
        (s.begin_turn()?, target)
    };
    let (window, text) = tauri::async_runtime::spawn_blocking(move || {
        Desktop
            .snapshot(Scope::from(&target), id)?
            .check_disclosure()?;
        native::document_excerpt(&target).map(|t| (target, t))
    })
    .await
    .map_err(|_| CHANGED)??;
    let mut s = lock_session(&state);
    if !s.current(id) || s.scope() != Some(Scope::from(&window)) {
        return Err(CHANGED);
    }
    let text = agent::source::bounded(&text)?;
    s.target.excerpt = Some(Preview {
        date,
        planner: Arc::downgrade(&s.settings),
        window: Some(window),
        until: Instant::now() + Duration::from_secs(60),
        task,
        text: text.clone(),
    });
    Ok(Reply { id, text })
}

#[cfg(test)]
#[test]
fn sharing_cannot_reuse_replace_or_upgrade_a_preview() {
    let mut s = Session::new();
    let w = assist::tests::target();
    s.target.selected_window = Some(Scope::from(&w));
    s.target.last_observation = Some(WindowObservation {
        window: w.clone(),
        revision: 1,
        captured_at_ms: 0,
        semantic_available: true,
        cursor: None,
        elements: vec![],
    });
    for mode in 0..6 {
        let id = s.begin_turn().unwrap();
        s.target.excerpt = Some(Preview {
            date: None,
            planner: Arc::downgrade(&s.settings),
            window: Some(w.clone()),
            until: Instant::now() + Duration::from_secs(30),
            task: "summarize".into(),
            text: "test".into(),
        });
        match mode {
            0 => assert!(take(&mut s, id, "delete").is_err()),
            1 => s.stop_all(),
            2 => s.target.excerpt.as_mut().unwrap().until = Instant::now(),
            3 => {
                s.target
                    .excerpt
                    .as_mut()
                    .unwrap()
                    .window
                    .as_mut()
                    .unwrap()
                    .pid += 1
            }
            4 => {
                s.settings = Arc::new(Settings::default());
                assert!(take(&mut s, id, "summarize").is_err());
            }
            _ => assert!(take(&mut s, id, "summarize").is_ok()),
        }
        assert!(take(&mut s, id, "summarize").is_err());
    }
}
