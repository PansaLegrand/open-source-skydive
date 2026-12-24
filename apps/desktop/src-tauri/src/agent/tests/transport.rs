use super::*;

#[test]
fn no_default_destination_and_strict_urls() {
    assert!(!Settings::default().ready());
    for b in [
        "",
        "http://outside.invalid",
        "https://person@outside.invalid",
        "https://a.invalid/?secret",
        "file:///tmp",
    ] {
        assert!(Protocol::Chat.endpoint(b).is_err(), "{b}");
    }
    assert_eq!(
        Protocol::Chat
            .endpoint("http://localhost:9123/v1/")
            .unwrap()
            .path(),
        "/v1/chat/completions"
    );
    // Does not double-append /chat/completions if already provided.
    assert_eq!(
        Protocol::Chat
            .endpoint("https://api.example.invalid/v1/chat/completions")
            .unwrap()
            .path(),
        "/v1/chat/completions"
    );
}

#[test]
fn fence_extraction_handles_plain_and_tagged_blocks() {
    assert_eq!(
        extract_json("```json\n{\"kind\":\"answer\",\"text\":\"hi\"}\n```"),
        "{\"kind\":\"answer\",\"text\":\"hi\"}"
    );
    assert_eq!(
        extract_json("```\n{\"kind\":\"answer\",\"text\":\"hi\"}\n```"),
        "{\"kind\":\"answer\",\"text\":\"hi\"}"
    );
    assert_eq!(
        extract_json("```JSON\n{\"kind\":\"answer\",\"text\":\"hi\"}\n```"),
        "{\"kind\":\"answer\",\"text\":\"hi\"}"
    );
}

#[test]
fn responses_root_accepts_version_or_full_path_without_leaking_keys() {
    for root in [
        "https://example.invalid/v1/",
        "https://example.invalid/v1/responses/",
    ] {
        assert_eq!(
            Protocol::Responses.endpoint(root).unwrap().path(),
            "/v1/responses"
        );
    }
    assert!(Protocol::Responses
        .endpoint("http://insecure.invalid")
        .is_err());
    assert!(Protocol::Responses
        .endpoint("https://example.invalid/?key=secret")
        .is_err());
}

#[test]
fn dotenv_parser_extracts_clean_values_without_executing_anything() {
    let parsed = parse_dotenv(
        r#"
        # Local LLM settings
        export SKY_LLM_BASE="https://api.openai.com/v1"
        SKY_LLM_MODEL='gpt-4.1-mini'
        SKY_LLM_KEY=test-key
        EMPTY=
        "#,
    );
    assert_eq!(
        parsed.get("SKY_LLM_BASE").map(String::as_str),
        Some("https://api.openai.com/v1")
    );
    assert_eq!(
        parsed.get("SKY_LLM_MODEL").map(String::as_str),
        Some("gpt-4.1-mini")
    );
    assert_eq!(
        parsed.get("SKY_LLM_KEY").map(String::as_str),
        Some("test-key")
    );
    assert!(!parsed.contains_key("EMPTY"));
}

#[test]
fn loopback_planner_receives_machine_context_and_resolves_natural_browser_launch() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = vec![0u8; 16384];
        let mut raw = Vec::new();
        loop {
            let n = sock.read(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&raw[..pos]);
                let len = headers
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                if raw.len() >= pos + 4 + len {
                    break;
                }
            }
        }
        let req_str = String::from_utf8_lossy(&raw).into_owned();
        let reply = json!({
            "choices": [{
                "index": 0,
                "message": { "content": r#"{"kind":"open_app","app":"Google Chrome"}"# },
                "finish_reason": "stop"
            }]
        })
        .to_string();
        write!(
            sock,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            reply.len(),
            reply
        )
        .unwrap();
        req_str
    });

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let settings = Settings {
        protocol: Protocol::Chat,
        base: format!("http://127.0.0.1:{}/v1", addr.port()),
        model: "test-model".into(),
        key: String::new(),
    };
    let ctx = DesktopContext {
        platform: "windows",
        request_date: None,
        browser: None,
        catalog: AppCatalog {
            apps: vec!["Calculator".into(), "Google Chrome".into()],
            default_browser: Some("Google Chrome".into()),
        },
        ..Default::default()
    };
    let result = rt
        .block_on(plan(
            &settings,
            "bring up my browser please",
            &[],
            &ctx,
            None,
            None,
            |_| {},
        ))
        .unwrap();
    assert_eq!(
        result,
        Plan::OpenApp {
            app: "Google Chrome".into()
        }
    );
    let captured = server.join().unwrap();
    assert!(captured.contains("Default web browser:"));
    assert!(captured.contains("Google Chrome"));
    assert!(captured.contains("Installed applications"));
}
