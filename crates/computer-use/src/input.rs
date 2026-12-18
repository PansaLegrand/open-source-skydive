//! Bounded universal text-typing and normalized window-coordinate click
//! specifications. Every payload is validated locally before acquiring a
//! controller permit, and re-validated in the native actuator.
use crate::{Point, Rect};
use serde::{Deserialize, Serialize};

pub const MAX_TEXT_LEN: usize = 400;
pub const INVALID_TEXT: &str = "That text input is empty, too long, sensitive, or unsupported.";
pub const INVALID_POINT: &str = "Click coordinates must be inside the window (1..=999).";

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextInput {
    pub text: String,
    #[serde(default)]
    pub submit: bool,
}

impl TextInput {
    /// Validate plain single-line text for typing into the currently focused
    /// non-sensitive control. Rejects secrets, control characters, and bidi
    /// spoofing overrides; explicit Enter submission uses `submit: true`.
    pub fn parse(text: &str, submit: bool) -> Result<Self, &'static str> {
        if text.is_empty()
            || text.trim().is_empty()
            || text.chars().count() > MAX_TEXT_LEN
            || text.chars().any(|c| {
                c.is_control()
                    || matches!(
                        c,
                        '\u{200b}'..='\u{200f}'
                            | '\u{202a}'..='\u{202e}'
                            | '\u{2066}'..='\u{2069}'
                            | '\u{feff}'
                    )
            })
            || crate::privacy::sensitive(text)
        {
            return Err(INVALID_TEXT);
        }
        Ok(Self {
            text: text.to_owned(),
            submit,
        })
    }

    pub fn summary(&self) -> String {
        let count = self.text.chars().count();
        if self.submit {
            format!("Type {count} characters and press Return")
        } else {
            format!("Type {count} characters")
        }
    }
}

/// Click target expressed in normalized `1..=999` window coordinates
/// (`0` and `1000` are excluded so clicks never land on window resize borders).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PointClick {
    pub x: u16,
    pub y: u16,
    #[serde(default)]
    pub double_click: bool,
}

impl PointClick {
    pub fn parse(x: u16, y: u16, double_click: bool) -> Result<Self, &'static str> {
        if !(1..=999).contains(&x) || !(1..=999).contains(&y) {
            return Err(INVALID_POINT);
        }
        Ok(Self { x, y, double_click })
    }

    pub fn screen_point(&self, window: Rect) -> Option<Point> {
        if !window.is_valid() {
            return None;
        }
        let x = window.x + (f64::from(self.x) / 1000.0) * window.width;
        let y = window.y + (f64::from(self.y) / 1000.0) * window.height;
        (x.is_finite()
            && y.is_finite()
            && x > window.x
            && x < window.x + window.width
            && y > window.y
            && y < window.y + window.height)
            .then_some(Point { x, y })
    }

    pub fn preview_bounds(&self, window: Rect) -> Rect {
        let Some(pt) = self.screen_point(window) else {
            return window;
        };
        let size = 32.0_f64.min(window.width).min(window.height);
        let half = size / 2.0;
        let x = (pt.x - half).clamp(window.x, (window.x + window.width - size).max(window.x));
        let y = (pt.y - half).clamp(window.y, (window.y + window.height - size).max(window.y));
        Rect {
            x,
            y,
            width: size,
            height: size,
        }
    }

    pub fn summary(&self) -> String {
        if self.double_click {
            format!("Double-click ({}, {})", self.x, self.y)
        } else {
            format!("Click ({}, {})", self.x, self.y)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_safe_text_and_rejects_secrets_or_control_chars() {
        let ok = TextInput::parse("open source skydive", true).unwrap();
        assert_eq!(ok.text, "open source skydive");
        assert!(ok.submit);
        assert_eq!(ok.summary(), "Type 19 characters and press Return");

        let plain = TextInput::parse("hello world", false).unwrap();
        assert_eq!(plain.summary(), "Type 11 characters");

        for bad in [
            "",
            "   ",
            "line1\nline2",
            "tab\there",
            "my password is 123",
            "api_key=sk-test-1234",
            "bidi\u{202e}spoof",
            &"a".repeat(MAX_TEXT_LEN + 1),
        ] {
            assert!(TextInput::parse(bad, false).is_err(), "must reject {bad:?}");
        }
    }

    #[test]
    fn validates_normalized_point_and_projects_inside_window() {
        let w = Rect {
            x: 100.0,
            y: 50.0,
            width: 1000.0,
            height: 800.0,
        };
        let click = PointClick::parse(500, 250, false).unwrap();
        let pt = click.screen_point(w).unwrap();
        assert_eq!(pt, Point { x: 600.0, y: 250.0 });
        let preview = click.preview_bounds(w);
        assert!(preview.is_valid());
        assert!(preview.x >= w.x && preview.x + preview.width <= w.x + w.width);
        assert!(preview.y >= w.y && preview.y + preview.height <= w.y + w.height);

        for (x, y) in [(0, 500), (500, 0), (1000, 500), (500, 1000), (1200, 10)] {
            assert!(
                PointClick::parse(x, y, false).is_err(),
                "must reject ({x}, {y})"
            );
        }
    }
}
