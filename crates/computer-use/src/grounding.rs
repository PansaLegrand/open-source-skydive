//! Set-of-marks for a user-requested window snapshot. No device authority.
//! Coordinates and numbers only describe this exact frame.
use crate::{CapturedFrame, Rect, WindowObservation};
use std::collections::HashSet;
use zune_jpeg::{zune_core::bytestream::ZCursor, JpegDecoder};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Badge {
    pub number: usize,
    pub rect: [u16; 4],
    pub element: Option<usize>,
}

fn normalized(frame: Rect, rect: Rect) -> [u16; 4] {
    let x = |v: f64| ((v - frame.x) * 1000. / frame.width).clamp(0., 1000.) as u16;
    let y = |v: f64| ((v - frame.y) * 1000. / frame.height).clamp(0., 1000.) as u16;
    [
        x(rect.x),
        y(rect.y),
        x(rect.x + rect.width),
        y(rect.y + rect.height),
    ]
}

pub fn needed(obs: &WindowObservation) -> bool {
    !badges(obs).is_empty()
}

pub fn badges(obs: &WindowObservation) -> Vec<Badge> {
    let frame = obs.window.bounds;
    if !frame.is_valid() {
        return vec![];
    }
    let mut seen = HashSet::new();
    let mut repeated = HashSet::new();
    let mut candidates = vec![];
    for (index, e) in obs.elements.iter().enumerate() {
        if !e.enabled || !e.bounds.is_valid() || !frame.intersects(e.bounds) {
            continue;
        }
        let key = e.label.trim().to_lowercase();
        if !seen.insert(key.clone()) || key.is_empty() {
            repeated.insert(key.clone());
        }
        candidates.push((key, index, normalized(frame, e.bounds)));
    }
    // Browser chrome can expose many controls while the page itself is opaque.
    let content = |(_, index, rect): &(String, usize, [u16; 4])| {
        rect[1] >= 200
            && !matches!(
                obs.elements[*index].role.as_str(),
                "AXScrollBar" | "ScrollBar"
            )
    };
    let body = candidates.iter().filter(|c| content(c)).count();
    let sparse = body < 5;
    if sparse && candidates.len() >= 5 {
        candidates.retain(content);
    }
    let mut result = Vec::new();
    for (label, index, rect) in candidates {
        if !sparse && !repeated.contains(&label) {
            continue;
        }
        if rect[2] <= rect[0] || rect[3] <= rect[1] {
            continue;
        }
        result.push(Badge {
            number: result.len() + 1,
            rect,
            element: Some(index),
        });
        if result.len() == 24 {
            break;
        }
    }
    // A canvas with no semantic objects still gets reference regions.
    if result.is_empty() && sparse {
        for row in 0..3 {
            for col in 0..4 {
                result.push(Badge {
                    number: result.len() + 1,
                    element: None,
                    rect: [col * 250, row * 333, (col + 1) * 250, (row + 1) * 333],
                });
            }
        }
    }
    result
}

pub(crate) fn encode(rgb: &[u8], width: u16, height: u16) -> Option<Vec<u8>> {
    let mut jpeg = vec![];
    jpeg_encoder::Encoder::new(&mut jpeg, 88)
        .encode(rgb, width, height, jpeg_encoder::ColorType::Rgb)
        .ok()?;
    (jpeg.len() < 2_999_000).then_some(jpeg)
}

// Only internally captured JPEGs enter this function. User attachments stay intact.
pub fn annotate(frame: CapturedFrame, marks: &[Badge]) -> Option<Vec<u8>> {
    if marks.is_empty() {
        return Some(frame.jpeg);
    }
    let mut decoder = JpegDecoder::new(ZCursor::new(&frame.jpeg));
    decoder.decode_headers().ok()?;
    let (w, h) = decoder.dimensions()?;
    if !(40..=1440).contains(&w) || !(24..=1440).contains(&h) {
        return None;
    }
    let mut pixels = decoder.decode().ok()?;
    if pixels.len() != 3 * w * h {
        return None;
    }
    const NUMBERS: [[u8; 5]; 10] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 2, 2, 2],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
    ];
    for mark in marks {
        let [l, t, _, _] = mark.rect;
        let digits = mark.number.to_string();
        let width = digits.len() * 12 + 4;
        if width > w || l > 1000 || t > 1000 {
            return None;
        }
        let left = (l as usize * w / 1000)
            .saturating_sub(width / 2)
            .min(w - width);
        let top = (t as usize * h / 1000).saturating_sub(18).min(h - 21);
        for y in 0..21 {
            for x in 0..width {
                let dx = x.saturating_sub(3);
                let ink = x >= 3
                    && (3..18).contains(&y)
                    && dx % 12 < 9
                    && digits.as_bytes().get(dx / 12).is_some_and(|b| {
                        NUMBERS[(b - b'0') as usize][(y - 3) / 3] & (4 >> ((dx % 12) / 3)) != 0
                    });
                let i = ((top + y) * w + left + x) * 3;
                let border = x == 0 || y == 0 || x + 1 == width || y == 20;
                pixels[i..i + 3].copy_from_slice(if ink || border {
                    &[255, 255, 255]
                } else {
                    &[30, 24, 164]
                });
            }
        }
    }
    encode(&pixels, w as u16, h as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiElement, WindowInfo};
    #[test]
    fn sparse_repeated_and_empty_windows_get_scoped_marks() {
        let bounds = Rect {
            x: -400.,
            y: 0.,
            width: 400.,
            height: 200.,
        };
        let mut obs = WindowObservation {
            window: WindowInfo {
                id: 1,
                pid: 2,
                title: "test".into(),
                app_name: "test".into(),
                bounds,
                is_focused: true,
            },
            revision: 2,
            captured_at_ms: 1,
            elements: vec![],
            semantic_available: true,
            cursor: None,
        };
        let marks = badges(&obs);
        assert_eq!(marks.len(), 12);
        let rgb = vec![255; 400 * 200 * 3];
        let jpeg = annotate(
            CapturedFrame {
                jpeg: encode(&rgb, 400, 200).unwrap(),
                digest: None,
            },
            &marks,
        )
        .unwrap();
        let decoded = JpegDecoder::new(ZCursor::new(jpeg)).decode().unwrap();
        assert!(decoded[400 * 3 * 2 + 9] < 100);
        assert!(decoded[400 * 3 * 40 + 9] > 230);
        for i in 0..5 {
            obs.elements.push(UiElement {
                id: i.to_string(),
                label: format!("Item {i}"),
                role: "TabItem".into(),
                enabled: true,
                value: None,
                bounds: Rect {
                    x: -400. + i as f64 * 70.,
                    y: 50.,
                    width: 50.,
                    height: 20.,
                },
            });
        }
        assert!(badges(&obs).is_empty());
        obs.elements[4].label = obs.elements[0].label.clone();
        let pair = badges(&obs);
        assert_eq!(pair.len(), 2);
        assert_eq!(pair[0].rect, [0, 250, 125, 350]);
        assert_eq!(pair[1].element, Some(4));
    }
}
