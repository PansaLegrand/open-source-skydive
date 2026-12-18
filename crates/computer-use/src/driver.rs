//! OS contract. Observation alone cannot invoke an action.
use super::{CapturedFrame, OverlayMark, Point, Rect, UiElement, WindowInfo, WindowObservation};
use skydive_controller::ActionPermit;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scope {
    pub id: u64,
    pub pid: u32,
}
impl From<&WindowInfo> for Scope {
    fn from(w: &WindowInfo) -> Self {
        Self {
            id: w.id,
            pid: w.pid,
        }
    }
}

pub trait DisplaySurface {
    fn windows(&self) -> Vec<WindowInfo>;
    fn capture(&self, scope: Scope) -> Result<String, &'static str>;
    fn capture_frame(&self, scope: Scope) -> Result<CapturedFrame, &'static str> {
        let _ = scope;
        Err("Raw frame capture unavailable.")
    }
    fn resolve_window(&self, scope: Scope) -> Result<WindowInfo, &'static str> {
        let mut matches = self
            .windows()
            .into_iter()
            .filter(|w| Scope::from(w) == scope);
        matches
            .next()
            .filter(|w| w.bounds.is_valid() && matches.next().is_none())
            .ok_or("Window changed, ambiguous or no longer visible.")
    }
}
pub trait SemanticSurface: DisplaySurface {
    fn snapshot(&self, scope: Scope, revision: u64) -> Result<WindowObservation, &'static str>;
    fn resolve(&self, scope: Scope, id: &str) -> Option<UiElement> {
        let mut hits = self
            .snapshot(scope, 0)
            .ok()?
            .elements
            .into_iter()
            .filter(|el| el.id == id);
        let target = hits.next()?;
        hits.next().is_none().then_some(target)
    }
}
pub trait UserPriorityMonitor {
    fn escape_down(&self) -> bool;
    fn cursor(&self) -> Option<Point>;
}
pub trait OverlaySurface {
    fn draw(&self, bounds: Rect, marks: Vec<OverlayMark>) -> Result<(), String>;
    fn clear(&self);
}

/// Native implementations must never substitute a different operation after approval.
/// Acknowledgement alone does not verify the postcondition.
pub trait InputActuator {
    type Op: skydive_controller::ActionPolicy;
    type Receipt;
    fn execute(&mut self, permit: ActionPermit<Self::Op>) -> Self::Receipt;
}

pub struct Desktop;
impl DisplaySurface for Desktop {
    fn windows(&self) -> Vec<WindowInfo> {
        super::list_windows()
    }
    fn resolve_window(&self, scope: Scope) -> Result<WindowInfo, &'static str> {
        let mut matches = self
            .windows()
            .into_iter()
            .filter(|w| Scope::from(w) == scope);
        #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
        let mut win = matches
            .next()
            .filter(|w| w.bounds.is_valid() && matches.next().is_none())
            .ok_or("Window changed, ambiguous or no longer visible.")?;
        #[cfg(target_os = "macos")]
        crate::macos::fill_missing_title(&mut win);
        Ok(win)
    }
    fn capture(&self, scope: Scope) -> Result<String, &'static str> {
        self.capture_frame(scope)
            .map(|frame| super::encode_jpeg_data_url(&frame.jpeg))
    }
    fn capture_frame(&self, scope: Scope) -> Result<CapturedFrame, &'static str> {
        let before = self.resolve_window(scope)?;
        let frame = super::capture_window_frame(scope.id)?;
        let after = self.resolve_window(scope)?;
        if before.bounds != after.bounds || before.title != after.title {
            return Err("Window changed during capture.");
        }
        Ok(frame)
    }
}
impl SemanticSurface for Desktop {
    fn snapshot(&self, scope: Scope, revision: u64) -> Result<WindowObservation, &'static str> {
        let before = self.resolve_window(scope)?;
        let mut obs = super::observe_window(scope.id, revision)?;
        let after = self.resolve_window(scope)?;
        if Scope::from(&obs.window) != scope
            || after.bounds != before.bounds
            || before.title != after.title
            || obs.window.bounds != after.bounds
        {
            return Err("Window changed during inspection. Retry with a fresh selection.");
        }
        // Never include cursor coordinates from another application.
        let b = after.bounds;
        obs.cursor = obs
            .cursor
            .filter(|p| p.x >= b.x && p.y >= b.y && p.x < b.x + b.width && p.y < b.y + b.height);
        Ok(obs)
    }
}
impl UserPriorityMonitor for Desktop {
    fn escape_down(&self) -> bool {
        super::is_escape_down()
    }
    fn cursor(&self) -> Option<Point> {
        super::cursor_position()
    }
}

/// Read back window state, never infer success from process invocation.
/// Conservative exact application identity: unrecognized aliases stay Unknown.
pub fn observed_launch(name: &str, before: &[WindowInfo], after: &[WindowInfo]) -> bool {
    after.iter().any(|w| {
        w.app_name.eq_ignore_ascii_case(name)
            && w.bounds.is_valid()
            && (w.is_focused || !before.iter().any(|old| Scope::from(old) == Scope::from(w)))
    })
}

