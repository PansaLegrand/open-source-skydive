//! One reviewed window. A captured JPEG, badge mapping and semantic revision
//! stay together. Only a crop signature survives a live visual guide.
use super::*;
use native::grounding::Luma;
use skydive_realtime_session::frame_digest_changed;
const CHANGED: &str = "The approved window changed. Check the target and ask again.";
pub(super) struct Capture {
    pub scope: Scope,
    pub data: String,
    raw_jpeg: Vec<u8>,
    pub observed: WindowObservation,
    badges: Vec<native::grounding::Badge>,
    luma: Luma,
}

fn same(a: &WindowObservation, b: &WindowObservation) -> bool {
    Scope::from(&a.window) == Scope::from(&b.window)
        && a.window.title == b.window.title
        && a.window.app_name == b.window.app_name
        && a.window.bounds == b.window.bounds
        && a.elements == b.elements
        && a.semantic_available == b.semantic_available
}
impl Capture {
    pub fn checked(&self, observed: &WindowObservation) -> Answer<()> {
        observed.check_disclosure()?;
        same(&self.observed, observed).then_some(()).ok_or(CHANGED)
    }
    pub fn image(&self) -> agent::Image<'_> {
        agent::Image::Scoped(&self.data, &self.badges)
    }
    pub async fn take(rt: &Runtime, id: u64, expected: WindowObservation) -> Answer<Self> {
        let rt = rt.clone();
        let scope = Scope::from(&expected.window);
        tauri::async_runtime::spawn_blocking(move || {
            let current = || {
                let s = lock_session(&rt);
                s.current(id) && s.scope() == Some(scope)
            };
            let before = Desktop.snapshot(scope, expected.revision)?;
            focus::check_identity(&expected.window, &before.window)?;
            before.check_disclosure()?;
            if !current() {
                return Err(CHANGED);
            }
            let frame = Desktop.capture_frame(scope)?;
            let raw_jpeg = frame.jpeg.clone();
            let observed = Desktop.snapshot(scope, expected.revision)?;
            observed.check_disclosure()?;
            if !same(&before, &observed) || !current() {
                return Err(CHANGED);
            }
            let luma = Luma::decode(&frame.jpeg).ok_or(CHANGED)?;
            let badges = native::grounding::badges(&observed);
            let jpeg =
                native::grounding::annotate(frame, &badges).ok_or("Cannot prepare this frame.")?;
            Ok(Self {
                scope,
                data: native::encode_jpeg_data_url(&jpeg),
                raw_jpeg,
                observed,
                badges,
                luma,
            })
        })
        .await
        .map_err(|_| CHANGED)?
    }
}

#[derive(Clone)]
pub(super) struct Region {
    scope: Scope,
    bounds: Rect,
    rect: [u16; 4],
    dimensions: (usize, usize),
    target: [u8; 256],
    expires: Instant,
}
impl Region {
    fn matches(&self, w: &WindowInfo, jpeg: &[u8]) -> bool {
        if Instant::now() >= self.expires || Scope::from(w) != self.scope || w.bounds != self.bounds
        {
            return false;
        }
        Luma::decode(jpeg)
            .filter(|p| p.dimensions() == self.dimensions)
            .and_then(|p| p.signature(self.rect))
            .is_some_and(|next| !frame_digest_changed(&self.target, &next))
    }
    pub fn valid(&self, w: &WindowInfo) -> bool {
        Instant::now() < self.expires
            && Desktop
                .capture_frame(self.scope)
                .is_ok_and(|f| self.matches(w, &f.jpeg))
    }
}

