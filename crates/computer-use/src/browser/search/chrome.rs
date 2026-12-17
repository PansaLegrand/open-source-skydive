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
    result: bool,
    headless: bool,
}

fn fingerprint(value: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

impl Chrome {
    pub fn installed() -> bool {
        std::path::Path::new(pipe::BIN).is_file()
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
    ) -> Result<(u64, Value)> {
        let tab = self.tab.as_mut().ok_or(CHANGED)?;
        tab.same_tab()?;
        let tree = tab.call("Page.getFrameTree", json!({}))?;
        let frame = &tree["frameTree"]["frame"];
        let loader = frame["loaderId"].as_str().ok_or(CHANGED)?;
        let origin = format!("https://{}", goal.host());
        if frame["securityOrigin"] != origin
            || !frame["url"]
                .as_str()
                .is_some_and(|url| url.starts_with(&format!("{origin}/")))
        {
            return Err(CHANGED);
        }
        let world = tab.call(
            "Page.createIsolatedWorld",
            json!({"frameId":frame["id"],"worldName":"skydive-control"}),
        )?;
        let result = self.field.as_ref().filter(|_| self.result);
        let args = json!([{"value":goal.host()},{"value":goal.query()},{"value":action},
          {"value":self.field.is_some() && !self.result},{"value":result.map(|v|&v.0)},{"value":result.map(|v|&v.1)}]);
        if !current() {
            return Err(CHANGED);
        }
        let response=tab.call("Runtime.callFunctionOn",json!({
            "executionContextId":world["executionContextId"],
            "functionDeclaration":include_str!("chrome/control.js"),"arguments":args,"returnByValue":true
        }))?;
        Ok((fingerprint(loader), response["result"]["value"].clone()))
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
        let (document, data) = self.control(goal, "observe", &|| true)?;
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
        match op.phase {
            Phase::Start => Err(CHANGED),
            Phase::Blank => {
                self.tab = Some(Pipe::launch(self.headless, current)?);
                Ok(())
            }
            Phase::Home => self.navigate(format!("https://{}/", op.goal.host()), current),
            Phase::Focus | Phase::Fill => {
                let action = if op.phase == Phase::Focus {
                    "focus"
                } else {
                    "fill"
                };
                let (doc, ok) = self.control(&op.goal, action, current)?;
                (doc == op.before.document && ok == true)
                    .then_some(())
                    .ok_or(CHANGED)
            }
            Phase::Results => {
                let (path, key) = self.field.as_ref().ok_or(CHANGED)?;
                // Submit only this observed GET field. No form event, hidden
                // values, arbitrary keys or page-provided absolute URLs.
                let mut url = format!("https://{}{path}?{key}=", op.goal.host());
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
        loop {
            if !current() {
                return Err(CHANGED);
            }
            let observed = self.observe(&op.goal);
            if let Ok(after) = &observed {
                if op.verified(after) {
                    return observed;
                }
            }
            if !matches!(op.phase, Phase::Home | Phase::Results)
                || start.elapsed() > Duration::from_secs(18)
            {
                return Err(if op.phase == Phase::Home {
                    NO_FIELD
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
    use skydive_controller::{Controller, Decision, Mode, View};
    #[test]
    #[ignore = "Opens a clean Chrome profile and sends one public search"]
    fn public_search() {
        let mut driver = Chrome {
            headless: std::env::var_os("SKY_VISIBLE").is_none(),
            ..Default::default()
        };
        let goal = Goal::new("www.youtube.com", "sport").unwrap();
        goal.check_request("search sport in youtube").unwrap();
        let mut c = Controller::default();
        let mut before = Observation::start();
        let mut id = 0;
        while let Some(op) = before.next(&goal) {
            id += 1;
            let view = View {
                window: before.tab,
                revision: id,
                target: fingerprint(&before),
            };
            let ticket = c.arm_action(id, Mode::Act, view, 1, op.clone()).unwrap();
            assert_eq!(driver.observe(&goal).unwrap(), before);
            let permit = c.authorize(ticket, view).unwrap();
            let dispatch = driver.perform(permit, &|| true);
            eprintln!("phase {:?} dispatch {dispatch:?}", op.phase);
            let after = driver.readback(&op, &|| true).unwrap();
            assert_eq!(
                c.observe(
                    id,
                    View {
                        revision: id + 1,
                        ..view
                    },
                    Some(op.verified(&after) as u64)
                ),
                Decision::Verified
            );
            before = after;
        }
        assert_eq!(before.state, Phase::Results);
    }
}
