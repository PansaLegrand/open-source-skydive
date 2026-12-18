//! Chrome is a scoped driver for a newly created profile. No scripting or
//! debugging endpoint is available to the planner, the renderer or a website.
use super::*;
use serde_json::{json, Value};
use std::{
    hash::{Hash, Hasher},
    time::{Duration, Instant},
};
mod pipe;
use pipe::Pipe;

#[derive(Default)]
pub struct Chrome {
    tab: Option<Pipe>,
    field: Option<(String, String)>,
    pinned_host: Option<String>,
    result: bool,
    headless: bool,
}

fn fingerprint(value: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

fn checked_host<'a>(
    goal: &Goal,
    pinned: Option<&str>,
    origin: &'a str,
    url: &str,
) -> Result<&'a str> {
    let host = origin.strip_prefix("https://").ok_or(CHANGED)?;
    if !goal.permits_home(host)
        || !url
            .strip_prefix(origin)
            .is_some_and(|path| path.starts_with('/'))
        || pinned.is_some_and(|expected| expected != host)
        || (pinned.is_none() && url != format!("{origin}/"))
    {
        return Err(CHANGED);
    }
    Ok(host)
}

impl Chrome {
    #[cfg(debug_assertions)]
    pub fn headless_trial() -> Self {
        Self {
            headless: true,
            ..Self::default()
        }
    }
    pub fn installed() -> bool {
        std::path::Path::new(pipe::BIN).is_file()
    }
    pub fn pid(&self) -> Option<u32> {
        self.tab.as_ref().map(Pipe::pid)
    }
    pub fn has_window(&self) -> bool {
        self.tab.is_some()
    }
    pub fn hand_back(mut self) {
        if let Some(tab) = self.tab.take() {
            tab.hand_back();
        }
    }

    fn control(
        &mut self,
        goal: &Goal,
        action: &'static str,
        current: &dyn Fn() -> bool,
    ) -> Result<(u64, Value, String)> {
        let tab = self.tab.as_mut().ok_or(CHANGED)?;
        tab.same_tab()?;
        let tree = tab.call("Page.getFrameTree", json!({}))?;
        let frame = &tree["frameTree"]["frame"];
        let loader = frame["loaderId"].as_str().ok_or(CHANGED)?;
        let host = checked_host(
            goal,
            self.pinned_host.as_deref(),
            frame["securityOrigin"].as_str().ok_or(CHANGED)?,
            frame["url"].as_str().ok_or(CHANGED)?,
        )?;
        if action != "observe" && self.pinned_host.is_none() {
            return Err(CHANGED);
        }
        let world = tab.call(
            "Page.createIsolatedWorld",
            json!({"frameId":frame["id"],"worldName":"skydive-control"}),
        )?;
        let result = self.field.as_ref().filter(|_| self.result);
        let args = json!([{"value":host},{"value":goal.query()},{"value":action},
          {"value":self.field.is_some() && !self.result},{"value":result.map(|v|&v.0)},{"value":result.map(|v|&v.1)}]);
        if !current() {
            return Err(CHANGED);
        }
        let response=tab.call("Runtime.callFunctionOn",json!({
            "executionContextId":world["executionContextId"],
            "functionDeclaration":include_str!("chrome/control.js"),"arguments":args,"returnByValue":true
        }))?;
        Ok((
            fingerprint(loader),
            response["result"]["value"].clone(),
            host.into(),
        ))
    }

    fn navigate(&mut self, url: String, current: &dyn Fn() -> bool) -> Result<()> {
        let tab = self.tab.as_mut().ok_or(CHANGED)?;
        tab.same_tab()?;
        if !current() {
            return Err(CHANGED);
        }
        let result = tab.call("Page.navigate", json!({"url":url}))?;
        if result.get("errorText").is_some() || result.get("loaderId").is_none() {
            return Err(UNKNOWN);
        }
        Ok(())
    }
}

