use crate::{group::LOST, WindowInfo, WindowObservation};
use ::windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{GetForegroundWindow, GetWindow, GetWindowThreadProcessId, GW_OWNER},
};

use ::windows::{
    core::w,
    Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{
            FindWindowExW, GetGUIThreadInfo, GetWindowRect, IsWindowVisible, GUITHREADINFO,
            GUI_INMENUMODE, GUI_POPUPMENUMODE,
        },
    },
};

// Popup menus generally have no title and don't take Win32 foreground.
// Bind the single visible menu to the foreground GUI thread's menu owner.
// Keep this special handling completely out of ordinary window enumeration.
fn menu(owner: &WindowInfo, focus: HWND) -> Result<Option<WindowInfo>, &'static str> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let mut pid = 0;
    unsafe {
        let thread = GetWindowThreadProcessId(focus, Some(&raw mut pid));
        if thread == 0 || pid != owner.pid {
            return Err(LOST);
        }
        GetGUIThreadInfo(thread, &raw mut info).map_err(|_| LOST)?;
        if info.flags.0 & (GUI_INMENUMODE | GUI_POPUPMENUMODE).0 == 0 {
            return Ok(None);
        }
        if info.hwndMenuOwner != focus {
            return Err(LOST);
        }
        let mut prior = None;
        let mut found = None;
        for _ in 0..64 {
            let Ok(hwnd) = FindWindowExW(None, prior, w!("#32768"), None) else {
                return found.map(Some).ok_or(LOST);
            };
            prior = Some(hwnd);
            if GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) != thread
                || pid != owner.pid
                || !IsWindowVisible(hwnd).as_bool()
            {
                continue;
            }
            if found.is_some() {
                return Err(LOST);
            }
            let mut rect = RECT::default();
            GetWindowRect(hwnd, &raw mut rect).map_err(|_| LOST)?;
            found = Some(WindowInfo {
                id: hwnd.0 as u32 as u64,
                title: "Active popup menu".into(),
                bounds: crate::Rect {
                    x: rect.left.into(),
                    y: rect.top.into(),
                    width: f64::from(rect.right) - f64::from(rect.left),
                    height: f64::from(rect.bottom) - f64::from(rect.top),
                },
                is_focused: true,
                ..owner.clone()
            });
        }
    }
    Err(LOST)
}
pub(super) fn current_menu(window: &WindowInfo) -> bool {
    let focus = unsafe { GetForegroundWindow() };
    let Some(parent) = crate::find_window(focus.0 as u32 as u64) else {
        return false;
    };
    menu(&parent, focus).ok().flatten().as_ref() == Some(window)
}

fn front(owner: &WindowInfo) -> Result<Option<WindowInfo>, &'static str> {
    let focus = unsafe { GetForegroundWindow() };
    if focus.is_invalid() {
        return Ok(None);
    }
    let mut current = focus;
    for _ in 0..12 {
        let mut pid = 0;
        if unsafe { GetWindowThreadProcessId(current, Some(&raw mut pid)) } == 0 {
            return Err(LOST);
        }
        if pid != owner.pid {
            return if current == focus {
                Ok(None)
            } else {
                Err(LOST)
            };
        }
        if current.0 as u32 as u64 == owner.id {
            let item = crate::find_window(focus.0 as u32 as u64).ok_or(LOST)?;
            if item.pid != owner.pid || !item.is_focused {
                return Err(LOST);
            }
            return Ok(Some(menu(&item, focus)?.unwrap_or(item)));
        }
        current = unsafe { GetWindow(current, GW_OWNER) }.unwrap_or(HWND::default());
        if current.is_invalid() {
            break;
        }
    }
    Err(LOST)
}
pub(crate) fn guide_surface(
    owner: &WindowInfo,
    revision: u64,
) -> Result<Option<WindowObservation>, &'static str> {
    let Some(window) = front(owner)? else {
        return Ok(None);
    };
    let (elements, available) = super::uia::observation(&window);
    if !available || front(owner)?.as_ref() != Some(&window) {
        return Err(LOST);
    }
    Ok(Some(WindowObservation {
        window,
        revision,
        elements,
        captured_at_ms: crate::now_ms(),
        cursor: None,
        semantic_available: true,
    }))
}
