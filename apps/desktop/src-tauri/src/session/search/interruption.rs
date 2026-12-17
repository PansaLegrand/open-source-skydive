//! Preserve the first reason a live operation stopped. This state is local
//! to one request. It holds no text, raw input, key codes or window data.
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};

pub(super) const ACCESS: &str =
    "Global stop unavailable. Recheck access in Ink & diagnostics. No search was sent.";
const LIMIT: Duration = Duration::from_secs(180);

#[derive(Clone, Copy)]
enum Cause {
    Input,
    Access,
    Timeout,
}

#[derive(Default, Clone)]
pub(super) struct Watch(Arc<OnceLock<Cause>>);

impl Watch {
    pub(super) fn clear(&self, elapsed: Duration, sample: impl FnOnce() -> Option<bool>) -> bool {
        if self.0.get().is_some() {
            return false;
        }
        let cause = if elapsed >= LIMIT {
            Cause::Timeout
        } else {
            match sample() {
                Some(true) => return self.0.get().is_none(),
                Some(false) => Cause::Input,
                None => Cause::Access,
            }
        };
        let _ = self.0.set(cause);
        false
    }

    pub(super) fn reason(&self, fallback: &'static str, opened: bool) -> &'static str {
        match (self.0.get(), opened) {
            (None, _) => fallback,
            (Some(Cause::Input), false) => {
                "Input detected before reaching the site. No search was sent."
            }
            (Some(Cause::Input), true) => {
                "Input detected. Search interrupted. Check the browser before retrying."
            }
            (Some(Cause::Access), false) => ACCESS,
            (Some(Cause::Access), true) => {
                "Global stop became unavailable. Check the browser and recheck access."
            }
            (Some(Cause::Timeout), false) => "Search timed out before reaching the site.",
            (Some(Cause::Timeout), true) => {
                "The search timed out. Check the browser before asking again."
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn takeover_is_latched_and_cannot_rearm() {
        let watch = Watch::default();
        assert!(watch.clear(Duration::ZERO, || Some(true)));
        assert_eq!(
            watch.reason("model unavailable", false),
            "model unavailable"
        );
        assert!(!watch.clone().clear(Duration::from_secs(1), || Some(false)));
        assert!(!watch.clear(LIMIT, || panic!("resampled after takeover")));
        assert!(watch.reason("error", false).contains("No search was sent"));
        assert!(watch.reason("error", true).contains("Check the browser"));
    }

    #[test]
    fn timing_out_or_losing_access_never_blames_the_user() {
        let watch = Watch::default();
        assert!(!watch.clear(LIMIT, || panic!("input after deadline")));
        assert!(watch.reason("error", true).contains("timed out"));
        let watch = Watch::default();
        assert!(!watch.clear(Duration::ZERO, || None));
        assert_eq!(watch.reason("error", false), ACCESS);
        assert!(!watch.reason("error", true).contains("Input detected"));
    }
}
