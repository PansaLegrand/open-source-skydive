//! One bounded tool stream per request. Fragments can produce a read-only
//! preview, never a proposed action or a receipt. The final envelope wins
//! only when it matches every accumulated function field.
use super::{chat, stream_guard::StreamGuard, Answer, Protocol};
use serde_json::{json, Value};
const BAD: &str = "Incomplete or conflicting planner tool stream. No action was issued.";
const LIMIT: usize = 1_048_576;
#[derive(Default)]
struct Call {
    name: String,
    id: String,
    guard: StreamGuard,
    index: Option<u64>,
    item: Option<String>,
    closed: bool,
}
impl Call {
    fn args(&self) -> &str {
        self.guard.emitted()
    }
    fn slot(&mut self, msg: &Value) -> Answer<()> {
        if let Some(i) = msg.get("output_index") {
            let i = i.as_u64().ok_or(BAD)?;
            if *self.index.get_or_insert(i) != i {
                return Err(BAD);
            }
        }
        if let Some(s) = msg.get("item_id").or_else(|| msg["item"].get("id")) {
            let s = s.as_str().ok_or(BAD)?;
            if self.item.get_or_insert_with(|| s.to_owned()) != s {
                return Err(BAD);
            }
        }
        Ok(())
    }
    fn identity(&mut self, name: &Value, id: &Value) -> Answer<()> {
        for (slot, field) in [(&mut self.name, name), (&mut self.id, id)] {
            if field.is_null() {
                continue;
            }
            let value = field.as_str().ok_or(BAD)?;
            if value.is_empty() || value.len() > 160 || (!slot.is_empty() && slot != value) {
                return Err(BAD);
            }
            if slot.is_empty() {
                slot.push_str(value);
            }
        }
        Ok(())
    }
    fn append(&mut self, part: &str) -> Answer<()> {
        self.append_guarded(part, None, None)
    }
    fn append_guarded(
        &mut self,
        part: &str,
        offset: Option<usize>,
        attempt: Option<u32>,
    ) -> Answer<()> {
        if self.closed {
            return Err(BAD);
        }
        self.guard.push_delta(part, offset, attempt)?;
        self.guard.check_incremental_batch(&self.name)?;
        Ok(())
    }
    fn seal(&mut self, raw: &Value) -> Answer<()> {
        if self.guard.has_pending_gaps() {
            return Err(BAD);
        }
        let raw = raw.as_str().ok_or(BAD)?;
        if !self.args().is_empty() && self.args() != raw {
            let same_obj = matches!(
                (
                    serde_json::from_str::<Value>(self.args()),
                    serde_json::from_str::<Value>(raw),
                ),
                (Ok(Value::Object(a)), Ok(Value::Object(b))) if a == b
            );
            if !same_obj {
                return Err(BAD);
            }
        }
        if self.args().is_empty() {
            self.append(raw)?;
        }
        self.closed = true;
        Ok(())
    }
}

