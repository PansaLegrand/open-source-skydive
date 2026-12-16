//! Read namespace-qualified XML. Only rewrite changed text spans, preserving
//! surrounding run properties, unknown attributes, layout and part ordering.
use super::{active, Parts, Result, FAILED, INVALID, LIMIT, MATCHES, PROTECTED, XML};
use quick_xml::{
    escape::{escape, unescape},
    events::Event,
    name::{Namespace, ResolveResult},
    reader::NsReader,
    XmlVersion,
};
use std::collections::{BTreeMap, BTreeSet};

const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const MIME: &str = "application/vnd.openxmlformats-officedocument.";
const DOC: &str = "word/document.xml";
const DECK: &str = "ppt/presentation.xml";

struct Tag {
    ns: String,
    local: String,
    start: usize,
    end: usize,
    empty: bool,
}
impl Tag {
    fn is(&self, ns: &str, local: &str) -> bool {
        self.ns == ns && self.local == local
    }
}

type Attrs = BTreeMap<String, String>;

fn walk(
    data: &str,
    root: (&str, &str),
    mut handle: impl FnMut(&[Tag], &Tag, &Attrs) -> Result<()>,
) -> Result<()> {
    if data.chars().any(|c| {
        matches!(c, '\u{fffe}' | '\u{ffff}') || (c < ' ' && !matches!(c, '\t' | '\r' | '\n'))
    }) {
        return Err(INVALID);
    }
    let raw = data.strip_prefix('\u{feff}').unwrap_or(data);
    let bom = data.len() - raw.len();
    let mut reader = NsReader::from_str(raw);
    reader.config_mut().check_comments = true;
    let mut stack: Vec<Tag> = Vec::new();
    let mut seen = false;
    loop {
        let start = reader.buffer_position() as usize + bom;
        let event = reader.read_event().map_err(|_| INVALID)?;
        let empty = matches!(&event, Event::Empty(_));
        match event {
            Event::Decl(e) if start == bom => {
                if e.version().map_err(|_| INVALID)? != "1.0"
                    || e.encoding()
                        .transpose()
                        .map_err(|_| INVALID)?
                        .is_some_and(|s| !s.eq_ignore_ascii_case("utf-8"))
                {
                    return Err(INVALID);
                }
            }
            Event::Start(e) | Event::Empty(e) => {
                if stack.len() >= 96 || e.as_ref().len() > 65536 {
                    return Err(LIMIT);
                }
                let (binding, local) = reader.resolver().resolve_element(e.name());
                let ns = match binding {
                    ResolveResult::Bound(Namespace(value)) => value,
                    ResolveResult::Unbound => "",
                    ResolveResult::Unknown(_) => return Err(INVALID),
                };
                if ns.len() > 2048 {
                    return Err(LIMIT);
                }
                let tag = Tag {
                    ns: ns.to_owned(),
                    local: local.into_inner().to_owned(),
                    start,
                    end: reader.buffer_position() as usize + bom,
                    empty,
                };
                if stack.is_empty() {
                    if seen || !tag.is(root.0, root.1) {
                        return Err(INVALID);
                    }
                    seen = true;
                }
                if stack.last().is_some_and(|t| t.is(W, "t") || t.is(A, "t")) {
                    return Err(INVALID);
                }
                let mut attrs = Attrs::new();
                for item in e.attributes() {
                    if attrs.len() >= 256 {
                        return Err(LIMIT);
                    }
                    let item = item.map_err(|_| INVALID)?;
                    let value = item
                        .normalized_value(XmlVersion::Implicit1_0)
                        .map_err(|_| INVALID)?
                        .into_owned();
                    let name = match reader.resolver().resolve_attribute(item.key) {
                        (ResolveResult::Bound(Namespace(R)), local)
                            if local.into_inner() == "id" =>
                        {
                            "r:id"
                        }
                        (ResolveResult::Unknown(_), _) => return Err(INVALID),
                        _ => item.key.0,
                    };
                    if attrs.insert(name.to_owned(), value).is_some() {
                        return Err(INVALID);
                    }
                }
                handle(&stack, &tag, &attrs)?;
                if !empty {
                    stack.push(tag);
                }
            }
            Event::End(_) => {
                stack.pop().ok_or(INVALID)?;
            }
            Event::Text(t) if !stack.is_empty() || t.trim().is_empty() => {}
            Event::GeneralRef(r) if !stack.is_empty() => {
                unescape(&format!("&{};", r.as_ref())).map_err(|_| INVALID)?;
            }
            Event::Comment(_) if !stack.last().is_some_and(|t| t.is(W, "t") || t.is(A, "t")) => {}
            Event::Eof if seen && stack.is_empty() => return Ok(()),
            _ => return Err(INVALID), // Includes DTDs and processing instructions.
        }
    }
}

