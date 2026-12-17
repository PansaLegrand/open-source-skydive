//! One native read grant. No URLs or callable tool names from an LLM.
//! The preview must be reviewed anew before it may enter the text-only Pi scope.
use super::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use skydive_controller::{ActionPolicy, RiskTier};
use tokio_tungstenite::{
    accept_hdr_async_with_config,
    tungstenite::{
        handshake::server::{Request, Response},
        protocol::WebSocketConfig,
        Message,
    },
};

const STOPPED: &str = "Source changed or unavailable. No excerpt was approved.";
#[derive(Deserialize)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    Tab,
    Mcp { port: u16, uri: String },
}
impl ActionPolicy for Source {
    fn risk_tier(&self) -> RiskTier {
        RiskTier::ReadOnly
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    code: String,
    origin: String,
    text: String,
}
fn accept(packet: Packet, expected: &str) -> Answer<String> {
    let origin = reqwest::Url::parse(&packet.origin).map_err(|_| STOPPED)?;
    if packet.code != expected
        || !matches!(origin.scheme(), "http" | "https")
        || origin.origin().ascii_serialization() != packet.origin
        || packet.text.trim().is_empty()
        || packet.text.chars().count() > 2400
        || !native::editor::valid_text(&packet.text)
    {
        return Err(STOPPED);
    }
    Ok(format!("{}\n{}", packet.origin, packet.text))
}

async fn tab(show: impl FnOnce(String) -> Answer<()>) -> Answer<String> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| STOPPED)?;
    let mut secret = [0; 16];
    getrandom::fill(&mut secret).map_err(|_| STOPPED)?;
    let code = secret
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect::<String>();
    show(format!(
        "{}-{code}",
        listener.local_addr().map_err(|_| STOPPED)?.port()
    ))?;
    let (stream, peer) = listener.accept().await.map_err(|_| STOPPED)?;
    drop(listener);
    if !peer.ip().is_loopback() {
        return Err(STOPPED);
    }
    let config = WebSocketConfig::default()
        .max_message_size(Some(16_384))
        .max_frame_size(Some(16_384));
    #[allow(clippy::result_large_err)]
    let check = |req: &Request, reply: Response| {
        let origin = req
            .headers()
            .get("origin")
            .and_then(|s| s.to_str().ok())
            .and_then(|s| reqwest::Url::parse(s).ok());
        if req.uri().path() == "/preview"
            && origin.is_some_and(|url| {
                matches!(url.scheme(), "chrome-extension" | "moz-extension")
                    && url.host_str().is_some()
            })
        {
            Ok(reply)
        } else {
            Err(tokio_tungstenite::tungstenite::http::Response::builder()
                .status(403)
                .body(None)
                .unwrap())
        }
    };
    let mut socket = accept_hdr_async_with_config(stream, check, Some(config))
        .await
        .map_err(|_| STOPPED)?;
    let Some(Ok(Message::Text(text))) = socket.next().await else {
        return Err(STOPPED);
    };
    let result = accept(serde_json::from_str(&text).map_err(|_| STOPPED)?, &code)?;
    socket
        .send(Message::Text("accepted".into()))
        .await
        .map_err(|_| STOPPED)?;
    Ok(result)
}

// Stateless or session-bound Streamable HTTP, JSON responses only. No
// redirects, tool invocation, bearer credentials, implicit discovery or SSE.
async fn mcp(port: u16, uri: &str) -> Answer<String> {
    if port < 1024
        || uri.len() > 512
        || uri.chars().any(|c| c.is_control())
        || reqwest::Url::parse(uri).is_err()
    {
        return Err(STOPPED);
    }
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| STOPPED)?;
    let mut session = None;
    for (i,body) in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"Skydive","version":env!("CARGO_PKG_VERSION")},"capabilities":{}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":uri}})
    ].into_iter().enumerate(){
        let mut request=http.post(format!("http://127.0.0.1:{port}/mcp")).header("Accept","application/json, text/event-stream").json(&body);
        if i>0{
            request=request.header("MCP-Protocol-Version","2025-06-18");
            if let Some(ref value)=session{request=request.header("Mcp-Session-Id",value);}
        }
        let mut response=request.send().await.map_err(|_|STOPPED)?;
        if !response.status().is_success(){return Err(STOPPED);}
        if i==1 {continue;}
        if i==0{session=response.headers().get("Mcp-Session-Id").cloned();}
        let mut bytes=Vec::new();
        while let Some(chunk)=response.chunk().await.map_err(|_|STOPPED)?{
            if chunk.len()+bytes.len()>65536{return Err(STOPPED);}
            bytes.extend_from_slice(&chunk);
        }
        let reply:Value=serde_json::from_slice(&bytes).map_err(|_|STOPPED)?;
        if reply["jsonrpc"]!="2.0" || reply["id"]!=body["id"] || !reply["error"].is_null(){return Err(STOPPED);}
        if i==0{
            if reply["result"]["protocolVersion"]!="2025-06-18" || !reply["result"]["capabilities"]["resources"].is_object(){return Err(STOPPED);}
        }else{
            let [entry]=reply["result"]["contents"].as_array().ok_or(STOPPED)?.as_slice() else{return Err(STOPPED)};
            let text=entry["text"].as_str().ok_or(STOPPED)?;
            if entry["uri"]!=uri || !entry["blob"].is_null() || !native::editor::valid_text(text) {return Err(STOPPED);}
            return agent::source::bounded(text);
        }
    }
    Err(STOPPED)
}