impl Driver for Chrome {
    fn observe(&mut self, goal: &Goal) -> Result<Observation> {
        let Some(tab) = self.tab.as_mut() else {
            return Ok(Observation::start());
        };
        let id = tab.id();
        if self.field.is_none() {
            tab.same_tab()?;
            let tree = tab.call("Page.getFrameTree", json!({}))?;
            let frame = &tree["frameTree"]["frame"];
            if frame["url"] == "about:blank" {
                return Ok(Observation {
                    tab: id,
                    document: fingerprint(frame["loaderId"].as_str().ok_or(CHANGED)?),
                    field: 0,
                    state: Phase::Blank,
                });
            }
        }
        let (document, data, host) = self.control(goal, "observe", &|| true)?;
        if data["error"].as_str() == Some("unfocused") {
            return Err(UNFOCUSED);
        }
        let state = match data["state"].as_str() {
            Some("home") => Phase::Home,
            Some("focus") => Phase::Focus,
            Some("fill") => Phase::Fill,
            Some("results") => Phase::Results,
            _ => return Err(NO_FIELD),
        };
        let path = data["path"].as_str().ok_or(NO_FIELD)?;
        let key = data["key"].as_str().ok_or(NO_FIELD)?;
        if !path.starts_with('/')
            || path.starts_with("//")
            || path.len() > 121
            || key.is_empty()
            || key.len() > 64
            || !path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_-".contains(&b))
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            || crate::privacy::sensitive(path)
            || crate::privacy::sensitive(key)
        {
            return Err(NO_FIELD);
        }
        let field = (path.to_string(), key.to_string());
        if self.field.as_ref().is_some_and(|old| old != &field) {
            return Err(CHANGED);
        }
        self.pinned_host = Some(host);
        self.field = Some(field.clone());
        Ok(Observation {
            tab: id,
            document,
            field: fingerprint(field),
            state,
        })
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
                self.tab = Some(Pipe::launch(self.headless, current)?);
                Ok(())
            }
            Action::Navigate => self.navigate(format!("https://{}/", op.goal.host()), current),
            Action::FocusField | Action::FillField => {
                let action = if op.action == Action::FocusField {
                    "focus"
                } else {
                    "fill"
                };
                let (doc, ok, _) = self.control(&op.goal, action, current)?;
                (doc == op.before.document && ok == true)
                    .then_some(())
                    .ok_or(CHANGED)
            }
            Action::SubmitForm => {
                let (path, key) = self.field.as_ref().ok_or(CHANGED)?;
                // Submit only this observed GET field. No form event, hidden
                // values, arbitrary keys or page-provided absolute URLs.
                let host = self.pinned_host.as_deref().ok_or(CHANGED)?;
                let mut url = format!("https://{host}{path}?{key}=");
                for b in op.goal.query().bytes() {
                    if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                        url.push(b as char);
                    } else {
                        url.push_str(&format!("%{b:02X}"));
                    }
                }
                self.result = true;
                self.navigate(url, current)
            }
        }
    }

    fn readback(&mut self, op: &Operation, current: &dyn Fn() -> bool) -> Result<Observation> {
        let start = Instant::now();
        let mut last_err = None;
        loop {
            if !current() {
                return Err(CHANGED);
            }
            let observed = self.observe(&op.goal);
            match &observed {
                Ok(after) if op.verified(after) => return observed,
                Err(err)
                    if *err == UNFOCUSED
                        && matches!(op.action, Action::Navigate | Action::SubmitForm) =>
                {
                    last_err = Some(*err);
                    if let Some(tab) = self.tab.as_mut() {
                        tab.bring_to_front(current);
                    }
                }
                Err(err) => last_err = Some(*err),
                _ => {}
            }
            if !matches!(op.action, Action::Navigate | Action::SubmitForm)
                || start.elapsed() > Duration::from_secs(30)
            {
                return Err(if op.action == Action::Navigate {
                    last_err.unwrap_or(NO_FIELD)
                } else {
                    UNKNOWN
                });
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn field_and_results_lock_to_the_first_eligible_https_home() {
        let goal = Goal::new("example.com", "sport").unwrap();
        let root = "https://www.example.com";
        assert_eq!(
            checked_host(&goal, None, root, &format!("{root}/")),
            Ok("www.example.com")
        );
        let pin = Some("www.example.com");
        assert!(checked_host(&goal, pin, root, &format!("{root}/results?q=sport")).is_ok());
        assert!(checked_host(&goal, None, root, &format!("{root}/results?q=sport")).is_err());
        for (site, url) in [
            ("http://www.example.com", "http://www.example.com/"),
            (root, "https://www.example.com.evil.org/"),
            ("https://example.com", "https://example.com/"),
            (
                "https://www.example.com:8443",
                "https://www.example.com:8443/",
            ),
        ] {
            assert!(checked_host(&goal, pin, site, url).is_err());
        }
    }
}