fn attr<'a>(attrs: &'a Attrs, name: &str) -> Result<&'a str> {
    attrs
        .get(name)
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(INVALID)
}

fn part<'a>(parts: &'a Parts, name: &str) -> Result<&'a str> {
    std::str::from_utf8(parts.get(name).ok_or(INVALID)?).map_err(|_| INVALID)
}

pub(super) fn targets(parts: &Parts, ext: &str) -> Result<BTreeSet<String>> {
    let (main, kind) = if ext == "docx" {
        (DOC, "wordprocessingml.document.main+xml")
    } else {
        (DECK, "presentationml.presentation.main+xml")
    };
    let mut types = BTreeMap::new();
    walk(
        part(parts, "[Content_Types].xml")?,
        (TYPES, "Types"),
        |parents, tag, a| {
            if parents.is_empty() {
                return Ok(());
            }
            let ty = attr(a, "ContentType")?;
            if active(ty) {
                return Err(PROTECTED);
            }
            if tag.is(TYPES, "Override") {
                let name = attr(a, "PartName")?.strip_prefix('/').ok_or(INVALID)?;
                if !parts.contains_key(name)
                    || types.insert(name.to_owned(), ty.to_owned()).is_some()
                {
                    return Err(INVALID);
                }
            } else if !tag.is(TYPES, "Default") {
                return Err(INVALID);
            }
            Ok(())
        },
    )?;
    if types.get(main) != Some(&format!("{MIME}{kind}")) {
        return Err(INVALID);
    }
    let mut root = false;
    let mut slides = Attrs::new();
    for (name, bytes) in parts
        .iter()
        .filter(|(name, _)| name.to_ascii_lowercase().ends_with(".rels"))
    {
        let mut ids = BTreeSet::new();
        walk(
            std::str::from_utf8(bytes).map_err(|_| INVALID)?,
            (RELS, "Relationships"),
            |ancestors, t, a| {
                if ancestors.is_empty() {
                    return Ok(());
                }
                if !t.is(RELS, "Relationship") || ancestors.len() != 1 {
                    return Err(INVALID);
                }
                let kind = attr(a, "Type")?;
                let target = attr(a, "Target")?;
                let id = attr(a, "Id")?;
                if active(kind) || active(target) {
                    return Err(PROTECTED);
                }
                if !ids.insert(id.to_owned()) {
                    return Err(INVALID);
                }
                if a.get("TargetMode").is_some_and(|m| m != "Internal") {
                    return if kind == format!("{R}/hyperlink") {
                        Ok(())
                    } else {
                        Err(PROTECTED)
                    };
                }
                if name == "_rels/.rels" && kind == format!("{R}/officeDocument") {
                    if root || target.strip_prefix('/').unwrap_or(target) != main {
                        return Err(INVALID);
                    }
                    root = true;
                } else if name == "ppt/_rels/presentation.xml.rels" && kind == format!("{R}/slide")
                {
                    let path = if let Some(path) = target.strip_prefix('/') {
                        path.to_string()
                    } else {
                        format!("ppt/{target}")
                    };
                    let number = path
                        .strip_prefix("ppt/slides/slide")
                        .and_then(|s| s.strip_suffix(".xml"))
                        .ok_or(INVALID)?;
                    if number.is_empty()
                        || !number.bytes().all(|b| b.is_ascii_digit())
                        || types.get(&path) != Some(&format!("{MIME}presentationml.slide+xml"))
                    {
                        return Err(INVALID);
                    }
                    slides.insert(id.to_owned(), path);
                }
                Ok(())
            },
        )?;
    }
    if !root {
        return Err(INVALID);
    }
    if ext == "docx" {
        return Ok(BTreeSet::from([DOC.to_owned()]));
    }
    let mut targets = BTreeSet::new();
    walk(
        part(parts, DECK)?,
        (P, "presentation"),
        |parents, t, attrs| {
            if t.is(P, "sldId") && parents.len() == 2 && parents[1].is(P, "sldIdLst") {
                let path = slides.remove(attr(attrs, "r:id")?).ok_or(INVALID)?;
                if !targets.insert(path) {
                    return Err(INVALID);
                }
            }
            Ok(())
        },
    )?;
    if targets.is_empty() {
        return Err(INVALID);
    }
    Ok(targets)
}

