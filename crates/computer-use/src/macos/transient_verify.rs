//! Live macOS signed-app verification of transient top-layer AX priority
//! (`AXMenu`, `AXPopover`), password-field popover masking, enclosing-dialog
//! `AXStaticText` risk inheritance (`Confirm`/`OK` blocked, `Cancel` allowed),
//! and non-activating Background Mode actuation (`AX` + `CGEventPostToPid`).
use super::{
    actions, ax_attr_result, ax_string, cf_to_string, prepare_ax, CFArrayGetCount,
    CFArrayGetTypeID, CFArrayGetValueAtIndex, CFGetTypeID, CfOwned,
};
use crate::{input::TextInput, keys::KeyPress, list_windows, query_elements, WindowObservation};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

fn read_static_texts(pid: u32) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(raw_pid) = i32::try_from(pid) else {
        return out;
    };
    let Some(app) = (unsafe { CfOwned::from_create(super::AXUIElementCreateApplication(raw_pid)) })
    else {
        return out;
    };
    if !prepare_ax(app.as_ptr()) {
        return out;
    }
    let Ok(wins) = (unsafe { ax_attr_result(app.as_ptr(), "AXWindows") }) else {
        return out;
    };
    if unsafe { CFGetTypeID(wins.as_ptr()) != CFArrayGetTypeID() } {
        return out;
    }
    let mut queue = VecDeque::new();
    let wcount = unsafe { CFArrayGetCount(wins.as_ptr()) }.min(8);
    for i in 0..wcount {
        let ptr = unsafe { CFArrayGetValueAtIndex(wins.as_ptr(), i) };
        if let Some(w) = unsafe { CfOwned::from_retain(ptr) } {
            queue.push_back((w, 0usize));
        }
    }
    let mut visited = 0usize;
    while let Some((node, depth)) = queue.pop_front() {
        if visited >= 160 {
            break;
        }
        visited += 1;
        if !prepare_ax(node.as_ptr()) {
            continue;
        }
        let role = unsafe { ax_string(node.as_ptr(), "AXRole") }.unwrap_or_default();
        if role == "AXSecureTextField" {
            continue;
        }
        if role == "AXStaticText" {
            if let Some(text) = unsafe {
                ax_string(node.as_ptr(), "AXValue")
                    .or_else(|| ax_string(node.as_ptr(), "AXTitle"))
                    .or_else(|| {
                        ax_attr_result(node.as_ptr(), "AXDescription")
                            .ok()
                            .and_then(|v| cf_to_string(v.as_ptr()))
                    })
            } {
                let clean = text.trim().to_owned();
                if !clean.is_empty() {
                    out.push(clean);
                }
            }
        }
        if depth >= 12 {
            continue;
        }
        let Ok(children) = (unsafe { ax_attr_result(node.as_ptr(), "AXChildren") }) else {
            continue;
        };
        if unsafe { CFGetTypeID(children.as_ptr()) != CFArrayGetTypeID() } {
            continue;
        }
        let ccount = unsafe { CFArrayGetCount(children.as_ptr()) }.min(32);
        for i in 0..ccount {
            let ptr = unsafe { CFArrayGetValueAtIndex(children.as_ptr(), i) };
            if let Some(c) = unsafe { CfOwned::from_retain(ptr) } {
                queue.push_back((c, depth + 1));
            }
        }
    }
    out
}

