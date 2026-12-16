//! Native Responses function items for a scoped session. Only a single
//! completed, offered function may cross into Pi. No partial tool execution.
use super::*;
use serde_json::Value;
const BAD: &str = "The provider returned no valid completed tool or answer.";
const DEFINITIONS: &str = include_str!("../../../pi/functions.json");

#[derive(Debug)]
pub(crate) struct Function {
    pub id: String,
    pub name: String,
    pub args: Value,
}
pub(crate) enum Outcome {
    Function(Function),
    Answer(String),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Text {
    element_id: String,
    text: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Click {
    element_id: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Scroll {}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Summary {
    summary: String,
}

impl Function {
    fn parse(item: &Value, offered: &[&str]) -> Answer<Self> {
        let id = item["call_id"].as_str().ok_or(BAD)?;
        let name = item["name"].as_str().ok_or(BAD)?;
        let raw = item["arguments"].as_str().ok_or(BAD)?;
        if id.is_empty()
            || id.len() > 160
            || id.chars().any(char::is_control)
            || !offered.contains(&name)
            || item["type"] != "function_call"
            || !(item["status"].is_null() || item["status"] == "completed")
            || raw.len() > 1024
        {
            return Err(BAD);
        }
        let args = match name {
            "type_text" => json!(serde_json::from_str::<Text>(raw).map_err(|_| BAD)?),
            "click_element" => json!(serde_json::from_str::<Click>(raw).map_err(|_| BAD)?),
            "scroll" => json!(serde_json::from_str::<Scroll>(raw).map_err(|_| BAD)?),
            _ => return Err(BAD),
        };
        Ok(Self {
            id: id.to_owned(),
            name: name.to_owned(),
            args,
        })
    }
    pub fn record(&self, input: &mut Vec<Value>, observed: Value) {
        input.push(json!({"type":"function_call","call_id":self.id,"name":self.name,"arguments":self.args.to_string()}));
        input.push(
            json!({"type":"function_call_output","call_id":self.id,"output":observed.to_string()}),
        );
    }
}

fn decode(reply: &Value, offered: &[&str]) -> Answer<Outcome> {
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
            normalize_multiline(&data.summary, 4000).ok_or(BAD)?,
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
    Ok(Outcome::Function(Function::parse(item, offered)?))
}

pub(crate) async fn infer(cfg: &Settings, input: &[Value], offered: &[&str]) -> Answer<Outcome> {
    if cfg.protocol != Protocol::Responses {
        return Err(BAD);
    }
    let mut body =
        json!({"model":cfg.model,"input":input,"stream":false,"reasoning":{"effort":"low"}});
    if offered.is_empty() {
        body["text"] = json!({"format":{"type":"json_schema","name":"summary","strict":true,
            "schema":{"type":"object","required":["summary"],"additionalProperties":false,"properties":{"summary":{"type":"string"}}}}});
    } else {
        let mut tools: Vec<Value> = serde_json::from_str(DEFINITIONS).map_err(|_| BAD)?;
        tools.retain(|t| t["name"].as_str().is_some_and(|n| offered.contains(&n)));
        if tools.len() != offered.len() {
            return Err(BAD);
        }
        body["tools"] = json!(tools);
        body["tool_choice"] = json!("auto");
        body["parallel_tool_calls"] = json!(false);
    }
    let mut request = client()?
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
    decode(&parsed, offered).inspect_err(|_| {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn function_calls_require_one_complete_offered_item_and_strict_arguments() {
        let f = json!({"type":"function_call","name":"click_element","call_id":"t7","status":"completed","arguments":r#"{"element_id":"a"}"#});
        let ok = json!({"status":"completed","output":[{"type":"reasoning"},f]});
        let allowed = &["click_element"];
        let Outcome::Function(function) = decode(&ok, allowed).unwrap() else {
            panic!()
        };
        let mut items = vec![];
        function.record(&mut items, json!({"revision":2}));
        assert_eq!(items[0]["call_id"], items[1]["call_id"]);
        assert_eq!(items[1]["type"], "function_call_output");
        assert!(decode(&ok, &[]).is_err());
        assert!(decode(&ok, &["scroll"]).is_err());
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