struct Run {
    offset: usize, // decoded byte offset within the paragraph segment
    start: usize,  // source bytes inside the text element
    end: usize,
    space: Option<bool>,
}
#[derive(Default)]
struct Segment {
    text: String,
    runs: Vec<Run>,
}
impl Segment {
    fn end(&self, index: usize) -> usize {
        self.runs
            .get(index + 1)
            .map_or(self.text.len(), |run| run.offset)
    }
}

fn segments(data: &str, word: bool) -> Result<Vec<Segment>> {
    let (root, ns) = if word {
        ((W, "document"), W)
    } else {
        ((P, "sld"), A)
    };
    let mut groups = Vec::new();
    let mut key = None;
    let mut body = false;
    let mut runs = 0;
    walk(data, root, |stack, tag, attrs| {
        if tag.is(W, "body") && stack.len() == 1 {
            if body {
                return Err(INVALID);
            }
            body = true;
        }
        if word && !stack.get(1).is_some_and(|t| t.is(W, "body")) {
            return Ok(());
        }
        if tag.ns == W
            && matches!(
                tag.local.as_str(),
                "fldChar" | "instrText" | "fldSimple" | "ins" | "del" | "moveFrom" | "moveTo"
            )
        {
            return Err("Tracked changes and document fields are unsupported.");
        }
        // Only join runs inside one actual paragraph. A break, tab, object,
        // field or hyperlink boundary must never disappear into a match.
        if tag.ns == ns
            && matches!(
                tag.local.as_str(),
                "br" | "cr"
                    | "tab"
                    | "ptab"
                    | "fld"
                    | "sym"
                    | "drawing"
                    | "object"
                    | "hyperlink"
                    | "noBreakHyphen"
                    | "softHyphen"
            )
        {
            key = None;
        }
        if tag.empty || !tag.is(ns, "t") || !stack.last().is_some_and(|p| p.is(ns, "r")) {
            return Ok(());
        }
        if !word
            && !(stack.get(1).is_some_and(|t| t.is(P, "cSld"))
                && stack.get(2).is_some_and(|t| t.is(P, "spTree"))
                && stack
                    .iter()
                    .rev()
                    .nth(2)
                    .is_some_and(|t| t.is(P, "txBody") || t.is(A, "txBody")))
        {
            return Ok(());
        }
        let Some(parent) = stack.iter().rev().nth(1) else {
            return Err(INVALID);
        };
        if !parent.is(ns, "p") && !parent.is(W, "hyperlink") {
            return Ok(());
        }
        let Some(paragraph) = stack.iter().rev().find(|p| p.is(ns, "p")) else {
            return Err(INVALID);
        };
        if stack.iter().any(|t| t.local == "AlternateContent") {
            return Err(INVALID);
        }
        let end = tag.end
            + data
                .get(tag.end..)
                .and_then(|s| s.find('<'))
                .ok_or(INVALID)?;
        let value = unescape(&data[tag.end..end]).map_err(|_| INVALID)?;
        if value.is_empty() {
            return Ok(());
        }
        let next = (paragraph.start, parent.start);
        if key != Some(next) {
            groups.push(Segment::default());
            key = Some(next);
        }
        let segment = groups.last_mut().ok_or(INVALID)?;
        runs += 1;
        if runs > 100_000 {
            return Err(LIMIT);
        }
        segment.runs.push(Run {
            offset: segment.text.len(),
            start: tag.end,
            end,
            space: attrs.get("xml:space").map(|s| s == "preserve"),
        });
        segment.text.push_str(&value);
        Ok(())
    })?;
    if word && !body {
        return Err(INVALID);
    }
    Ok(groups)
}