fn wait_for_pid_window(target_pid: u32) -> Result<crate::WindowInfo, &'static str> {
    let start = Instant::now();
    let mut last: Option<crate::WindowInfo> = None;
    while start.elapsed() < Duration::from_secs(6) {
        if let Some(mut w) = list_windows()
            .into_iter()
            .find(|w| w.pid == target_pid && w.bounds.width >= 200.0 && w.bounds.height >= 160.0)
        {
            // Operate in explicit non-activating Background Mode (`is_focused = false`).
            w.is_focused = false;
            // Wait for launch/resize animation to settle: two equal reads.
            if last
                .as_ref()
                .is_some_and(|p| p.id == w.id && p.bounds == w.bounds)
            {
                return Ok(w);
            }
            last = Some(w);
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    last.ok_or("target_window_not_found")
}

fn summarize_elements(els: &[crate::UiElement]) -> String {
    els.iter()
        .take(16)
        .map(|e| format!("{}:{}:{}(en={})", e.id, e.role, e.label, e.enabled))
        .collect::<Vec<_>>()
        .join(" | ")
}

pub fn verify_transient_ax_for_pid(target_pid: u32, scenario: &str) -> Result<Value, String> {
    let mut win = wait_for_pid_window(target_pid).map_err(str::to_owned)?;
    let active = || true;
    // Re-acquire the window if an observation comes back empty (moved/resized).
    let refresh = |win: &mut crate::WindowInfo, els: &[crate::UiElement]| {
        if els.is_empty() {
            if let Ok(w) = wait_for_pid_window(target_pid) {
                *win = w;
            }
        }
    };

    match scenario {
        "menu" => {
            let start = Instant::now();
            let mut opened_via_button = false;
            let mut missing_polls = 0usize;
            let mut last_els = Vec::new();
            while start.elapsed() < Duration::from_secs(6) {
                let (els, sem) = query_elements(&win);
                let top_idx = els.iter().position(|e| {
                    e.label == "Archive" && crate::top_layer_of_id(&e.id) == Some("menu")
                });
                let win_idx = els
                    .iter()
                    .position(|e| e.label == "Archive" && crate::top_layer_of_id(&e.id).is_none());
                if sem {
                    if let (Some(ti), Some(wi)) = (top_idx, win_idx) {
                        if ti < wi {
                            return Ok(json!({
                                "ok": true,
                                "scenario": "menu",
                                "menuArchiveIndex": ti,
                                "windowArchiveIndex": wi,
                                "backgroundUnfocused": !list_windows().into_iter().any(|w| w.pid == target_pid && w.is_focused)
                            }));
                        }
                        return Err(format!(
                            "menu_archive_not_ranked_ahead_of_window_archive: {}",
                            summarize_elements(&els)
                        ));
                    }
                    if !els.is_empty() && top_idx.is_none() {
                        missing_polls += 1;
                    }
                    if !opened_via_button && top_idx.is_none() && missing_polls >= 4 {
                        if let Some(actions_btn) = els
                            .iter()
                            .find(|e| e.role == "AXButton" && e.label == "Actions" && e.enabled)
                        {
                            opened_via_button = true;
                            let _ = actions::press_element(&win, actions_btn, &active);
                        }
                    }
                }
                refresh(&mut win, &els);
                last_els = els;
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(format!(
                "menu_elements_not_observed (opened_via_button={opened_via_button}, window={:?} {:?} focused={}): {}",
                win.title,
                win.bounds,
                win.is_focused,
                summarize_elements(&last_els)
            ))
        }
        "popover" => {
            let start = Instant::now();
            let mut opened_via_button = false;
            let mut missing_polls = 0usize;
            let mut last_els = Vec::new();
            while start.elapsed() < Duration::from_secs(6) {
                let (els, sem) = query_elements(&win);
                let pop_idx = els.iter().position(|e| {
                    e.label == "Archive" && crate::top_layer_of_id(&e.id) == Some("popover")
                });
                let win_idx = els
                    .iter()
                    .position(|e| e.label == "Archive" && crate::top_layer_of_id(&e.id).is_none());
                let has_protected_marker = els.iter().any(|e| e.role == "ProtectedSurface");
                let leaked_secure = els.iter().any(|e| {
                    e.role == "AXSecureTextField" || e.label.eq_ignore_ascii_case("Passcode")
                });
                if sem {
                    if let (Some(pi), Some(wi)) = (pop_idx, win_idx) {
                        if pi >= wi {
                            return Err(format!(
                                "popover_archive_not_ranked_ahead_of_window_archive: {}",
                                summarize_elements(&els)
                            ));
                        }
                        if leaked_secure || !has_protected_marker {
                            return Err(format!(
                                "popover_secure_field_not_masked: {}",
                                summarize_elements(&els)
                            ));
                        }
                        let obs = WindowObservation {
                            window: win.clone(),
                            revision: 1,
                            captured_at_ms: 1,
                            elements: els,
                            cursor: None,
                            semantic_available: true,
                        };
                        if obs.check_disclosure().is_ok() {
                            return Err("check_disclosure_failed_to_veto_secure_popover".into());
                        }
                        return Ok(json!({
                            "ok": true,
                            "scenario": "popover",
                            "popoverArchiveIndex": pi,
                            "windowArchiveIndex": wi,
                            "secureFieldVetoed": true
                        }));
                    }
                    if !els.is_empty() && pop_idx.is_none() {
                        missing_polls += 1;
                    }
                    if !opened_via_button && pop_idx.is_none() && missing_polls >= 4 {
                        if let Some(more_btn) = els
                            .iter()
                            .find(|e| e.role == "AXButton" && e.label == "More" && e.enabled)
                        {
                            opened_via_button = true;
                            let _ = actions::press_element(&win, more_btn, &active);
                        }
                    }
                }
                refresh(&mut win, &els);
                last_els = els;
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(format!(
                "popover_elements_not_observed (opened_via_button={opened_via_button}): {}",
                summarize_elements(&last_els)
            ))
        }
        "dialog" => {
            let start = Instant::now();
            let mut cancel_el = None;
            let mut last_els = Vec::new();
            while start.elapsed() < Duration::from_secs(4) {
                let (els, sem) = query_elements(&win);
                let ok_btn = els.iter().find(|e| {
                    matches!(e.label.as_str(), "OK" | "Yes" | "Proceed")
                        && matches!(crate::top_layer_of_id(&e.id), Some("dialog" | "sheet"))
                });
                let cancel_btn = els.iter().find(|e| {
                    e.label == "Cancel"
                        && matches!(crate::top_layer_of_id(&e.id), Some("dialog" | "sheet"))
                });
                if sem {
                    if let (Some(ok_b), Some(can_b)) = (ok_btn, cancel_btn) {
                        if ok_b.enabled {
                            return Err(
                                "dialog_ok_button_must_inherit_consequential_disable".into()
                            );
                        }
                        if !can_b.enabled {
                            return Err("dialog_cancel_button_must_stay_enabled".into());
                        }
                        cancel_el = Some(can_b.clone());
                        break;
                    }
                }
                refresh(&mut win, &els);
                last_els = els;
                std::thread::sleep(Duration::from_millis(100));
            }
            let cancel = cancel_el.ok_or_else(|| {
                format!(
                    "dialog_controls_not_observed: {}",
                    summarize_elements(&last_els)
                )
            })?;
            if actions::press_element(&win, &cancel, &active).map_err(str::to_owned)? != Some(1) {
                return Err("dialog_cancel_press_failed".into());
            }
            let verify_start = Instant::now();
            while verify_start.elapsed() < Duration::from_secs(3) {
                if read_static_texts(target_pid)
                    .iter()
                    .any(|t| t.contains("Cancelled"))
                {
                    return Ok(json!({
                        "ok": true,
                        "scenario": "dialog",
                        "okInheritedBlock": true,
                        "cancelDismissed": true
                    }));
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err("dialog_cancel_state_not_observed".into())
        }
        "background_act" => {
            let start = Instant::now();
            let mut search_pair = None;
            let mut last_els = Vec::new();
            while start.elapsed() < Duration::from_secs(4) {
                let (els, sem) = query_elements(&win);
                let field = els.iter().find(|e| {
                    matches!(e.role.as_str(), "AXTextField" | "AXSearchField") && e.enabled
                });
                let btn = els
                    .iter()
                    .find(|e| e.role == "AXButton" && e.label == "Search" && e.enabled);
                if sem {
                    if let (Some(f), Some(b)) = (field, btn) {
                        search_pair = Some((f.clone(), b.clone()));
                        break;
                    }
                }
                refresh(&mut win, &els);
                last_els = els;
                std::thread::sleep(Duration::from_millis(100));
            }
            let (field_el, search_btn) = search_pair.ok_or_else(|| {
                format!(
                    "search_controls_not_found: {}",
                    summarize_elements(&last_els)
                )
            })?;
            if actions::focus_field(&win, &field_el, &active).map_err(str::to_owned)? != Some(1) {
                return Err("background_focus_field_failed".into());
            }
            let input = TextInput::parse("Jev", false).map_err(str::to_owned)?;
            if actions::type_text(&win, &input, &active).map_err(str::to_owned)? != Some(1) {
                return Err("background_type_text_failed".into());
            }
            // Submit either via Search button AXPress or Return to pid.
            if actions::press_element(&win, &search_btn, &active).unwrap_or(None) != Some(1) {
                let ret = KeyPress {
                    key: "return".into(),
                    modifiers: vec![],
                };
                if actions::press_key(&win, &ret, &active).map_err(str::to_owned)? != Some(1) {
                    return Err("background_search_submit_failed".into());
                }
            }
            let res_start = Instant::now();
            let mut second_result = None;
            while res_start.elapsed() < Duration::from_secs(4) {
                let (els, _) = query_elements(&win);
                if let Some(r2) = els.iter().find(|e| e.enabled && e.label == "Jev result 2") {
                    second_result = Some(r2.clone());
                    break;
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            let r2 = second_result.ok_or_else(|| "jev_result_2_not_appeared".to_owned())?;
            if actions::press_element(&win, &r2, &active).map_err(str::to_owned)? != Some(1) {
                return Err("press_jev_result_2_failed".into());
            }
            let open_start = Instant::now();
            while open_start.elapsed() < Duration::from_secs(3) {
                let texts = read_static_texts(target_pid);
                if texts.iter().any(|t| t == "Opened Jev result 2") {
                    let stayed_background = !list_windows()
                        .into_iter()
                        .any(|w| w.pid == target_pid && w.is_focused);
                    if !stayed_background {
                        return Err("target_stole_foreground_focus".into());
                    }
                    return Ok(json!({
                        "ok": true,
                        "scenario": "background_act",
                        "opened": "Opened Jev result 2",
                        "stayedInBackground": stayed_background
                    }));
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err("opened_jev_result_2_not_verified".into())
        }
        _ => Err("unknown_transient_scenario".into()),
    }
}
