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
        (self.element == after.element
            && self.min == after.min
            && self.max == after.max
            && after.before != self.before
            && (target - after.before).abs() < (self.max - self.min) * 0.001)
            .then_some(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finite_vertical_only_and_readback_bound_to_the_original_object() {
        let mut op = Scroll {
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
        };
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
