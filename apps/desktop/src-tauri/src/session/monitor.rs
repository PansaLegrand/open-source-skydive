//! Observe the overlay target and stop on takeover. Keep local Stop independent
//! of the potentially blocking accessibility checks in the tracking loop.
use super::*;

fn snapshot_key(marks: &[OverlayMark]) -> Option<(u64, u64)> {
    marks.first().map(|m| (m.window_id, m.revision))
}

pub fn spawn_native_loop(app: AppHandle, rt: Runtime) {
    if smoke_requested() {
        return;
    }

    // Keep the priority path separate from accessibility calls and slow windows.
    let (sapp, srt) = (app.clone(), rt.clone());
    tauri::async_runtime::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_millis(12));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut esc = DoubleEscapeDetector::default();
        loop {
            timer.tick().await;
            if panel_status(&srt).0 == 0 {
                esc = DoubleEscapeDetector::default();
                continue;
            }
            if esc.update(Desktop.escape_down(), Instant::now()) {
                let live = {
                    let mut s = lock_session(&srt);
                    let live = s.voice.live.is_some();
                    s.stop_all();
                    live
                };
                emit_stop(&sapp, StopReason::DoubleEscape);
                if live {
                    listening::notify(&sapp, "closed", "Stopped locally.")
                }
            }
        }
    });

    tauri::async_runtime::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_millis(60));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut shown: Option<(u64, Rect, Vec<OverlayMark>)> = None;
        loop {
            timer.tick().await;
            let data = {
                let s = lock_session(&rt);
                s.scope()
                    .zip(s.target.last_observation.as_ref())
                    .filter(|_| !s.target.active_marks.is_empty())
                    .map(|(scope, obs)| {
                        (
                            scope,
                            s.execution.active_id,
                            obs.window.clone(),
                            s.target.active_marks.clone(),
                            s.target.guided.clone(),
                            s.target.region.clone(),
                            s.target.walk_root.clone(),
                        )
                    })
            };
            let Some((scope, id, expected, mut marks, guide, region, walk)) = data else {
                if shown.take().is_some() {
                    overlay::hide(&app)
                }
                continue;
            };
            let grouped = walk.is_some();
            let prior = snapshot_key(&marks);
            let probe = tauri::async_runtime::spawn_blocking(move || {
                if let Some(root) = walk {
                    let Some(current) = root.snapshot(id)? else {
                        return Ok(None);
                    };
                    let window = &current.window;
                    let ok = if let Some(region) = &region {
                        region.valid(window)
                    } else {
                        marks.iter_mut().all(|m| {
                            if m.window_id != window.id {
                                return false;
                            }
                            let mut hits = current
                                .elements
                                .iter()
                                .filter(|e| Some(&e.id) == m.element_id.as_ref());
                            let Some(target) = hits.next() else {
                                return false;
                            };
                            if hits.next().is_some() || !target.enabled {
                                return false;
                            }
                            m.bounds = target.bounds;
                            true
                        })
                    };
                    return Ok(Some((window.bounds, marks, ok)));
                }
                let win = Desktop.resolve_window(scope)?;
                if !win.is_focused {
                    return Ok(None);
                }
                focus::check_identity(&expected, &win)?;
                if let Some(region) = region {
                    let valid = region.valid(&win);
                    if Desktop.resolve_window(scope)? != win {
                        return Ok(None);
                    }
                    return Ok(Some((win.bounds, marks, valid)));
                }
                if let Some(reference) = guide {
                    let ok = match marks.as_mut_slice() {
                        [mark] => reference.track(&win, mark, native::tracked_row).is_ok(),
                        _ => false,
                    };
                    // An AX scan can outlive the foreground window it inspected.
                    let current = Desktop.resolve_window(scope)?;
                    focus::check_identity(&expected, &current)?;
                    if !current.is_focused || current.bounds != win.bounds {
                        return Ok(None);
                    }
                    return Ok(Some((win.bounds, marks, ok)));
                }
                let obs = Desktop.snapshot(scope, 0)?;
                if !obs.window.is_focused {
                    return Ok(None);
                }
                focus::check_identity(&expected, &obs.window)?;
                let ok = marks.iter_mut().all(|m| {
                    let Some(target) = m.element_id.as_ref() else {
                        return false;
                    };
                    let mut candidates = obs
                        .elements
                        .iter()
                        .filter(|el| el.id == *target && el.bounds.intersects(obs.window.bounds));
                    let Some(el) = candidates.next() else {
                        return false;
                    };
                    if candidates.next().is_some() {
                        return false;
                    }
                    m.bounds = el.bounds;
                    true
                });
                Ok::<_, &'static str>(Some((obs.window.bounds, marks, ok)))
            })
            .await;
            if !lock_session(&rt).current(id) {
                continue;
            }
            let (bounds, marks, ok) = match probe {
                Ok(Ok(Some(frame))) => frame,
                Ok(Ok(None)) => {
                    if shown.take().is_some() {
                        overlay::hide(&app)
                    }
                    continue;
                }
                _ => {
                    let mut s = lock_session(&rt);
                    if !s.current(id) {
                        continue;
                    }
                    s.stop_all();
                    s.reviews.undo = None;
                    s.target.attached_draft = None;
                    s.target.selected_window = None;
                    s.target.last_observation = None;
                    s.history.clear();
                    drop(s);
                    shown = None;
                    emit_stop(&app, StopReason::WindowInvalidated);
                    continue;
                }
            };
            {
                let mut s = lock_session(&rt);
                if !s.current(id) || s.scope() != Some(scope) {
                    continue;
                }
                if prior != snapshot_key(&s.target.active_marks)
                    || grouped != s.target.walk_root.is_some()
                {
                    continue;
                }
                if !ok && grouped && s.execution.in_flight.is_some() {
                    drop(s);
                    shown = None;
                    overlay::hide(&app);
                    continue;
                }
                if !ok {
                    s.reviews.control_review = None;
                    if let Some(row) = s.target.guided.as_mut() {
                        row.invalidate();
                    }
                    s.target.active_marks.clear();
                    drop(s);
                    shown = None;
                    overlay::hide(&app);
                    continue;
                }
                s.target.active_marks = marks.clone();
            }
            let frame = (id, bounds, marks);
            if shown.as_ref() != Some(&frame) {
                if overlay::show(&app, frame.1, frame.2.clone()).is_ok()
                    && lock_session(&rt).current(id)
                {
                    shown = Some(frame);
                } else {
                    shown = None;
                    overlay::hide(&app);
                }
            }
        }
    });
}
