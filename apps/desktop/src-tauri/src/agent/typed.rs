//! Test-only stdin bridge for the core text diagnostic. No Runtime, app
//! inventory, media, platform driver, or action permit enters this process.
use super::*;
use crate::native::{Rect, UiElement, WindowInfo};
use std::io::{self, BufRead, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    task: String,
    os: String,
    menu: Menu,
    #[serde(default)]
    history: Vec<Turn>,
    window: Option<String>,
    elements: Vec<(String, String, String)>,
}

impl Input {
    fn frame(&self) -> Option<WindowObservation> {
        let window = WindowInfo {
            id: 10,
            pid: 90,
            title: "Workshop".into(),
            app_name: self.window.clone()?,
            bounds: Rect {
                x: 10.,
                y: 20.,
                width: 900.,
                height: 600.,
            },
            is_focused: true,
        };
        let elements = self
            .elements
            .iter()
            .enumerate()
            .map(|(i, (id, role, label))| UiElement {
                id: id.clone(),
                role: role.clone(),
                label: label.clone(),
                enabled: true,
                value: Some("NEVER_SHARE_FIELD_VALUE".into()),
                bounds: Rect {
                    x: 32.,
                    y: 150. + i as f64 * 43.,
                    width: 360.,
                    height: 30.,
                },
            })
            .collect();
        Some(WindowObservation {
            window,
            elements,
            revision: 1,
            captured_at_ms: 1,
            semantic_available: true,
            cursor: None,
        })
    }
    async fn propose(&self, settings: &Settings) -> Answer<Plan> {
        let frame = self.frame();
        let (platform, apps) = match self.os.as_str() {
            "macos" => (
                "macos",
                vec![
                    "Finder",
                    "TextEdit",
                    "Pages",
                    "Safari",
                    "Mail",
                    "Google Chrome",
                    "Microsoft Word",
                    "Microsoft PowerPoint",
                    "System Settings",
                ],
            ),
            "windows" => (
                "windows",
                vec![
                    "File Explorer",
                    "Notepad",
                    "Microsoft Edge",
                    "Outlook",
                    "Google Chrome",
                    "Microsoft Word",
                    "Microsoft PowerPoint",
                    "Settings",
                ],
            ),
            _ => return Err("Unknown fixture."),
        };
        let ctx = DesktopContext {
            platform,
            catalog: AppCatalog {
                apps: apps.into_iter().map(str::to_owned).collect(),
                default_browser: None,
            },
            request_date: time::Date::from_calendar_date(2026, time::Month::December, 17).ok(),
            ..Default::default()
        };
        self.menu.verify(Profile::Task, 0, false, false, false)?;
        plan_with_menu(
            settings,
            &self.task,
            &self.history,
            &ctx,
            frame.as_ref(),
            None,
            self.menu.clone(),
            true,
            |_| {},
        )
        .await
    }
}

pub(crate) fn test_profile() -> Settings {
    use crate::session::pi::trial;
    assert!(std::env::var_os("SKY_LLM_BASE").is_some());
    let settings = Settings::from_env();
    assert_eq!(settings.protocol, Protocol::Responses);
    let url = trusted_root(&settings.base).unwrap();
    let live = std::env::var("SKY_TYPED_MODE").as_deref() == Ok("live");
    let effort = std::env::var("SKY_TYPED_EFFORT").ok();
    if live {
        assert!(
            std::env::var_os("CI").is_none()
                && !settings.key.is_empty()
                && url.scheme() == "https"
                && url
                    .domain()
                    .is_some_and(|d| d == "kie.ai" || d.ends_with(".kie.ai"))
        );
    } else {
        assert!(
            effort.is_none()
                && url.scheme() == "http"
                && url.host_str() == Some("127.0.0.1")
                && settings.key.is_empty()
        );
    }
    assert!(settings.ready());
    trial::typed_start(effort.as_deref()).unwrap();
    settings
}

#[tokio::test]
#[ignore = "Run via npm run bench:core:typed with disposable observations"]
async fn first_decisions() {
    use crate::session::pi::trial;
    let settings = test_profile();
    for line in io::stdin().lock().lines() {
        let raw = line.unwrap();
        assert!(raw.len() < 16384);
        let req: Input = serde_json::from_str(&raw).expect("Invalid synthetic turn");
        // Errors contain no evidence of a usable decision. Never print raw
        // provider diagnostics. The runner drops all payloads after scoring.
        let result = req.propose(&settings).await;
        let mut receipt = trial::typed_receipt();
        let failure = match &result {
            Ok(_) => None,
            Err(e) if *e == chat::INTERRUPTED => Some("incomplete_stream"),
            Err(_) if receipt["status"].is_null() => Some("before_response"),
            Err(_) if receipt["status"] != 200 => Some("http"),
            Err(_) => Some("invalid_result"),
        };
        receipt["failure"] = json!(failure);
        receipt["plan"] = json!(result.ok());
        println!("TYPED {receipt}");
        io::stdout().flush().unwrap();
    }
}
