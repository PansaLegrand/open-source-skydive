//! Classic Win32 Notepad only. Packaged app redirection, existing process,
//! restored tabs, RichEdit, password controls and file-backed titles fail closed.
use crate::{editor::Result, WindowInfo};
use ::windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetParent, GetWindowLongW,
        GetWindowThreadProcessId, SendMessageTimeoutW, ES_MULTILINE, ES_PASSWORD, ES_READONLY,
        GUITHREADINFO, GWL_STYLE, SMTO_ABORTIFHUNG, WM_GETTEXT, WM_GETTEXTLENGTH, WS_DISABLED,
    },
};
const CHANGED: &str = "Notepad is not a fresh empty classic editor.";
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(path: *mut u16, size: u32) -> u32;
}
pub(crate) fn launch(active: &dyn Fn() -> bool) -> Result<Option<u32>> {
    let mut buf = [0u16; 512];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), 512) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(CHANGED);
    }
    let editor = std::path::PathBuf::from(String::from_utf16(&buf[..len]).map_err(|_| CHANGED)?)
        .join("notepad.exe");
    if !editor.is_absolute() || !active() {
        return Err(CHANGED);
    }
    let child = std::process::Command::new(editor)
        .spawn()
        .map_err(|_| CHANGED)?;
    Ok(Some(child.id()))
}

fn class(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    if n <= 0 {
        return None;
    }
    String::from_utf16(&buf[..n as usize]).ok()
}
fn send(hwnd: HWND, msg: u32, w: usize, l: isize) -> Option<usize> {
    let mut result = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            msg,
            WPARAM(w),
            LPARAM(l),
            SMTO_ABORTIFHUNG,
            350,
            Some(&raw mut result),
        )
    };
    (sent.0 != 0).then_some(result)
}
fn focused(w: &WindowInfo) -> Option<HWND> {
    if !w.is_focused
        || !w.app_name.eq_ignore_ascii_case("notepad")
        || !matches!(
            w.title.as_str(),
            "Untitled - Notepad" | "*Untitled - Notepad"
        )
    {
        return None;
    }
    unsafe {
        let main = GetForegroundWindow();
        if main.0 as u32 as u64 != w.id || class(main)? != "Notepad" {
            return None;
        }
        let mut gui = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(0, &raw mut gui).ok()?;
        let hwnd = gui.hwndFocus;
        let mut pid = 0;
        if hwnd.is_invalid()
            || gui.hwndActive != main
            || GetParent(hwnd).ok()? != main
            || class(hwnd)? != "Edit"
            || GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) == 0
            || pid != w.pid
        {
            return None;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        (style & ES_MULTILINE as u32 != 0
            && style & (ES_READONLY as u32 | ES_PASSWORD as u32 | WS_DISABLED.0) == 0)
            .then_some(hwnd)
    }
}
pub(crate) fn buffer(w: &WindowInfo, text: &str) -> Option<u64> {
    let hwnd = focused(w)?;
    if text.is_empty() && w.title.starts_with('*') {
        return None;
    }
    let expected: Vec<_> = text.replace('\n', "\r\n").encode_utf16().collect();
    if send(hwnd, WM_GETTEXTLENGTH, 0, 0)? != expected.len() {
        return None;
    }
    let mut actual = vec![0u16; expected.len() + 1];
    let n = send(hwnd, WM_GETTEXT, actual.len(), actual.as_mut_ptr() as isize)?;
    if n != expected.len() || actual[..n] != expected || focused(w)? != hwnd {
        return None;
    }
    Some((u64::from(w.pid) << 32) | hwnd.0 as u32 as u64)
}
pub(crate) fn fill(
    w: &WindowInfo,
    identity: u64,
    text: &str,
    active: &dyn Fn() -> bool,
) -> Result<()> {
    const EM_REPLACESEL: u32 = 0x00c2;
    let data: Vec<_> = text
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .collect();
    let hwnd = focused(w).ok_or(CHANGED)?;
    if buffer(w, "") != Some(identity) || hwnd.0 as u32 != identity as u32 || !active() {
        return Err(CHANGED);
    }
    let _ = send(hwnd, EM_REPLACESEL, 1, data.as_ptr() as isize);
    Ok(())
}
