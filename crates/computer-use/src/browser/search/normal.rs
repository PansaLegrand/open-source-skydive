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
    press, Desktop, Scope, SemanticSurface, UiElement, WindowInfo,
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

fn find_chrome_window() -> Option<WindowInfo> {
    let wins = list_windows();
    wins.iter()
        .find(|w| w.app_name == "Google Chrome" && w.is_focused)
        .or_else(|| wins.iter().find(|w| w.app_name == "Google Chrome"))
        .cloned()
}

/// Pick the site's in-page search input (below Chrome's ~88pt tab/toolbar header
/// so Chrome's top address bar is never mistaken for the website's search field).
fn find_web_search_field(w: &WindowInfo, elements: &[UiElement]) -> Option<UiElement> {
    let web_top = w.bounds.y + 88.0;
    let candidates: Vec<&UiElement> = elements
        .iter()
        .filter(|e| {
            focusable_field(e)
                && e.bounds.y >= web_top
                && w.bounds.intersects(e.bounds)
                && !e.label.to_ascii_lowercase().contains("address and search")
        })
        .collect();
    if let Some(best) = candidates.iter().find(|e| {
        e.role == "AXSearchField" || {
            let l = e.label.to_ascii_lowercase();
            l.contains("search") || l.contains("query") || l.contains("find")
        }
    }) {
        return Some((*best).clone());
    }
    (candidates.len() == 1).then(|| candidates[0].clone())
}

fn find_collapsed_search_button(w: &WindowInfo, elements: &[UiElement]) -> Option<UiElement> {
    let web_top = w.bounds.y + 88.0;
    elements
        .iter()
        .find(|e| {
            press::eligible(e)
                && e.bounds.y >= web_top
                && w.bounds.intersects(e.bounds)
                && e.label.trim().eq_ignore_ascii_case("search")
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
                let status = Command::new("/usr/bin/open")
                    .args(["-a", "Google Chrome"])
                    .status()
                    .map_err(|_| "Could not open Google Chrome.")?;
                if !status.success() {
                    return Err("Could not open Google Chrome.");
                }
                Ok(())
            }
            Action::Navigate => {
                let url = format!("https://{}/", op.goal.host());
                let status = Command::new("/usr/bin/open")
                    .args(["-a", "Google Chrome", &url])
                    .status()
                    .map_err(|_| CHANGED)?;
                if !status.success() {
                    return Err(CHANGED);
                }
                self.expanded_button = false;
                Ok(())
            }
            Action::FocusField | Action::FillField => {
                let win = find_chrome_window().ok_or(UNFOCUSED)?;
                let el = self.field_el.clone().ok_or(NO_FIELD)?;
                if focus_field(&win, &el, &|| current())? != Some(1) {
                    return Err(CHANGED);
                }
                if op.action == Action::FillField {
                    let input = TextInput::parse(op.goal.query(), false).map_err(|_| INVALID)?;
                    let fresh = find_chrome_window().ok_or(UNFOCUSED)?;
                    if type_text(&fresh, &input, &|| current())? != Some(1) {
                        return Err(CHANGED);
                    }
                }
                Ok(())
            }
            Action::SubmitForm => {
                let win = find_chrome_window().ok_or(UNFOCUSED)?;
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
                    if let Ok(snap) = Desktop.snapshot(Scope::from(&w), 1) {
                        let title_lower = snap.window.title.to_ascii_lowercase();
                        let still_blank = title_lower.is_empty()
                            || title_lower.starts_with("new tab")
                            || title_lower.starts_with("about:blank");
                        if !still_blank {
                            if let Some(field_el) =
                                find_web_search_field(&snap.window, &snap.elements)
                            {
                                let field_hash = hash_id(&field_el.id);
                                self.window = Some(snap.window);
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
                if !current() {
                    return Err(CHANGED);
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
                        if let Ok(snap) = Desktop.snapshot(Scope::from(&w), 1) {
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
                            if (title_changed || title_has_query) && result_links >= 1
                                || (start.elapsed() > Duration::from_millis(1800)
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
