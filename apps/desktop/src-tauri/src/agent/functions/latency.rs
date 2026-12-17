//! Deterministic, offline Responses request measurements. No request is sent,
//! and these numbers do not measure inference, the desktop or visible ink.
use super::*;

fn window() -> WindowObservation {
    let mut obs = crate::agent::tests::checkbox();
    let base = obs.elements.remove(0);
    obs.elements = (0..16)
        .map(|i| {
            let mut el = base.clone();
            el.id = format!("ax:{i}");
            el.role = match i % 4 {
                0 => "AXRow",
                1 => "AXButton",
                2 => "AXTab",
                _ => "AXCheckBox",
            }
            .into();
            el.bounds.y += f64::from(i * 25);
            el.label = format!("Control {i}");
            el
        })
        .collect();
    obs
}

fn prepare(
    menu: &Menu,
    obs: Option<&WindowObservation>,
    task: &str,
    history: &[Turn],
    baseline: bool,
) -> Vec<u8> {
    let text = prompt::build(task, history, &DesktopContext::default(), obs, None, menu).unwrap();
    let body = responses::request("gpt-6-sol", history, &text, None, &menu.tool_instructions());
    // Compare against rebuilding and deep-copying the same registrations.
    // Both paths include the current instructions and per-turn restrictions.
    if baseline {
        let offered = menu.uncached_offer(obs).unwrap();
        let mut copied = body;
        copied["stream"] = json!(true);
        copied["tool_choice"] = json!("required");
        copied["parallel_tool_calls"] = json!(false);
        copied["tools"] = Value::Array(offered.clone());
        return serde_json::to_vec(&copied).unwrap();
    }
    let offered = menu.offered(obs).unwrap();
    serde_json::to_vec(&function_body(Protocol::Responses, body, &offered)).unwrap()
}

#[test]
#[ignore = "CPU timing diagnostic. Offline, synthetic, no provider calls."]
fn responses_request_preparation() {
    use std::time::Instant;
    let obs = window();
    let history = [
        Turn {
            role: "user".into(),
            content: "Find the second control".into(),
        },
        Turn {
            role: "assistant".into(),
            content: "Guided observed Control 1 (ax:1)".into(),
        },
    ];
    for (name, profile, frame, task, prior) in [
        (
            "guide",
            Profile::Guide,
            Some(&obs),
            "Where is Control 4?",
            &[][..],
        ),
        (
            "ordinary",
            Profile::Task,
            None,
            "open a new doc in pages",
            &[][..],
        ),
        (
            "correction",
            Profile::Task,
            Some(&obs),
            "Wait, the fourth one.",
            &history[..],
        ),
        (
            "progress",
            Profile::Progress,
            Some(&obs),
            "VERIFIED_STEPS: wider. Select Control 2.",
            &[][..],
        ),
    ] {
        let menu = Menu::reference(profile);
        let request = |baseline| prepare(&menu, frame, task, prior, baseline);
        let bytes = request(false);
        assert_eq!(request(true), bytes);
        let mut times = [Vec::with_capacity(250), Vec::with_capacity(250)];
        for i in 0..250 {
            // Alternate the order to avoid favoring the warmed-up path.
            for baseline in [i % 2 == 0, i % 2 == 1] {
                let start = Instant::now();
                let payload = std::hint::black_box(request(baseline));
                times[usize::from(baseline)].push(start.elapsed().as_nanos());
                assert_eq!(payload, bytes);
            }
        }
        for (mode, mut elapsed) in ["shared", "rebuilt"].into_iter().zip(times) {
            elapsed.sort_unstable();
            println!(
                "{name} {mode} n=250 p50_ns={} p95_ns={} bytes={}",
                elapsed[124],
                elapsed[237],
                bytes.len()
            );
        }
    }
}

