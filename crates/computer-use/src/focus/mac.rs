use super::*;
use std::ffi::c_void;

unsafe extern "C" {
    fn skydive_focus_existing(
        pid: i32,
        context: *const c_void,
        current: extern "C" fn(*const c_void) -> bool,
    ) -> bool;
}

pub(super) fn request(op: &Focus, active: &(dyn Fn() -> bool + Sync)) -> bool {
    if crate::macos::focus::single_window(op.window()).is_none() || !active() {
        return false;
    }
    // Recheck the on-screen inventory after waiting for the main queue.
    // This final check never asks Accessibility for a synchronous response.
    let ready = || op.ready(&crate::macos::on_screen_windows(std::process::id())) && active();
    let check: &(dyn Fn() -> bool + Sync) = &ready;
    extern "C" fn current(data: *const c_void) -> bool {
        // SAFETY: Swift calls synchronously and never retains this reference.
        let f = unsafe { *data.cast::<&(dyn Fn() -> bool + Sync)>() };
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(false)
    }
    unsafe { skydive_focus_existing(op.window().pid as i32, (&raw const check).cast(), current) }
}
