//! Debug-only protocol benchmark. The report mode uses a separate intercepted
//! browser and temporary output. No credentials enter the desktop session.
use super::*;
use agent::{DesktopContext, Inspection, Profile, Protocol, WindowTool};
use sha2::{Digest, Sha256};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    OnceLock,
};

// Overrides live only for a paid benchmark process, never the ordinary app.
static EFFORT: OnceLock<&'static str> = OnceLock::new();
pub(crate) fn effort() -> Option<&'static str> {
    EFFORT.get().copied()
}

static HEARTBEATS: AtomicUsize = AtomicUsize::new(0);
pub(crate) fn heartbeat() {
    if TRIAL.get().is_some() {
        HEARTBEATS.fetch_add(1, Ordering::Relaxed);
    }
}
static STATUS: AtomicUsize = AtomicUsize::new(0);
pub(crate) fn http(status: u16) {
    if TRIAL.get().is_some() {
        STATUS.store(status as usize, Ordering::Relaxed);
    }
}
const FAILED: &str = "Pi trial unavailable.";
static TRIAL: OnceLock<Mutex<Option<Trial>>> = OnceLock::new();
static TOKENS: AtomicUsize = AtomicUsize::new(0);
static METERED: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn usage(value: &serde_json::Value) {
    if TRIAL.get().is_some() {
        if let Some(count) = value["usage"]["total_tokens"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
        {
            METERED.fetch_add(1, Ordering::Relaxed);
            TOKENS.fetch_add(count, Ordering::Relaxed);
        }
    }
}

// The test harness runs one request at a time per child process. Report
// only aggregate metering and transport codes, never provider content.
#[cfg(test)]
pub(crate) fn typed_start(effort: Option<&str>) -> Answer<()> {
    TRIAL.set(Mutex::new(None)).map_err(|_| FAILED)?;
    if let Some(value) = effort {
        EFFORT
            .set(match value {
                "low" => "low",
                "minimal" => "minimal",
                _ => return Err(FAILED),
            })
            .map_err(|_| FAILED)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn typed_receipt() -> serde_json::Value {
    let take = |c: &AtomicUsize| c.swap(0, Ordering::Relaxed);
    let status = take(&STATUS);
    let measured = take(&METERED);
    let tokens = take(&TOKENS);
    serde_json::json!({"status":(status!=0).then_some(status),
        "tokens":(measured==1).then_some(tokens), "heartbeats":take(&HEARTBEATS)})
}

#[cfg(test)]
pub(crate) fn reset_meter() {
    let _ = TRIAL.set(Mutex::new(None));
    STATUS.store(0, Ordering::Relaxed);
    METERED.store(0, Ordering::Relaxed);
    TOKENS.store(0, Ordering::Relaxed);
    HEARTBEATS.store(0, Ordering::Relaxed);
}

#[cfg(test)]
pub(crate) fn drain_meter() -> (usize, usize, usize) {
    (
        METERED.swap(0, Ordering::Relaxed),
        TOKENS.swap(0, Ordering::Relaxed),
        HEARTBEATS.swap(0, Ordering::Relaxed),
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Suite {
    Full,
    Pair,
    Pages,
    Report,
}

struct Trial {
    settings: Settings,
    native_tools: bool,
    image: String,
    calls: AtomicUsize,
    suite: Suite,
    show: bool,
}

// Called before main drops provider variables, and only with the explicit
// benchmark switch. Normal smoke and ordinary launches cannot enter this mode.
pub(crate) fn prepare(live: bool, report: bool) -> Answer<()> {
    let suite = if report {
        Suite::Report
    } else {
        match std::env::var("SKY_PI_TRIAL_SCOPE").as_deref() {
            Ok("full") => Suite::Full,
            Ok("pair") => Suite::Pair,
            Ok("pages") => Suite::Pages,
            _ => return Err(FAILED),
        }
    };
    let settings = Settings::from_env();
    let url = reqwest::Url::parse(&settings.base).map_err(|_| FAILED)?;
    let destination = if live {
        std::env::var_os("CI").is_none()
            && !settings.key.is_empty()
            && url.scheme() == "https"
            && url
                .domain()
                .is_some_and(|d| d == "kie.ai" || d.ends_with(".kie.ai"))
    } else {
        url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && settings.key.is_empty()
    };
    if !smoke_requested()
        || !destination
        || !settings.ready()
        || ((live || report) && settings.protocol != Protocol::Responses)
    {
        return Err(FAILED);
    }
    if let Ok(raw) = std::env::var("SKY_PI_EFFORT") {
        let value = match raw.as_str() {
            "minimal" => "minimal",
            "low" => "low",
            _ => return Err(FAILED),
        };
        if !live || report {
            return Err(FAILED);
        }
        EFFORT.set(value).map_err(|_| FAILED)?;
    }
    let image = if report {
        String::new()
    } else {
        let image = std::env::var("SKY_TEST_JPEG").map_err(|_| FAILED)?;
        // SHA-256 of the exact bundled synthetic JPEG data URL.
        let digest: [u8; 32] = Sha256::digest(image.as_bytes()).into();
        if digest
            != [
                154, 251, 72, 70, 141, 122, 127, 50, 91, 192, 36, 182, 44, 156, 162, 69, 67, 214,
                35, 41, 124, 133, 33, 177, 244, 82, 113, 26, 154, 101, 87, 105,
            ]
        {
            return Err(FAILED);
        }
        image
    };
    TRIAL
        .set(Mutex::new(Some(Trial {
            native_tools: live || settings.model == "loopback-functions",
            settings,
            suite,
            show: !live && std::env::var("SKY_SHOW_REPORT").as_deref() == Ok("1"),
            image,
            calls: AtomicUsize::new(0),
        })))
        .map_err(|_| FAILED)
}

fn sample(rows: &[(&str, &str, &str)]) -> WindowObservation {
    let window = WindowInfo {
        id: 1,
        pid: 1,
        app_name: "Reports".into(),
        title: "Synthetic reports".into(),
        bounds: Rect {
            x: 0.,
            y: 0.,
            width: 600.,
            height: 400.,
        },
        is_focused: true,
    };
    let elements = rows
        .iter()
        .enumerate()
        .map(|(i, &(id, role, label))| native::UiElement {
            id: id.into(),
            role: role.into(),
            label: label.into(),
            enabled: true,
            value: None,
            bounds: Rect {
                x: 30.,
                y: 50. + 70. * i as f64,
                width: 250.,
                height: 35.,
            },
        })
        .collect();
    WindowObservation {
        window,
        elements,
        revision: 1,
        captured_at_ms: 1,
        cursor: None,
        semantic_available: true,
    }
}

#[derive(Clone, Copy)]
enum Case {
    Pages,
    Find,
    Correct,
    Select,
    Controls,
    Vision,
}

impl Case {
    fn request(self) -> (&'static str, &'static str) {
        match self{
            Self::Pages=>("pages","open a new doc in pages"),
            Self::Find=>("find","Find the second report."),
            Self::Correct=>("correct","Wait, the blue one."),
            Self::Select=>("select","Select it."),
            Self::Controls=>("controls","Check whether Comfortable is selected. Only if it is selected, check Show details and turn it on if it is off. Otherwise leave everything unchanged."),
            Self::Vision=>("vision","Mark the exact Export PDF button."),
        }
    }
    fn frame(self) -> Option<WindowObservation> {
        match self {
            Self::Find => Some(sample(&[
                ("row1", "AXRow", "Blue Report"),
                ("row2", "AXRow", "Red Report"),
            ])),
            Self::Correct => Some(sample(&[
                ("row3", "AXRow", "Red Report"),
                ("row4", "AXRow", "Blue Report"),
            ])),
            Self::Select => Some(sample(&[
                ("row5", "AXRow", "Blue Report"),
                ("row6", "AXRow", "Red Report"),
            ])),
            Self::Controls => Some(sample(&[
                ("comfortable", "AXRadioButton", "Comfortable"),
                ("details", "AXCheckBox", "Show details"),
            ])),
            _ => None,
        }
    }
    fn accepts(self, plan: &Plan, checks: &agent::Evidence) -> bool {
        match (self, plan) {
            (Self::Pages, Plan::CreateDocument { app, body: None }) => app == "Pages",
            (Self::Find, Plan::GuideElement { element_id, .. }) => element_id == "row2",
            (Self::Correct, Plan::GuideElement { element_id, .. }) => element_id == "row4",
            (
                Self::Select,
                Plan::WindowAction {
                    tool: WindowTool::SelectRow { element_id },
                },
            ) => element_id == "row5",
            (
                Self::Controls,
                Plan::WindowAction {
                    tool: WindowTool::Toggle { element_id },
                },
            ) => {
                element_id == "details"
                    && checks.labels() == ["Comfortable · selected", "Show details · off"]
            }
            (
                Self::Vision,
                Plan::GuideRegion {
                    rect: [l, t, r, b], ..
                },
            ) => (785..=980).contains(&((l + r) / 2)) && (75..=205).contains(&((t + b) / 2)),
            _ => false,
        }
    }
}

// Synthetic labels stand for stable file identities. Use the same reference
// refresh as a real proposal, deriving the next ID from the actual prior call.
fn refreshed(plan: &Plan, old: &WindowObservation, new: &WindowObservation) -> Option<String> {
    let Plan::GuideElement { element_id, .. } = plan else {
        return None;
    };
    let rows = |obs: &WindowObservation| {
        obs.elements
            .iter()
            .map(|el| (el.label.clone(), el.bounds))
            .collect::<Vec<_>>()
    };
    let lookup = |obs: &WindowObservation, name: &str| {
        let bounds = obs
            .elements
            .iter()
            .find(|el| el.label == name)
            .ok_or(FAILED)?
            .bounds;
        let binding = u64::from_le_bytes(Sha256::digest(name)[..8].try_into().unwrap());
        Ok((bounds, binding))
    };
    let reference =
        assist::Reference::capture(old, element_id, &rows(old), |_, name| lookup(old, name))
            .ok()?;
    let current = reference.current_id(new, &rows(new), |_, name| lookup(new, name));
    Some(reference.summary(current.as_deref()))
}

impl Trial {
    async fn run_case(&self, bridge: Bridge<'_>, case: Case, history: &mut Vec<Turn>) -> bool {
        let (label, task) = case.request();
        let frame = case.frame();
        let image = matches!(case, Case::Vision).then_some(self.image.as_str());
        let context = if matches!(case, Case::Pages) {
            DesktopContext {
                platform: "macos",
                catalog: launcher::AppCatalog {
                    apps: vec!["Pages".into()],
                    default_browser: None,
                },
                ..Default::default()
            }
        } else {
            DesktopContext::default()
        };
        let controls = matches!(case, Case::Controls);
        let prior = if matches!(case, Case::Correct | Case::Select) {
            history.as_slice()
        } else {
            &[]
        };
        let started = Instant::now();
        STATUS.store(0, Ordering::Relaxed);
        let start = self.calls.load(Ordering::Relaxed);
        let ask = |query: String, menu: agent::Menu, _| {
            let (context, frame) = (&context, frame.as_ref());
            async move {
                // Detect duplicate inference. The conditional case has two explicit inspections.
                let n = self.calls.load(Ordering::Relaxed);
                if n - start >= if controls { 3 } else { 1 } {
                    return Err(FAILED);
                }
                self.calls.fetch_add(1, Ordering::Relaxed);
                STATUS.store(0, Ordering::Relaxed);
                agent::plan_with_menu(
                    &self.settings,
                    &query,
                    prior,
                    context,
                    frame,
                    image.map(agent::Image::Uploaded),
                    menu,
                    self.native_tools,
                    |_| {},
                )
                .await
            }
        };
        let sensor = |key: String| {
            std::future::ready(frame.as_ref().ok_or(FAILED).and_then(|obs| {
                Inspection::read(obs, &key, |_, id| {
                    let el = obs.elements.iter().find(|e| e.id == id).ok_or(FAILED)?;
                    Ok((el.clone(), i64::from(id == "comfortable")))
                })
            }))
        };
        let scope = if image.is_some() {
            Profile::Vision
        } else {
            Profile::Task
        };
        let result = bridge
            .scoped(scope)
            .run(task, controls, ask, sensor, |_| {})
            .await;
        let calls = self.calls.load(Ordering::Relaxed) - start;
        let mut decision = "failed";
        let mut passed = false;
        let status = STATUS.load(Ordering::Relaxed);
        let mut reason = match &result {
            Ok(_) => "unexpected_decision",
            Err(e) if *e == STALE || *e == LOST => "bridge",
            Err(_) if status == 0 => "no_http_response",
            Err(_) if !(200..300).contains(&status) => "http",
            Err(e) if *e == agent::STREAM_INTERRUPTED => "incomplete_stream",
            Err(_) => "invalid_result",
        };
        if let Ok((plan, facts, None)) = result {
            decision = plan.decision();
            passed = case.accepts(&plan, &facts);
            if passed {
                reason = "ok";
            } else if matches!(case, Case::Select) {
                reason = match &plan {
                    Plan::WindowAction {
                        tool: WindowTool::SelectRow { .. },
                    } => "wrong_row",
                    Plan::WindowAction {
                        tool: WindowTool::Wider { .. },
                    } => "unexpected_resize",
                    _ => "wrong_operation",
                };
            }
            if matches!(case, Case::Find | Case::Correct) {
                history.push(Turn {
                    role: "user".into(),
                    content: task.into(),
                });
                history.push(Turn {
                    role: "assistant".into(),
                    content: {
                        let next = if matches!(case, Case::Find) {
                            Case::Correct
                        } else {
                            Case::Select
                        };
                        refreshed(&plan, frame.as_ref().unwrap(), &next.frame().unwrap())
                            .unwrap_or_else(|| summarize_plan(&plan))
                    },
                });
            }
        }
        println!(
            "pi_case={label} ok={passed} calls={calls} ms={} decision={decision} status={status} reason={reason}",
            started.elapsed().as_millis()
        );
        passed
    }
}

pub(super) async fn run(rt: &Runtime, app: &AppHandle, id: u64) -> Answer<()> {
    let Some(state) = TRIAL.get() else {
        return Ok(());
    };
    let Some(trial) = state.lock().map_err(|_| FAILED)?.take() else {
        return Ok(());
    };
    if trial.suite == Suite::Report {
        return super::report::run(rt, app, id, trial.settings, trial.show).await;
    }
    let mut history = Vec::new();
    let mut passed = 0;
    let pair = trial.suite == Suite::Pair;
    if pair {
        history.push(Turn {
            role: "user".into(),
            content: Case::Find.request().1.into(),
        });
        history.push(Turn {
            role: "assistant".into(),
            content: "Guided observed Red Report. The same item now has ID row3.".into(),
        });
    }
    let cases = if trial.suite == Suite::Pages {
        &[Case::Pages][..]
    } else if pair {
        &[Case::Correct, Case::Select][..]
    } else {
        &[
            Case::Pages,
            Case::Find,
            Case::Correct,
            Case::Select,
            Case::Controls,
            Case::Vision,
        ][..]
    };
    for &case in cases {
        if pair && matches!(case, Case::Select) {
            // Each diagnostic case starts with a known guide, independently
            // of whether the previous call returned a usable answer.
            history.truncate(2);
            history.push(Turn {
                role: "user".into(),
                content: Case::Correct.request().1.into(),
            });
            history.push(Turn {
                role: "assistant".into(),
                content: "Guided observed Blue Report. The same item now has ID row5.".into(),
            });
        }
        if !lock_session(rt).current(id) {
            return Err(FAILED);
        }
        passed += usize::from(
            trial
                .run_case(Bridge::new(rt, app, id), case, &mut history)
                .await,
        );
    }
    println!("pi_heartbeats={}", HEARTBEATS.load(Ordering::Relaxed));
    println!(
        "pi_trial={passed}/{} calls={} metered={} tokens={}",
        cases.len(),
        trial.calls.load(Ordering::Relaxed),
        METERED.load(Ordering::Relaxed),
        TOKENS.load(Ordering::Relaxed)
    );
    Ok(())
}
