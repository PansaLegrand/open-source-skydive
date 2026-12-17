//! A one-tenth vertical movement, never wheel posting to the cursor.
use crate::{UiElement, WindowInfo};
pub(crate) const CHANGED: &str = "The vertical scroll bar changed or cannot be safely adjusted.";

#[derive(Clone, Debug, PartialEq)]
pub struct Scroll {
    pub element: UiElement,
    pub down: bool,
    pub(crate) before: f64,
    pub(crate) min: f64,
    pub(crate) max: f64,
}

impl Scroll {
    pub fn read(w: &WindowInfo, id: &str, down: bool) -> Result<Self, &'static str> {
        #[cfg(target_os = "macos")]
        {
            crate::macos::read_scroll(w, id, down)
        }
        #[cfg(target_os = "windows")]
        {
            crate::windows::uia::read_scroll(w, id, down)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = (w, id, down);
            Err(CHANGED)
        }
    }
    pub(crate) fn next(&self) -> Option<f64> {
        let el = &self.element;
        if !el.enabled
            || el.id.is_empty()
            || !el.bounds.is_valid()
            || el.bounds.height <= el.bounds.width
            || !matches!(el.role.as_str(), "AXScrollBar" | "ScrollBar")
            || ![self.min, self.max, self.before]
                .iter()
                .all(|x| x.is_finite())
            || self.max <= self.min
            || !(self.min..=self.max).contains(&self.before)
        {
            return None;
        }
        let step = (self.max - self.min) * 0.1;
        let next = (self.before + if self.down { step } else { -step }).clamp(self.min, self.max);
        (step.is_finite() && next != self.before).then_some(next)
    }
    pub(crate) fn verified(&self, after: &Self) -> Option<u64> {
        let target = self.next()?;
        let forward = if self.down {
            after.before > self.before
        } else {
            after.before < self.before
        };
        (self.element == after.element
            && self.down == after.down
            && self.min == after.min
            && self.max == after.max
            && (self.min..=self.max).contains(&after.before)
            && forward
            && (target - after.before).abs() < (self.max - self.min) * 0.001)
            .then_some(1)
    }

    /// A verified movement can finish exactly at an edge. Only a fresh
    /// sample with room for another step can support a continuation.
    pub fn can_continue_at(&self, fresh: &Self) -> bool {
        let tolerance = (self.max - self.min) * 0.001;
        self.verified(fresh) == Some(1)
            && (fresh.before - self.before).abs() >= tolerance
            && fresh
                .next()
                .is_some_and(|next| (next - fresh.before).abs() >= tolerance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Scroll {
        Scroll {
            element: UiElement {
                id: "id".into(),
                role: "ScrollBar".into(),
                label: "vertical".into(),
                bounds: crate::Rect {
                    x: 10.,
                    y: 10.,
                    width: 12.,
                    height: 130.,
                },
                enabled: true,
                value: None,
            },
            down: true,
            before: 95.,
            min: 0.,
            max: 100.,
        }
    }

    #[test]
    fn a_small_wrong_way_move_or_out_of_range_sample_never_verifies_at_an_edge() {
        for down in [true, false] {
            let op = Scroll {
                before: if down { 99.95 } else { 0.05 },
                down,
                ..sample()
            };
            let mut after = op.clone();
            for value in [
                if down { 99.94 } else { 0.06 },
                if down { 100.01 } else { -0.01 },
                f64::NAN,
            ] {
                after.before = value;
                assert_eq!(op.verified(&after), None);
            }
            after.before = op.next().unwrap();
            assert_eq!(op.verified(&after), Some(1));
            assert!(!op.can_continue_at(&after));
        }
    }

    #[test]
    fn continuation_needs_matching_direction_range_and_room_to_move_again() {
        let op = Scroll {
            before: 40.,
            down: false,
            ..sample()
        };
        let mut after = Scroll {
            before: 30.01,
            ..op.clone()
        };
        assert!(op.can_continue_at(&after));
        after.down = true;
        assert!(!op.can_continue_at(&after));
        after.down = false;
        after.max = 101.;
        assert!(!op.can_continue_at(&after));
        let op = Scroll {
            before: 0.1,
            min: 0.,
            max: 1.,
            down: false,
            ..sample()
        };
        after = Scroll {
            before: 1e-15,
            ..op.clone()
        };
        assert_eq!(op.verified(&after), Some(1));
        assert!(!op.can_continue_at(&after));
    }

    #[test]
    fn finite_vertical_only_and_readback_bound_to_the_original_object() {
        let mut op = sample();
        assert_eq!(op.next(), Some(100.));
        assert_eq!(op.verified(&op), None);
        let mut after = op.clone();
        after.before = 100.;
        assert_eq!(op.verified(&after), Some(1));
        assert_eq!(after.next(), None);
        after.element.id = "other".into();
        assert_eq!(op.verified(&after), None);
        op.down = false;
        assert_eq!(op.next(), Some(85.));
        op.max = f64::NAN;
        assert_eq!(op.next(), None);
        op.max = 100.;
        op.element.role = "Slider".into();
        assert_eq!(op.next(), None);
    }
}
