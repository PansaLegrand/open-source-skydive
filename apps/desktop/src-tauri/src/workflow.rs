//! Single-use proposals scoped to the local launcher. Slow work never holds the lock.
use crate::{
    agent::{self, Answer, Plan, Settings},
    launcher, next_step, notion, smoke_requested,
};
use serde::Serialize;
use std::io::Write;
use std::sync::{Arc, Mutex};
use tauri::{Manager, State, WebviewWindow};

pub struct Workflow {
    settings: Arc<Settings>,
    active: u64,
    pending: Option<Plan>,
    issuing: bool,
}
impl Workflow {
    pub fn new() -> Self {
        let config = if smoke_requested() {
            Settings::default()
        } else {
            Settings::from_env()
        };
        Self {
            settings: Arc::new(config),
            active: 0,
            pending: None,
            issuing: false,
        }
    }
    fn begin(&mut self, id: u64) -> Answer<()> {
        if self.issuing {
            return Err("Wait for the current action to finish.");
        }
        self.active = id;
        self.pending = None;
        Ok(())
    }
    fn accept(&mut self, id: u64, plan: Plan) -> Answer<Plan> {
        if self.active != id || self.issuing {
            return Err("Cancelled.");
        }
        self.pending = Some(plan.clone());
        Ok(plan)
    }
    fn consume(&mut self, id: u64, effect: &str) -> Answer<Plan> {
        if id != self.active || self.issuing {
            return Err("That proposal expired.");
        }
        if !matches!(
            (&self.pending, effect),
            (Some(Plan::Open { .. }), "open") | (Some(Plan::Page { .. }), "save" | "create")
        ) {
            return Err("No matching reviewed action.");
        }
        self.issuing = true;
        self.active = 0;
        Ok(self.pending.take().expect("matched pending proposal"))
    }
}
pub type Runtime = Mutex<Workflow>;
pub fn check(w: &WebviewWindow) -> Answer<()> {
    if w.label() != "main" || w.url().ok().as_ref().map(|u| u.path()) != Some("/launcher.html") {
        return Err("Use the launcher.");
    }
    Ok(())
}
#[derive(Serialize)]
pub struct Connected {
    planner: bool,
    notion: bool,
}
#[tauri::command]
pub fn connections(window: WebviewWindow, state: State<'_, Runtime>) -> Answer<Connected> {
    check(&window)?;
    let state = state.lock().unwrap();
    Ok(Connected {
        planner: state.settings.ready(),
        notion: !state.settings.notion.is_empty(),
    })
}
#[tauri::command]
pub fn configure(
    window: WebviewWindow,
    state: State<'_, Runtime>,
    config: Settings,
    disconnect: bool,
) -> Answer<Connected> {
    check(&window)?;
    {
        let mut s = state.lock().unwrap();
        let mut config = config;
        if !disconnect {
            if config.base.is_empty() && config.model.is_empty() && config.key.is_empty() {
                config.base = s.settings.base.clone();
                config.model = s.settings.model.clone();
                config.key = s.settings.key.clone();
            } else if !config.ready() {
                return Err("Enter a private API root and model together.");
            }
            if config.notion.is_empty() {
                config.notion = s.settings.notion.clone();
            }
        } else {
            config = Settings::default();
        }
        s.begin(next_step())?;
        s.settings = Arc::new(config);
    }
    connections(window, state)
}

#[tauri::command]
pub fn supersede(window: WebviewWindow, state: State<'_, Runtime>) -> Answer<u64> {
    check(&window)?;
    let mut s = state.lock().unwrap();
    let id = next_step();
    s.begin(id)?;
    Ok(id)
}
#[tauri::command]
pub async fn propose(
    window: WebviewWindow,
    state: State<'_, Runtime>,
    id: u64,
    task: String,
    image: Option<String>,
) -> Answer<Plan> {
    check(&window)?;
    let cfg = {
        let s = state.lock().unwrap();
        if s.active != id || s.pending.is_some() {
            return Err("Request expired.");
        }
        s.settings.clone()
    };
    let result = tauri::async_runtime::spawn_blocking(move || {
        if smoke_requested() && task == "test draft" {
            return Ok(Plan::Page {
                title: "Smoke draft".into(),
                paragraphs: vec!["No live write.".into()],
            });
        }
        if !cfg.ready() {
            return Err("Connect a planner in Settings to interpret requests.");
        }
        agent::plan(&cfg, &task, image.as_deref())
    })
    .await
    .map_err(|_| "Planner stopped.")??;
    state.lock().unwrap().accept(id, result)
}

pub fn save(dir: &std::path::Path, plan: &Plan) -> Answer<String> {
    let Plan::Page { title, paragraphs } = plan else {
        return Err("No page draft.");
    };
    let file = format!(
        "Skydive-{}.txt",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "Clock unavailable.")?
            .as_millis()
    );
    let path = dir.join(&file);
    let text = format!("{title}\n\n{}\n", paragraphs.join("\n\n"));
    let err = "Could not save and verify the file in Documents.";
    let mut output = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)
        .map_err(|_| err)?;
    output.write_all(text.as_bytes()).map_err(|_| err)?;
    output.sync_all().map_err(|_| err)?;
    drop(output);
    if std::fs::read_to_string(path).map_err(|_| err)? != text {
        return Err(err);
    }
    Ok(format!("Saved and verified in Documents: {file}"))
}

#[tauri::command]
pub async fn apply_proposal(
    window: WebviewWindow,
    state: State<'_, Runtime>,
    id: u64,
    effect: String,
) -> Answer<String> {
    check(&window)?;
    if smoke_requested() {
        return Err("Effects are disabled during smoke tests.");
    }
    let (cfg, p) = {
        let mut s = state.lock().unwrap();
        (s.settings.clone(), s.consume(id, &effect)?)
    };
    let result = tauri::async_runtime::spawn_blocking(move || match (&p, effect.as_str()) {
        (Plan::Open { app }, "open") => launcher::submit(&format!("open {app}"), false),
        (Plan::Page { .. }, "save") => save(
            &window
                .path()
                .document_dir()
                .map_err(|_| "Documents unavailable.")?,
            &p,
        ),
        (Plan::Page { .. }, "create") => notion::create(&cfg.notion, &p),
        _ => Err("Action unavailable."),
    })
    .await
    .unwrap_or(Err(
        "Action interrupted. Check the destination before retrying.",
    ));
    state.lock().unwrap().issuing = false;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn make() -> Plan {
        Plan::Page {
            title: "Sample".into(),
            paragraphs: vec!["Step 1".into()],
        }
    }
    #[test]
    fn stale_and_replayed_effects_rejected() {
        let mut s = Workflow::new();
        s.begin(1).unwrap();
        s.begin(2).unwrap();
        assert!(s.accept(1, make()).is_err());
        s.accept(2, make()).unwrap();
        assert!(s.consume(2, "open").is_err());
        s.consume(2, "create").unwrap();
        assert!(s.consume(2, "create").is_err());
        assert!(s.begin(3).is_err());
    }
    #[test]
    fn save_reads_actual_file() {
        let root =
            std::env::temp_dir().join(format!("skydive-save-fixture-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        save(&root, &make()).unwrap();
        let path = std::fs::read_dir(&root)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "Sample\n\nStep 1\n");
        std::fs::remove_dir_all(root).unwrap();
    }
}
