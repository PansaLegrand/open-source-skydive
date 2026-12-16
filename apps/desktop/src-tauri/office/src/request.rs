//! Only explicit creation or replacement requests can start a file review.
//! Literal content never becomes a path, an app command, or a planner prompt.
use super::Result;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Create {
        title: Option<String>,
        body: String,
    },
    Replace {
        from: String,
        to: String,
        kind: Option<&'static str>,
    },
}

const REPLACE: &str = "Try Replace “Draft” with “Final” in my presentation. Use quotes for phrases. Nothing was sent or saved.";
const CREATE: &str =
    "Try Create a document titled “Meeting notes” with text “Review the July metrics.”";
const NAME: &str = "Choose a short document title without a path or reserved file characters.";

/// Check a single filename component against the same restrictions on both platforms.
pub fn safe_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    !name.is_empty()
        && name.trim() == name
        && name.len() <= 180
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.chars().count() == 4
            && stem.ends_with(|c: char| c.is_numeric()))
}

fn remove<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())
        .filter(|t| t.eq_ignore_ascii_case(prefix))
        .map(|_| &s[prefix.len()..])
}

fn quoted(s: &str) -> Option<(&str, &str)> {
    let first = s.chars().next()?;
    let close = match first {
        '“' => '”',
        '‘' => '’',
        '"' | '\'' => first,
        _ => return None,
    };
    s[first.len_utf8()..].split_once(close)
}

fn literal(s: &str) -> Option<(&str, &str)> {
    if let Some(pair) = quoted(s) {
        return Some(pair);
    }
    // Unquoted single words work with dictation. Never guess a boundary
    // between a multiword replacement and a following instruction.
    let word = s.split_whitespace().next()?;
    (word
        .chars()
        .all(|c| c.is_alphanumeric() || "-_".contains(c))
        && !matches!(
            word.to_ascii_lowercase().as_str(),
            "stop" | "cancel" | "pause" | "wait" | "never" | "not" | "no"
        ))
    .then_some((word, &s[word.len()..]))
}

fn kind(s: &str) -> Result<Option<&'static str>> {
    if s.is_empty() {
        return Ok(None);
    }
    let rest = remove(s, "in ").ok_or(REPLACE)?;
    let noun = ["my ", "the ", "this ", "a "]
        .iter()
        .find_map(|p| remove(rest, p))
        .unwrap_or(rest);
    match noun.to_ascii_lowercase().as_str() {
        "document" | "word document" | "word file" | "docx" | "docx file" => Ok(Some("docx")),
        "presentation"
        | "powerpoint"
        | "powerpoint presentation"
        | "powerpoint file"
        | "slides"
        | "deck"
        | "ppt"
        | "pptx"
        | "pptx file" => Ok(Some("pptx")),
        "file" => Ok(None),
        _ => Err(REPLACE),
    }
}

fn replace(s: &str) -> Result<Request> {
    let (from, rest) = literal(s.trim()).ok_or(REPLACE)?;
    let rest = remove(rest.trim_start(), "with ").ok_or(REPLACE)?;
    let (to, ending) = literal(rest.trim_start()).ok_or(REPLACE)?;
    if from.trim().is_empty()
        || to.trim().is_empty()
        || from == to
        || from.len() > 512
        || to.len() > 512
        || (!ending.is_empty() && !ending.starts_with(' '))
    {
        return Err(REPLACE);
    }
    Ok(Request::Replace {
        from: from.into(),
        to: to.into(),
        kind: kind(ending.trim())?,
    })
}

