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

/// Crop a normalized `[left, top, right, bottom]` (`0..=1000`) sub-region from
/// an unmarked window JPEG and bilinearly upscale up to `4×` (capped at `640 px`
/// on the longer edge) so dense controls, small icons, and fine typography can
/// be inspected without exceeding prompt image budgets.
pub fn crop_zoom_jpeg(jpeg: &[u8], rect: [u16; 4]) -> Option<Vec<u8>> {
    let [l, t, r, b] = rect;
    if jpeg.len() > 3_000_000 || l >= r || t >= b || r > 1000 || b > 1000 {
        return None;
    }
    let mut decoder = JpegDecoder::new(ZCursor::new(jpeg));
    decoder.decode_headers().ok()?;
    let (w, h) = decoder.dimensions()?;
    if !(16..=2560).contains(&w) || !(16..=2560).contains(&h) {
        return None;
    }
    let rgb = decoder.decode().ok()?;
    if rgb.len() != w * h * 3 {
        return None;
    }
    let x0 = (usize::from(l) * w / 1000).min(w - 1);
    let y0 = (usize::from(t) * h / 1000).min(h - 1);
    let x1 = (usize::from(r) * w).div_ceil(1000).clamp(x0 + 1, w);
    let y1 = (usize::from(b) * h).div_ceil(1000).clamp(y0 + 1, h);
    let cw = x1 - x0;
    let ch = y1 - y0;
    if cw < 8 || ch < 8 {
        return None;
    }
    let longest = cw.max(ch) as f64;
    let scale = if longest >= 640.0 {
        640.0 / longest
    } else {
        (640.0 / longest).min(4.0)
    };
    let out_w = ((cw as f64 * scale).round() as usize).clamp(8, 640);
    let out_h = ((ch as f64 * scale).round() as usize).clamp(8, 640);
    let mut out = vec![0u8; out_w * out_h * 3];
    for oy in 0..out_h {
        let sy = y0 as f64 + ((oy as f64 + 0.5) * ch as f64 / out_h as f64 - 0.5).max(0.0);
        let sy0 = (sy.floor() as usize).clamp(y0, y1 - 1);
        let sy1 = (sy0 + 1).min(y1 - 1);
        let fy = sy - sy0 as f64;
        for ox in 0..out_w {
            let sx = x0 as f64 + ((ox as f64 + 0.5) * cw as f64 / out_w as f64 - 0.5).max(0.0);
            let sx0 = (sx.floor() as usize).clamp(x0, x1 - 1);
            let sx1 = (sx0 + 1).min(x1 - 1);
            let fx = sx - sx0 as f64;
            let p00 = (sy0 * w + sx0) * 3;
            let p10 = (sy0 * w + sx1) * 3;
            let p01 = (sy1 * w + sx0) * 3;
            let p11 = (sy1 * w + sx1) * 3;
            let dst = (oy * out_w + ox) * 3;
            for c in 0..3 {
                let top = f64::from(rgb[p00 + c]) * (1.0 - fx) + f64::from(rgb[p10 + c]) * fx;
                let bot = f64::from(rgb[p01 + c]) * (1.0 - fx) + f64::from(rgb[p11 + c]) * fx;
                out[dst + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    encode(&out, out_w as u16, out_h as u16)
}

// Only internally captured JPEGs enter this function. User attachments stay intact.
pub fn annotate(frame: CapturedFrame, marks: &[Badge]) -> Option<Vec<u8>> {
    let mut decoder = JpegDecoder::new(ZCursor::new(&frame.jpeg));
    decoder.decode_headers().ok()?;
    let (w, h) = decoder.dimensions()?;
    if !(40..=1280).contains(&w) || !(24..=1280).contains(&h) {
        return None;
    }
    if marks.is_empty() {
        return Some(frame.jpeg);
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

// A bounded, non-serializable luminance plane from the unmarked window.
// Each target gets a 16x16 signature. Never compare overlay pixels or JPEG bytes.
pub struct Luma {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}
impl Luma {
    pub fn decode(jpeg: &[u8]) -> Option<Self> {
        if jpeg.len() > 3_000_000 {
            return None;
        }
        let mut decoder = JpegDecoder::new(ZCursor::new(jpeg));
        decoder.decode_headers().ok()?;
        let (width, height) = decoder.dimensions()?;
        if !(16..=1280).contains(&width) || !(16..=1280).contains(&height) {
            return None;
        }
        let rgb = decoder.decode().ok()?;
        if rgb.len() != width * height * 3 {
            return None;
        }
        let pixels = rgb
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[r, g, b]| {
                ((77 * u32::from(r) + 150 * u32::from(g) + 29 * u32::from(b)) >> 8) as u8
            })
            .collect();
        Some(Self {
            width,
            height,
            pixels,
        })
    }
    pub fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }
    pub fn signature(&self, rect: [u16; 4]) -> Option<[u8; 256]> {
        let [l, t, r, b] = rect;
        if l >= r || t >= b || r > 1000 || b > 1000 {
            return None;
        }
        let x = usize::from(l) * self.width / 1000;
        let y = usize::from(t) * self.height / 1000;
        let width = (usize::from(r) * self.width).div_ceil(1000) - x;
        let height = (usize::from(b) * self.height).div_ceil(1000) - y;
        if width < 4 || height < 4 {
            return None;
        }
        let mut grid = [0; 256];
        for (i, cell) in grid.iter_mut().enumerate() {
            let (row, col) = (i / 16, i % 16);
            let x0 = x + col * width / 16;
            let x1 = (x + (col + 1) * width / 16).max(x0 + 1);
            let y0 = y + row * height / 16;
            let y1 = (y + (row + 1) * height / 16).max(y0 + 1);
            let mut sum = 0usize;
            for line in y0..y1 {
                let offset = line * self.width;
                sum += self.pixels[offset + x0..offset + x1]
                    .iter()
                    .map(|&v| v as usize)
                    .sum::<usize>();
            }
            *cell = (sum / ((x1 - x0) * (y1 - y0))) as u8;
        }
        Some(grid)
    }
}

#[cfg(test)]
#[test]
fn a_caret_outside_the_target_does_not_invalidate_it_but_a_changed_button_does() {
    let (w, h) = (640, 360);
    let mut rgb = vec![224u8; w * h * 3];
    let crop = [250, 250, 500, 500];
    let digest = |rgb: &[u8]| {
        Luma::decode(&encode(rgb, w as u16, h as u16).unwrap())
            .unwrap()
            .signature(crop)
            .unwrap()
    };
    let original = digest(&rgb);
    for y in 10..34 {
        let k = (y * w + 4) * 3;
        rgb[k..k + 6].fill(0);
    }
    assert_eq!(original, digest(&rgb));
    for y in 112..152 {
        let k = (y * w + 215) * 3;
        rgb[k..k + 180].fill(0);
    }
    assert_ne!(original, digest(&rgb));
    let plane = Luma::decode(&encode(&rgb, w as u16, h as u16).unwrap()).unwrap();
    for bad in [
        [0, 0, 0, 0],
        [999, 200, 1000, 500],
        [0, 0, 1001, 1000],
        [0, 1, 10, 0],
    ] {
        assert!(plane.signature(bad).is_none());
    }
    assert!(Luma::decode(b"corrupt").is_none());

    let src = encode(&vec![180u8; 400 * 200 * 3], 400, 200).unwrap();
    let zoomed = crop_zoom_jpeg(&src, [250, 250, 500, 500]).unwrap();
    let mut dec = JpegDecoder::new(ZCursor::new(&zoomed));
    dec.decode_headers().unwrap();
    assert_eq!(dec.dimensions(), Some((400, 200)));
    assert!(crop_zoom_jpeg(&src, [500, 500, 500, 600]).is_none());
    assert!(crop_zoom_jpeg(&src, [0, 0, 10, 10]).is_none());
}