// The server sends a complete read-only preview but withholds completion.
// A correction must cancel this turn and narrow a fresh copy of each schema.
fn server(
    id: &'static str,
    hold: bool,
) -> (
    Settings,
    std::sync::mpsc::Sender<()>,
    std::thread::JoinHandle<Value>,
) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let cfg = Settings {
        protocol: Protocol::Responses,
        base: format!("http://{}/v1", listener.local_addr().unwrap()),
        model: "fixture".into(),
        key: String::new(),
    };
    let (release, wait) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&mut socket);
        let mut size = None;
        for line in reader.by_ref().lines() {
            let line = line.unwrap();
            if line.is_empty() {
                break;
            }
            if let Some(length) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                size = Some(length.trim().parse::<usize>().unwrap());
            }
        }
        let mut bytes = vec![0u8; size.unwrap()];
        reader.read_exact(&mut bytes).unwrap();
        let args = json!({"element_id":id,"label":"Report","instruction":"Here"});
        let call = json!({"type":"function_call","call_id":"c","name":"guide_element","arguments":args.to_string()});
        let prefix = format!(
            "data: {}\n\n",
            json!({"type":"response.output_item.added","item":call})
        );
        let tail = format!(
            "data: {}\n\n",
            json!({"type":"response.completed","response":{"status":"completed","output":[call]}})
        );
        write!(socket,"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{prefix}",prefix.len()+tail.len()).unwrap();
        if hold {
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        let _ = socket.write_all(tail.as_bytes());
        serde_json::from_slice(&bytes).unwrap()
    });
    (cfg, release, server)
}

#[tokio::test]
async fn correction_after_cancel_uses_fresh_ids_and_no_prior_revision_grant() {
    let frame = |id: &str, label: &str| {
        let mut obs = window();
        obs.elements[0].id = id.to_owned();
        obs.elements[0].label = label.to_owned();
        obs
    };
    let (cfg, release, old) = server("retired", true);
    let (seen, preview) = tokio::sync::oneshot::channel();
    let worker = tokio::spawn(async move {
        let mut seen = Some(seen);
        plan_with_menu(
            &cfg,
            "Find the second report",
            &[],
            &DesktopContext::default(),
            Some(&frame("retired", "Beige report")),
            None,
            Menu::reference(Profile::Task).allow_revision(true),
            true,
            |plan| {
                assert!(matches!(plan,Plan::GuideElement {element_id,..} if element_id=="retired"));
                seen.take().unwrap().send(()).unwrap();
            },
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(4), preview)
        .await
        .unwrap()
        .unwrap();
    worker.abort();
    assert!(worker.await.unwrap_err().is_cancelled());
    release.send(()).unwrap();
    fn assert_scope(body: &Value, id: &str, may_revise: bool) {
        let tools = body["tools"].as_array().unwrap();
        let properties = |name: &str| {
            &tools.iter().find(|t| t["name"] == name).unwrap()["parameters"]["properties"]
        };
        let modes = properties("edit_draft")["mode"]["enum"].as_array().unwrap();
        assert_eq!(modes.contains(&json!("revise_last")), may_revise);
        for name in ["window_step", "window_action"] {
            let options = properties(name)["tool"]["anyOf"].as_array().unwrap();
            let row = options
                .iter()
                .find(|option| option["properties"]["operation"]["enum"] == json!(["select_row"]))
                .unwrap();
            assert_eq!(
                row["properties"]["element_id"]["enum"],
                json!([id, "ax:4", "ax:8", "ax:12"])
            );
        }
    }
    assert_scope(&old.join().unwrap(), "retired", true);

    let (cfg, _, current) = server("current", false);
    let result = plan_with_menu(
        &cfg,
        "Wait, the blue one.",
        &[],
        &DesktopContext::default(),
        Some(&frame("current", "Blue report")),
        None,
        Menu::reference(Profile::Task),
        true,
        |_| {},
    )
    .await
    .unwrap();
    assert!(matches!(result, Plan::GuideElement { element_id, .. } if element_id=="current"));
    let request = current.join().unwrap();
    assert_scope(&request, "current", false);
    assert!(!request.to_string().contains("retired"));
}