// Keep the original formatting boundaries. Each covered run takes as many
// replacement characters as it contributed. The final one takes the rest.
fn distribute(group: &Segment, from: &str, to: &str, count: &mut usize) -> Result<Vec<String>> {
    let mut pieces = vec![String::new(); group.runs.len()];
    let mut written: Vec<usize> = group.runs.iter().map(|r| r.offset).collect();
    for (start, _) in group.text.match_indices(from) {
        *count += 1;
        if *count > MATCHES {
            return Err(LIMIT);
        }
        let stop = start + from.len();
        let mut cursor = start;
        let mut replacement = to;
        let mut i = group.runs.partition_point(|r| r.offset <= start) - 1;
        while cursor < stop {
            let next = stop.min(group.end(i));
            let n = group.text[cursor..next].chars().count();
            let take = if next == stop {
                replacement.len()
            } else {
                replacement
                    .char_indices()
                    .nth(n)
                    .map_or(replacement.len(), |(index, _)| index)
            };
            pieces[i].push_str(&group.text[written[i]..cursor]);
            pieces[i].push_str(&replacement[..take]);
            replacement = &replacement[take..];
            written[i] = next;
            cursor = next;
            i += 1;
        }
    }
    for (i, piece) in pieces.iter_mut().enumerate() {
        piece.push_str(&group.text[written[i]..group.end(i)]);
    }
    Ok(pieces)
}

pub(super) fn edit(
    input: &[u8],
    ext: &str,
    from: &str,
    to: &str,
    count: &mut usize,
) -> Result<Option<Vec<u8>>> {
    let s = std::str::from_utf8(input).map_err(|_| INVALID)?;
    let word = ext == "docx";
    let groups = segments(s, word)?;
    let mut out = String::new();
    let mut written = 0;
    for group in &groups {
        if !group.text.contains(from) {
            continue;
        }
        let pieces = distribute(group, from, to, count)?;
        for (i, (run, replacement)) in group.runs.iter().zip(pieces).enumerate() {
            if replacement == group.text[run.offset..group.end(i)] {
                continue;
            }
            if word && replacement.trim() != replacement && run.space != Some(true) {
                if run.space.is_some() {
                    return Err(INVALID);
                }
                out.push_str(&s[written..run.start - 1]);
                out.push_str(" xml:space=\"preserve\">");
            } else {
                out.push_str(&s[written..run.start]);
            }
            out.push_str(&escape(replacement));
            if out.len() > XML {
                return Err(LIMIT);
            }
            written = run.end;
        }
    }
    if written == 0 {
        return Ok(None);
    }
    out.push_str(&s[written..]);
    if out.len() > XML {
        return Err(LIMIT);
    }
    // Parse the rewritten XML independently. Verify the projected text of
    // each segment against ordinary literal replacement, not the split logic.
    let checked = segments(&out, word)?;
    if !groups
        .iter()
        .map(|g| g.text.replace(from, to))
        .filter(|t| !t.is_empty())
        .eq(checked.into_iter().map(|g| g.text))
    {
        return Err(FAILED);
    }
    Ok(Some(out.into_bytes()))
}
