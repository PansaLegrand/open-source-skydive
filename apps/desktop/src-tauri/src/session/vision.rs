//! One reviewed window. A captured JPEG, badge mapping and semantic revision
//! stay together. Only the frame hash survives a live visual guide.
use super::*;
use sha2::{Digest, Sha256};
const CHANGED: &str = "The approved window changed. Check the target and ask again.";
pub(super) struct Capture {
    pub scope: Scope,
    pub data: String,
    pub observed: WindowObservation,
    badges: Vec<native::grounding::Badge>,
    hash: [u8; 32],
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
            let observed = Desktop.snapshot(scope, expected.revision)?;
            observed.check_disclosure()?;
            if !same(&before, &observed) || !current() {
                return Err(CHANGED);
            }
            let hash = Sha256::digest(&frame.jpeg).into();
            let badges = native::grounding::badges(&observed);
            let jpeg =
                native::grounding::annotate(frame, &badges).ok_or("Cannot prepare this frame.")?;
            Ok(Self {
                scope,
                data: native::encode_jpeg_data_url(&jpeg),
                observed,
                badges,
                hash,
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
    hash: [u8; 32],
    expires: Instant,
}
impl Region {
    fn matches(&self, w: &WindowInfo, jpeg: &[u8]) -> bool {
        Instant::now() < self.expires
            && Scope::from(w) == self.scope
            && w.bounds == self.bounds
            && <[u8; 32]>::from(Sha256::digest(jpeg)) == self.hash
    }
    pub fn valid(&self, w: &WindowInfo) -> bool {
        Instant::now() < self.expires
            && Desktop
                .capture_frame(self.scope)
                .is_ok_and(|f| self.matches(w, &f.jpeg))
    }
}

/// Keep the first semantic decision and its native step loop independent
/// from pixels. Only an unresolved read can consume the one-shot image grant.
pub(super) fn needed(grant: bool, obs: &WindowObservation, plan: &Plan) -> bool {
    grant
        && matches!(plan, Plan::Answer { .. } | Plan::Clarify { .. })
        && native::grounding::needed(obs)
}

pub(super) async fn guide(
    rt: &Runtime,
    app: &AppHandle,
    id: u64,
    cfg: &Settings,
    task: &str,
    obs: &WindowObservation,
) -> Answer<(Plan, Option<Region>)> {
    let capture = Capture::take(rt, id, obs.clone()).await?;
    capture.checked(obs)?;
    let grant = &capture;
    let (proposal, _, _) = pi::Bridge::new(rt, app, id)
        .scoped(agent::Profile::Vision)
        .run(
            task,
            false,
            |query, menu, _| async move {
                if !lock_session(rt).current(id) {
                    return Err(CHANGED);
                }
                agent::plan_with_menu(
                    cfg,
                    &query,
                    &[],
                    &agent::DesktopContext::default(),
                    Some(&grant.observed),
                    Some(grant.image()),
                    menu,
                    true,
                    |_| {},
                )
                .await
            },
            pi::no_read,
            |_| {},
        )
        .await?;
    if !lock_session(rt).current(id) {
        return Err(CHANGED);
    }
    let region = tauri::async_runtime::spawn_blocking(move || {
        let proof = Region {
            scope: capture.scope,
            bounds: capture.observed.window.bounds,
            hash: capture.hash,
            expires: Instant::now() + Duration::from_secs(20),
        };
        let fresh = Desktop.snapshot(proof.scope, id)?;
        capture.checked(&fresh)?;
        if !proof.valid(&fresh.window) {
            return Err(CHANGED);
        }
        Ok(proof)
    })
    .await
    .map_err(|_| CHANGED)??;
    let live = matches!(proposal, Plan::GuideRegion { .. }).then_some(region);
    Ok((proposal, live))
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
        let read = Plan::Answer {
            text: "unresolved".into(),
        };
        assert!(!needed(false, &obs, &read));
        assert!(needed(true, &obs, &read));
        assert!(!needed(
            true,
            &obs,
            &Plan::WindowStep {
                tool: agent::WindowTool::Wider
            }
        ));
        let mut proof = Region {
            scope: Scope::from(&w),
            bounds: w.bounds,
            hash: Sha256::digest(b"one").into(),
            expires: Instant::now() + Duration::from_secs(5),
        };
        assert!(proof.matches(&w, b"one"));
        assert!(!proof.matches(&w, b"two"));
        assert!(!proof.matches(
            &WindowInfo {
                pid: w.pid + 1,
                ..w.clone()
            },
            b"one"
        ));
        proof.expires = Instant::now();
        assert!(!proof.matches(&w, b"one"));
    }
}
