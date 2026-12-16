//! Stable speech may request a model proposal. Only interruption is local.
use super::*;
#[derive(Clone, Serialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Route {
    Ask,
    Stop,
    Reply { message: String },
}

pub(crate) fn display_name(name: &str) -> String {
    if name.chars().any(char::is_uppercase) {
        return name.to_owned();
    }
    let mut chars = name.chars();
    if let Some(first) = chars.next() {
        format!("{}{}", first.to_uppercase(), chars.as_str())
    } else {
        String::new()
    }
}

// Speech is held for an explicit sharing decision. No local intent inference.
pub(super) fn speech_route(text: &str) -> Answer<Route> {
    if text.trim().is_empty() || text.len() > 16384 {
        return Err("Invalid transcript.");
    }
    Ok(if interrupt(text) {
        Route::Stop
    } else {
        Route::Ask
    })
}

pub(super) fn interrupt(text: &str) -> bool {
    matches!(
        text.trim()
            .trim_end_matches(['.', '!', '?'])
            .to_ascii_lowercase()
            .as_str(),
        "stop" | "cancel" | "pause" | "wait" | "hold on" | "please stop"
    )
}

#[test]
fn natural_requests_never_dispatch_locally() {
    for input in [
        "open Pages",
        "open browser",
        "wider",
        "open a new doc in pages",
        "replace Draft with Final",
        "打开浏览器",
        "don't open Pages",
    ] {
        assert_eq!(speech_route(input), Ok(Route::Ask));
    }
    assert_eq!(speech_route("Stop!"), Ok(Route::Stop));
}
