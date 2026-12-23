//! Disposable, effects-isolated benchmark. The chooser is simulated;
//! the controller, writer, save receipt and one-shot guards are real.
use super::*;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
const INVALID: &str = "Rejected synthetic workflow.";

#[derive(Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Route {
        task: String,
        menu: agent::Menu,
    },
    Read {
        task: String,
        review: u64,
        source: String,
        surface: Option<Surface>,
        menu: agent::Menu,
    },
    Draft {
        id: u64,
        title: String,
    },
    Save {
        id: u64,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Surface {
    pid: u32,
    token: String,
}

impl Surface {
    // A separate, explicitly local probe. No real window text can reach
    // a provider or diagnostic unless it matches every synthetic byte.
    fn read(&self, expected: &str) -> Answer<String> {
        if std::env::var("SKY_TYPED_MODE").as_deref() != Ok("offline")
            || self.pid <= 1
            || self.token.len() != 32
            || !self.token.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(INVALID);
        }
        let prefix = format!("Skydive source {}", self.token);
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            let windows = native::list_windows();
            let mut matches = windows
                .iter()
                .filter(|w| w.pid == self.pid && w.title.starts_with(&prefix));
            if let Some(target) = matches.next().filter(|_| matches.next().is_none()) {
                let text = native::document_excerpt(target)?;
                if text != expected {
                    return Err(INVALID);
                }
                return Ok(text);
            }
            std::thread::sleep(Duration::from_millis(75));
        }
        Err(INVALID)
    }
}

fn sample() -> WindowObservation {
    WindowObservation {
        window: WindowInfo {
            id: 99,
            pid: 88,
            title: "Workspace".into(),
            app_name: "Chrome".into(),
            is_focused: true,
            bounds: Rect {
                x: 10.,
                y: 10.,
                width: 980.,
                height: 650.,
            },
        },
        revision: 1,
        captured_at_ms: 1,
        cursor: None,
        semantic_available: true,
        elements: ["Home", "Search", "Zoom", "Refresh", "Help", "Layout"]
            .iter()
            .enumerate()
            .map(|(i, label)| native::UiElement {
                id: format!("control-{i}"),
                label: label.to_string(),
                role: "AXButton".into(),
                enabled: true,
                value: Some("NEVER_SHARE_FIELD_VALUE".into()),
                bounds: Rect {
                    x: 40.,
                    y: 160. + i as f64 * 45.,
                    width: 120.,
                    height: 30.,
                },
            })
            .collect(),
    }
}

fn begin(s: &mut Session) -> Answer<TurnScope> {
    let id = s.begin_turn()?;
    s.execution.in_flight = Some((id, tokio::spawn(async {}).abort_handle()));
    Ok(request(id))
}

async fn exchange(rt: &Runtime, settings: &Arc<Settings>, input: Input) -> Answer<Value> {
    match input {
        Input::Route { task, menu } => {
            let day = time::Date::from_calendar_date(2026, time::Month::December, 17).ok();
            let view = sample();
            view.check_disclosure()?;
            if vision::local_offer(&view, agent::Profile::Task) {
                return Err(INVALID);
            }
            let mut scope = {
                let mut s = lock_session(rt);
                s.stop_all();
                s.target = Default::default();
                s.history.clear();
                s.target.selected_window = Some(Scope::from(&view.window));
                s.target.last_observation = Some(view.clone());
                begin(&mut s)?
            };
            scope.request_date = day;
            menu.verify(agent::Profile::Task, 0, false, false, true)?;
            let ctx = agent::DesktopContext {
                platform: "macos",
                request_date: day,
                catalog: launcher::AppCatalog {
                    apps: vec![
                        "Chrome".into(),
                        "Pages".into(),
                        "TextEdit".into(),
                        "Microsoft Word".into(),
                        "Mail".into(),
                    ],
                    default_browser: Some("Chrome".into()),
                },
                ..Default::default()
            };
            let plan = agent::plan_with_menu(
                settings,
                &task,
                &[],
                &ctx,
                Some(&view),
                None,
                menu,
                true,
                |_| {},
            )
            .await?;
            if !matches!(
                plan,
                Plan::ReadWindow {
                    source: agent::SourceKind::Excerpt
                }
            ) {
                return Ok(json!({"unexpected":plan.decision()}));
            }
            let reply = finish(
                rt,
                scope,
                task,
                Ok(Outcome {
                    fresh_obs: Some(view),
                    ..completed(plan)
                }),
            )?;
            if reply.automatic != Some(routine::Automatic::Consent)
                || !matches!(
                    reply.review.as_ref().map(|card| card.kind),
                    Some(Kind::Excerpt)
                )
            {
                return Err(INVALID);
            }
            Ok(json!(reply))
        }
        Input::Read {
            task,
            review,
            source,
            surface,
            menu,
        } => {
            let scope = {
                let mut s = lock_session(rt);
                let pending = consent::take(&mut s, review, &task)?;
                if pending.kind != Kind::Excerpt || s.scope() != Some(Scope::from(&sample().window))
                {
                    return Err(INVALID);
                }
                let mut scope = begin(&mut s)?;
                scope.kind = Some(Kind::Excerpt);
                scope.contextual = false;
                scope.reading = true;
                scope.request_date = pending.request_date;
                scope
            };
            let source = match surface {
                Some(window) => window.read(&source)?,
                None => source,
            };
            let (plan, evidence) =
                agent::source::answer(settings, menu, &task, &source, scope.request_date).await?;
            let supported = !evidence.quotes.is_empty();
            let reply = finish(
                rt,
                scope,
                task,
                Ok(Outcome {
                    source_evidence: Some(evidence),
                    fresh_obs: Some(sample()),
                    ..completed(plan)
                }),
            )?;
            let mut s = lock_session(rt);
            if reply.automatic.is_some()
                || s.reviews.copy.is_some()
                || s.reviews.pending_action.is_some()
                || !s.history.is_empty()
                || s.reviews.transfer.is_some() != supported
                || s.reviews.image_answer.is_some() != supported
            {
                return Err(INVALID);
            }
            if !supported && s.draft_image_answer(reply.id, "Draft".into()).is_ok() {
                return Err(INVALID);
            }
            Ok(json!(reply))
        }
        Input::Draft { id, title } => {
            let draft = lock_session(rt).draft_image_answer(id, title)?;
            Ok(json!(draft))
        }
        Input::Save { id } => {
            let folder = tempfile::tempdir().map_err(|_| INVALID)?;
            let name = copies::benchmark_save(rt, id, folder.path().into())?;
            if copies::benchmark_save(rt, id, folder.path().into()).is_ok() {
                return Err(INVALID);
            }
            let bytes = std::fs::read(folder.path().join(&name)).map_err(|_| INVALID)?;
            if bytes.len() > 512 * 1024 {
                return Err(INVALID);
            }
            Ok(json!({"bytes":native::encode_base64(&bytes)}))
        }
    }
}

#[tokio::test]
#[ignore = "Run only through npm run bench:workflows. Synthetic source text and disposable DOCX output."]
async fn source_documents() {
    let settings = Arc::new(agent::typed::test_profile());
    let rt = build_runtime();
    lock_session(&rt).settings = Arc::clone(&settings);
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        assert!(line.len() < 20000);
        let request: Input = serde_json::from_str(&line).expect("Invalid synthetic turn");
        let result = exchange(&rt, &settings, request).await;
        let mut status = pi::trial::typed_receipt();
        status["result"] = json!(result.ok());
        println!("WORKFLOW {status}");
        io::stdout().flush().unwrap();
    }
}
