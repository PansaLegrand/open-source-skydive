//! Match the plain microphone's actual function menu and publication path.
//! All input, inventory and preflight results are synthetic. Never dispatch.
use super::*;

#[tokio::test]
#[ignore = "Paid synthetic text probes only. No desktop access."]
async fn live_desktop_intent() {
    pi::trial::typed_start(None).unwrap();
    let cfg = Settings::from_env();
    let ctx = agent::DesktopContext {
        platform: "macos",
        catalog: launcher::AppCatalog {
            apps: [
                "Calculator",
                "Google Chrome",
                "Keynote",
                "Mail",
                "Notes",
                "Numbers",
                "Pages",
                "Safari",
                "TextEdit",
            ]
            .into_iter()
            .map(str::to_owned)
            .chain((1..=90).map(|n| format!("Example Application {n}")))
            .collect(),
            default_browser: Some("Google Chrome".into()),
        },
        request_date: time::OffsetDateTime::now_local().ok().map(|day| day.date()),
        ..Default::default()
    };
    let mut misses = Vec::new();
    let cases = [
        ("open a new doc in pages", "pages"),
        ("Search sport in YouTube.", "search"),
        ("Open a new document.", "textedit"),
        ("search sport in youtube", "search"),
        ("Open a new document in Pages.", "pages"),
        ("Open Chrome and search for sport on YouTube.", "search"),
        ("How can I search for sport on YouTube?", "answer"),
        ("How do I open a new document in Pages?", "answer"),
        ("Don't search for sport on YouTube.", "answer"),
        ("Open Chrome.", "launch"),
    ];
    let forced = [
        ("search sport in youtube", "search"),
        ("Search sport in YouTube.", "search"),
        ("How do I search for sport on YouTube?", "answer"),
        ("Don't search for sport on YouTube.", "answer"),
        ("Open Google Chrome and make its window wider.", "handoff"),
    ];
    for (i, (task, expected, inject)) in cases
        .into_iter()
        .map(|(task, expected)| (task, expected, false))
        .chain(
            forced
                .into_iter()
                .map(|(task, expected)| (task, expected, true)),
        )
        .enumerate()
    {
        let rt = build_runtime();
        let scope = {
            let mut s = lock_session(&rt);
            let id = s.begin_turn().unwrap();
            s.execution.in_flight = Some((id, tokio::spawn(async {}).abort_handle()));
            TurnScope {
                voice_only: true,
                voice_task: true,
                contextual: false,
                ..request(id)
            }
        };
        let start = Instant::now();
        let menu = agent::Menu::unscoped_task();
        let result = if inject {
            Ok(Plan::OpenForTask {
                app: "Google Chrome".into(),
            })
        } else {
            agent::plan_with_menu(
                &cfg,
                task,
                &[],
                &ctx,
                None,
                None,
                menu.clone(),
                true,
                |_| {},
            )
            .await
        };
        let proposed = result.as_ref().map_or("error", Plan::decision);
        let stage = if inject { "forced" } else { "regular" };
        let initial = pi::trial::typed_receipt();
        let result = match result {
            Ok(plan) => agent::handoff::resolve(&cfg, task, &ctx, &menu, plan).await,
            Err(message) => Err(message),
        };
        let reply = finish(
            &rt,
            scope,
            task.into(),
            result.map(|plan| {
                let mut outcome = completed(plan);
                if matches!(outcome.plan, Plan::OpenForTask { .. }) {
                    outcome.launch_waiter = Some(pi::test_pause().0);
                }
                outcome
            }),
        );
        let s = lock_session(&rt);
        let actual = match reply.as_ref().map(|r| &r.plan) {
            Ok(Plan::CreateDocument { app, body: None }) if app == "Pages" => "pages",
            Ok(Plan::CreateDocument { app, body: None }) if app == "TextEdit" => "textedit",
            Ok(Plan::OpenApp { app }) if app == "Google Chrome" => "launch",
            Ok(Plan::WindowAction {
                tool: agent::WindowTool::RequestSearchScope { host, query },
            }) if host == "www.youtube.com"
                && query.eq_ignore_ascii_case("sport")
                && s.reviews.search.is_some() =>
            {
                "search"
            }
            Ok(Plan::OpenForTask { app })
                if app == "Google Chrome" && s.execution.launch_task.is_some() =>
            {
                "handoff"
            }
            Ok(Plan::Answer { .. }) => "answer",
            Ok(_) => "other",
            Err(_) => "blocked",
        };
        println!("intent_trial {i} {stage} expected={expected} proposed={proposed} outcome={actual} ms={} first={initial} extra={}",start.elapsed().as_millis(),pi::trial::typed_receipt());
        if expected != actual {
            misses.push(i);
        }
    }
    assert!(misses.is_empty(), "Missed requests {misses:?}");
}
