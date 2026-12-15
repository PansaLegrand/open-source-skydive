//! One reviewed workspace-level private page. Credentials are never sent to
//! the LLM. No search, sharing, update, deletion, public links or POST retries.
use crate::agent::{client, decode, Answer, Plan};
use reqwest::blocking::{Client, RequestBuilder};
use serde_json::{json, Value};
const API: &str = "https://api.notion.com/v1";
const UNKNOWN: &str =
    "Could not verify creation. Check Notion’s Private section before trying again.";
const MISMATCH:&str="A page may exist, but its private parent, title or content did not match. Check Notion before retrying.";
fn headers(b: RequestBuilder, key: &str) -> RequestBuilder {
    b.bearer_auth(key).header("Notion-Version", "2026-12-01")
}
fn request(plan: &Plan) -> Answer<Value> {
    let Plan::Page { title, paragraphs } = plan else {
        return Err("Only a reviewed draft can create a page.");
    };
    let blocks:Vec<_>=paragraphs.iter().map(|text|json!({"object":"block","type":"paragraph","paragraph":{"rich_text":[{"type":"text","text":{"content":text}}]}})).collect();
    Ok(
        json!({"parent":{"type":"workspace","workspace":true},"properties":{"title":{"type":"title","title":[{"type":"text","text":{"content":title}}]}},"children":blocks}),
    )
}
fn read(client: &Client, api: &str, key: &str, path: &str) -> Answer<Value> {
    let r = headers(client.get(format!("{api}/{path}")), key)
        .send()
        .map_err(|_| UNKNOWN)?;
    decode(r).map_err(|_| UNKNOWN)
}
fn join_text(value: &Value) -> Option<String> {
    value
        .as_array()?
        .iter()
        .map(|v| v["plain_text"].as_str())
        .collect::<Option<String>>()
}
fn matches(plan: &Plan, id: &str, page: &Value, blocks: &Value) -> bool {
    let Plan::Page { title, paragraphs } = plan else {
        return false;
    };
    if page["id"] != id
        || page["parent"]["type"] != "workspace"
        || page["parent"]["workspace"] != true
        || page["in_trash"] != false
        || join_text(&page["properties"]["title"]["title"]).as_ref() != Some(title)
        || blocks["has_more"] != false
    {
        return false;
    }
    let Some(list) = blocks["results"].as_array() else {
        return false;
    };
    list.len() == paragraphs.len()
        && list.iter().zip(paragraphs).all(|(block, text)| {
            block["type"] == "paragraph"
                && join_text(&block["paragraph"]["rich_text"]).as_ref() == Some(text)
        })
}
pub fn create(key: &str, plan: &Plan) -> Answer<String> {
    if key.is_empty() {
        return Err("Connect a Notion personal access token first.");
    }
    send(&client()?, API, key, plan)
}

fn send(http: &Client, api: &str, key: &str, plan: &Plan) -> Answer<String> {
    let body = request(plan)?;
    let r = headers(http.post(format!("{api}/pages")), key)
        .json(&body)
        .send()
        .map_err(|_| UNKNOWN)?;
    if r.status().is_client_error() && r.status().as_u16() != 408 {
        return Err("Notion declined creation. Check the token, its workspace and page access.");
    }
    let created = decode(r).map_err(|_| UNKNOWN)?;
    let id = created["id"]
        .as_str()
        .filter(|s| s.len() == 36 && s.bytes().all(|b| b == b'-' || b.is_ascii_hexdigit()))
        .ok_or(UNKNOWN)?;
    let page = read(http, api, key, &format!("pages/{id}"))?;
    let blocks = read(http, api, key, &format!("blocks/{id}/children"))?;
    if !matches(plan, id, &page, &blocks) {
        return Err(MISMATCH);
    }
    Ok(format!("https://www.notion.so/{}", id.replace('-', "")))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Plan {
        Plan::Page {
            title: "Test".into(),
            paragraphs: vec!["Content".into()],
        }
    }
    #[test]
    fn private_parent_only() {
        let req = request(&sample()).unwrap();
        assert_eq!(req["parent"], json!({"type":"workspace","workspace":true}));
        assert_eq!(
            req["children"][0]["paragraph"]["rich_text"][0]["text"]["content"],
            "Content"
        );
        assert!(request(&Plan::Open {
            app: "Notion".into()
        })
        .is_err());
        assert!(create("", &sample()).is_err());
    }
    #[test]
    fn readback_must_match_every_field() {
        let page = json!({"id":"one","parent":{"type":"workspace","workspace":true},"in_trash":false,"properties":{"title":{"title":[{"plain_text":"Test"}]}}});
        let blocks = json!({"has_more":false,"results":[{"type":"paragraph","paragraph":{"rich_text":[{"plain_text":"Con"},{"plain_text":"tent"}]}}]});
        assert!(matches(&sample(), "one", &page, &blocks));
        assert!(!matches(&sample(), "two", &page, &blocks));
        for k in ["parent", "in_trash", "properties"] {
            let mut bad = page.clone();
            bad[k] = Value::Null;
            assert!(!matches(&sample(), "one", &bad, &blocks));
        }
        let mut other = blocks.clone();
        other["results"][0]["paragraph"]["rich_text"][1]["plain_text"] = json!("text");
        assert!(!matches(&sample(), "one", &page, &other));
    }
    #[test]
    fn single_post_followed_by_independent_page_and_block_reads() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}/v1", listener.local_addr().unwrap());
        let id = "00000000-0000-0000-0000-000000000042";
        let server = std::thread::spawn(move || {
            let sequence = [
                ("POST /v1/pages ".to_owned(), json!({"id":id})),
                (
                    format!("GET /v1/pages/{id} "),
                    json!({"id":id,"parent":{"type":"workspace","workspace":true},"in_trash":false,"properties":{"title":{"title":[{"plain_text":"Test"}]}}}),
                ),
                (
                    format!("GET /v1/blocks/{id}/children "),
                    json!({"has_more":false,"results":[{"type":"paragraph","paragraph":{"rich_text":[{"plain_text":"Content"}]}}]}),
                ),
            ];
            for (path, payload) in sequence {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(std::time::Duration::from_secs(4)))
                    .unwrap();
                let mut reader = BufReader::new(&mut socket);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert!(line.starts_with(&path));
                let mut length = 0;
                let mut authorized = false;
                loop {
                    line.clear();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    let (field, value) = line.split_once(':').unwrap();
                    match field.to_ascii_lowercase().as_str() {
                        "content-length" => length = value.trim().parse().unwrap(),
                        "authorization" => authorized = value.trim() == "Bearer test-only",
                        _ => {}
                    }
                }
                assert!(authorized);
                if path.starts_with("POST") {
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    assert_eq!(
                        serde_json::from_slice::<Value>(&body).unwrap(),
                        request(&sample()).unwrap()
                    );
                }
                let raw = payload.to_string();
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                    raw.len(),
                    raw
                )
                .unwrap();
            }
        });
        let http = Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        let result = send(&http, &api, "test-only", &sample()).unwrap();
        assert!(result.ends_with("00000000000000000000000000000042"));
        server.join().unwrap();
    }
}