pub(super) struct Stream {
    protocol: Protocol,
    pending: Vec<u8>,
    data: String,
    size: usize,
    call: Call,
    previewed: bool,
    finished: bool,
}
impl Stream {
    pub(super) fn new(protocol: Protocol) -> Self {
        Self {
            protocol,
            pending: vec![],
            data: String::new(),
            size: 0,
            call: Call::default(),
            previewed: false,
            finished: false,
        }
    }
    pub(super) fn feed(
        &mut self,
        chunk: &[u8],
        preview: &mut impl FnMut(&str, &str),
    ) -> Answer<Option<Value>> {
        self.size = self.size.checked_add(chunk.len()).ok_or(BAD)?;
        if self.size > LIMIT {
            return Err(BAD);
        }
        for &byte in chunk {
            if byte != b'\n' {
                self.pending.push(byte);
                continue;
            }
            let line = std::str::from_utf8(&self.pending)
                .map_err(|_| BAD)?
                .trim_end_matches('\r');
            if let Some(part) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(part.strip_prefix(' ').unwrap_or(part));
            } else if line.is_empty() && !self.data.is_empty() {
                let data = std::mem::take(&mut self.data);
                if let Some(done) = self.event(data.trim())? {
                    return Ok(Some(done));
                }
                if !self.previewed
                    && matches!(
                        self.call.name.as_str(),
                        "answer" | "guide_element" | "guide_region" | "clarify"
                    )
                    && self.call.args().trim_end().ends_with('}')
                {
                    preview(&self.call.name, self.call.args());
                    self.previewed = true;
                }
            }
            self.pending.clear();
        }
        Ok(None)
    }
    fn event(&mut self, data: &str) -> Answer<Option<Value>> {
        if data == "[DONE]" {
            if self.protocol != Protocol::Chat
                || !self.finished
                || self.call.guard.has_pending_gaps()
            {
                return Err(BAD);
            }
            return Ok(Some(
                json!({"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","tool_calls":[
                    {"id":self.call.id,"type":"function","function":{"name":self.call.name,"arguments":self.call.args()}}
                ]}}]}),
            ));
        }
        let msg: Value = serde_json::from_str(data).map_err(|_| BAD)?;
        if !msg["error"].is_null() {
            return Err(BAD);
        }
        if !self.call.guard.accept_frame(&msg, data)? {
            return Ok(None);
        }
        match self.protocol {
            Protocol::Responses => self.responses(&msg),
            Protocol::Chat => self.chat(&msg),
        }
    }
    fn chat(&mut self, msg: &Value) -> Answer<Option<Value>> {
        let choices = msg["choices"].as_array().ok_or(BAD)?;
        if choices.is_empty() && msg["usage"].is_object() {
            return Ok(None);
        }
        let [choice] = choices.as_slice() else {
            return Err(BAD);
        };
        let d = &choice["delta"];
        if self.finished
            || !d.is_object()
            || choice["index"].as_u64().is_some_and(|i| i != 0)
            || !(d["content"].is_null() || d["content"] == "")
            || !d["refusal"].is_null()
            || !d["function_call"].is_null()
            || !(d["role"].is_null() || d["role"] == "assistant")
        {
            return Err(BAD);
        }
        if !d["tool_calls"].is_null() {
            let [call] = d["tool_calls"].as_array().ok_or(BAD)?.as_slice() else {
                return Err(BAD);
            };
            if call["index"] != 0 || !(call["type"].is_null() || call["type"] == "function") {
                return Err(BAD);
            }
            let f = &call["function"];
            self.call.identity(&f["name"], &call["id"])?;
            if !f["arguments"].is_null() {
                let off = call
                    .get("offset")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok());
                let att = msg
                    .get("attempt")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok());
                self.call
                    .append_guarded(f["arguments"].as_str().ok_or(BAD)?, off, att)?;
            }
        }
        if !choice["finish_reason"].is_null() {
            if choice["finish_reason"] != "tool_calls"
                || self.call.name.is_empty()
                || self.call.id.is_empty()
                || self.call.guard.has_pending_gaps()
            {
                return Err(BAD);
            }
            self.finished = true;
        }
        Ok(None)
    }
    fn responses(&mut self, msg: &Value) -> Answer<Option<Value>> {
        match msg["type"].as_str().ok_or(BAD)? {
            "response.output_item.added" | "response.output_item.done" => {
                let item = &msg["item"];
                if chat::non_tool_item(item) {
                    return Ok(None);
                }
                if item["type"] != "function_call" {
                    return Err(BAD);
                }
                self.call.slot(msg)?;
                self.call.identity(&item["name"], &item["call_id"])?;
                if msg["type"] == "response.output_item.done" {
                    self.call.seal(&item["arguments"])?;
                } else if let Some(s) = item["arguments"].as_str() {
                    self.call.append(s)?;
                }
            }
            "response.content_part.added" | "response.content_part.done" => {
                if msg["part"]["type"] == "refusal" {
                    return Err(BAD);
                }
            }
            "response.output_text.delta" | "response.output_text.done" => {}
            "response.function_call_arguments.delta" => {
                self.call.slot(msg)?;
                let off = msg
                    .get("offset")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok());
                let att = msg
                    .get("attempt")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok());
                self.call
                    .append_guarded(msg["delta"].as_str().ok_or(BAD)?, off, att)?;
            }
            "response.function_call_arguments.done" => {
                self.call.slot(msg)?;
                self.call.identity(&msg["name"], &msg["call_id"])?;
                self.call.seal(&msg["arguments"])?;
            }
            "response.completed" => {
                let result = &msg["response"];
                let mut items = result["output"]
                    .as_array()
                    .ok_or(BAD)?
                    .iter()
                    .filter(|v| !chat::non_tool_item(v));
                let item = items.next().ok_or(BAD)?;
                if items.next().is_some()
                    || item["type"] != "function_call"
                    || result["status"] != "completed"
                    || !result["error"].is_null()
                    || !result["incomplete_details"].is_null()
                {
                    return Err(BAD);
                }
                self.call.identity(&item["name"], &item["call_id"])?;
                if let (Some(id), Some(expected)) = (item["id"].as_str(), self.call.item.as_deref())
                {
                    if id != expected {
                        return Err(BAD);
                    }
                }
                self.call.seal(&item["arguments"])?;
                return Ok(Some(result.clone()));
            }
            "response.heartbeat" => {
                #[cfg(debug_assertions)]
                crate::session::pi::trial::heartbeat();
            }
            "response.created"
            | "response.in_progress"
            | "response.queued"
            | "response.relay_ready"
            | "response.metadata"
            | "response.reasoning_summary_part.added"
            | "response.reasoning_summary_part.done"
            | "response.reasoning_summary_text.delta"
            | "response.reasoning_summary_text.done"
            | "response.reasoning_text.delta"
            | "response.reasoning_text.done" => {}
            name if chat::inert_metadata(name, msg) => {}
            _ => return Err(BAD),
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn event(value: Value) -> String {
        format!("data: {value}\r\n\r\n")
    }
    #[test]
    fn responses_requires_one_matching_completed_call_even_after_preview() {
        let args = r#"{"text":"français 你好"}"#;
        let call = json!({"type":"function_call","call_id":"a","name":"answer","arguments":args});
        let start = event(
            json!({"type":"response.output_item.added","item":{"type":"function_call","call_id":"a","name":"answer","arguments":""}}),
        ) + &event(
            json!({"type":"response.function_call_arguments.delta","delta":args}),
        );
        for mode in 0..5 {
            let mut stream = Stream::new(Protocol::Responses);
            let mut seen = 0;
            for byte in start.bytes() {
                assert!(stream
                    .feed(&[byte], &mut |_, s| {
                        assert_eq!(s, args);
                        seen += 1;
                    })
                    .unwrap()
                    .is_none());
            }
            assert_eq!(seen, 1);
            let mut reply = json!({"type":"response.completed","response":{"status":"completed","output":[call]}});
            match mode {
                1 => reply["response"]["output"][0]["arguments"] = json!("{}"),
                2 => reply["response"]["output"][0]["call_id"] = json!("b"),
                3 => reply["response"]["output"] = json!([call, call]),
                4 => reply["response"]["status"] = json!("incomplete"),
                _ => {}
            }
            assert_eq!(
                stream
                    .feed(event(reply).as_bytes(), &mut |_, _| panic!())
                    .is_ok(),
                mode == 0
            );
        }
    }
    #[test]
    fn chat_never_previews_effects_and_rejects_parallel_truncated_or_late_calls() {
        let delta = event(
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"1","function":{"name":"open_app","arguments":"{}"}}]}}]}),
        );
        let finish = event(json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]}));
        for (tail, ok) in [
            (finish.clone() + "data: [DONE]\n\n", true),
            ("data: [DONE]\n\n".into(), false),
            (finish + &delta, false),
            (delta.replace("\"index\":0", "\"index\":1"), false),
        ] {
            let mut stream = Stream::new(Protocol::Chat);
            assert!(stream
                .feed(delta.as_bytes(), &mut |_, _| panic!())
                .unwrap()
                .is_none());
            assert_eq!(
                stream.feed(tail.as_bytes(), &mut |_, _| panic!()).is_ok(),
                ok
            );
        }
    }

    #[test]
    fn responses_accepts_commentary_preamble_and_relay_telemetry_while_rejecting_refusals() {
        let args = r#"{"host":"www.youtube.com","query":"sports"}"#;
        let commentary = json!({
            "type": "message",
            "id": "msg_1",
            "role": "assistant",
            "status": "completed",
            "phase": "commentary",
            "content": [{"type": "output_text", "text": "I'll search YouTube for sports videos."}]
        });
        let call = json!({
            "type": "function_call",
            "id": "fc_1",
            "call_id": "call_1",
            "name": "request_search_scope",
            "arguments": args,
            "status": "completed"
        });
        let sse = [
            json!({"type": "gateway.upstream_accepted", "upstream_id": "up_1"}),
            json!({"type": "codex.rate_limits", "plan_type": "business"}),
            json!({"type": "codex.response.metadata", "headers": {"x-etag": "1"}}),
            json!({"type": "response.output_item.added", "output_index": 0, "item": {"type": "message", "id": "msg_1", "role": "assistant", "phase": "commentary"}}),
            json!({"type": "response.content_part.added", "output_index": 0, "part": {"type": "output_text", "text": ""}}),
            json!({"type": "response.output_text.delta", "output_index": 0, "delta": "I'll search YouTube."}),
            json!({"type": "response.output_text.done", "output_index": 0}),
            json!({"type": "response.content_part.done", "output_index": 0, "part": {"type": "output_text", "text": "I'll search YouTube."}}),
            json!({"type": "response.output_item.done", "output_index": 0, "item": commentary}),
            json!({"type": "response.output_item.added", "output_index": 1, "item": {"type": "function_call", "id": "fc_1", "call_id": "call_1", "name": "request_search_scope", "arguments": ""}}),
            json!({"type": "response.function_call_arguments.delta", "output_index": 1, "item_id": "fc_1", "delta": args}),
            json!({"type": "response.function_call_arguments.done", "output_index": 1, "item_id": "fc_1", "arguments": r#"{ "query": "sports", "host": "www.youtube.com" }"#}),
            json!({"type": "response.output_item.done", "output_index": 1, "item": call}),
            json!({"type": "responsesapi.websocket_timing", "timing_metrics": {"total_turn_time_s": 0.9}}),
            json!({"type": "response.completed", "response": {"status": "completed", "output": [commentary, call]}}),
        ]
        .into_iter()
        .map(event)
        .collect::<String>();
        let mut stream = Stream::new(Protocol::Responses);
        let done = stream
            .feed(sse.as_bytes(), &mut |_, _| {})
            .unwrap()
            .unwrap();
        assert_eq!(done["status"], "completed");

        // Refusal parts must still fail closed.
        let refusal =
            event(json!({"type": "response.content_part.added", "part": {"type": "refusal"}}));
        assert!(Stream::new(Protocol::Responses)
            .feed(refusal.as_bytes(), &mut |_, _| {})
            .is_err());
    }

    #[test]
    fn stream_guard_deduplicates_replayed_sse_deltas_and_aborts_smuggled_batch_steps_early() {
        let args = r#"{"steps":[{"action":"focus_field","element_id":"ax:1"},{"action":"type_text","text":"Jev","submit":true}]}"#;
        let call = json!({
            "type": "function_call",
            "id": "fc_b",
            "call_id": "call_b",
            "name": "batch",
            "arguments": args,
            "status": "completed"
        });
        let delta1 = json!({"type":"response.function_call_arguments.delta","sequence_number":2,"output_index":0,"item_id":"fc_b","delta":&args[..54]});
        let delta2 = json!({"type":"response.function_call_arguments.delta","sequence_number":3,"output_index":0,"item_id":"fc_b","delta":&args[54..]});
        let replayed_sse = [
            json!({"type":"response.output_item.added","sequence_number":1,"output_index":0,"item":{"type":"function_call","id":"fc_b","call_id":"call_b","name":"batch","arguments":""}}),
            delta1.clone(),
            delta1, // Exact duplicate SSE frame replayed by proxy
            delta2,
            json!({"type":"response.completed","sequence_number":4,"response":{"status":"completed","output":[call]}}),
        ]
        .into_iter()
        .map(event)
        .collect::<String>();
        let mut stream = Stream::new(Protocol::Responses);
        let done = stream
            .feed(replayed_sse.as_bytes(), &mut |_, _| {})
            .unwrap()
            .unwrap();
        assert_eq!(done["output"][0]["arguments"], args);

        // Smuggled non-batchable step inside `batch` aborts mid-stream on the offending delta.
        let smuggled = [
            json!({"type":"response.output_item.added","output_index":0,"item":{"type":"function_call","id":"fc_x","call_id":"call_x","name":"batch","arguments":""}}),
            json!({"type":"response.function_call_arguments.delta","output_index":0,"item_id":"fc_x","delta":r#"{"steps":[{"action":"export_excel","filename":"bad.xlsx"},"#}),
        ]
        .into_iter()
        .map(event)
        .collect::<String>();
        assert!(Stream::new(Protocol::Responses)
            .feed(smuggled.as_bytes(), &mut |_, _| {})
            .is_err());
    }
}
