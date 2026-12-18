//! Bounded universal text-typing and normalized window-coordinate click
//! specifications. Every payload is validated locally before acquiring a
//! controller permit, and re-validated in the native actuator.
use crate::{
    Desktop, Point, Rect, Scope, SemanticSurface, UiElement, WindowInfo, WindowObservation,
};
use serde::{Deserialize, Serialize};

pub const MAX_TEXT_LEN: usize = 2000;
pub const INVALID_TEXT: &str = "That text input is empty, too long, sensitive, or unsupported.";
pub const INVALID_POINT: &str = "Click coordinates must be inside the window (1..=999).";
pub const FIELD_CHANGED: &str = "Editable field unavailable, ambiguous, or changed.";

pub fn focusable_field(el: &UiElement) -> bool {
    el.enabled
        && !el.id.is_empty()
        && el.bounds.is_valid()
        && matches!(
            el.role.as_str(),
            "AXTextField" | "AXTextArea" | "AXComboBox" | "AXSearchField" | "Edit" | "ComboBox"
        )
        && !crate::privacy::sensitive(&el.label)
        && !el.label.split(|c: char| !c.is_alphanumeric()).any(|word| {
            matches!(
                word.to_ascii_lowercase().as_str(),
                "pin"
                    | "cvv"
                    | "cvc"
                    | "otp"
                    | "totp"
                    | "passkey"
                    | "password"
                    | "pwd"
                    | "ccnumber"
                    | "iban"
                    | "2fa"
            )
        })
}

pub fn read_field(w: &WindowInfo, id: &str) -> Result<UiElement, &'static str> {
    let snapshot = Desktop.snapshot(Scope::from(w), 0)?;
    focus_review(&snapshot, w, id)
}

pub(crate) fn focus_review(
    snapshot: &WindowObservation,
    w: &WindowInfo,
    id: &str,
) -> Result<UiElement, &'static str> {
    snapshot.check_disclosure()?;
    if !snapshot.window.is_focused
        || !snapshot.window.same_surface(w)
        || !snapshot.semantic_available
    {
        return Err(FIELD_CHANGED);
    }
    let mut candidates = snapshot.elements.iter().filter(|e| e.id == id);
    let el = candidates
        .next()
        .filter(|el| focusable_field(el))
        .ok_or(FIELD_CHANGED)?;
    if candidates.next().is_some() {
        return Err(FIELD_CHANGED);
    }
    Ok(el.clone())
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextInput {
    pub text: String,
    #[serde(default)]
    pub submit: bool,
}

impl TextInput {
    /// Validate plain text (including `\n` line breaks, posted via Shift+Return
    /// so multi-line bodies never prematurely submit forms) for typing into the
    /// currently focused non-sensitive control. Rejects secrets, non-newline
    /// control characters, and bidi spoofing overrides; explicit Enter
    /// submission uses `submit: true`.
    pub fn parse(text: &str, submit: bool) -> Result<Self, &'static str> {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        if normalized.is_empty()
            || normalized.trim().is_empty()
            || normalized.chars().count() > MAX_TEXT_LEN
            || normalized.chars().any(|c| {
                (c.is_control() && c != '\n')
                    || matches!(
                        c,
                        '\u{200b}'..='\u{200f}'
                            | '\u{202a}'..='\u{202e}'
                            | '\u{2066}'..='\u{2069}'
                            | '\u{feff}'
                    )
            })
            || crate::privacy::sensitive(&normalized)
        {
            return Err(INVALID_TEXT);
        }
        Ok(Self {
            text: normalized,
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

    pub fn check_observation(&self, obs: &WindowObservation) -> Result<(), &'static str> {
        obs.check_disclosure()?;
        let pt = self.screen_point(obs.window.bounds).ok_or(INVALID_POINT)?;
        let blocked = obs.elements.iter().any(|el| {
            let b = el.bounds;
            b.is_valid()
                && pt.x >= b.x - 2.0
                && pt.x <= b.x + b.width + 2.0
                && pt.y >= b.y - 2.0
                && pt.y <= b.y + b.height + 2.0
                && (matches!(el.role.as_str(), "ProtectedSurface" | "AXSecureTextField")
                    || crate::privacy::sensitive(&el.label)
                    || (!el.label.trim().is_empty()
                        && !crate::semantic::safe_control_label(&el.label)))
        });
        if blocked {
            return Err("Click target overlaps a consequential or protected control.");
        }
        Ok(())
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
        let multi = TextInput::parse("Hi Team,\r\n\r\nQ4 Summary", false).unwrap();
        assert_eq!(multi.text, "Hi Team,\n\nQ4 Summary");

        for bad in [
            "",
            "   ",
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

        // Consequential controls (such as "Send" or "Delete") cannot be bypassed via ClickPoint.
        let obs = WindowObservation {
            window: WindowInfo {
                id: 1,
                pid: 2,
                app_name: "Google Chrome".into(),
                title: "Gmail".into(),
                bounds: w,
                is_focused: true,
            },
            revision: 1,
            captured_at_ms: 1,
            elements: vec![UiElement {
                id: "ax:send".into(),
                role: "AXButton".into(),
                label: "Send".into(),
                value: None,
                bounds: Rect {
                    x: 580.0,
                    y: 230.0,
                    width: 80.0,
                    height: 36.0,
                },
                enabled: true,
            }],
            cursor: None,
            semantic_available: true,
        };
        assert!(click.check_observation(&obs).is_err());
        let safe_click = PointClick::parse(200, 250, false).unwrap();
        assert!(safe_click.check_observation(&obs).is_ok());
    }
}