// Region estimates are read-only. Changes to the target's own AX/UIA
// neighborhood retire the mark even if the new control looks similar.
fn neighborhood(obs: &WindowObservation, rect: [u16; 4]) -> Vec<&native::UiElement> {
    let box_on_screen = Rect::from_normalized_in(obs.window.bounds, rect);
    obs.elements
        .iter()
        .filter(|el| el.bounds.intersects(box_on_screen))
        .collect()
}
fn has_rich_body(obs: &WindowObservation) -> bool {
    let content_top = obs.window.bounds.y + obs.window.bounds.height * 0.15;
    let distinct_body: std::collections::HashSet<String> = obs
        .elements
        .iter()
        .filter(|e| {
            e.enabled
                && e.bounds.is_valid()
                && e.bounds.y >= content_top
                && obs.window.bounds.intersects(e.bounds)
                && matches!(
                    e.role.as_str(),
                    "AXLink"
                        | "Hyperlink"
                        | "AXButton"
                        | "Button"
                        | "AXCheckBox"
                        | "CheckBox"
                        | "AXRadioButton"
                        | "RadioButton"
                        | "AXTab"
                        | "AXTabButton"
                        | "TabItem"
                        | "AXMenuItem"
                        | "AXToolbarButton"
                )
        })
        .map(|e| e.label.trim().to_ascii_lowercase())
        .filter(|l| !l.is_empty())
        .collect();
    distinct_body.len() >= 5
}

/// Keep the first semantic decision and its native step loop independent
/// from pixels. Only an unresolved clarification on a sparse/non-rich surface
/// can suggest a one-shot image review; completed answers never turn into
/// screenshot prompts, and the model can always request `read_window(frame)`.
pub(super) fn needed(grant: bool, obs: &WindowObservation, plan: &Plan) -> bool {
    grant
        && matches!(plan, Plan::Clarify { .. })
        && !has_rich_body(obs)
        && native::grounding::needed(obs)
}

pub(super) fn local_offer(obs: &WindowObservation, scope: agent::Profile) -> bool {
    if !matches!(scope, agent::Profile::Task | agent::Profile::Guide)
        || obs.check_disclosure().is_err()
    {
        return false;
    }
    // Keep directly actionable lists and an already bound edit semantic.
    // Ordinary browser text controls (including the address bar) do not
    // establish that the requested content is accessible.
    if scope == agent::Profile::Task {
        if obs
            .elements
            .iter()
            .any(|e| e.enabled && matches!(e.role.as_str(), "AXRow" | "DraftBuffer"))
        {
            return false;
        }
        if has_rich_body(obs) {
            return false;
        }
    }
    native::grounding::needed(obs)
}

