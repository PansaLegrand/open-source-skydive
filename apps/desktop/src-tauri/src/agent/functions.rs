//! Native Responses and Chat Completions function items for a scoped session. Only a single
//! completed, offered function may cross into Pi. No partial tool execution.
use super::*;
use serde_json::Value;
const BAD: &str = "The provider returned no valid completed tool or answer.";

#[derive(Debug)]
#[cfg_attr(not(any(test, debug_assertions)), allow(dead_code))]
pub(crate) struct Function<Op> {
    pub operation: Op,
    pub id: String,
    pub name: String,
    pub args: Value,
}
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub(crate) enum Outcome<Op> {
    Function(Function<Op>),
    Answer(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Summary {
    summary: String,
}

// Keep arguments in their original string form through strict decoding.
type BindResult<Op> = Answer<(Value, Op)>;
impl<Op> Function<Op> {
    fn parse(
        item: &Value,
        offered: &[Value],
        bind: impl FnOnce(&str, &str) -> BindResult<Op>,
    ) -> Answer<Self> {
        let id = item["call_id"].as_str().ok_or(BAD)?;
        let name = item["name"].as_str().ok_or(BAD)?;
        let raw = item["arguments"].as_str().ok_or(BAD)?;
        if id.is_empty()
            || id.len() > 160
            || id.chars().any(char::is_control)
            || !offered.iter().any(|schema| schema["name"] == name)
            || item["type"] != "function_call"
            || !(item["status"].is_null() || item["status"] == "completed")
            || raw.len() > 65536
        {
            return Err(BAD);
        }
        let (args, operation) = bind(name, raw)?;
        Ok(Self {
            operation,
            id: id.to_owned(),
            name: name.to_owned(),
            args,
        })
    }
    #[cfg(any(test, debug_assertions))]
    pub fn record(&self, input: &mut Vec<Value>, observed: Value) {
        input.push(json!({"type":"function_call","call_id":self.id,"name":self.name,"arguments":self.args.to_string()}));
        input.push(
            json!({"type":"function_call_output","call_id":self.id,"output":observed.to_string()}),
        );
    }
}

fn decode<Op>(
    reply: &Value,
    offered: &[Value],
    bind: impl FnOnce(&str, &str) -> BindResult<Op>,
) -> Answer<Outcome<Op>> {
    if reply["status"] != "completed"
        || !reply["error"].is_null()
        || !reply["incomplete_details"].is_null()
    {
        return Err(BAD);
    }
    if offered.is_empty() {
        let text = chat::output_text(reply)?;
        let data = serde_json::from_str::<Summary>(text).map_err(|_| BAD)?;
        return Ok(Outcome::Answer(
            validate::normalize_multiline(&data.summary, 4000).ok_or(BAD)?,
        ));
    }
    let mut outputs = reply["output"]
        .as_array()
        .ok_or(BAD)?
        .iter()
        .filter(|item| item["type"] != "reasoning");
    let item = outputs.next().ok_or(BAD)?;
    if outputs.next().is_some() {
        return Err(BAD);
    }
    Ok(Outcome::Function(Function::parse(item, offered, bind)?))
}

#[cfg(debug_assertions)]
pub(crate) async fn infer<Op>(
    cfg: &Settings,
    input: &[Value],
    offered: &[Value],
    bind: impl FnOnce(&str, &str) -> BindResult<Op>,
) -> Answer<Outcome<Op>> {
    if cfg.protocol != Protocol::Responses {
        return Err(BAD);
    }
    let mut body =
        json!({"model":cfg.model,"input":input,"stream":false,"reasoning":{"effort":"low"}});
    if offered.is_empty() {
        body["text"] = json!({"format":{"type":"json_schema","name":"summary","strict":true,
            "schema":{"type":"object","required":["summary"],"additionalProperties":false,"properties":{"summary":{"type":"string"}}}}});
    } else {
        body["tools"] = json!(offered);
        body["tool_choice"] = json!("auto");
        body["parallel_tool_calls"] = json!(false);
    }
    let mut request = transport(cfg)?
        .post(cfg.protocol.endpoint(&cfg.base)?)
        .json(&body);
    if !cfg.key.is_empty() {
        request = request.bearer_auth(&cfg.key);
    }
    let mut response = request
        .timeout(Duration::from_secs(65))
        .send()
        .await
        .map_err(|_| "Provider unreachable.")?;
    println!("report_status={}", response.status().as_u16());
    if !response.status().is_success() {
        return Err("Provider rejected the function request.");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| BAD)? {
        if bytes.len() + chunk.len() > 1_048_576 {
            return Err(BAD);
        }
        bytes.extend_from_slice(&chunk);
    }
    let parsed: Value = serde_json::from_slice(&bytes).map_err(|_| {
        println!("report_failure=invalid_envelope");
        BAD
    })?;
    crate::session::pi::trial::usage(&parsed);
    decode(&parsed, offered, bind).inspect_err(|_| {
        let category = if parsed["status"] != "completed" {
            "not_completed"
        } else if offered.is_empty() {
            "summary_schema"
        } else if parsed["output"]
            .as_array()
            .is_some_and(|items| items.iter().any(|i| i["type"] == "function_call"))
        {
            "invalid_function"
        } else {
            "missing_function"
        };
        println!("report_failure={category}");
    })
}

// Responses can serialize the already-restricted tools directly. Keep
// those same immutable schemas for checking streamed and terminal names.
#[derive(Serialize)]
struct FunctionBody<'a> {
    #[serde(flatten)]
    body: Value,
    tools: std::borrow::Cow<'a, [Value]>,
}

fn function_body(protocol: Protocol, mut body: Value, offered: &[Value]) -> FunctionBody<'_> {
    use std::borrow::Cow;

    body["stream"] = json!(true);
    body["tool_choice"] = json!("required");
    body["parallel_tool_calls"] = json!(false);
    let tools = match protocol {
        Protocol::Responses => Cow::Borrowed(offered),
        Protocol::Chat => Cow::Owned(
            offered
                .iter()
                .cloned()
                .map(|mut def| {
                    def.as_object_mut().unwrap().remove("type");
                    let mut wrapper = json!({"type":"function"});
                    wrapper["function"] = def;
                    wrapper
                })
                .collect(),
        ),
    };
    FunctionBody { body, tools }
}