#[tauri::command]
pub async fn preview_source(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    expected: u64,
    task: String,
    request: Source,
) -> Answer<excerpt::Reply> {
    check_main(&window)?;
    let date = time::OffsetDateTime::now_local().ok().map(|d| d.date());
    let (turn, job) = {
        let mut s = lock_session(&state);
        if !s.current(expected)
            || s.scope().is_some()
            || s.execution.in_flight.is_some()
            || s.target.capture.is_some()
            || s.voice.handsfree.is_some()
            || task.trim().is_empty()
            || task.len() > 900
            || smoke_requested()
            || request.risk_tier() != RiskTier::ReadOnly
        {
            return Err(STOPPED);
        }
        let turn = s.begin_turn()?;
        let job = tokio::spawn(async move {
            tokio::time::timeout(Duration::from_secs(90), async move {
                match request {
                    Source::Tab => {
                        tab(|code| {
                            app.emit_to("main", "tab:pair", json!({"turn":turn,"code":code}))
                                .map_err(|_| STOPPED)
                        })
                        .await
                    }
                    Source::Mcp { port, uri } => mcp(port, &uri).await,
                }
            })
            .await
            .map_err(|_| STOPPED)?
        });
        s.execution.in_flight = Some((turn, job.abort_handle()));
        (turn, job)
    };
    let result = job.await.unwrap_or(Err(STOPPED));
    let mut s = lock_session(&state);
    if !s.current(turn) {
        return Err(STOPPED);
    }
    s.execution.in_flight = None;
    excerpt::external(&mut s, turn, task, result?, date)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrong_pairing_origin_or_capability_never_creates_a_grant() {
        for (code, origin) in [
            ("x", "https://example.invalid"),
            ("ok", "file:///private"),
            ("ok", "https://example.invalid/other"),
        ] {
            assert!(accept(
                Packet {
                    code: code.into(),
                    origin: origin.into(),
                    text: "sample".into()
                },
                "ok"
            )
            .is_err());
        }
        assert!(!Source::Tab.risk_tier().permits_action());
        assert!(serde_json::from_str::<Source>(
            r#"{"source":"mcp","port":8001,"uri":"local:test","tool":"send"}"#
        )
        .is_err());
    }
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_tungstenite::{connect_async, tungstenite::client::IntoClientRequest};
    #[tokio::test]
    async fn one_local_tab_pairing_only_accepts_an_extension_with_the_exact_code() {
        for (origin, valid) in [
            ("chrome-extension://abc", true),
            ("moz-extension://abc", true),
            ("https://example.invalid", false),
        ] {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let server = tokio::spawn(tab(|s| tx.send(s).map_err(|_| STOPPED)));
            let code = rx.await.unwrap();
            let (port, secret) = code.split_once('-').unwrap();
            let mut request = format!("ws://127.0.0.1:{port}/preview")
                .into_client_request()
                .unwrap();
            request
                .headers_mut()
                .insert("origin", origin.parse().unwrap());
            let result = connect_async(request).await;
            if valid {
                let (mut ws, _) = result.unwrap();
                ws.send(Message::Text(
                    json!({"code":secret,"origin":"https://example.invalid","text":"Test page"})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
                assert_eq!(
                    server.await.unwrap().unwrap(),
                    "https://example.invalid\nTest page"
                );
                // A different listener can reuse a released ephemeral port.
                // Verify the actual one-shot channel and its only receipt.
                assert_eq!(
                    ws.next().await.unwrap().unwrap(),
                    Message::Text("accepted".into())
                );
                assert!(matches!(
                    tokio::time::timeout(Duration::from_secs(2), ws.next()).await,
                    Ok(None | Some(Err(_)) | Some(Ok(Message::Close(_))))
                ));
            } else {
                assert!(result.is_err());
                assert!(server.await.unwrap().is_err());
            }
        }
    }

    #[tokio::test]
    async fn mcp_sends_only_the_named_resource_and_refuses_substitution() {
        for matching in [true, false] {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let port = listener.local_addr().unwrap().port();
            let mock = tokio::spawn(async move {
                for (i, method) in ["initialize", "notifications/initialized", "resources/read"]
                    .into_iter()
                    .enumerate()
                {
                    let (mut conn, _) = listener.accept().await.unwrap();
                    let mut raw = vec![];
                    loop {
                        let mut part = [0; 4096];
                        let n = conn.read(&mut part).await.unwrap();
                        assert!(n > 0);
                        raw.extend_from_slice(&part[..n]);
                        if let Some(index) = raw.windows(4).position(|b| b == b"\r\n\r\n") {
                            if let Ok(req) = serde_json::from_slice::<Value>(&raw[index + 4..]) {
                                assert_eq!(req["method"], method);
                                if i == 2 {
                                    assert_eq!(req["params"]["uri"], "notes://summary");
                                }
                                break;
                            }
                        }
                    }
                    let result = if i == 0 {
                        json!({"protocolVersion":"2025-06-18","capabilities":{"resources":{}}})
                    } else {
                        json!({"contents":[{"uri":if matching{"notes://summary"}else{"notes://other"},"text":"Three items"}]})
                    };
                    let data = json!({"jsonrpc":"2.0","id":i+1,"result":result}).to_string();
                    let response=format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{data}",data.len());
                    conn.write_all(response.as_bytes()).await.unwrap();
                }
            });
            let result = mcp(port, "notes://summary").await;
            assert_eq!(result.is_ok(), matching);
            mock.await.unwrap();
        }
    }
}