/// Deterministic backend for contract replays. No operating system access.
#[derive(Default)]
pub struct FakeBackend {
    pub observations: Vec<WindowObservation>,
    pub escape: bool,
    pub selected: Option<String>,
}
impl DisplaySurface for FakeBackend {
    fn windows(&self) -> Vec<WindowInfo> {
        self.observations.iter().map(|o| o.window.clone()).collect()
    }
    fn capture(&self, _: Scope) -> Result<String, &'static str> {
        Err("Fixture has no image")
    }
}
impl SemanticSurface for FakeBackend {
    fn snapshot(&self, scope: Scope, _: u64) -> Result<WindowObservation, &'static str> {
        let mut hits = self
            .observations
            .iter()
            .filter(|o| Scope::from(&o.window) == scope);
        hits.next()
            .filter(|o| o.window.bounds.is_valid() && hits.next().is_none())
            .cloned()
            .ok_or("Missing or ambiguous fixture")
    }
}
impl UserPriorityMonitor for FakeBackend {
    fn escape_down(&self) -> bool {
        self.escape
    }
    fn cursor(&self) -> Option<Point> {
        None
    }
}
pub struct Select {
    pub scope: Scope,
    pub element: String,
}
impl skydive_controller::ActionPolicy for Select {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        skydive_controller::RiskTier::Bounded
    }
}

impl InputActuator for FakeBackend {
    type Op = Select;
    type Receipt = bool;
    fn execute(&mut self, permit: ActionPermit<Select>) -> bool {
        let view = permit.view();
        let op = permit.into_operation();
        if self.escape
            || view.window != op.scope.id
            || !self
                .snapshot(op.scope, 0)
                .is_ok_and(|obs| obs.revision == view.revision && obs.window.is_focused)
            || !self
                .resolve(op.scope, &op.element)
                .is_some_and(|el| el.enabled)
        {
            return false;
        }
        self.selected = Some(op.element);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skydive_controller::{Controller, Mode, View};
    fn fixture() -> WindowObservation {
        let bounds = Rect {
            x: -800.,
            y: 60.,
            width: 770.,
            height: 480.,
        };
        WindowObservation {
            window: WindowInfo {
                id: 42,
                pid: 5,
                app_name: "Editor".into(),
                title: "Test".into(),
                bounds,
                is_focused: true,
            },
            revision: 1,
            captured_at_ms: 0,
            elements: vec![UiElement {
                id: "report".into(),
                label: "Sample".into(),
                role: "row".into(),
                value: None,
                enabled: true,
                bounds,
            }],
            cursor: None,
            semantic_available: true,
        }
    }
    #[test]
    fn native_and_fake_share_observation_contracts_and_reject_ambiguous_scope() {
        fn surface<T: DisplaySurface + SemanticSurface + UserPriorityMonitor>() {}
        fn actuator<T: InputActuator>() {}
        surface::<Desktop>();
        surface::<FakeBackend>();
        actuator::<super::super::SemanticDriver<fn() -> bool>>();
        actuator::<FakeBackend>();
        let mut backend = FakeBackend {
            observations: vec![fixture(), fixture()],
            ..Default::default()
        };
        let scope = Scope::from(&backend.observations[0].window);
        assert!(backend.resolve_window(scope).is_err());
        assert!(backend.snapshot(scope, 1).is_err());
        let mut c = Controller::default();
        let view = View {
            window: scope.id,
            revision: 1,
            target: 2,
        };
        let ticket = c
            .arm_action(
                1,
                Mode::Act,
                view,
                1,
                Select {
                    scope,
                    element: "report".into(),
                },
            )
            .unwrap();
        assert!(!backend.execute(c.authorize(ticket, view).unwrap()));
        assert!(backend.selected.is_none());
    }

    #[test]
    fn request_success_is_not_observation() {
        let mut w = fixture().window;
        w.is_focused = false;
        assert!(!observed_launch(
            "Editor",
            std::slice::from_ref(&w),
            std::slice::from_ref(&w)
        ));
        assert!(!observed_launch("Another", &[], std::slice::from_ref(&w)));
        assert!(observed_launch("editor", &[], std::slice::from_ref(&w)));
        w.is_focused = true;
        assert!(observed_launch(
            "Editor",
            std::slice::from_ref(&w),
            std::slice::from_ref(&w)
        ));
    }
    #[test]
    fn scope_and_revision_survive_the_authority_boundary() {
        let mut backend = FakeBackend {
            observations: vec![fixture()],
            ..Default::default()
        };
        let scope = Scope { id: 42, pid: 5 };
        let mut controller = Controller::default();
        let view = View {
            window: 42,
            revision: 1,
            target: 2,
        };
        let ticket = controller
            .arm_action(
                1,
                Mode::Act,
                view,
                1,
                Select {
                    scope,
                    element: "report".into(),
                },
            )
            .unwrap();
        let permit = controller.authorize(ticket, view).ok().unwrap();
        backend.observations[0].window.pid = 6;
        assert!(!backend.execute(permit));
        assert!(backend.selected.is_none());
        assert!(backend.resolve_window(scope).is_err());
    }
}
