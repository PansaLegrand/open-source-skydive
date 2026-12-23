//! Stdio unified Pi desktop worker relay (`DesktopWorkerRelay`, mirroring
//! `connectPi` in `apps/desktop/ui/pi-bridge.js`) and `FakeDesktop` window
//! surface (`TrackerSurface`) for `unified_worker_bench`.
use super::*;
use native::{
    input::TextInput, keys::KeyPress, FakeDesktop, InputActuator, SemanticAction, SemanticOp,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::{mpsc, oneshot};

fn resolve_node_bin() -> PathBuf {
    if let Some(explicit) = std::env::var_os("SKY_NODE_BIN") {
        let candidate = PathBuf::from(explicit);
        if candidate.is_file() {
            return candidate;
        }
    }
    let probe = |bin: &Path| -> bool {
        std::process::Command::new(bin)
            .args(["-e", "if (!Promise.withResolvers) process.exit(1);"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    let default_node = PathBuf::from("node");
    if probe(&default_node) {
        return default_node;
    }
    if let Some(home) = std::env::var_os("HOME") {
        let nvm_dir = PathBuf::from(home).join(".nvm/versions/node");
        if let Ok(entries) = std::fs::read_dir(nvm_dir) {
            let mut candidates: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("bin/node"))
                .filter(|p| p.is_file())
                .collect();
            candidates.sort();
            candidates.reverse();
            for candidate in candidates {
                if probe(&candidate) {
                    return candidate;
                }
            }
        }
    }
    default_node
}

/// Exact async mirror of `connectPi` (`apps/desktop/ui/pi-bridge.js`) driving
/// `benchmarks/agent/desktop-worker.mjs` against `Session::receive_pi`.
pub(super) struct DesktopWorkerRelay {
    rt: Runtime,
    node_bin: PathBuf,
    script_path: PathBuf,
    pub(super) workers_spawned: AtomicUsize,
    pub(super) worker_calls: AtomicUsize,
    pub(super) worker_aborts: AtomicUsize,
    pub(super) active: Mutex<HashMap<u64, oneshot::Sender<()>>>,
    handles: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

impl DesktopWorkerRelay {
    pub(super) fn new(rt: Runtime) -> Arc<Self> {
        let script_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../benchmarks/agent/desktop-worker.mjs");
        assert!(
            script_path.is_file(),
            "missing unified worker transport at {}",
            script_path.display()
        );
        Arc::new(Self {
            rt,
            node_bin: resolve_node_bin(),
            script_path,
            workers_spawned: AtomicUsize::new(0),
            worker_calls: AtomicUsize::new(0),
            worker_aborts: AtomicUsize::new(0),
            active: Mutex::new(HashMap::new()),
            handles: Mutex::new(Vec::new()),
        })
    }

    pub(super) fn retire_ticket(&self, ticket: u64) {
        if let Ok(mut map) = self.active.lock() {
            if let Some(cancel) = map.remove(&ticket) {
                self.worker_aborts.fetch_add(1, Ordering::Relaxed);
                let _ = cancel.send(());
            }
        }
    }

    pub(super) async fn join_all(&self) {
        let pending: Vec<_> = self
            .handles
            .lock()
            .map(|mut h| std::mem::take(&mut *h))
            .unwrap_or_default();
        for handle in pending {
            let _ = tokio::time::timeout(Duration::from_secs(5), handle).await;
        }
    }

    pub(super) fn emit_arc(this: &Arc<Self>, event: &'static str, payload: Value) -> Answer<()> {
        match event {
            "pi:start" => Self::spawn_worker_arc(this, payload),
            "pi:retire" => {
                if let Some(ticket) = payload.as_u64() {
                    this.retire_ticket(ticket);
                }
                Ok(())
            }
            _ => Err("Unexpected Pi transport event."),
        }
    }

    fn spawn_worker_arc(this: &Arc<Self>, payload: Value) -> Answer<()> {
        let ticket = payload["ticket"].as_u64().ok_or("Missing worker ticket.")?;
        let initial_turn = payload["turn"].as_u64().ok_or("Missing worker turn.")?;
        let start = json!({
            "task": payload["task"],
            "canInspect": payload["canInspect"],
            "canStep": payload["canStep"],
            "scope": payload["scope"],
            "functions": payload["functions"],
        });
        let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
        if let Ok(mut map) = this.active.lock() {
            for (_, old_cancel) in map.drain() {
                let _ = old_cancel.send(());
            }
            map.insert(ticket, cancel_tx);
        }
        this.workers_spawned.fetch_add(1, Ordering::Relaxed);

        let relay = Arc::clone(this);
        let join = tokio::spawn(async move {
            let mut child = Command::new(&relay.node_bin)
                .arg(&relay.script_path)
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap_or_default())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("failed to spawn desktop-worker.mjs");
            let mut stdin = child.stdin.take().expect("worker stdin");
            let stdout = child.stdout.take().expect("worker stdout");
            let (line_tx, mut line_rx) = mpsc::unbounded_channel::<String>();
            std::thread::spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines() {
                    match line {
                        Ok(text) => {
                            if line_tx.send(text).is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            });

            let write_msg = |pipe: &mut std::process::ChildStdin, body: &str| -> bool {
                pipe.write_all(body.as_bytes()).is_ok() && pipe.flush().is_ok()
            };

            let start_line = format!("{}\n", json!({ "start": start }));
            if !write_msg(&mut stdin, &start_line) {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }

            let mut turn = initial_turn;
            let mut seq: u32 = 0;

            loop {
                let line = tokio::select! {
                    biased;
                    _ = &mut cancel_rx => {
                        let _ = write_msg(&mut stdin, "{\"abort\":true}\n");
                        break;
                    }
                    next = line_rx.recv() => match next {
                        Some(line) => line,
                        None => break,
                    }
                };
                if line.trim().is_empty() {
                    continue;
                }
                let Ok(envelope) = serde_json::from_str::<Value>(&line) else {
                    break;
                };
                if envelope["failed"] == true {
                    let _ =
                        lock_session(&relay.rt).receive_pi(turn, ticket, seq, pi::Call::Abort {});
                    break;
                }
                let raw_call = &envelope["call"];
                let is_await_step = raw_call["op"] == "await_step";
                let is_await_goal = raw_call["op"] == "await_goal";
                let is_await_tools = raw_call["op"] == "await_tools";
                let is_finish = raw_call["op"] == "finish";
                let Ok(call) = serde_json::from_value::<pi::Call>(raw_call.clone()) else {
                    break;
                };
                relay.worker_calls.fetch_add(1, Ordering::Relaxed);
                let current_seq = seq;
                seq += 1;
                let rx = match lock_session(&relay.rt).receive_pi(turn, ticket, current_seq, call) {
                    Ok(rx) => rx,
                    Err(_) => {
                        let _ = write_msg(&mut stdin, "{\"abort\":true}\n");
                        break;
                    }
                };
                let reply = tokio::select! {
                    biased;
                    _ = &mut cancel_rx => {
                        let _ = write_msg(&mut stdin, "{\"abort\":true}\n");
                        break;
                    }
                    res = rx => match res {
                        Ok(reply) => reply,
                        Err(_) => {
                            let _ = write_msg(&mut stdin, "{\"abort\":true}\n");
                            break;
                        }
                    }
                };
                match &reply {
                    pi::Reply::Verified {
                        turn: next_turn, ..
                    } if is_await_step => {
                        turn = *next_turn;
                    }
                    pi::Reply::Granted {
                        turn: next_turn, ..
                    } if is_await_goal || is_await_tools => {
                        turn = *next_turn;
                    }
                    _ => {}
                }
                let reply_line = format!("{}\n", json!({ "reply": reply }));
                if !write_msg(&mut stdin, &reply_line) {
                    break;
                }
                if is_finish {
                    break;
                }
            }
            drop(stdin);
            let _ = tokio::task::spawn_blocking(move || {
                let deadline = Instant::now() + Duration::from_secs(3);
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) if Instant::now() < deadline => {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        _ => {
                            let _ = child.kill();
                            let _ = child.wait();
                            break;
                        }
                    }
                }
            })
            .await;
            if let Ok(mut map) = relay.active.lock() {
                map.remove(&ticket);
            }
        });
        if let Ok(mut handles) = this.handles.lock() {
            handles.push(join);
        }
        Ok(())
    }
}

pub(super) struct TrackerSurface {
    pub(super) window: WindowInfo,
    pub(super) fake: FakeDesktop,
    pub(super) status_tab_selected: bool,
    pub(super) modal_open: bool,
    pub(super) inject_modal_before_next_field_focus: bool,
    pub(super) modal_dismissed_count: usize,
    focused_field: Option<String>,
    select_all_armed: bool,
    pub(super) log_entry_text: String,
    pub(super) permits_issued: usize,
}

impl TrackerSurface {
    pub(super) fn new() -> Self {
        let window = WindowInfo {
            id: 840,
            pid: 9840,
            app_name: "Release Tracker".into(),
            title: "Release Tracker".into(),
            bounds: Rect {
                x: 80.,
                y: 50.,
                width: 1080.,
                height: 740.,
            },
            is_focused: true,
        };
        let mut surface = Self {
            window,
            fake: FakeDesktop::default(),
            status_tab_selected: false,
            modal_open: false,
            inject_modal_before_next_field_focus: false,
            modal_dismissed_count: 0,
            focused_field: None,
            select_all_armed: false,
            log_entry_text: String::new(),
            permits_issued: 0,
        };
        surface.sync_observation(1);
        surface
    }

    fn build_elements(&self) -> Vec<native::UiElement> {
        let mut elements = vec![
            native::UiElement {
                id: "ax:tab-overview".into(),
                role: "AXTab".into(),
                label: "Overview".into(),
                value: None,
                bounds: Rect {
                    x: 110.,
                    y: 92.,
                    width: 120.,
                    height: 32.,
                },
                enabled: true,
            },
            native::UiElement {
                id: "ax:tab-log".into(),
                role: "AXTab".into(),
                label: "Status Log".into(),
                value: None,
                bounds: Rect {
                    x: 242.,
                    y: 92.,
                    width: 132.,
                    height: 32.,
                },
                enabled: true,
            },
        ];
        if self.modal_open {
            elements.push(native::UiElement {
                id: "ax:dialog-dismiss".into(),
                role: "AXButton".into(),
                label: "Dismiss sync warning".into(),
                value: None,
                bounds: Rect {
                    x: 420.,
                    y: 320.,
                    width: 220.,
                    height: 38.,
                },
                enabled: true,
            });
        } else if self.status_tab_selected {
            elements.extend([
                native::UiElement {
                    id: "ax:log-entry".into(),
                    role: "AXTextArea".into(),
                    label: "Log Entry".into(),
                    value: None,
                    bounds: Rect {
                        x: 110.,
                        y: 156.,
                        width: 780.,
                        height: 220.,
                    },
                    enabled: true,
                },
                native::UiElement {
                    id: "ax:clear-log".into(),
                    role: "AXButton".into(),
                    label: "Clear log entry".into(),
                    value: None,
                    bounds: Rect {
                        x: 110.,
                        y: 396.,
                        width: 152.,
                        height: 32.,
                    },
                    enabled: true,
                },
            ]);
        }
        elements
    }

    pub(super) fn current_revision(&self) -> u64 {
        let scope = Scope::from(&self.window);
        self.fake
            .backend
            .observations
            .iter()
            .find(|o| Scope::from(&o.window) == scope)
            .map_or(1, |o| o.revision)
    }

    pub(super) fn sync_observation(&mut self, min_revision: u64) -> WindowObservation {
        let rev = self.current_revision().max(min_revision);
        let obs = WindowObservation {
            window: self.window.clone(),
            revision: rev,
            captured_at_ms: rev * 100,
            elements: self.build_elements(),
            cursor: None,
            semantic_available: true,
        };
        let scope = Scope::from(&self.window);
        if let Some(existing) = self
            .fake
            .backend
            .observations
            .iter_mut()
            .find(|o| Scope::from(&o.window) == scope)
        {
            *existing = obs.clone();
        } else {
            self.fake.backend.observations.push(obs.clone());
        }
        let state = self.fake.state.entry(scope).or_default();
        state.values.insert(
            "ax:tab-overview".into(),
            f64::from(!self.status_tab_selected),
        );
        state
            .values
            .insert("ax:tab-log".into(), f64::from(self.status_tab_selected));
        if self.modal_open {
            state.values.insert("ax:dialog-dismiss".into(), 0.0);
        }
        if self.status_tab_selected && !self.modal_open {
            state.values.insert("ax:clear-log".into(), 0.0);
        }
        obs
    }

    pub(super) fn attach_to_session(&mut self, session: &mut Session) {
        let obs = self.sync_observation(1);
        launch::attach_window_observation(session, obs);
    }

    /// Execute one window primitive through `Session::controller` (`ActionPermit`)
    /// and `FakeDesktop::execute`. Returns `Ok(Ok(receipt))` when verified, or
    /// `Ok(Err(pre_dispatch_miss_reason))` when an unexpected modal dialog occluded
    /// the target control before any permit was armed (`ControllerState::Idle`).
    pub(super) fn dispatch_window_tool(
        &mut self,
        session: &mut Session,
        task: &window_task::Task,
        tool: &agent::WindowTool,
    ) -> Answer<Result<String, &'static str>> {
        if self.inject_modal_before_next_field_focus
            && matches!(
                tool,
                agent::WindowTool::FocusField { element_id }
                    | agent::WindowTool::Press { element_id }
                    if element_id == "ax:log-entry"
            )
        {
            self.inject_modal_before_next_field_focus = false;
            self.modal_open = true;
            let next_rev = self.current_revision() + 1;
            let fresh = self.sync_observation(next_rev);
            session.target.last_observation = Some(fresh);
        }

        let obs = self.sync_observation(self.current_revision());
        let find_el = |id: &str| obs.elements.iter().find(|e| e.id == id).cloned();

        let (op, summary) = match tool {
            agent::WindowTool::SelectTab { element_id } => {
                let Some(el) = find_el(element_id) else {
                    return Ok(Err("Target tab is not available in the current view."));
                };
                let before_state =
                    i64::from(element_id == "ax:tab-log" && self.status_tab_selected);
                (
                    SemanticOp::InvokeElement {
                        element_id: el.id,
                        role: el.role,
                        label: el.label.clone(),
                        bounds: el.bounds,
                        before_state,
                    },
                    format!("Verified Select tab “{}”.", el.label),
                )
            }
            agent::WindowTool::Press { element_id } => {
                let Some(el) = find_el(element_id) else {
                    return Ok(Err("Target button is blocked or no longer visible."));
                };
                let label = el.label.clone();
                (SemanticOp::Press(el), format!("Verified Click “{label}”."))
            }
            agent::WindowTool::FocusField { element_id } => {
                let Some(el) = find_el(element_id) else {
                    return Ok(Err(
                        "Target field is occluded by an active warning dialog in this window.",
                    ));
                };
                let label = el.label.clone();
                (
                    SemanticOp::FocusField(el),
                    format!("Verified Focus “{label}”."),
                )
            }
            agent::WindowTool::PressKey { key, modifiers } => {
                let parsed = KeyPress::parse(key, modifiers)?;
                let chord = parsed.display_chord();
                (
                    SemanticOp::PressKey(parsed),
                    format!("Verified Press {chord}."),
                )
            }
            agent::WindowTool::TypeText { text, submit } => {
                if self.modal_open || self.focused_field.as_deref() != Some("ax:log-entry") {
                    return Ok(Err("No editable field is focused in the active window."));
                }
                let parsed = TextInput::parse(text, *submit)?;
                let chars = parsed.text.chars().count();
                (
                    SemanticOp::TypeText(parsed),
                    format!("Verified Type {chars} characters."),
                )
            }
            _ => return Err("Unsupported window primitive in tracker qualification."),
        };

        task.check_dispatch(tool, &self.window, &op)?;
        let rev = obs.revision;
        let action_id = session.alloc_id();
        let view = View {
            window: self.window.id,
            revision: rev,
            target: action_id,
        };
        let ticket = session
            .controller
            .arm_action(
                action_id,
                Mode::Act,
                view,
                1,
                SemanticAction {
                    window: self.window.clone(),
                    op,
                },
            )
            .ok_or("Controller refused to arm window action.")?;
        let permit = session
            .controller
            .authorize(ticket, view)
            .map_err(|_| "Controller refused to authorize window permit.")?;
        let readback = self.fake.execute(permit)?;
        assert_eq!(readback, Some(1));
        let decision = session.controller.observe(
            action_id,
            View {
                revision: rev + 1,
                ..view
            },
            readback,
        );
        assert_eq!(decision, Decision::Verified);
        self.permits_issued += 1;

        match tool {
            agent::WindowTool::SelectTab { element_id } if element_id == "ax:tab-log" => {
                self.status_tab_selected = true;
            }
            agent::WindowTool::Press { element_id } if element_id == "ax:dialog-dismiss" => {
                self.modal_open = false;
                self.modal_dismissed_count += 1;
            }
            agent::WindowTool::Press { element_id } if element_id == "ax:clear-log" => {
                self.log_entry_text.clear();
                self.select_all_armed = false;
            }
            agent::WindowTool::FocusField { element_id } => {
                self.focused_field = Some(element_id.clone());
                self.select_all_armed = false;
            }
            agent::WindowTool::PressKey { key, modifiers } => {
                if key.eq_ignore_ascii_case("a")
                    && modifiers
                        .iter()
                        .any(|m| m.eq_ignore_ascii_case("cmd") || m.eq_ignore_ascii_case("ctrl"))
                {
                    self.select_all_armed = true;
                } else if (key.eq_ignore_ascii_case("backspace")
                    || key.eq_ignore_ascii_case("delete"))
                    && self.select_all_armed
                {
                    self.log_entry_text.clear();
                    self.select_all_armed = false;
                }
            }
            agent::WindowTool::TypeText { text, .. } => {
                if self.select_all_armed {
                    self.log_entry_text.clear();
                    self.select_all_armed = false;
                }
                self.log_entry_text.push_str(text);
            }
            _ => {}
        }

        let refreshed = self.sync_observation(rev + 1);
        session.target.last_observation = Some(refreshed);
        Ok(Ok(summary))
    }
}
