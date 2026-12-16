//! A disposable intercept-only Chrome process. No credentials or user profile.
use super::*;
use native::browser::{ListTool, Page, Receipt};
use serde_json::{json, Value};
use std::{io::Read, path::Path, process::Command};
const LOST: &str = "No verified response from the isolated browser.";
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Stdio};

pub(super) struct Tab {
    child: Child,
    reader: BufReader<ChildStdout>,
}

impl Tab {
    pub(super) fn start(workspace: bool, show: bool) -> Answer<Self> {
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../benchmarks/browser/driver.mjs");
        let mut cmd = Command::new("node");
        cmd.arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .env_clear();
        if workspace {
            cmd.arg("--workspace");
        }
        if show {
            cmd.arg("--show");
        }
        for key in [
            "PATH",
            "HOME",
            "USERPROFILE",
            "TMPDIR",
            "TMP",
            "TEMP",
            "SYSTEMROOT",
            "WINDIR",
            "PROGRAMFILES",
            "PROGRAMFILES(X86)",
            "LOCALAPPDATA",
            "LANG",
            "LC_ALL",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        let mut child = cmd.spawn().map_err(|_| LOST)?;
        let reader = BufReader::new(child.stdout.take().ok_or(LOST)?);
        Ok(Self { child, reader })
    }
    pub(super) fn call(&mut self, msg: Value) -> Answer<Value> {
        writeln!(self.child.stdin.as_mut().ok_or(LOST)?, "{msg}").map_err(|_| LOST)?;
        let mut line = String::new();
        self.reader
            .by_ref()
            .take(4_000_001)
            .read_line(&mut line)
            .map_err(|_| LOST)?;
        if line.len() > 4_000_000 {
            return Err(LOST);
        }
        serde_json::from_str(&line).map_err(|_| LOST)
    }
    pub(super) fn page(&mut self, kind: &str) -> Answer<Page> {
        serde_json::from_value(self.call(json!({"kind":kind}))?).map_err(|_| LOST)
    }
}
impl Drop for Tab {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = self.child.wait();
    }
}

pub(super) struct Workspace {
    tab: Tab,
    controller: Controller,
    pub page: Page,
    navigated: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Readback {
    page: Page,
    pub content: String,
    pub image: String,
}

impl Workspace {
    pub(super) fn start(show: bool) -> Answer<Self> {
        let mut tab = Tab::start(true, show)?;
        let page = tab.page("observe")?;
        if page.viewport.is_none() || page.document != 1 {
            return Err(LOST);
        }
        Ok(Self {
            tab,
            controller: Controller::default(),
            page,
            navigated: false,
        })
    }

    pub(super) fn list(&mut self, tool: ListTool, current: impl Fn() -> bool) -> Answer<()> {
        if self.navigated || !current() {
            return Err(LOST);
        }
        let before = &self.page;
        let fresh = self.tab.page("observe")?;
        let turn = self.controller.last_id() + 1;
        self.page=tool.apply(&mut self.controller,turn,before,&fresh,&current,|permit|{
            if !current(){return None;}
            let msg=json!({"kind":"list","revision":before.revision,"document":before.document,"tab":before.tab,"before":before.viewport,"tool":permit.into_operation()});
            serde_json::from_value(self.tab.call(msg).ok()?).ok()
        }).map_err(|_|LOST)?;
        Ok(())
    }

    pub(super) fn follow(&mut self, id: &str, current: impl Fn() -> bool) -> Answer<()> {
        if self.navigated || !current() {
            return Err(LOST);
        }
        let turn = self.controller.last_id() + 1;
        let fresh = self.tab.page("observe")?;
        let review = self.page.arm(&mut self.controller, turn, id).ok_or(LOST)?;
        if !current() {
            self.controller.cancel_through(turn);
            return Err(LOST);
        }
        let permit = review
            .authorize(&mut self.controller, &fresh)
            .map_err(|_| LOST)?;
        let mut after = None;
        let receipt = Receipt::dispatch(permit, |link| {
            if current() {
                let msg = json!({"kind":"follow","id":link.id,"label":link.label,"destination":link.destination});
                after = self
                    .tab
                    .call(msg)
                    .ok()
                    .and_then(|v| serde_json::from_value(v).ok());
            }
        });
        if receipt.settle(&mut self.controller, after.as_ref()) != Decision::Verified || !current()
        {
            return Err(LOST);
        }
        self.page = after.ok_or(LOST)?;
        self.navigated = true;
        Ok(())
    }

    pub(super) fn read(&mut self, current: impl Fn() -> bool) -> Answer<Readback> {
        if !self.navigated || !current() {
            return Err(LOST);
        }
        let result: Readback = serde_json::from_value(
            self.tab
                .call(json!({"kind":"read","revision":self.page.revision}))?,
        )
        .map_err(|_| LOST)?;
        if !current()
            || result.page != self.page
            || result.content.trim().is_empty()
            || result.content.len() > 8192
            || !result.image.starts_with("data:image/jpeg;base64,/9j/")
            || result.image.len() > 4_000_000
        {
            return Err(LOST);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fixed_filter_and_scroll_arguments_are_accepted() {
        for unsupported in [
            r#"{"operation":"filter","element_id":"category","text":"sales","submit":true}"#,
            r#"{"operation":"send"}"#,
            r#"{"operation":"filter","element_id":"category","text":"sales","selector":"private"}"#,
        ] {
            assert!(serde_json::from_str::<ListTool>(unsupported).is_err());
        }
    }

    #[test]
    #[ignore = "Requires an installed Chrome and a disposable profile"]
    fn isolated_list_tools() {
        let mut w = Workspace::start(false).unwrap();
        let filter = ListTool::Filter {
            element_id: "category".into(),
            text: "Sales".into(),
        };
        assert!(w.list(filter.clone(), || false).is_err());
        assert!(w.read(|| true).is_err());
        w.list(filter.clone(), || true).unwrap();
        assert!(w.page.links.is_empty());
        assert!(w.list(filter, || true).is_err());
        w.list(ListTool::ScrollDown, || true).unwrap();
        assert_eq!(w.page.links.len(), 3);
        assert!(w.follow("r1-1", || true).is_err());
        let id = w
            .page
            .links
            .iter()
            .find(|l| l.destination == 2)
            .unwrap()
            .id
            .clone();
        assert!(w.follow(&id, || false).is_err());
        w.follow(&id, || true).unwrap();
        assert!(w.follow(&id, || true).is_err());
        assert!(w.read(|| false).is_err());
        let capture = w.read(|| true).unwrap();
        assert!(capture.content.contains("December 15, 2026"));
        assert!(capture.image.len() > 10000);
    }
}
