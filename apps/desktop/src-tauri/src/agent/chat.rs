//! One typed JSON proposal carried by Chat Completions SSE or plain JSON.
//! Only a *complete*, validated, read-only proposal may be previewed. Partial
//! arguments, raw provider text and error bodies never leave this decoder.
use super::{
    extract_json, validate_with_context, Answer, DesktopContext, Plan, Protocol, WindowObservation,
};
use reqwest::Response;
use serde_json::Value;

const MAX_WIRE: usize = 1_048_576;
const MAX_CONTENT: usize = 65_536;
const INVALID: &str = "The planner did not return a supported proposal.";
pub(super) const INTERRUPTED: &str =
    "The planner stream stopped before completing. No action authorized.";

fn proposal(
    raw: &str,
    obs: Option<&WindowObservation>,
    ctx: Option<&DesktopContext>,
    image: bool,
) -> Answer<Plan> {
    if raw.len() > MAX_CONTENT {
        return Err(INVALID);
    }
    let plan = serde_json::from_str(extract_json(raw)).map_err(|_| INVALID)?;
    validate_with_context(plan, obs, ctx, image)
}

fn choice(reply: &Value) -> Answer<&Value> {
    let choices = reply["choices"].as_array().ok_or(INVALID)?;
    if !reply["error"].is_null() || choices.len() != 1 {
        return Err(INVALID);
    }
    let first = &choices[0];
    if !first["index"].is_null() && first["index"] != 0 {
        return Err(INVALID);
    }
    if !first["finish_reason"].is_null() && first["finish_reason"] != "stop" {
        return Err(INTERRUPTED);
    }
    Ok(first)
}

fn text_only(value: &Value) -> Answer<()> {
    if !value.is_object()
        || !value["tool_calls"].is_null()
        || !value["function_call"].is_null()
        || !value["refusal"].is_null()
    {
        return Err(INVALID);
    }
    Ok(())
}

/// Collect bytes until the SSE line boundary so arbitrary UTF-8 chunk splits
/// and CRLF split across network reads are safe. Bound total input including
/// comments, reasoning tokens and unterminated events.
#[derive(Default)]
struct Stream<'a> {
    protocol: Protocol,
    context: Option<&'a DesktopContext>,
    line: Vec<u8>,
    data: String,
    content: String,
    commentary_ids: Vec<String>,
    previewed: bool,
}

pub(super) fn non_tool_item(item: &Value) -> bool {
    if item["type"] == "reasoning" {
        return true;
    }
    item["type"] == "message"
        && item["role"] == "assistant"
        && item["refusal"].is_null()
        && !item["content"]
            .as_array()
            .is_some_and(|parts| parts.iter().any(|p| p["type"] == "refusal"))
}

pub(super) fn output_text(response: &Value) -> Answer<&str> {
    if response["status"] != "completed"
        || !response["error"].is_null()
        || !response["incomplete_details"].is_null()
    {
        return Err(INTERRUPTED);
    }
    let items = response["output"].as_array().ok_or(INVALID)?;
    let has_non_commentary_msg = items
        .iter()
        .any(|item| item["type"] == "message" && item["phase"] != "commentary");
    let mut result = None;
    for item in items {
        match item["type"].as_str() {
            Some("reasoning") => continue,
            Some("message")
                if has_non_commentary_msg
                    && item["phase"] == "commentary"
                    && item["role"] == "assistant" =>
            {
                continue;
            }
            Some("message")
                if result.is_none()
                    && item["role"] == "assistant"
                    && (item["status"].is_null() || item["status"] == "completed") =>
            {
                let parts = item["content"].as_array().ok_or(INVALID)?;
                if parts.len() != 1 || parts[0]["type"] != "output_text" {
                    return Err(INVALID);
                }
                result = Some(parts[0]["text"].as_str().ok_or(INVALID)?);
            }
            _ => return Err(INVALID),
        }
    }
    result.ok_or(INVALID)
}
pub(super) fn inert_metadata(name: &str, msg: &Value) -> bool {
    (name.starts_with("response.metadata.")
        || name.starts_with("rate_limits.")
        || name.starts_with("codex.")
        || name.starts_with("responsesapi.")
        || name.starts_with("gateway.")
        || matches!(
            name,
            "ping" | "keepalive" | "response.keepalive" | "response.ping"
        ))
        && [
            "error",
            "code",
            "delta",
            "output",
            "response",
            "item",
            "arguments",
            "status",
        ]
        .iter()
        .all(|key| msg[*key].is_null())
}