fn authored(s: &str) -> Result<Request> {
    let (title, body) = if let Some((title, rest)) = quoted(s.trim()) {
        let content = remove(rest.trim_start(), "with text ").ok_or(CREATE)?;
        let (body, end) = quoted(content.trim_start()).ok_or(CREATE)?;
        if !end.trim().is_empty() {
            return Err(CREATE);
        }
        (title, body)
    } else {
        // Dictation rarely includes literal quote characters. Only an
        // explicit title/text separator can start a new document review.
        // Everything after that separator is document content, never a step.
        let lower = s.to_ascii_lowercase();
        let (index, separator) = [
            " with the text ",
            " with text ",
            " with the text, ",
            " with text, ",
            " with the text: ",
            " with text: ",
        ]
        .into_iter()
        .filter_map(|p| lower.find(p).map(|i| (i, p)))
        .min_by_key(|(i, _)| *i)
        .ok_or(CREATE)?;
        let title = s[..index].trim_end_matches(',').trim();
        let body = s[index + separator.len()..].trim();
        if title.contains(['“', '”', '"']) || body.starts_with(['“', '"']) {
            return Err(CREATE);
        }
        (title, body)
    };
    if s.chars().any(|c| matches!(c, '\u{fffe}' | '\u{ffff}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
        return Err(CREATE);
    }
    if !safe_name(title) || title.len() > 100 {
        return Err(NAME);
    }
    if body.trim().is_empty() || body.len() > 2800 {
        return Err(CREATE);
    }
    Ok(Request::Create {
        title: Some(title.into()),
        body: body.into(),
    })
}

/// Return `None` for unrelated requests and `Some(Err(_))` for a recognized
/// but invalid file request, so the host can keep its contents local.
pub fn parse(raw: &str) -> Option<Result<Request>> {
    let s = raw.trim().trim_end_matches(['.', '!']).trim_end();
    let s = remove(s, "please ").unwrap_or(s).trim_start();
    let s = ["can you ", "could you ", "would you "]
        .iter()
        .find_map(|p| remove(s, p).map(|t| t.trim_end_matches('?')))
        .unwrap_or(s)
        .trim();
    if let Some(rest) = remove(s, "replace ") {
        return Some(replace(rest));
    }
    let doc = remove(s, "create ").or_else(|| remove(s, "make "))?;
    let doc = remove(doc, "a ").unwrap_or(doc);
    if matches!(
        doc.to_ascii_lowercase().as_str(),
        "blank word document"
            | "blank docx"
            | "blank docx file"
            | "blank .docx"
            | "blank .docx file"
    ) {
        return Some(Ok(Request::Create {
            title: None,
            body: String::new(),
        }));
    }
    for prefix in [
        "document titled ",
        "word document titled ",
        "document called ",
        "word document called ",
    ] {
        if let Some(t) = remove(doc, prefix) {
            let title_and_body = if quoted(t).is_some() {
                t
            } else {
                // Preserve final punctuation in dictated, unquoted content.
                let raw = raw.trim();
                let Some(start) = raw.rfind(t) else {
                    return Some(Err(CREATE));
                };
                &raw[start..]
            };
            return Some(authored(title_and_body));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spoken_doc_needs_explicit_boundaries_and_preserves_literal_body() {
        for phrase in [
            "Create a document titled Meeting Notes with Text Review the July metrics.",
            "Create a document titled Meeting Notes, with the text, Review the July metrics.",
        ] {
            assert_eq!(
                parse(phrase).unwrap().unwrap(),
                Request::Create {
                    title: Some("Meeting Notes".into()),
                    body: "Review the July metrics.".into()
                }
            );
        }
        for phrase in [
            "create a document titled Notes and email it",
            "create a document titled ../notes with text hello",
            "create a document titled Notes with text \"unterminated",
        ] {
            assert!(parse(phrase).unwrap().is_err());
        }
    }

    #[test]
    fn bounded_copy_requests_preserve_literal_spaces_and_require_full_consumption() {
        assert_eq!(
            parse("Please replace “R & D” with “Q4  results” in my presentation.")
                .unwrap()
                .unwrap(),
            Request::Replace {
                from: "R & D".into(),
                to: "Q4  results".into(),
                kind: Some("pptx")
            }
        );
        assert!(matches!(
            parse("Replace Draft with Final in the Word document."),
            Some(Ok(Request::Replace {
                kind: Some("docx"),
                ..
            }))
        ));
        assert!(matches!(
            parse("create a document titled \"Agenda\" with text \"Open Calculator and save it.\""),
            Some(Ok(Request::Create { .. }))
        ));
        for text in [
            "replace Draft with Final and email it",
            "replace x with x",
            "replace Draft with Final in ~/Desktop",
            "replace X with Y on slide 3",
            "replace x with y in my presentation then send it",
            "create a document titled “../bad” with text “ok”",
            "create a document titled “Good” with text “ok” and share it",
        ] {
            assert!(parse(text).unwrap().is_err(), "{text}");
        }
        for text in [
            "open a new doc in pages",
            "Don't replace Draft with Final",
            "Where is Replace?",
            "create a blank document in Pages",
        ] {
            assert!(parse(text).is_none());
        }
        for name in [
            "..",
            ".hidden",
            "C:\\test",
            "NUL",
            "COM1.tmp",
            "file. ",
            "A/B",
            "a\u{202e}b",
        ] {
            assert!(!safe_name(name));
        }
    }
}
