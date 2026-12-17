//! Build Responses requests from the same trusted observations as Chat Completions.
//! No hosted tools. A completed text item is still only a local planner proposal.
use super::Turn;
use serde_json::{json, Value};

pub(super) fn request(
    model: &str,
    history: &[Turn],
    text: &str,
    image: Option<&str>,
    system: &str,
) -> Value {
    let mut input = vec![json!({"role":"system","content":[{"type":"input_text","text":system}]})];
    for turn in history {
        let ty = if turn.role == "assistant" {
            "output_text"
        } else {
            "input_text"
        };
        input.push(json!({"role":turn.role,"content":[{"type":ty,"text":turn.content}]}));
    }
    let mut content = vec![json!({"type":"input_text","text":text})];
    if let Some(data) = image {
        content.push(json!({"type":"input_image","image_url":data}));
    }
    // Move the prompt and any approved JPEG through the envelope once.
    let mut user = json!({"role":"user"});
    user["content"] = Value::Array(content);
    input.push(user);
    let mut body = json!({"model":model,"stream":true});
    body["input"] = Value::Array(input);
    if model.starts_with("gpt-6") {
        body["reasoning"] = json!({"effort":"low"});
    }
    #[cfg(debug_assertions)]
    if let Some(effort) = crate::session::pi::trial::effort() {
        body["reasoning"] = json!({"effort":effort});
    }
    body
}

#[cfg(test)]
mod tests {
    use super::super::instructions;
    use super::*;
    #[test]
    fn image_and_correction_use_responses_content_types() {
        let history = [
            Turn {
                role: "user".into(),
                content: "Find".into(),
            },
            Turn {
                role: "assistant".into(),
                content: "One".into(),
            },
        ];
        let payload = request(
            "gpt-6-sol",
            &history,
            "The other one",
            Some("image"),
            instructions(true),
        );
        assert_eq!(payload["input"][0]["role"], "system");
        assert_eq!(
            payload["input"][0]["content"][0]["text"],
            instructions(true)
        );
        assert_eq!(
            request("custom", &[], "test", None, instructions(false))["input"][0]["content"][0]
                ["text"],
            instructions(false)
        );
        assert_eq!(payload["input"][1]["content"][0]["type"], "input_text");
        assert_eq!(payload["input"][2]["content"][0]["type"], "output_text");
        assert_eq!(
            payload["input"][3]["content"][1],
            json!({"type":"input_image","image_url":"image"})
        );
        assert!(payload.get("tools").is_none());
        assert_eq!(payload["stream"], true);
        assert!(request("custom", &[], "test", None, instructions(false))
            .get("reasoning")
            .is_none());
    }
}