fn chat_item(reply: &Value) -> Answer<Value> {
    let [choice] = reply["choices"].as_array().ok_or(BAD)?.as_slice() else {
        return Err(BAD);
    };
    let msg = &choice["message"];
    let [call] = msg["tool_calls"].as_array().ok_or(BAD)?.as_slice() else {
        return Err(BAD);
    };
    if !reply["error"].is_null()
        || choice["finish_reason"] != "tool_calls"
        || msg["role"] != "assistant"
        || !(msg["content"].is_null() || msg["content"] == "")
        || !msg["refusal"].is_null()
        || !msg["function_call"].is_null()
        || call["type"] != "function"
    {
        return Err(BAD);
    }
    Ok(
        json!({"type":"function_call","call_id":call["id"],"name":call["function"]["name"],"arguments":call["function"]["arguments"]}),
    )
}

pub(super) async fn desktop<Op>(
    cfg: &Settings,
    body: Value,
    offered: &[Value],
    bind: impl FnOnce(&str, &str) -> BindResult<Op>,
    preview: impl FnMut(&str, &str) + Send,
) -> Answer<Op> {
    Ok(select(cfg, body, offered, bind, preview).await?.operation)
}

pub(super) async fn select<Op>(
    cfg: &Settings,
    body: Value,
    offered: &[Value],
    bind: impl FnOnce(&str, &str) -> BindResult<Op>,
    mut preview: impl FnMut(&str, &str) + Send,
) -> Answer<Function<Op>> {
    if offered.is_empty() {
        return Err(BAD);
    }
    let visual = offered.iter().any(|s| s["name"] == "guide_region");
    let mut request = transport(cfg)?
        .post(cfg.protocol.endpoint(&cfg.base)?)
        .timeout(Duration::from_secs(if visual { 90 } else { 45 }))
        .header(
            reqwest::header::ACCEPT,
            "text/event-stream, application/json",
        )
        .json(&function_body(cfg.protocol, body, offered));
    if !cfg.key.is_empty() {
        request = request.bearer_auth(&cfg.key);
    }
    let mut response = request
        .send()
        .await
        .map_err(|_| "Planner unreachable. Check the connection.")?;
    #[cfg(debug_assertions)]
    crate::session::pi::trial::http(response.status().as_u16());
    if !response.status().is_success() {
        return Err("Planner rejected the tool request. Check model and tool support.");
    }
    let sse = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("text/event-stream"));
    let mut stream = tool_stream::Stream::new(cfg.protocol);
    let mut bytes = Vec::new();
    let reply: Value = loop {
        let Some(chunk) = response.chunk().await.map_err(|_| BAD)? else {
            if sse {
                return Err(chat::INTERRUPTED);
            }
            break serde_json::from_slice(&bytes).map_err(|_| BAD)?;
        };
        if sse {
            if let Some(reply) = stream.feed(&chunk, &mut preview)? {
                break reply;
            }
        } else {
            if bytes.len() + chunk.len() > 1_048_576 {
                return Err(BAD);
            }
            bytes.extend_from_slice(&chunk);
        }
    };
    #[cfg(debug_assertions)]
    crate::session::pi::trial::usage(&reply);
    let f = match cfg.protocol {
        Protocol::Chat => Function::parse(&chat_item(&reply)?, offered, bind)?,
        Protocol::Responses => match decode(&reply, offered, bind)? {
            Outcome::Function(f) => f,
            Outcome::Answer(_) => return Err(BAD),
        },
    };
    Ok(f)
}

