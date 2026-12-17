//! Print only the selected HWND into a private memory bitmap. Never copy
//! screen pixels or switch capture methods on a failed or protected window.
use super::{resize::PhysicalPixels, WindowInfo};
use crate::{find_window, CapturedFrame};
use ::windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
    },
    Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS},
    UI::WindowsAndMessaging::{GetWindowRect, IsHungAppWindow},
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::sync_channel,
    },
    time::Duration,
};

const FAILED: &str = "This window could not be captured. Check the window and its permissions.";
static BUSY: AtomicBool = AtomicBool::new(false);
struct Busy;
impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}
pub(crate) fn frame(id: u64) -> Result<CapturedFrame, &'static str> {
    let w = find_window(id).ok_or(FAILED)?;
    if BUSY.swap(true, Ordering::AcqRel) {
        return Err("A window capture is still pending.");
    }
    // PrintWindow may block inside the target. At most one worker exists.
    let guard = Busy;
    let (tx, rx) = sync_channel(1);
    std::thread::Builder::new()
        .name("skydive-print-window".into())
        .spawn(move || {
            let _guard = guard;
            let _ = tx.send(print(w));
        })
        .map_err(|_| FAILED)?;
    rx.recv_timeout(Duration::from_secs(3))
        .ok()
        .flatten()
        .ok_or(FAILED)
}

struct Bitmap {
    dc: HDC,
    bmp: HBITMAP,
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        // The memory DC has no external owner. Release its selection first.
        unsafe {
            let _ = DeleteDC(self.dc);
            if !self.bmp.is_invalid() {
                let _ = DeleteObject(self.bmp.into());
            }
        }
    }
}

fn print(w: WindowInfo) -> Option<CapturedFrame> {
    let _pixels = PhysicalPixels::enter()?;
    let hwnd = HWND(w.id as u32 as i32 as isize as *mut _);
    let same = || find_window(w.id).is_some_and(|now| now == w);
    // SAFETY: size and offsets are checked before making the slice. A top-down
    // 32-bit DIB has no row padding. No handles or pointers escape this call.
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let (width, height) = (r.right.checked_sub(r.left)?, r.bottom.checked_sub(r.top)?);
        if !(2..=8192).contains(&width)
            || !(2..=8192).contains(&height)
            || width * height > 16_777_216
            || IsHungAppWindow(hwnd).as_bool()
        {
            return None;
        }
        let (x, y) = (
            w.bounds.x as i64 - i64::from(r.left),
            w.bounds.y as i64 - i64::from(r.top),
        );
        let (vw, vh) = (w.bounds.width as i64, w.bounds.height as i64);
        if x < 0 || y < 0 || x + vw > i64::from(width) || y + vh > i64::from(height) {
            return None;
        }
        let header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let mut bitmap = Bitmap {
            dc,
            bmp: Default::default(),
        };
        let mut raw = std::ptr::null_mut();
        bitmap.bmp = CreateDIBSection(Some(dc), &header, DIB_RGB_COLORS, &mut raw, None, 0).ok()?;
        if raw.is_null() || SelectObject(dc, bitmap.bmp.into()).is_invalid() {
            return None;
        }
        let len = (width * height * 4) as usize;
        raw.write_bytes(0, len);
        if !same()
            || !PrintWindow(hwnd, dc, PRINT_WINDOW_FLAGS(2)).as_bool()
            || !GdiFlush().as_bool()
            || !same()
        {
            return None;
        }
        let mut end = RECT::default();
        GetWindowRect(hwnd, &mut end).ok()?;
        if r != end {
            return None;
        }
        let src = std::slice::from_raw_parts(raw.cast::<u8>(), len);
        let scale = 1280.0_f64.min(vw.max(vh) as f64) / vw.max(vh) as f64;
        let (ow, oh) = (
            (vw as f64 * scale).round() as u16,
            (vh as f64 * scale).round() as u16,
        );
        if ow < 2 || oh < 2 {
            return None;
        }
        let mut rgb = Vec::with_capacity(ow as usize * oh as usize * 3);
        for row in 0..i64::from(oh) {
            for col in 0..i64::from(ow) {
                let i = 4
                    * ((y + row * vh / i64::from(oh)) * i64::from(width)
                        + x
                        + col * vw / i64::from(ow)) as usize;
                rgb.extend_from_slice(&[src[i + 2], src[i + 1], src[i]]);
            }
        }
        if rgb.as_chunks::<3>().0.iter().all(|p| p == &rgb[..3]) {
            return None;
        }
        let jpeg = crate::grounding::encode(&rgb, ow, oh)?;
        Some(CapturedFrame { jpeg, digest: None })
    }
}