fn same_proposal(delta: &str, final_text: &str) -> bool {
    let parse = |text: &str| serde_json::from_str::<Plan>(extract_json(text));
    matches!((parse(delta),parse(final_text)),(Ok(a),Ok(b)) if a==b)
}

impl Stream<'_> {
    fn append(
        &mut self,
        part: &str,
        obs: Option<&WindowObservation>,
        image: bool,
        preview: &mut impl FnMut(&Plan),
    ) -> Answer<()> {
        if self.content.len() + part.len() > MAX_CONTENT {
            return Err(INVALID);
        }
        self.content.push_str(part);
        if !self.previewed
            && !part.is_empty()
            && matches!(self.content.trim_end().as_bytes().last(), Some(b'}' | b'`'))
        {
            if let Ok(
                p @ (Plan::GuideElement { .. }
                | Plan::GuideRegion { .. }
                | Plan::Answer { .. }
                | Plan::Clarify { .. }),
            ) = proposal(&self.content, obs, self.context, image)
            {
                preview(&p);
                self.previewed = true;
            }
        }
        Ok(())
    }

    fn responses_event(
        &mut self,
        msg: &Value,
        obs: Option<&WindowObservation>,
        image: bool,
        preview: &mut impl FnMut(&Plan),
    ) -> Answer<Option<Plan>> {
        if !msg["error"].is_null() {
            return Err(INTERRUPTED);
        }
        match msg["type"].as_str().ok_or(INVALID)? {
            "response.output_text.delta" => {
                let is_commentary = msg["item_id"]
                    .as_str()
                    .is_some_and(|id| self.commentary_ids.iter().any(|c| c == id));
                if !is_commentary {
                    self.append(msg["delta"].as_str().ok_or(INVALID)?, obs, image, preview)?;
                }
            }
            "response.completed" => {
                #[cfg(debug_assertions)]
                crate::session::pi::trial::usage(&msg["response"]);
                let text = output_text(&msg["response"])?;
                // A relay can format the completed JSON differently. Require
                // equivalent typed payloads, including every string and ID.
                if !self.content.is_empty()
                    && text != self.content
                    && !same_proposal(&self.content, text)
                {
                    return Err(INTERRUPTED);
                }
                return proposal(text, obs, self.context, image).map(Some);
            }
            "response.output_item.added" | "response.output_item.done" => {
                if !matches!(msg["item"]["type"].as_str(), Some("message" | "reasoning")) {
                    return Err(INVALID);
                }
                if msg["type"] == "response.output_item.added"
                    && msg["item"]["type"] == "message"
                    && msg["item"]["phase"] == "commentary"
                {
                    if let Some(id) = msg["item"]["id"].as_str() {
                        if self.commentary_ids.len() < 16 {
                            self.commentary_ids.push(id.to_owned());
                        }
                    }
                }
            }
            // Kie may send keepalives before response.created or between deltas.
            // They never advance the parser or extend the request deadline.
            "response.heartbeat" => {
                #[cfg(debug_assertions)]
                crate::session::pi::trial::heartbeat();
            }
            "response.relay_ready"
            | "response.metadata"
            | "response.created"
            | "response.in_progress"
            | "response.queued"
            | "response.content_part.added"
            | "response.content_part.done"
            | "response.output_text.done"
            | "response.reasoning_summary_part.added"
            | "response.reasoning_summary_part.done"
            | "response.reasoning_summary_text.delta"
            | "response.reasoning_summary_text.done"
            | "response.reasoning_text.delta"
            | "response.reasoning_text.done" => {}
            // Extensions carrying telemetry only have no output authority.
            // Refuse unfamiliar output, tool, or lifecycle events.
            name if inert_metadata(name, msg) => {}
            _ => return Err(INTERRUPTED),
        }
        Ok(None)
    }

    fn dispatch(
        &mut self,
        obs: Option<&WindowObservation>,
        image: bool,
        preview: &mut impl FnMut(&Plan),
    ) -> Answer<Option<Plan>> {
        let event = self.data.trim();
        if event.is_empty() {
            return Ok(None);
        }
        if event == "[DONE]" {
            // A transport terminator alone cannot promote a partial reply.
            return Err(INTERRUPTED);
        }
        let msg: Value = serde_json::from_str(event).map_err(|_| INVALID)?;
        self.data.clear();
        if self.protocol == Protocol::Responses {
            return self.responses_event(&msg, obs, image, preview);
        }
        // A provider may send usage or prompt moderation in a separate record.
        if msg["error"].is_null() && msg["choices"].as_array().is_some_and(Vec::is_empty) {
            return Ok(None);
        }
        let item = choice(&msg)?;
        let delta = &item["delta"];
        text_only(delta)?;
        if !delta["content"].is_null() {
            let part = delta["content"].as_str().ok_or(INVALID)?;
            self.append(part, obs, image, preview)?;
        }
        if item["finish_reason"] == "stop" {
            return proposal(&self.content, obs, self.context, image).map(Some);
        }
        Ok(None)
    }

    fn feed(
        &mut self,
        bytes: &[u8],
        obs: Option<&WindowObservation>,
        image: bool,
        preview: &mut impl FnMut(&Plan),
    ) -> Answer<Option<Plan>> {
        for &byte in bytes {
            if byte != b'\n' {
                self.line.push(byte);
                continue;
            }
            let line = std::str::from_utf8(&self.line)
                .map_err(|_| INVALID)?
                .trim_end_matches('\r');
            if line.is_empty() {
                if let Some(plan) = self.dispatch(obs, image, preview)? {
                    return Ok(Some(plan));
                }
            } else if let Some(field) = line.strip_prefix("data:") {
                self.data.push_str(field.strip_prefix(' ').unwrap_or(field));
                self.data.push('\n');
            }
            self.line.clear();
        }
        Ok(None)
    }
}