#[cfg(test)]
#[test]
fn chat_requires_exactly_one_final_call_and_no_mixed_text() {
    let schemas = Menu::reference(Profile::Guide).tools().unwrap();
    let body = serde_json::to_value(function_body(Protocol::Chat, json!({}), &schemas)).unwrap();
    assert_eq!(body["tools"][0]["function"]["name"], "answer");
    assert!(body["tools"][0]["function"]["type"].is_null());
    let call = json!({"type":"function","id":"a","function":{"name":"answer","arguments":"{\"text\":\"hello\"}"}});
    let ok = json!({"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","tool_calls":[call]}}]});
    assert!(Function::parse(&chat_item(&ok).unwrap(), &schemas, desktop_tools::bind).is_ok());
    for mode in 0..5 {
        let mut bad = ok.clone();
        match mode {
            0 => bad["choices"][0]["finish_reason"] = json!("length"),
            1 => bad["choices"][0]["message"]["content"] = json!("also"),
            2 => bad["choices"][0]["message"]["tool_calls"] = json!([call, call]),
            3 => bad["choices"][0]["message"]["refusal"] = json!("no"),
            _ => bad["error"] = json!({}),
        }
        assert!(chat_item(&bad).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn function_calls_require_one_complete_offered_item_and_strict_arguments() {
        let f = json!({"type":"function_call","name":"click_element","call_id":"t7","status":"completed","arguments":r#"{"element_id":"a"}"#});
        let ok = json!({"status":"completed","output":[{"type":"reasoning"},f]});
        #[derive(Deserialize, Serialize)]
        #[serde(deny_unknown_fields)]
        struct Example {
            element_id: String,
        }
        let allowed = &[json!({"name":"click_element"})];
        let decode = |response: &Value, schemas: &[Value]| {
            super::decode(response, schemas, |_, raw| {
                let item = serde_json::from_str::<Example>(raw).map_err(|_| BAD)?;
                Ok((json!(item), ()))
            })
        };
        let Outcome::Function(function) = decode(&ok, allowed).unwrap() else {
            panic!()
        };
        let mut items = vec![];
        function.record(&mut items, json!({"revision":2}));
        assert_eq!(items[0]["call_id"], items[1]["call_id"]);
        assert_eq!(items[1]["type"], "function_call_output");
        assert!(decode(&ok, &[]).is_err());
        assert!(decode(&ok, &[json!({"name":"scroll"})]).is_err());
        for mode in 0..7 {
            let mut bad = ok.clone();
            match mode {
                0 => bad["status"] = json!("incomplete"),
                1 => bad["output"] = json!([f, f]),
                2 => {
                    bad["output"][1]["arguments"] = json!(r#"{"element_id":"a","url":"different"}"#)
                }
                3 => {
                    bad["output"][1]["arguments"] = json!(r#"{"element_id":"a","element_id":"b"}"#)
                }
                4 => bad["output"][1]["status"] = json!("in_progress"),
                5 => bad["error"] = json!({"code":401}),
                _ => bad["output"][1]["call_id"] = json!(""),
            }
            assert!(decode(&bad, allowed).is_err());
        }
    }
}

#[cfg(test)]
mod latency;
