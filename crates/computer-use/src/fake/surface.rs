//! Bind one synthetic frame to the exact observed surface. A fixture must
//! supply new pixels after the view changes, including after a mutation.
use super::{FakeDesktop, Scope, SemanticSurface, WindowObservation, STALE};
use crate::{
    grounding::Luma, CapturedFrame, DisplaySurface, Point, UserPriorityMonitor, WindowInfo,
};

impl FakeDesktop {
    pub fn bind_frame(&mut self, scope: Scope, jpeg: Vec<u8>) -> Result<(), &'static str> {
        self.frame = None;
        let obs = self.snapshot(scope, 0)?;
        obs.check_disclosure()?;
        let digest = Luma::decode(&jpeg)
            .and_then(|l| l.signature([0, 0, 1000, 1000]))
            .ok_or(STALE)?;
        self.frame = Some((
            obs,
            CapturedFrame {
                jpeg,
                digest: Some(digest),
            },
        ));
        Ok(())
    }
}
impl DisplaySurface for FakeDesktop {
    fn windows(&self) -> Vec<WindowInfo> {
        self.backend.windows()
    }
    fn capture(&self, scope: Scope) -> Result<String, &'static str> {
        self.capture_frame(scope)
            .map(|frame| crate::encode_jpeg_data_url(&frame.jpeg))
    }
    fn capture_frame(&self, scope: Scope) -> Result<CapturedFrame, &'static str> {
        let (before, frame) = self.frame.as_ref().ok_or(STALE)?;
        let now = self.snapshot(scope, 0)?;
        now.check_disclosure()?;
        if now != *before {
            return Err(STALE);
        }
        Ok(CapturedFrame {
            jpeg: frame.jpeg.clone(),
            digest: frame.digest,
        })
    }
}
impl SemanticSurface for FakeDesktop {
    fn snapshot(&self, scope: Scope, revision: u64) -> Result<WindowObservation, &'static str> {
        let mut obs = self.backend.snapshot(scope, revision)?;
        let b = obs.window.bounds;
        obs.cursor = obs
            .cursor
            .filter(|p| p.x >= b.x && p.y >= b.y && p.x < b.x + b.width && p.y < b.y + b.height);
        Ok(obs)
    }
}
impl UserPriorityMonitor for FakeDesktop {
    fn escape_down(&self) -> bool {
        self.backend.escape_down()
    }
    fn cursor(&self) -> Option<Point> {
        let mut focused = self
            .backend
            .observations
            .iter()
            .filter(|obs| obs.window.is_focused);
        let scope = Scope::from(&focused.next()?.window);
        if focused.next().is_some() {
            return None;
        }
        self.snapshot(scope, 0).ok()?.cursor
    }
}
