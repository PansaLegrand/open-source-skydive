//! Classic Win32 Notepad and verified packaged Notepad have independent proofs.
mod field;
mod modern;
use crate::{editor::Result, WindowInfo};
use ::windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetParent, GetWindowLongW,
        GetWindowThreadProcessId, SendMessageTimeoutW, ES_MULTILINE, ES_PASSWORD, ES_READONLY,
        GUITHREADINFO, GWL_STYLE, SMTO_ABORTIFHUNG, WM_GETTEXT, WM_GETTEXTLENGTH, WS_DISABLED,
    },
};
const CHANGED: &str = "Notepad did not expose a verified unsaved editor.";
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(path: *mut u16, size: u32) -> u32;
}
fn notepad() -> Result<std::path::PathBuf> {
    let mut buf = [0u16; 512];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), 512) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(CHANGED);
    }
    let editor = std::path::PathBuf::from(String::from_utf16(&buf[..len]).map_err(|_| CHANGED)?)
        .join("notepad.exe");
    Ok(editor)
}
fn is_classic(w: &WindowInfo) -> bool {
    notepad().is_ok_and(|editor| {
        editor
            .to_str()
            .is_some_and(|name| name.eq_ignore_ascii_case(&super::process_path(w.pid)))
    })
}
pub(crate) fn launch(active: &dyn Fn() -> bool) -> Result<Option<u32>> {
    let editor = notepad()?;
    if !editor.is_absolute() || !active() {
        return Err(CHANGED);
    }
    if crate::list_windows()
        .iter()
        .any(|w| modern::packaged(w.pid))
        || !active()
    {
        return Err(CHANGED);
    }
    let started = modern::timestamp();
    let mut child = std::process::Command::new(editor)
        .spawn()
        .map_err(|_| CHANGED)?;
    // A cold System32 launch can be redirected to the packaged app.
    // Require a new, unambiguous foreground window and single empty tab.
    for _ in 0..60 {
        if !active() {
            return Ok(None);
        }
        let all = crate::list_windows();
        if all.iter().any(|w| w.pid == child.id() && is_classic(w)) {
            return Ok(Some(child.id()));
        }
        let mut packaged = all
            .iter()
            .filter(|w| w.app_name.eq_ignore_ascii_case("notepad") && modern::packaged(w.pid));
        if let Some(w) = packaged.next() {
            if packaged.next().is_some() || !modern::started_since(w.pid, started) {
                return Ok(None);
            }
            if w.pid != child.id() {
                match child.try_wait() {
                    Ok(Some(status)) if status.success() => {}
                    Ok(None) => {
                        std::thread::sleep(std::time::Duration::from_millis(60));
                        continue;
                    }
                    _ => return Ok(None),
                }
            }
            if w.is_focused && buffer(w, "").is_some() {
                return Ok(Some(w.pid));
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    Ok(None)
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
    if !is_classic(w)
        || !w.is_focused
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
    if modern::packaged(w.pid) {
        let state = modern::read(w, true, true)?;
        return (state
            .text
            .iter()
            .copied()
            .eq(text.replace('\n', "\r\n").encode_utf16())
            && (!text.is_empty() || !w.title.starts_with('*')))
        .then_some(state.document);
    }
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
    if modern::packaged(w.pid) {
        let state = modern::read(w, true, true)
            .filter(|t| t.text.is_empty() && t.document == identity)
            .ok_or(CHANGED)?;
        let edit = crate::buffer::Edit::bind(w, state, crate::buffer::Mode::Insert, text)?;
        modern::change(w, &edit, active)?;
        return Ok(());
    }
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

fn selected(w: &WindowInfo, focus: bool) -> Option<HWND> {
    if !is_classic(w) {
        return None;
    }
    if focus {
        return focused(w);
    }
    let main = HWND(w.id as u32 as i32 as isize as *mut _);
    if class(main)? != "Notepad"
        || !w.app_name.eq_ignore_ascii_case("notepad")
        || !matches!(
            w.title.as_str(),
            "Untitled - Notepad" | "*Untitled - Notepad"
        )
    {
        return None;
    }
    let mut pid = 0;
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let thread = GetWindowThreadProcessId(main, Some(&raw mut pid));
        if thread == 0 || pid != w.pid {
            return None;
        }
        GetGUIThreadInfo(thread, &raw mut gui).ok()?;
        let child = gui.hwndFocus;
        if gui.hwndActive != main
            || GetParent(child).ok()? != main
            || class(child)? != "Edit"
            || GetWindowThreadProcessId(child, Some(&raw mut pid)) != thread
            || pid != w.pid
        {
            return None;
        }
        let style = GetWindowLongW(child, GWL_STYLE) as u32;
        (style & ES_MULTILINE as u32 != 0
            && style & (ES_READONLY as u32 | ES_PASSWORD as u32 | WS_DISABLED.0) == 0)
            .then_some(child)
    }
}
pub(crate) fn read_buffer(w: &WindowInfo, focus: bool) -> Option<crate::buffer::Snapshot> {
    if super::word::is_word(w.pid) {
        return super::word::buffer(w, focus);
    }
    if modern::packaged(w.pid) {
        return modern::read(w, focus, false);
    }
    if !is_classic(w) {
        return field::read(w, focus);
    }
    let child = selected(w, focus)?;
    let n = send(child, WM_GETTEXTLENGTH, 0, 0)?;
    if n > 16384 {
        return None;
    }
    let mut text = vec![0u16; n + 1];
    if send(child, WM_GETTEXT, n + 1, text.as_mut_ptr() as isize)? != n {
        return None;
    }
    text.pop();
    let packed = send(child, 0xb0, 0, 0)?; // EM_GETSEL
    let selection = (packed & 65535, (packed >> 16) & 65535);
    if selected(w, focus)? != child {
        return None;
    }
    Some(crate::buffer::Snapshot {
        document: (u64::from(w.pid) << 32) | child.0 as u32 as u64,
        text,
        selection,
        bounds: w.bounds,
    })
}
pub(crate) fn edit(
    w: &WindowInfo,
    op: &crate::buffer::Edit,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    if super::word::is_word(w.pid) {
        return super::word::edit(w, op, active);
    }
    if modern::packaged(w.pid) {
        return modern::change(w, op, active);
    }
    if !is_classic(w) {
        return field::change(w, op, active);
    }
    let hwnd = focused(w).ok_or(CHANGED)?;
    op.check(w)?;
    if hwnd.0 as u32 != op.before.document as u32 || !active() {
        return Err(CHANGED);
    }
    if op.before.selection != op.range {
        let _ = send(hwnd, 0xb1, op.range.0, op.range.1 as isize); // EM_SETSEL
    }
    let Some(current) = read_buffer(w, true) else {
        return Ok(None);
    };
    if !op.before.matches(&current) || current.selection != op.range || !active() {
        return Ok(None);
    }
    let mut text = op.replacement.clone();
    text.push(0);
    let _ = send(hwnd, 0xc2, 1, text.as_ptr() as isize); // EM_REPLACESEL
    let Some(after) = crate::find_window(w.id).filter(|a| a.is_focused && a.pid == w.pid) else {
        return Ok(None);
    };
    Ok(read_buffer(&after, true)
        .as_ref()
        .and_then(|s| op.verified(s)))
}