pub(super) async fn plan_with_frame(
    rt: &Runtime,
    app: &AppHandle,
    id: u64,
    cfg: &Settings,
    task: &str,
    obs: &WindowObservation,
    action_allowed: bool,
) -> Answer<(Plan, Option<Region>, Option<pi::Paused>)> {
    let capture = Capture::take(rt, id, obs.clone()).await?;
    capture.checked(obs)?;
    let grant = &capture;
    let use_visual_task = action_allowed && cfg!(target_os = "macos");
    let profile = if use_visual_task {
        agent::Profile::VisualTask
    } else {
        agent::Profile::Vision
    };
    let zoom_state: std::sync::Mutex<(Option<String>, Vec<String>)> =
        std::sync::Mutex::new((None, Vec::new()));
    let mut on_zoom = |rect: [u16; 4]| -> Answer<String> {
        if !use_visual_task {
            return Err(CHANGED);
        }
        let cropped = native::grounding::crop_zoom_jpeg(&grant.raw_jpeg, rect)
            .ok_or("The requested zoom region is too small or outside the window.")?;
        let [l, t, r, b] = rect;
        let (cx, cy) = ((l + r) / 2, (t + b) / 2);
        let ax_chain = native::point_ax_chain(&grant.observed.window, rect)
            .unwrap_or_else(|| "no semantic Accessibility node at region center".into());
        let mut guard = zoom_state.lock().unwrap_or_else(|e| e.into_inner());
        let idx = guard.1.len() + 1;
        let note = format!(
            "ZOOM_REGION_{idx} [{l},{t},{r},{b}] (center=({cx},{cy})): attached image now shows up to 4x Retina crop of full-window box [{l},{t},{r},{b}]. Live point Accessibility chain at ({cx},{cy}): {ax_chain}. Keep all click_point / drag_point / guide_region coordinates in FULL-WINDOW 0..1000 space (within {l}..{r}, {t}..{b}), or choose an observed semantic element_id."
        );
        guard.0 = Some(native::encode_jpeg_data_url(&cropped));
        guard.1.push(note.clone());
        Ok(note)
    };
    let mut bridge = pi::Bridge::new(rt, app, id)
        .scoped(profile)
        .with_steps(use_visual_task);
    if use_visual_task {
        bridge = bridge.with_zoom(&mut on_zoom);
    }
    let (proposal, _, waiting) = bridge
        .run(
            task,
            false,
            |query, menu, _| {
                let zoom_ref = &zoom_state;
                async move {
                    if !lock_session(rt).current(id) {
                        return Err(CHANGED);
                    }
                    let (zoomed_url, notes) = {
                        let guard = zoom_ref.lock().unwrap_or_else(|e| e.into_inner());
                        (guard.0.clone(), guard.1.clone())
                    };
                    let effective_query = if notes.is_empty() {
                        query
                    } else {
                        format!("{query}\n\n{}", notes.join("\n"))
                    };
                    let visual = match zoomed_url.as_deref() {
                        Some(url) => agent::Image::Scoped(url, &[]),
                        None => grant.image(),
                    };
                    agent::plan_with_menu(
                        cfg,
                        &effective_query,
                        &[],
                        &agent::DesktopContext::default(),
                        Some(&grant.observed),
                        Some(visual),
                        menu,
                        true,
                        |_| {},
                    )
                    .await
                }
            },
            pi::no_read,
            |_| {},
        )
        .await?;
    if !lock_session(rt).current(id) {
        return Err(CHANGED);
    }
    if matches!(
        &proposal,
        Plan::WindowAction { .. } | Plan::WindowStep { .. }
    ) {
        if !use_visual_task {
            return Err(CHANGED);
        }
        // Recheck that the live window has not moved, resized, or changed title
        // since the frame was captured before arming any visual-grounded action.
        tauri::async_runtime::spawn_blocking(move || {
            let fresh = Desktop.snapshot(capture.scope, id)?;
            fresh.check_disclosure()?;
            focus::check_identity(&capture.observed.window, &fresh.window)?;
            if fresh.window.bounds != capture.observed.window.bounds {
                return Err(CHANGED);
            }
            Ok(())
        })
        .await
        .map_err(|_| CHANGED)??;
        return Ok((proposal, None, waiting));
    }
    let crop = match &proposal {
        Plan::GuideRegion { rect, .. } => Some(*rect),
        _ => None,
    };
    let live = tauri::async_runtime::spawn_blocking(move || {
        let fresh = Desktop.snapshot(capture.scope, id)?;
        fresh.check_disclosure()?;
        focus::check_identity(&capture.observed.window, &fresh.window)?;
        if fresh.window.bounds != capture.observed.window.bounds
            || fresh.semantic_available != capture.observed.semantic_available
        {
            return Err(CHANGED);
        }
        let rect = crop.unwrap_or([0, 0, 1000, 1000]);
        if neighborhood(&fresh, rect) != neighborhood(&capture.observed, rect) {
            return Err(CHANGED);
        }
        let proof = Region {
            scope: capture.scope,
            bounds: fresh.window.bounds,
            rect,
            dimensions: capture.luma.dimensions(),
            target: capture.luma.signature(rect).ok_or(CHANGED)?,
            // The lifetime measures display time. A slow provider does not
            // extend an old proof. Recheck a fresh capture before first ink.
            expires: Instant::now() + Duration::from_secs(20),
        };
        if !proof.valid(&fresh.window) {
            return Err(CHANGED);
        }
        Ok(crop.map(|_| proof))
    })
    .await
    .map_err(|_| CHANGED)??;
    Ok((proposal, live, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grant_never_displaces_semantic_operations_and_frame_proof_is_scoped() {
        let w = assist::tests::target();
        let obs = WindowObservation {
            window: w.clone(),
            revision: 1,
            semantic_available: true,
            captured_at_ms: 1,
            cursor: None,
            elements: vec![],
        };
        assert!(local_offer(&obs, agent::Profile::Task));
        assert!(local_offer(&obs, agent::Profile::Guide));
        assert!(!local_offer(&obs, agent::Profile::Text));
        let mut field = obs.clone();
        field.elements.push(native::UiElement {
            id: "id".into(),
            role: "AXTextField".into(),
            bounds: w.bounds,
            label: "Body".into(),
            value: None,
            enabled: true,
        });
        assert!(local_offer(&field, agent::Profile::Task));
        field.elements[0].role = "AXRow".into();
        assert!(!local_offer(&field, agent::Profile::Task));
        assert!(local_offer(&field, agent::Profile::Guide));
        field.elements[0].label = "Password".into();
        assert!(!local_offer(&field, agent::Profile::Guide));

        // Rich web page with >= 5 distinct labeled links plus repeated action
        // buttons must NOT be forced into a read-only screenshot prompt.
        let mut rich_web = obs.clone();
        for i in 0..6 {
            rich_web.elements.push(native::UiElement {
                id: format!("ax:link-{i}"),
                role: "AXLink".into(),
                label: format!("Sports Highlight Video {i}"),
                value: None,
                bounds: Rect {
                    x: w.bounds.x + 40.,
                    y: w.bounds.y + w.bounds.height * 0.25 + (i as f64) * 32.,
                    width: 240.,
                    height: 24.,
                },
                enabled: true,
            });
        }
        for i in 0..2 {
            rich_web.elements.push(native::UiElement {
                id: format!("ax:menu-{i}"),
                role: "AXButton".into(),
                label: "Action menu".into(),
                value: None,
                bounds: Rect {
                    x: w.bounds.x + 300.,
                    y: w.bounds.y + w.bounds.height * 0.25 + (i as f64) * 32.,
                    width: 24.,
                    height: 24.,
                },
                enabled: true,
            });
        }
        assert!(!local_offer(&rich_web, agent::Profile::Task));
        let answer = Plan::Answer {
            text: "Browser is open in Google Chrome.".into(),
        };
        let clarify = Plan::Clarify {
            question: "Which icon did you mean?".into(),
            candidates: vec![],
        };
        // Completed answers never turn into a "Share one image" prompt, even on
        // sparse windows like New Tab or rich web pages with repeated buttons.
        assert!(!needed(false, &obs, &answer));
        assert!(!needed(true, &obs, &answer));
        assert!(!needed(true, &rich_web, &answer));
        // Unresolved clarification on a sparse surface still offers a frame,
        // while a rich web surface stays semantic.
        assert!(!needed(false, &obs, &clarify));
        assert!(needed(true, &obs, &clarify));
        assert!(!needed(true, &rich_web, &clarify));
        assert!(!needed(
            true,
            &obs,
            &Plan::WindowStep {
                tool: agent::WindowTool::Wider { app: None }
            }
        ));
        let pixels = include_bytes!("../../../../../benchmarks/fixtures/export.jpg");
        let luma = Luma::decode(pixels).unwrap();
        let rect = [780, 80, 990, 188];
        let mut proof = Region {
            scope: Scope::from(&w),
            bounds: w.bounds,
            dimensions: luma.dimensions(),
            rect,
            target: luma.signature(rect).unwrap(),
            expires: Instant::now() + Duration::from_secs(5),
        };
        assert!(proof.matches(&w, pixels));
        assert!(!proof.matches(&w, b"two"));
        assert!(!proof.matches(
            &WindowInfo {
                pid: w.pid + 1,
                ..w.clone()
            },
            pixels
        ));
        proof.expires = Instant::now();
        assert!(!proof.matches(&w, pixels));
    }
}