pub(super) async fn read(
    mut response: Response,
    protocol: Protocol,
    obs: Option<&WindowObservation>,
    context: Option<&DesktopContext>,
    image: bool,
    mut preview: impl FnMut(&Plan),
) -> Answer<Plan> {
    #[cfg(debug_assertions)]
    crate::session::pi::trial::http(response.status().as_u16());
    if !response.status().is_success() {
        return Err(match response.status().as_u16() {
            401 | 403 => "Provider denied access. Check credentials and permissions.",
            429 => "Rate limit reached. Try again later.",
            _ => "Provider rejected the request. Check model, API and streaming support.",
        });
    }
    let event_stream = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .is_some_and(|t| t.trim().eq_ignore_ascii_case("text/event-stream"));
    let mut stream = Stream {
        protocol,
        context,
        ..Stream::default()
    };
    let mut plain = Vec::new();
    let mut total = 0;
    while let Some(bytes) = response.chunk().await.map_err(|err| {
        if err.is_timeout() {
            "The planner timed out. Your request is still here. No action ran."
        } else {
            INTERRUPTED
        }
    })? {
        total += bytes.len();
        if total > MAX_WIRE {
            return Err("Planner response too large.");
        }
        if event_stream {
            if let Some(plan) = stream.feed(&bytes, obs, image, &mut preview)? {
                return Ok(plan);
            }
        } else {
            plain.extend_from_slice(&bytes);
        }
    }
    if event_stream {
        return Err(INTERRUPTED);
    }
    // Some servers ignore stream=true. Accept a single ordinary response
    // without issuing a duplicate request or exposing any provider payload.
    let reply: Value = serde_json::from_slice(&plain).map_err(|_| INVALID)?;
    if protocol == Protocol::Responses {
        #[cfg(debug_assertions)]
        crate::session::pi::trial::usage(&reply);
        return proposal(output_text(&reply)?, obs, context, image);
    }
    let message = &choice(&reply)?["message"];
    text_only(message)?;
    proposal(
        message["content"].as_str().ok_or(INVALID)?,
        obs,
        context,
        image,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{self, Sender};
    use std::time::Duration;

    const STOP: &str =
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n";
    const GUIDE: &str =
        r#"{"kind":"guide_region","label":"这里","instruction":"Select","rect":[10,20,50,60]}"#;
    const OPEN: &str = r#"{"kind":"open_app","app":"Calculator"}"#;

    fn event(content: &str) -> String {
        let record =
            json!({"choices":[{"index":0,"delta":{"content":content},"finish_reason":null}]});
        format!("data: {record}\r\n\r\n")
    }

    fn responses() -> Stream<'static> {
        Stream {
            protocol: Protocol::Responses,
            ..Stream::default()
        }
    }
    fn completed(text: &str) -> Value {
        json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"reasoning"},{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}]}})
    }
    #[test]
    fn heartbeats_are_not_completion_or_authority() {
        let mut stream = responses();
        let ping = json!({"type":"response.heartbeat"});
        for part in [
            ping.clone(),
            json!({"type":"response.output_text.delta","delta":GUIDE}),
            ping.clone(),
        ] {
            assert!(stream
                .responses_event(&part, None, true, &mut |_| {})
                .unwrap()
                .is_none());
        }
        assert!(matches!(
            stream.responses_event(&completed(GUIDE), None, true, &mut |_| {}),
            Ok(Some(Plan::GuideRegion { .. }))
        ));
        for event in [
            json!({"type":"response.heartbeat","error":{"code":401}}),
            json!({"type":"response.unknown"}),
            json!({"type":"response.failed"}),
        ] {
            assert!(responses()
                .responses_event(&event, None, false, &mut |_| panic!())
                .is_err());
        }
        let mut only = responses();
        assert!(only
            .responses_event(&ping, None, false, &mut |_| panic!())
            .unwrap()
            .is_none());
        assert!(only
            .feed(b"data: [DONE]\n\n", None, false, &mut |_| panic!())
            .is_err());
    }

    #[test]
    fn responses_fragments_require_matching_completed_message() {
        let mut stream = responses();
        let mut hints = 0;
        let mut preview = |_: &Plan| hints += 1;
        for e in [
            json!({"type":"response.relay_ready"}),
            json!({"type":"response.metadata","value":"non-text telemetry"}),
            json!({"type":"response.output_text.delta","delta":GUIDE}),
        ] {
            for byte in format!("data: {e}\r\n\r\n").bytes() {
                assert!(stream
                    .feed(&[byte], None, true, &mut preview)
                    .unwrap()
                    .is_none());
            }
        }
        let final_event = format!("event: response.completed\ndata: {}\n\n", completed(GUIDE));
        assert!(matches!(
            stream.feed(final_event.as_bytes(), None, true, &mut preview),
            Ok(Some(Plan::GuideRegion { .. }))
        ));
        assert_eq!(hints, 1);
        let changed = format!("data: {}\n\n", completed(OPEN));
        assert!(stream
            .feed(changed.as_bytes(), None, false, &mut |_| {})
            .is_err());
    }
    #[test]
    fn metadata_and_formatting_changes_cannot_change_a_proposal() {
        let mut s = responses();
        for name in [
            "response.metadata.route",
            "rate_limits.updated",
            "ping",
            "response.keepalive",
        ] {
            assert!(s
                .responses_event(&json!({"type":name}), None, false, &mut |_| panic!())
                .unwrap()
                .is_none());
        }
        let formatted =
            serde_json::to_string_pretty(&serde_json::from_str::<Value>(GUIDE).unwrap()).unwrap();
        s.content = formatted;
        assert!(s
            .responses_event(&completed(GUIDE), None, true, &mut |_| panic!())
            .unwrap()
            .is_some());
        assert!(!same_proposal(
            r#"{"kind":"answer","text":"a b"}"#,
            r#"{"kind":"answer","text":"ab"}"#
        ));
        assert!(!same_proposal(
            r#"{"kind":"open_app","app":"Pages","app":"Safari"}"#,
            OPEN
        ));
        for msg in [
            json!({"type":"response.metadata.fake","item":{}}),
            json!({"type":"response.ping","error":"failed"}),
            json!({"type":"response.unknown_output"}),
        ] {
            assert!(s
                .responses_event(&msg, None, false, &mut |_| panic!())
                .is_err());
        }
    }

    #[test]
    fn responses_validate_nonstreamed_output_and_incomplete_status() {
        let mut result = completed(GUIDE);
        assert_eq!(output_text(&result["response"]).unwrap(), GUIDE);
        result["response"]["status"] = json!("incomplete");
        assert!(output_text(&result["response"]).is_err());
    }

    #[test]
    fn responses_rejects_incomplete_and_tool_outputs_and_image_effects() {
        for msg in [
            json!({"type":"response.failed"}),
            json!({"type":"response.incomplete"}),
            json!({"type":"response.function_call_arguments.delta"}),
            json!({"code":402}),
            completed(OPEN),
        ] {
            assert!(responses()
                .feed(
                    format!("data: {msg}\n\n").as_bytes(),
                    None,
                    true,
                    &mut |_| panic!()
                )
                .is_err());
        }
        let mut msg = completed(OPEN);
        msg["response"]["output"][0]["type"] = json!("function_call");
        assert!(output_text(&msg["response"]).is_err());
        let complete = completed(OPEN);
        let no_image = responses().feed(
            format!("data: {complete}\n\n").as_bytes(),
            None,
            false,
            &mut |_| panic!(),
        );
        assert!(matches!(no_image, Ok(Some(Plan::OpenApp { .. }))));
    }

    #[test]
    fn split_utf8_preview_only_after_complete_read_only_json() {
        let mut s = Stream::default();
        let mut previews = Vec::new();
        let prefix = format!(
            ": keep-alive\r\n\r\n{}{}",
            event(&GUIDE[..10]),
            event(&GUIDE[10..])
        );
        for (n, byte) in prefix.as_bytes().iter().enumerate() {
            let result = s
                .feed(&[*byte], None, true, &mut |p| previews.push(p.clone()))
                .unwrap();
            assert!(result.is_none());
            assert_eq!(previews.len(), usize::from(n + 1 == prefix.len()));
        }
        let final_plan = s
            .feed(STOP.as_bytes(), None, true, &mut |_| {
                panic!("duplicate preview")
            })
            .unwrap()
            .unwrap();
        assert_eq!(previews, [final_plan]);
    }

    #[test]
    fn no_effect_until_explicit_success_and_never_from_images() {
        let mut s = Stream::default();
        let mut never = |_: &Plan| panic!("launch preview");
        assert!(s
            .feed(event(OPEN).as_bytes(), None, false, &mut never)
            .unwrap()
            .is_none());
        assert!(matches!(
            s.feed(STOP.as_bytes(), None, false, &mut never),
            Ok(Some(Plan::OpenApp { .. }))
        ));
        let whole = format!("{}{STOP}", event(OPEN));
        assert!(Stream::default()
            .feed(whole.as_bytes(), None, true, &mut never)
            .is_err());
        for end in [
            "data: [DONE]\n\n",
            "data: {\"error\":{}}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{}]}}]}\n\n",
        ] {
            assert!(Stream::default()
                .feed(
                    format!("{}{end}", event(OPEN)).as_bytes(),
                    None,
                    false,
                    &mut never
                )
                .is_err());
        }
    }

    #[test]
    fn invalid_content_cannot_escape_validation() {
        for raw in [
            r#"{"kind":"guide_element","element_id":"missing","label":"a","instruction":"click"}"#,
            r#"{"kind":"answer","text":"a","extra":1}"#,
            r#"{"kind":"answer","text":""}"#,
            &"x".repeat(MAX_CONTENT + 1),
        ] {
            assert!(Stream::default()
                .feed(
                    format!("{}{STOP}", event(raw)).as_bytes(),
                    None,
                    false,
                    &mut |_| panic!("invalid preview")
                )
                .is_err());
        }
    }

    // The local server withholds the tail until the test allows it. An
    // implementation that buffers to EOF cannot pass the preview assertion.
    async fn serve(
        mime: &'static str,
        prefix: String,
        tail: &'static str,
    ) -> (Response, Sender<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            for line in BufReader::new(&mut socket).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            write!(socket,"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n\r\n{prefix}",prefix.len()+tail.len()).unwrap();
            if !tail.is_empty() && rx.recv_timeout(Duration::from_secs(5)).is_ok() {
                let _ = socket.write_all(tail.as_bytes());
            }
        });
        let response = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap()
            .get(url)
            .send()
            .await
            .unwrap();
        (response, tx)
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    #[test]
    fn preview_arrives_before_server_finishes_and_plain_json_remains_supported() {
        runtime().block_on(async {
            let (response, release) =
                serve("text/event-stream; charset=utf-8", event(GUIDE), STOP).await;
            let result = read(response, Protocol::Chat, None, None, true, |_| {
                release.send(()).unwrap()
            })
            .await
            .unwrap();
            assert!(matches!(result, Plan::GuideRegion { .. }));
            let ordinary =
                json!({"choices":[{"message":{"content":GUIDE},"finish_reason":"stop"}]});
            let (response, _) = serve("application/json", ordinary.to_string(), "").await;
            assert_eq!(
                read(response, Protocol::Chat, None, None, true, |_| panic!(
                    "not a stream"
                ))
                .await
                .unwrap(),
                result
            );
            let (response, _) = serve("text/event-stream", event(OPEN), "").await;
            assert_eq!(
                read(response, Protocol::Chat, None, None, false, |_| panic!()).await,
                Err(INTERRUPTED)
            );
        });
    }

    #[test]
    fn abort_while_waiting_for_terminal_chunk_produces_no_final_plan() {
        runtime().block_on(async {
            let (response, release) = serve("text/event-stream", event(GUIDE), STOP).await;
            let (previewed, seen) = mpsc::channel();
            let job = tokio::spawn(read(
                response,
                Protocol::Chat,
                None,
                None,
                true,
                move |_| previewed.send(()).unwrap(),
            ));
            tokio::time::timeout(Duration::from_secs(3), async {
                while seen.try_recv().is_err() {
                    tokio::task::yield_now().await
                }
            })
            .await
            .expect("no preview before stream completion");
            job.abort();
            assert!(job.await.unwrap_err().is_cancelled());
            drop(release);
        });
    }
}
