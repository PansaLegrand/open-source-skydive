use super::*;
use ::windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        GetForegroundWindow, GetGUIThreadInfo, GetLastActivePopup, GetWindowThreadProcessId,
        SetForegroundWindow, GUITHREADINFO, GUI_INMENUMODE, GUI_INMOVESIZE, GUI_POPUPMENUMODE,
        GUI_SYSTEMMENUMODE,
    },
};

// Never attach input queues, emulate Alt, or retry an OS denial.
pub(super) fn request(op: &Focus, active: &(dyn Fn() -> bool + Sync)) -> bool {
    let target = op.window();
    let hwnd = HWND(target.id as u32 as i32 as isize as *mut _);
    let mut source_pid = 0;
    let mut owner = 0;
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: validate the one target and foreground owner. All Win32
    // out-parameters are owned here and remain live across each call.
    unsafe {
        let source = GetForegroundWindow();
        if source.is_invalid()
            || GetWindowThreadProcessId(source, Some(&raw mut source_pid)) == 0
            || source_pid != std::process::id()
            || !op.ready(&Desktop.windows())
            || !crate::windows::focus_candidate(target, hwnd)
            || GetLastActivePopup(hwnd) != hwnd
            || GetGUIThreadInfo(0, &raw mut gui).is_err()
            || gui.hwndActive != source
            || gui.flags.0
                & (GUI_INMENUMODE | GUI_INMOVESIZE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE).0
                != 0
            || !gui.hwndCapture.is_invalid()
            || GetWindowThreadProcessId(hwnd, Some(&raw mut owner)) == 0
            || owner != target.pid
            || GetForegroundWindow() != source
            || !active()
        {
            return false;
        }
        let _ = SetForegroundWindow(hwnd);
        true
    }
}
