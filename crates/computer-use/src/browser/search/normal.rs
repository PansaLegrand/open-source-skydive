//! Normal-profile macOS Google Chrome search driver.
//!
//! Launches or activates the user's ordinary Google Chrome via macOS
//! LaunchServices (`/usr/bin/open -a "Google Chrome"` — never `--incognito`
//! and never an isolated `--user-data-dir=/tmp` temporary profile), navigates to
//! the validated public `https://<host>/`, locates the page's live Accessibility
//! search field, types the approved query, submits it, and verifies results.
use super::*;
use crate::{
    input::{focusable_field, TextInput},
    keys::KeyPress,
    list_windows,
    macos::actions::{focus_field, press_element, press_key, type_text},
    observe_window, press, UiElement, WindowInfo,
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const CHROME_APP: &str = "/Applications/Google Chrome.app";

fn hash_id(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish().max(1)
}

fn is_browser_frame(w: &WindowInfo) -> bool {
    w.bounds.width >= 360.0 && w.bounds.height >= 240.0
}

fn find_chrome_window() -> Option<WindowInfo> {
    let wins = list_windows();
    wins.iter()
        .find(|w| w.app_name == "Google Chrome" && w.is_focused && is_browser_frame(w))
        .or_else(|| {
            wins.iter()
                .find(|w| w.app_name == "Google Chrome" && w.is_focused)
        })
        .or_else(|| {
            wins.iter()
                .find(|w| w.app_name == "Google Chrome" && is_browser_frame(w))
        })
        .or_else(|| wins.iter().find(|w| w.app_name == "Google Chrome"))
        .cloned()
}

fn is_search_hint(label: &str) -> bool {
    let l = label.to_lowercase();
    [
        "search",
        "query",
        "find",
        "recherch",
        "buscar",
        "suchen",
        "cerca",
        "pesquisar",
        "zoeken",
        "поиск",
        "搜索",
        "搜尋",
        "検索",
        "검색",
    ]
    .iter()
    .any(|kw| l.contains(kw))
}

/// Pick the site's in-page search input (below Chrome's ~74pt tab/toolbar header
/// so Chrome's top address bar is never mistaken for the website's search field).
pub fn find_web_search_field(w: &WindowInfo, elements: &[UiElement]) -> Option<UiElement> {
    let web_top = w.bounds.y + 74.0;
    let candidates: Vec<&UiElement> = elements
        .iter()
        .filter(|e| {
            let lower = e.label.to_ascii_lowercase();
            focusable_field(e)
                && e.bounds.y >= web_top
                && w.bounds.intersects(e.bounds)
                && !lower.contains("address and search")
                && !lower.contains("address bar")
                && !lower.contains("adresse et de recherche")
                && !lower.contains("adresses et de recherche")
                && !lower.contains("omnibox")
        })
        .collect();
    if let Some(best) = candidates
        .iter()
        .find(|e| e.role == "AXSearchField" || is_search_hint(&e.label))
    {
        return Some((*best).clone());
    }
    if candidates.len() == 1 {
        return Some(candidates[0].clone());
    }
    candidates
        .iter()
        .find(|e| e.bounds.y <= w.bounds.y + 260.0 && e.bounds.width >= 160.0)
        .map(|e| (*e).clone())
}

fn find_collapsed_search_button(w: &WindowInfo, elements: &[UiElement]) -> Option<UiElement> {
    let web_top = w.bounds.y + 88.0;
    elements
        .iter()
        .find(|e| {
            press::eligible(e)
                && e.bounds.y >= web_top
                && w.bounds.intersects(e.bounds)
                && is_search_hint(e.label.trim())
        })
        .cloned()
}

#[derive(Default)]
pub struct NormalChrome {
    pid: Option<u32>,
    window: Option<WindowInfo>,
    field_el: Option<UiElement>,
    obs: Option<Observation>,
    before_submit_title: String,
    expanded_button: bool,
    step_completed: bool,
    step_uncertain: bool,
}

impl NormalChrome {
    pub fn installed() -> bool {
        Path::new(CHROME_APP).exists()
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn has_window(&self) -> bool {
        self.window.is_some()
    }
}

impl Driver for NormalChrome {
    fn observe(&mut self, _goal: &Goal) -> Result<Observation> {
        Ok(self.obs.clone().unwrap_or_else(Observation::start))
    }

    fn perform(
        &mut self,
        permit: ActionPermit<Operation>,
        current: &dyn Fn() -> bool,
    ) -> Result<()> {
        let op = permit.into_operation();
        if self.observe(&op.goal)? != op.before || !current() {
            return Err(CHANGED);
        }
        match op.action {
            Action::OpenWindow => {
                if !Self::installed() {
                    return Err("Google Chrome is not installed in Applications.");
                }
                if let Some(existing) = find_chrome_window() {
                    crate::macos::focus_pid(existing.pid);
                }
                let status = Command::new("/usr/bin/open")
                    .args(["-a", "Google Chrome"])
                    .status()
                    .map_err(|_| "Could not open Google Chrome.")?;
                if !status.success() {
                    return Err("Could not open Google Chrome.");
                }
                if let Some(opened) = find_chrome_window() {
                    crate::macos::focus_pid(opened.pid);
                }
                Ok(())
            }
            Action::Navigate => {
                if let Some(existing) = find_chrome_window() {
                    crate::macos::focus_pid(existing.pid);
                }
                let url = format!("https://{}/", op.goal.host());
                let status = Command::new("/usr/bin/open")
                    .args(["-a", "Google Chrome", &url])
                    .status()
                    .map_err(|_| CHANGED)?;
                if !status.success() {
                    return Err(CHANGED);
                }
                if let Some(opened) = find_chrome_window() {
                    crate::macos::focus_pid(opened.pid);
                }
                self.expanded_button = false;
                Ok(())
            }
            Action::FocusField | Action::FillField => {
                self.step_completed = false;
                self.step_uncertain = false;
                let mut win = find_chrome_window().ok_or(UNFOCUSED)?;
                if !win.is_focused {
                    crate::macos::focus_pid(win.pid);
                    std::thread::sleep(Duration::from_millis(120));
                    win = find_chrome_window().ok_or(UNFOCUSED)?;
                }
                let mut el = self.field_el.clone().ok_or(NO_FIELD)?;
                // Live sites (like YouTube updating "YouTube" -> "(5) YouTube" or
                // shifting masthead bounds by a few pixels) can invalidate the
                // initial snapshot element before FillField runs; re-locate on the
                // same focused Chrome window if needed.
                let focused_res = match focus_field(&win, &el, &|| current()) {
                    Ok(Some(1)) => Ok(Some(1)),
                    _ => {
                        let snap = observe_window(win.id, 1).map_err(|_| CHANGED)?;
                        let fresh_el =
                            find_web_search_field(&snap.window, &snap.elements).ok_or(NO_FIELD)?;
                        win = snap.window;
                        el = fresh_el.clone();
                        self.field_el = Some(fresh_el);
                        focus_field(&win, &el, &|| current())
                    }
                };
                match focused_res {
                    Ok(Some(1)) => {}
                    Ok(_) => {
                        self.step_uncertain = true;
                        return Err(CHANGED);
                    }
                    Err(e) => return Err(e),
                }
                if op.action == Action::FillField {
                    let input = TextInput::parse(op.goal.query(), false).map_err(|_| INVALID)?;
                    let fresh = find_chrome_window()
                        .filter(|f| f.id == win.id && f.pid == win.pid)
                        .ok_or(UNFOCUSED)?;
                    match type_text(&fresh, &input, &|| current()) {
                        Ok(Some(1)) => {}
                        Ok(_) => {
                            self.step_uncertain = true;
                            return Err(CHANGED);
                        }
                        Err(e) => return Err(e),
                    }
                }
                self.step_completed = true;
                Ok(())
            }
            Action::SubmitForm => {
                let mut win = find_chrome_window().ok_or(UNFOCUSED)?;
                if !win.is_focused {
                    crate::macos::focus_pid(win.pid);
                    std::thread::sleep(Duration::from_millis(100));
                    win = find_chrome_window().ok_or(UNFOCUSED)?;
                }
                self.before_submit_title = win.title.clone();
                let ret = KeyPress {
                    key: "return".into(),
                    modifiers: vec![],
                };
                if press_key(&win, &ret, &|| current())? != Some(1) {
                    return Err(CHANGED);
                }
                Ok(())
            }
        }
    }

    fn readback(&mut self, op: &Operation, current: &dyn Fn() -> bool) -> Result<Observation> {
        let start = Instant::now();
        match op.action {
            Action::OpenWindow => {
                while start.elapsed() < Duration::from_secs(8) {
                    if !current() {
                        return Err(CHANGED);
                    }
                    if let Some(w) = find_chrome_window() {
                        if !w.is_focused {
                            crate::macos::focus_pid(w.pid);
                            std::thread::sleep(Duration::from_millis(120));
                            continue;
                        }
                        self.pid = Some(w.pid);
                        let tab = w.id.max(1);
                        self.window = Some(w);
                        let next = Observation {
                            tab,
                            document: 1,
                            field: 0,
                            state: Phase::Blank,
                        };
                        self.obs = Some(next.clone());
                        return Ok(next);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(UNFOCUSED)
            }
            Action::Navigate => {
                // Give Chrome a brief moment to open and focus the new HTTPS tab.
                std::thread::sleep(Duration::from_millis(350));
                while start.elapsed() < Duration::from_secs(20) {
                    if !current() {
                        return Err(CHANGED);
                    }
                    let Some(w) = find_chrome_window() else {
                        std::thread::sleep(Duration::from_millis(150));
                        continue;
                    };
                    if !w.is_focused {
                        crate::macos::focus_pid(w.pid);
                        std::thread::sleep(Duration::from_millis(150));
                        continue;
                    }
                    self.pid = Some(w.pid);
                    if let Ok(snap) = observe_window(w.id, 1) {
                        let title_lower = snap.window.title.to_ascii_lowercase();
                        let still_blank = title_lower.is_empty()
                            || title_lower.starts_with("new tab")
                            || title_lower.starts_with("about:blank");
                        if !still_blank {
                            if let Some(first_el) =
                                find_web_search_field(&snap.window, &snap.elements)
                            {
                                // Brief hydration settle for heavy SPA mastheads (e.g. YouTube)
                                // so re-rendering does not drop focus right as FillField clicks.
                                std::thread::sleep(Duration::from_millis(400));
                                let (win_now, field_el) = observe_window(snap.window.id, 1)
                                    .ok()
                                    .and_then(|s2| {
                                        find_web_search_field(&s2.window, &s2.elements)
                                            .map(|f2| (s2.window, f2))
                                    })
                                    .unwrap_or((snap.window, first_el));
                                let field_hash = hash_id(&field_el.id);
                                self.window = Some(win_now);
                                self.field_el = Some(field_el);
                                let next = Observation {
                                    tab: op.before.tab,
                                    document: 2,
                                    field: field_hash,
                                    state: Phase::Home,
                                };
                                self.obs = Some(next.clone());
                                return Ok(next);
                            }
                            if !self.expanded_button {
                                if let Some(btn) =
                                    find_collapsed_search_button(&snap.window, &snap.elements)
                                {
                                    self.expanded_button = true;
                                    let _ = press_element(&snap.window, &btn, &|| current());
                                }
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(NO_FIELD)
            }
            Action::FocusField | Action::FillField => {
                if self.step_uncertain {
                    return Err(UNKNOWN);
                }
                if !self.step_completed {
                    return Ok(self.obs.clone().unwrap_or_else(Observation::start));
                }
                let w = find_chrome_window().ok_or(UNFOCUSED)?;
                self.pid = Some(w.pid);
                self.window = Some(w);
                let next = Observation {
                    tab: op.before.tab,
                    document: op.before.document,
                    field: op.before.field,
                    state: if op.action == Action::FocusField {
                        Phase::Focus
                    } else {
                        Phase::Fill
                    },
                };
                self.obs = Some(next.clone());
                Ok(next)
            }
            Action::SubmitForm => {
                let query_lower = op.goal.query().to_ascii_lowercase();
                std::thread::sleep(Duration::from_millis(250));
                while start.elapsed() < Duration::from_secs(18) {
                    if !current() {
                        return Err(CHANGED);
                    }
                    if let Some(w) = find_chrome_window() {
                        self.pid = Some(w.pid);
                        if let Ok(snap) = observe_window(w.id, 1) {
                            let title_changed = !snap.window.title.is_empty()
                                && snap.window.title != self.before_submit_title;
                            let title_has_query = snap
                                .window
                                .title
                                .to_ascii_lowercase()
                                .contains(&query_lower);
                            let web_top = snap.window.bounds.y + 120.0;
                            let result_links = snap
                                .elements
                                .iter()
                                .filter(|e| {
                                    e.enabled
                                        && e.role == "AXLink"
                                        && e.bounds.y >= web_top
                                        && !e.label.trim().is_empty()
                                })
                                .count();
                            let settled_query_results = title_has_query
                                && result_links >= 2
                                && start.elapsed() >= Duration::from_millis(700);
                            let settled_title_results = (title_changed || title_has_query)
                                && result_links >= 1
                                && start.elapsed() >= Duration::from_millis(1800);
                            if settled_query_results
                                || settled_title_results
                                || (start.elapsed() > Duration::from_millis(6000)
                                    && result_links >= 3)
                            {
                                self.window = Some(snap.window);
                                let next = Observation {
                                    tab: op.before.tab,
                                    document: 3,
                                    field: op.before.field,
                                    state: Phase::Results,
                                };
                                self.obs = Some(next.clone());
                                return Ok(next);
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(UNKNOWN)
            }
        }
    }
}

/// Exercise the exact macOS Accessibility + private-source CGEvent search stack
/// (`observe_window` -> `find_web_search_field` -> `focus_field` -> `type_text` ->
/// `press_key(Return)` -> `observe_window` results readback) against an isolated
/// disposable Chrome PID (`--user-data-dir=/tmp/...`), never touching personal windows.
pub fn verify_ax_search_for_pid(target_pid: u32, query: &str) -> Result<usize> {
    let find_pid_win = || {
        let wins = list_windows();
        wins.iter()
            .find(|w| w.pid == target_pid && w.is_focused && is_browser_frame(w))
            .or_else(|| wins.iter().find(|w| w.pid == target_pid && w.is_focused))
            .or_else(|| {
                wins.iter()
                    .find(|w| w.pid == target_pid && is_browser_frame(w))
            })
            .or_else(|| wins.iter().find(|w| w.pid == target_pid))
            .cloned()
    };
    let start = Instant::now();
    let mut found_field = None;
    while start.elapsed() < Duration::from_secs(12) {
        let Some(w) = find_pid_win() else {
            std::thread::sleep(Duration::from_millis(120));
            continue;
        };
        if !w.is_focused {
            crate::macos::focus_pid(target_pid);
            std::thread::sleep(Duration::from_millis(120));
            continue;
        }
        if let Ok(snap) = observe_window(w.id, 1) {
            if let Some(el) = find_web_search_field(&snap.window, &snap.elements) {
                std::thread::sleep(Duration::from_millis(300));
                let pair = observe_window(snap.window.id, 1)
                    .ok()
                    .and_then(|s2| {
                        find_web_search_field(&s2.window, &s2.elements).map(|f2| (s2.window, f2))
                    })
                    .unwrap_or((snap.window, el));
                found_field = Some(pair);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let (win, field_el) = found_field.ok_or(NO_FIELD)?;
    let before_title = win.title.clone();
    let gesture = crate::focus::Gesture::capture().ok_or(CHANGED)?;
    let active = || gesture.check_active_takeover() == Some(true);
    if focus_field(&win, &field_el, &active)? != Some(1) {
        return Err(CHANGED);
    }
    let fresh = find_pid_win()
        .filter(|f| f.id == win.id && f.pid == win.pid)
        .ok_or(UNFOCUSED)?;
    let input = TextInput::parse(query, false).map_err(|_| INVALID)?;
    if type_text(&fresh, &input, &active)? != Some(1) {
        return Err(CHANGED);
    }
    let fresh2 = find_pid_win()
        .filter(|f| f.id == win.id && f.pid == win.pid)
        .ok_or(UNFOCUSED)?;
    let ret = KeyPress {
        key: "return".into(),
        modifiers: vec![],
    };
    if press_key(&fresh2, &ret, &active)? != Some(1) {
        return Err(CHANGED);
    }
    let query_lower = query.to_ascii_lowercase();
    let submit_start = Instant::now();
    let mut results_win = None;
    let mut initial_links = 0usize;
    while submit_start.elapsed() < Duration::from_secs(8) {
        if let Some(w) = find_pid_win() {
            if let Ok(snap) = observe_window(w.id, 1) {
                let title_has_query = snap
                    .window
                    .title
                    .to_ascii_lowercase()
                    .contains(&query_lower);
                let title_changed =
                    !snap.window.title.is_empty() && snap.window.title != before_title;
                let links = snap
                    .elements
                    .iter()
                    .filter(|e| e.enabled && e.role == "AXLink" && !e.label.trim().is_empty())
                    .count();
                if (title_has_query || title_changed) && links >= 2 {
                    results_win = Some(snap.window);
                    initial_links = links;
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let res_win = results_win.ok_or("stage1_results_unverified")?;

    // Stage 2: Scroll down via session-tap `page_down` so off-fold results enter view.
    let pgdn = KeyPress {
        key: "page_down".into(),
        modifiers: vec![],
    };
    let scroll_target = find_pid_win()
        .filter(|f| f.id == res_win.id && f.pid == res_win.pid)
        .ok_or(UNFOCUSED)?;
    if press_key(&scroll_target, &pgdn, &active)? != Some(1) {
        return Err("stage2_press_key_failed");
    }

    // Stage 3: Locate the newly revealed off-fold Red Bull result link, validate it
    // through `press::read` (`Desktop.snapshot` + `WindowInfo::same_surface`), and
    // activate it via `press_element` against SPA `pushState` + delayed title update.
    let scroll_start = Instant::now();
    let mut target_link = None;
    while scroll_start.elapsed() < Duration::from_secs(5) {
        if let Some(w) = find_pid_win().filter(|f| f.id == res_win.id && f.pid == res_win.pid) {
            if let Ok(snap) = observe_window(w.id, 2) {
                if let Some(el) = snap.elements.iter().find(|e| {
                    e.enabled
                        && e.role == "AXLink"
                        && e.label.to_ascii_lowercase().contains("red bull")
                }) {
                    target_link = Some((snap.window, el.clone()));
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    let (mut link_win, raw_link) = target_link.ok_or("stage2_scroll_did_not_reveal_link")?;
    crate::macos::fill_missing_title(&mut link_win);
    let checked_link = crate::press::read(&link_win, &raw_link.id)?;
    if press_element(&link_win, &checked_link, &active)? != Some(1) {
        return Err("stage3_press_element_unverified");
    }
    Ok(initial_links + 1)
}
