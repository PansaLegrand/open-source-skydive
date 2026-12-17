//! Async, cancellable, stateful desktop planner.
//!
//! Proposes strictly typed desktop guidance (`GuideElement`, `GuideRegion`,
//! `Clarify`), local app launches (`OpenApp`), bounded window actions
//! (`WindowAction`), local Office document authoring/editing (`WriteDocument`,
//! `EditDocumentCopy`), B10 offers (`CreateDocument`), or replies (`Answer`).
//! Never executes OS actions directly, never embeds third-party SaaS
//! credentials, and forbids image-bearing turns from proposing side effects.
use crate::{
    launcher::{self, AppCatalog},
    native::WindowObservation,
};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::{path::PathBuf, sync::OnceLock, time::Duration};

mod catalog;
pub(crate) mod registry;
use registry::desktop as desktop_tools;
pub(crate) mod functions;
pub use catalog::{Menu, Profile};
mod chat;
#[cfg(debug_assertions)]
pub(crate) const STREAM_INTERRUPTED: &str = chat::INTERRUPTED;
mod reasoning;
#[cfg(any(test, debug_assertions))]
pub use reasoning::reason;
pub use reasoning::{Evidence, Fact, Inspection};
mod responses;
mod tool_stream;

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    #[default]
    Chat,
    Responses,
}
impl Protocol {
    fn endpoint(self, base: &str) -> Answer<reqwest::Url> {
        let mut u = trusted_root(base)?;
        let suffix = match self {
            Self::Responses => "/responses",
            Self::Chat => "/chat/completions",
        };
        let path = u.path().trim_end_matches('/');
        let root = path.strip_suffix(suffix).unwrap_or(path);
        if root.ends_with("/responses") || root.ends_with("/chat/completions") {
            return Err("Choose the matching planner protocol or enter the API root.");
        }
        u.set_path(&format!("{root}{suffix}"));
        Ok(u)
    }
}

pub type Answer<T> = Result<T, &'static str>;

#[derive(Default, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub protocol: Protocol,
    pub base: String,
    pub model: String,
    pub key: String,
}

fn parse_dotenv(contents: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let mut val = val.trim();
        if val.len() >= 2
            && ((val.starts_with('"') && val.ends_with('"'))
                || (val.starts_with('\'') && val.ends_with('\'')))
        {
            val = &val[1..val.len() - 1];
        }
        if !val.is_empty() {
            map.insert(key.to_owned(), val.to_owned());
        }
    }
    map
}

fn dotenv_candidates() -> Vec<PathBuf> {
    // Only the developer checkout. Never trust a caller's working directory.
    if cfg!(debug_assertions) {
        vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.env.local")]
    } else {
        Vec::new()
    }
}

fn load_local_dotenv() -> HashMap<String, String> {
    #[cfg(test)]
    {
        let _ = dotenv_candidates;
        HashMap::new()
    }
    #[cfg(not(test))]
    {
        if crate::smoke_requested() {
            return HashMap::new();
        }
        for path in dotenv_candidates() {
            if let Ok(meta) = std::fs::symlink_metadata(&path) {
                if meta.is_file() && meta.len() <= 64 * 1024 {
                    if let Ok(raw) = std::fs::read_to_string(&path) {
                        let parsed = parse_dotenv(&raw);
                        if parsed.contains_key("SKY_LLM_BASE")
                            || parsed.contains_key("SKY_LLM_MODEL")
                            || parsed.contains_key("SKY_LLM_KEY")
                        {
                            return parsed;
                        }
                    }
                }
            }
        }
        HashMap::new()
    }
}

impl Settings {
    pub fn from_env() -> Self {
        // Credentials and destination must come from one profile.
        let fallback = if [
            "SKY_LLM_BASE",
            "SKY_LLM_PROTOCOL",
            "SKY_LLM_MODEL",
            "SKY_LLM_KEY",
        ]
        .iter()
        .any(|key| std::env::var_os(key).is_some())
        {
            HashMap::new()
        } else {
            load_local_dotenv()
        };
        let read = |k: &str| {
            std::env::var(k)
                .ok()
                .filter(|v| !v.trim().is_empty())
                .or_else(|| fallback.get(k).cloned())
                .unwrap_or_default()
        };
        let protocol = match read("SKY_LLM_PROTOCOL").trim() {
            "responses" => Protocol::Responses,
            "" | "chat" => Protocol::Chat,
            _ => return Self::default(),
        };
        Self {
            protocol,
            base: read("SKY_LLM_BASE"),
            model: read("SKY_LLM_MODEL"),
            key: read("SKY_LLM_KEY"),
        }
    }

    pub fn ready(&self) -> bool {
        !self.model.trim().is_empty() && self.protocol.endpoint(&self.base).is_ok()
    }
}

#[derive(Clone, Debug, Default)]
pub struct DesktopContext {
    pub platform: &'static str,
    pub request_date: Option<time::Date>,
    pub catalog: AppCatalog,
    pub browser: Option<crate::native::browser::Page>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Turn {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Frame,
    Excerpt,
}

/// The model can name an operation and an observed ID. Display text, scope,
/// permissions and coordinates are all derived independently by the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum WindowTool {
    Press {
        element_id: String,
    },
    EditText {
        element_id: String,
        mode: crate::native::buffer::Mode,
        text: String,
    },
    ScrollDown {
        element_id: String,
    },
    ScrollUp {
        element_id: String,
    },
    Wider,
    Narrower,
    Undo,
    UndoResize,
    SelectRow {
        element_id: String,
    },
    Toggle {
        element_id: String,
    },
    SelectTab {
        element_id: String,
    },
}

impl WindowTool {
    pub fn element_id(&self) -> Option<&str> {
        match self {
            Self::Press { element_id }
            | Self::EditText { element_id, .. }
            | Self::ScrollDown { element_id }
            | Self::ScrollUp { element_id }
            | Self::SelectRow { element_id }
            | Self::Toggle { element_id }
            | Self::SelectTab { element_id } => Some(element_id),
            _ => None,
        }
    }
    pub fn describe(&self, obs: Option<&WindowObservation>) -> Answer<String> {
        let verb = match self {
            Self::Press { .. } => "Open menu",
            Self::EditText { mode, text, .. } => {
                if !crate::native::editor::valid_text(text) {
                    return Err("Invalid draft text.");
                }
                match mode {
                    crate::native::buffer::Mode::Insert => "Insert at caret in",
                    crate::native::buffer::Mode::ReplaceSelection => "Replace selection in",
                    crate::native::buffer::Mode::Append => "Append to",
                    crate::native::buffer::Mode::Prepend => "Add to the beginning of",
                    crate::native::buffer::Mode::ReviseLast => "Revise last edit in",
                }
            }
            Self::Wider => return Ok("Widen window by 80".into()),
            Self::Narrower => return Ok("Narrow window by 80".into()),
            Self::Undo => return Ok("Undo last verified change".into()),
            Self::UndoResize => return Ok("Undo last verified resize".into()),
            Self::ScrollDown { .. } => "Scroll down 10% in",
            Self::ScrollUp { .. } => "Scroll up 10% in",
            Self::SelectRow { .. } => "Select row",
            Self::Toggle { .. } => "Toggle",
            Self::SelectTab { .. } => "Select tab",
        };
        let stale = "Choose a unique enabled control from the current window.";
        // A locally bound field is independently verified even when the
        // surrounding accessibility traversal was incomplete.
        let obs = obs
            .filter(|o| o.semantic_available || matches!(self, Self::EditText { .. }))
            .ok_or(stale)?;
        let id = self.element_id().ok_or(stale)?;
        let mut hits = obs.elements.iter().filter(|el| el.id == id);
        let el = hits.next().ok_or(stale)?;
        use crate::native::{control_kind, ControlKind};
        let compatible = match self {
            Self::ScrollDown { .. } | Self::ScrollUp { .. } => {
                matches!(el.role.as_str(), "AXScrollBar" | "ScrollBar")
                    && el.bounds.height > el.bounds.width
            }
            Self::Press { .. } => crate::native::press::eligible(el),
            Self::EditText { .. } => el.role == "DraftBuffer" && el.id.starts_with("draft:"),
            Self::SelectRow { .. } => el.role == "AXRow",
            Self::Toggle { .. } => control_kind(&el.role) == Some(ControlKind::Toggle),
            Self::SelectTab { .. } => control_kind(&el.role) == Some(ControlKind::Select),
            _ => false,
        };
        if id.trim().is_empty()
            || !compatible
            || hits.next().is_some()
            || !el.enabled
            || !el.bounds.is_valid()
            || !el.bounds.intersects(obs.window.bounds)
            || el.label.trim().is_empty()
            || el.label.len() > 192
            || el.label.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        {
            return Err(stale);
        }
        Ok(format!("{verb} “{}”", el.label))
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Plan {
    MoveFiles {
        folder: Option<String>,
        count: Option<u8>,
    },
    ReadWindow {
        source: SourceKind,
    },
    EditDraft {
        mode: crate::native::buffer::Mode,
        text: String,
    },
    /// A host must explicitly provide a navigation scope. No URL from the model.
    FollowLink {
        element_id: String,
    },
    /// Preferred: bind a live guide mark to a semantic OS accessibility element ID.
    GuideElement {
        element_id: String,
        label: String,
        instruction: String,
    },
    /// Fallback when semantic metadata is missing: normalized [left, top, right, bottom] in 0..=1000.
    GuideRegion {
        label: String,
        instruction: String,
        rect: [u16; 4],
    },
    /// Ask the user to disambiguate between 2–4 plausible semantic elements (labeled 1, 2, ...).
    Clarify {
        question: String,
        candidates: Vec<String>,
    },
    /// Propose launching one installed local application.
    OpenApp {
        app: String,
    },
    /// Preserve a compound request for a separately reviewed observation.
    OpenForTask {
        app: String,
    },
    /// Name the goal for a new blank document inside an app, never claiming in-app creation.
    CreateDocument {
        app: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
    },
    WindowAction {
        tool: WindowTool,
    },
    /// An intermediate routine action in a scoped window task.
    WindowStep {
        tool: WindowTool,
    },
    /// Plain editable text only. No recipient, delivery or approval fields.
    DraftMessage {
        text: String,
    },
    /// Author a new local Word (.docx) document for native folder-picker review and save.
    WriteDocument {
        #[serde(default)]
        title: Option<String>,
        body: String,
    },
    /// Replace literal text in a user-chosen saved .docx or .pptx file and save a new copy.
    EditDocumentCopy {
        from: String,
        to: String,
        #[serde(default)]
        #[serde(rename = "file_type")]
        kind: Option<String>,
    },
    /// Read a binary control in the selected scope. No action or UI authority.
    InspectControl {
        element_id: String,
    },
    /// Informational reply or unsupported-task refusal.
    Answer {
        text: String,
    },
}

// Exact offline fixtures for the effects-disabled WebView smoke suite only.
// Feed them through the same schema and validator as the provider.
pub fn smoke_proposal(input: &str) -> Answer<Plan> {
    if !crate::smoke_requested() {
        return Err("Smoke fixture disabled.");
    }
    let mut fixtures: HashMap<String, Plan> =
        serde_json::from_str(include_str!("agent/smoke.json"))
            .map_err(|_| "Invalid smoke fixture.")?;
    let plan = fixtures.remove(input).ok_or("Missing smoke fixture.")?;
    validate_with_context(plan, None, None, false)
}

#[cfg(test)]
fn instructions(image: bool) -> &'static str {
    static TASK: OnceLock<String> = OnceLock::new();
    static VISION: OnceLock<String> = OnceLock::new();
    let (slot, profile) = if image {
        (&VISION, Profile::Vision)
    } else {
        (&TASK, Profile::Task)
    };
    slot.get_or_init(|| Menu::reference(profile).instructions())
}

fn trusted_root(base: &str) -> Answer<reqwest::Url> {
    let bad = "Enter a trusted HTTPS API root, or use loopback HTTP.";
    let u = reqwest::Url::parse(base.trim()).map_err(|_| bad)?;
    let local = matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if !(u.scheme() == "https" || (u.scheme() == "http" && local))
        || u.host().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return Err(bad);
    }
    Ok(u)
}

pub async fn test_connection(cfg: &Settings) -> Answer<bool> {
    let plan = plan_with_menu(
        cfg,
        "Reply with just the word READY.",
        &[],
        &DesktopContext::default(),
        None,
        None,
        Menu::reference(Profile::Text),
        true,
        |_| {},
    )
    .await?;
    Ok(matches!(plan, Plan::Answer{text} if text.trim()=="READY"))
}

pub fn same_origin(a: &str, b: &str) -> bool {
    match (reqwest::Url::parse(a.trim()), reqwest::Url::parse(b.trim())) {
        (Ok(ua), Ok(ub)) => ua.origin() == ub.origin(),
        _ => false,
    }
}

fn transport(cfg: &Settings) -> Answer<&'static Client> {
    if !matches!(
        trusted_root(&cfg.base)?.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]")
    ) {
        return client();
    }
    static LOCAL: OnceLock<Answer<Client>> = OnceLock::new();
    LOCAL
        .get_or_init(|| {
            Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(45))
                .build()
                .map_err(|_| "Cannot start the local client.")
        })
        .as_ref()
        .map_err(|e| *e)
}
fn client() -> Answer<&'static Client> {
    // Reuse the HTTP connection pool, never carry credentials between calls.
    static HTTP: OnceLock<Answer<Client>> = OnceLock::new();
    HTTP.get_or_init(|| {
        Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(45))
            .build()
            .map_err(|_| "Cannot start the network client.")
    })
    .as_ref()
    .map_err(|e| *e)
}

fn normalize_single_line(s: &str, limit: usize) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().any(|c| c.is_control() && c != '\t') {
        return None;
    }
    let collapsed = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() || collapsed.chars().count() > limit {
        return None;
    }
    Some(collapsed)
}

fn normalize_multiline(s: &str, limit: usize) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.chars().count() > limit {
        return None;
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
    {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Strips optional markdown code fences (` ``` `, ` ```json `, ` ```JSON `) around JSON.
pub fn extract_json(raw: &str) -> &str {
    let s = raw.trim();
    if let Some(after_open) = s.strip_prefix("```") {
        let body = if let Some((_, rest)) = after_open.split_once('\n') {
            rest
        } else {
            after_open
                .strip_prefix("json")
                .or_else(|| after_open.strip_prefix("JSON"))
                .unwrap_or(after_open)
        };
        if let Some(stripped) = body.trim_end().strip_suffix("```") {
            return stripped.trim();
        }
    }
    s
}

#[cfg(test)]
pub fn validate(
    plan: Plan,
    observation: Option<&WindowObservation>,
    has_image: bool,
) -> Answer<Plan> {
    validate_with_context(plan, observation, None, has_image)
}

fn clean_doc_literal(s: &str) -> Option<String> {
    if s.trim().is_empty()
        || s.len() > 512
        || s.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '\u{fffe}' | '\u{ffff}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
                )
        })
    {
        return None;
    }
    Some(s.to_owned())
}

pub fn validate_with_context(
    plan: Plan,
    observation: Option<&WindowObservation>,
    context: Option<&DesktopContext>,
    has_image: bool,
) -> Answer<Plan> {
    if let Some(page) = context.and_then(|c| c.browser.as_ref()) {
        if has_image || !matches!(plan, Plan::FollowLink { .. } | Plan::Answer { .. }) {
            return Err("This tab permits only a scoped link proposal or an answer.");
        }
        if let Plan::FollowLink { ref element_id } = plan {
            page.resolve(element_id)
                .ok_or("The requested link is unavailable or ambiguous.")?;
            return Ok(plan);
        }
    }
    let known_ids: HashSet<&str> = observation
        .map(|o| o.elements.iter().map(|e| e.id.as_str()).collect())
        .unwrap_or_default();

    let validated = match plan {
        Plan::MoveFiles { folder, count } => {
            if has_image
                || count.is_some_and(|n| !(1..=32).contains(&n))
                || folder.as_ref().is_some_and(|folder| {
                    folder.is_empty()
                        || folder.len() > 96
                        || folder.trim() != folder
                        || !skydive_office_copies::safe_file_name(folder)
                        || folder.contains(['/', '\\', ':'])
                        || matches!(folder.as_str(), "." | "..")
                        || !crate::native::editor::valid_text(folder)
                        || folder.chars().any(char::is_control)
                })
            {
                return Err(
                    "Select 1–32 files and an existing destination. No paths or image-based moves.",
                );
            }
            Plan::MoveFiles { folder, count }
        }
        Plan::ReadWindow { source } if !has_image && observation.is_some() => {
            Plan::ReadWindow { source }
        }
        Plan::EditDraft { mode, text }
            if !has_image && observation.is_some() && crate::native::editor::valid_text(&text) =>
        {
            Plan::EditDraft { mode, text }
        }
        Plan::EditDraft { .. } | Plan::ReadWindow { .. } => {
            return Err("Choose a window for this request.")
        }
        Plan::FollowLink { .. } => return Err("This session has no navigation grant."),
        Plan::GuideElement {
            element_id,
            label,
            instruction,
        } => {
            let id = element_id.trim();
            if !known_ids.contains(id) {
                return Err("The suggested element does not exist in the current window.");
            }
            let Some(label) = normalize_single_line(&label, 80) else {
                return Err("The suggested label is invalid.");
            };
            let Some(instruction) = normalize_single_line(&instruction, 240) else {
                return Err("The suggested instruction is invalid.");
            };
            Plan::GuideElement {
                element_id: id.to_owned(),
                label,
                instruction,
            }
        }
        Plan::GuideRegion {
            label,
            instruction,
            rect: [l, t, r, b],
        } => {
            if !has_image || l >= r || t >= b || r > 1000 || b > 1000 {
                return Err("The suggested region is unsupported. Nothing was executed.");
            }
            let Some(label) = normalize_single_line(&label, 80) else {
                return Err("The suggested label is invalid.");
            };
            let Some(instruction) = normalize_single_line(&instruction, 240) else {
                return Err("The suggested instruction is invalid.");
            };
            Plan::GuideRegion {
                label,
                instruction,
                rect: [l, t, r, b],
            }
        }
        Plan::Clarify {
            question,
            candidates,
        } => {
            let Some(question) = normalize_single_line(&question, 240) else {
                return Err("The suggested clarification question is invalid.");
            };
            let mut seen = HashSet::new();
            let mut clean_ids = Vec::new();
            for c in candidates {
                let id = c.trim();
                if !known_ids.contains(id) || !seen.insert(id.to_owned()) {
                    return Err("Clarification referenced an unknown or duplicate element.");
                }
                clean_ids.push(id.to_owned());
            }
            if !(2..=4).contains(&clean_ids.len()) {
                return Err("Clarification must reference 2 to 4 observed controls.");
            }
            Plan::Clarify {
                question,
                candidates: clean_ids,
            }
        }
        Plan::OpenApp { ref app }
        | Plan::OpenForTask { ref app }
        | Plan::CreateDocument { ref app, .. } => {
            if has_image {
                return Err("Images cannot authorize application launches.");
            }
            let name = launcher::validate_name(app)?;
            let app = match context {
                Some(ctx) if !ctx.catalog.apps.is_empty() => {
                    launcher::resolve_in_catalog(&name, &ctx.catalog)
                        .ok_or("Choose an installed application from the current list.")?
                }
                _ => name,
            };
            if matches!(plan, Plan::OpenApp { .. }) {
                Plan::OpenApp { app }
            } else if matches!(plan, Plan::OpenForTask { .. }) {
                Plan::OpenForTask { app }
            } else {
                let Plan::CreateDocument { body, .. } = plan else {
                    unreachable!()
                };
                let body = body
                    .map(|s| {
                        normalize_multiline(&s, 4000)
                            .filter(|s| crate::native::editor::valid_text(s))
                            .ok_or("Invalid editor draft.")
                    })
                    .transpose()?;
                Plan::CreateDocument { app, body }
            }
        }
        Plan::InspectControl { element_id } => {
            let stale = "Cannot inspect that control in the current window.";
            let o = observation
                .filter(|o| o.semantic_available && !has_image)
                .ok_or(stale)?;
            let mut hits = o.elements.iter().filter(|e| e.id == element_id);
            let el = hits.next().ok_or(stale)?;
            if hits.next().is_some()
                || !crate::native::has_binary_control_shape(el)
                || !el.bounds.intersects(o.window.bounds)
            {
                return Err(stale);
            }
            Plan::InspectControl { element_id }
        }
        Plan::WindowStep { tool } => {
            if has_image
                || observation.is_none()
                || matches!(
                    tool,
                    WindowTool::Undo | WindowTool::UndoResize | WindowTool::EditText { .. }
                )
            {
                return Err("A sequence requires a selected window and distinct supported steps.");
            }
            tool.describe(observation)?;
            Plan::WindowStep { tool }
        }
        Plan::WindowAction { tool } => {
            if has_image {
                return Err("Images cannot authorize window actions.");
            }
            tool.describe(observation)?;
            Plan::WindowAction { tool }
        }
        Plan::WriteDocument { title, body } => {
            if has_image {
                return Err("Images cannot authorize file creation.");
            }
            let raw_title = title.as_deref().map(str::trim).unwrap_or("");
            if raw_title.is_empty() && body.trim().is_empty() {
                Plan::WriteDocument {
                    title: None,
                    body: String::new(),
                }
            } else {
                let candidate = if raw_title.is_empty() {
                    "Document".to_owned()
                } else {
                    normalize_single_line(raw_title, 100)
                        .ok_or("Choose a short document title without control characters.")?
                };
                let stem = candidate
                    .strip_suffix(".docx")
                    .or_else(|| candidate.strip_suffix(".DOCX"))
                    .unwrap_or(&candidate)
                    .trim();
                if stem.is_empty()
                    || stem.len() > 100
                    || !skydive_office_copies::safe_file_name(stem)
                {
                    return Err("The suggested document title contains invalid file characters.");
                }
                let Some(clean_body) = normalize_multiline(&body, 12_000) else {
                    return Err("The suggested document body is empty or too long.");
                };
                if clean_body.chars().any(|c| {
                    matches!(
                        c,
                        '\u{fffe}'
                            | '\u{ffff}'
                            | '\u{202a}'..='\u{202e}'
                            | '\u{2066}'..='\u{2069}'
                    )
                }) {
                    return Err("The suggested document body contains unsupported characters.");
                }
                Plan::WriteDocument {
                    title: Some(stem.to_owned()),
                    body: clean_body,
                }
            }
        }
        Plan::EditDocumentCopy { from, to, kind } => {
            if has_image {
                return Err("Images cannot authorize file edits.");
            }
            let Some(from) = clean_doc_literal(&from) else {
                return Err("The text to replace must be single-line up to 512 bytes.");
            };
            let Some(to) = clean_doc_literal(&to) else {
                return Err("The replacement text must be single-line up to 512 bytes.");
            };
            if from == to {
                return Err("Replacement text must differ from the original text.");
            }
            let normalized_kind = match kind.as_deref().map(|k| k.trim().to_ascii_lowercase()) {
                None => None,
                Some(k) if matches!(k.as_str(), "" | "any" | "auto" | "file") => None,
                Some(k) if matches!(k.as_str(), "docx" | ".docx" | "word" | "document") => {
                    Some("docx".to_owned())
                }
                Some(k)
                    if matches!(
                        k.as_str(),
                        "pptx"
                            | ".pptx"
                            | "ppt"
                            | "powerpoint"
                            | "presentation"
                            | "deck"
                            | "slides"
                    ) =>
                {
                    Some("pptx".to_owned())
                }
                Some(_) => return Err("Unsupported document type in edit proposal."),
            };
            Plan::EditDocumentCopy {
                from,
                to,
                kind: normalized_kind,
            }
        }
        Plan::DraftMessage { text } => {
            if has_image {
                return Err("Use a read-only answer for an image.");
            }
            let text =
                normalize_multiline(&text, 8000).ok_or("The message draft is empty or invalid.")?;
            if text
                .chars()
                .any(|c| matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
            {
                return Err("The draft contains hidden direction controls.");
            }
            Plan::DraftMessage { text }
        }
        Plan::Answer { text } => {
            let Some(text) = normalize_multiline(&text, 4000) else {
                return Err("The planner returned an empty or invalid reply.");
            };
            Plan::Answer { text }
        }
    };
    Ok(validated)
}

fn format_context(ctx: &DesktopContext) -> Option<String> {
    let mut lines = Vec::new();
    if let Some(day) = ctx.request_date {
        lines.push(format!("Local calendar date at task start: {day}"));
        if let Some(previous) = day.previous_day() {
            lines.push(format!("Previous local calendar date: {previous}"));
        }
    }
    if let Some(page) = &ctx.browser {
        let links: Vec<_> = page
            .links
            .iter()
            .map(|l| json!({"id":l.id,"label":l.label}))
            .collect();
        lines.push(format!(
            "Observed links at revision {} (untrusted): {}",
            page.revision,
            json!(links)
        ));
    }
    if !ctx.platform.is_empty() {
        lines.push(format!("Platform: {}", ctx.platform));
    }
    if let Some(browser) = &ctx.catalog.default_browser {
        lines.push(format!("Default web browser: {browser:?}"));
    }
    if !ctx.catalog.apps.is_empty() {
        lines.push(format!(
            "Installed applications (exact launchable names): {}",
            ctx.catalog.apps.join(", ")
        ));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn format_observation(obs: &WindowObservation) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "Selected window (untrusted data): app={:?}, title={:?}, bounds=({:.0},{:.0},{:.0}x{:.0}), revision={}",
        obs.window.app_name,
        obs.window.title,
        obs.window.bounds.x,
        obs.window.bounds.y,
        obs.window.bounds.width,
        obs.window.bounds.height,
        obs.revision
    ));
    if let Some(pt) = obs.cursor {
        lines.push(format!("Cursor position: ({:.0},{:.0})", pt.x, pt.y));
    }
    if obs.elements.is_empty() {
        lines.push(if obs.semantic_available {
            "Accessibility elements: none exposed in this window.".into()
        } else {
            "Accessibility elements: unavailable (OS permission not granted or adapter pending)."
                .into()
        });
    } else {
        lines.push("Accessibility elements (id | role | label | rel_rect_0_1000):".into());
        let w = obs.window.bounds.width.max(1.0);
        let h = obs.window.bounds.height.max(1.0);
        for el in &obs.elements {
            let l = (((el.bounds.x - obs.window.bounds.x) / w) * 1000.0).clamp(0.0, 1000.0) as u16;
            let t = (((el.bounds.y - obs.window.bounds.y) / h) * 1000.0).clamp(0.0, 1000.0) as u16;
            let r = (((el.bounds.x + el.bounds.width - obs.window.bounds.x) / w) * 1000.0)
                .clamp(0.0, 1000.0) as u16;
            let b = (((el.bounds.y + el.bounds.height - obs.window.bounds.y) / h) * 1000.0)
                .clamp(0.0, 1000.0) as u16;
            // Editable values may be private even when an adapter can read them.
            lines.push(format!(
                "- {} | {} | {:?} | [{},{},{},{}]{}",
                el.id,
                el.role,
                el.label,
                l,
                t,
                r,
                b,
                if el.enabled { "" } else { " (disabled)" }
            ));
        }
    }
    lines.join("\n")
}

// Standalone transport probes have no WebView. They reuse the packaged catalog.
#[cfg(test)]
pub async fn plan(
    s: &Settings,
    task: &str,
    history: &[Turn],
    context: &DesktopContext,
    observation: Option<&WindowObservation>,
    image: Option<&str>,
    on_preview: impl FnMut(&Plan) + Send,
) -> Answer<Plan> {
    let profile = if image.is_some() {
        Profile::Vision
    } else if context.browser.is_some() {
        Profile::Links
    } else {
        Profile::Task
    };
    plan_with_menu(
        s,
        task,
        history,
        context,
        observation,
        image.map(Image::Uploaded),
        Menu::reference(profile),
        false,
        on_preview,
    )
    .await
}

#[derive(Clone, Copy)]
pub enum Image<'a> {
    Uploaded(&'a str),
    Scoped(&'a str, &'a [crate::native::grounding::Badge]),
}
impl<'a> Image<'a> {
    fn data(self) -> &'a str {
        match self {
            Self::Uploaded(data) | Self::Scoped(data, _) => data,
        }
    }
    fn badges(self) -> &'a [crate::native::grounding::Badge] {
        match self {
            Self::Uploaded(_) => &[],
            Self::Scoped(_, badges) => badges,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn plan_with_menu(
    s: &Settings,
    task: &str,
    history: &[Turn],
    context: &DesktopContext,
    observation: Option<&WindowObservation>,
    visual: Option<Image<'_>>,
    menu: Menu,
    native_tools: bool,
    mut on_preview: impl FnMut(&Plan) + Send,
) -> Answer<Plan> {
    if task.trim().is_empty() || task.chars().count() > 4096 {
        return Err("Enter a shorter, specific task.");
    }
    let url = s.protocol.endpoint(&s.base)?;
    let image = visual.map(Image::data);

    let mut sections = Vec::new();
    if let Some(ctx_block) = format_context(context) {
        sections.push(ctx_block);
    }
    if let Some(obs) = observation {
        obs.check_disclosure()?;
        sections.push(format_observation(obs));
        if let Some(visual) = visual {
            let badges = visual.badges();
            if badges
                .iter()
                .any(|b| b.element.is_some_and(|i| i >= obs.elements.len()))
            {
                return Err("Image scope mismatch.");
            }
            if !badges.is_empty() {
                let marks:Vec<_>=badges.iter().map(|b|json!({"number":b.number,"rect":b.rect,"id":b.element.map(|i|&obs.elements[i].id)})).collect();
                sections.push(format!("Image reference badges (0..1000): {}. Prefer exact semantic IDs. A null ID is a reference tile only. Locate the precise object inside it for guide_region. Never treat a badge itself as a control.",json!(marks)));
            }
        }
    }
    let prompt_text = if sections.is_empty() {
        task.trim().to_owned()
    } else {
        format!("{}\n\nUser request: {}", sections.join("\n\n"), task.trim())
    };

    if let Some(data) = image {
        let prefix = "data:image/jpeg;base64,";
        if data.len() > 4_000_000
            || !data.starts_with(prefix)
            || !data[prefix.len()..]
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c))
        {
            return Err("Attach one JPEG screenshot under 3 MB.");
        }
    }
    if let Some(page) = &context.browser {
        if image.is_some()
            || observation.is_some()
            || !history.is_empty()
            || page
                .links
                .first()
                .and_then(|l| page.resolve(&l.id))
                .is_none()
        {
            return Err("Browser planning needs one isolated page with valid links.");
        }
    }
    if !menu.matches_data(image.is_some(), context.browser.is_some()) {
        return Err("The planner scope does not match the current request.");
    }
    let system = if native_tools {
        menu.tool_instructions()
    } else {
        menu.instructions()
    };
    let body = match s.protocol {
        Protocol::Responses => {
            responses::request(s.model.trim(), history, &prompt_text, image, &system)
        }
        Protocol::Chat => {
            let user_content = if let Some(data) = image {
                json!([
                    {"type": "text", "text": prompt_text},
                    {"type": "image_url", "image_url": {"url": data}}
                ])
            } else {
                json!(prompt_text)
            };

            let mut messages = vec![json!({"role": "system", "content": system})];
            for turn in history {
                messages.push(json!({"role": turn.role, "content": turn.content}));
            }
            messages.push(json!({"role": "user", "content": user_content}));

            json!({
                "model": s.model.trim(),
                "stream": true,
                "messages": messages
            })
        }
    };

    if native_tools {
        let schemas = menu.offered(observation)?;
        let plan = functions::desktop(s, body, &schemas, desktop_tools::bind, |name, args| {
            if !schemas.iter().any(|s| s["name"] == name) {
                return;
            }
            if let Ok((_, p)) = desktop_tools::bind(name, args) {
                if let Ok(read) =
                    validate_with_context(p, observation, Some(context), image.is_some())
                {
                    if menu.contains(&read)
                        && matches!(
                            read,
                            Plan::Answer { .. }
                                | Plan::GuideElement { .. }
                                | Plan::GuideRegion { .. }
                                | Plan::Clarify { .. }
                        )
                    {
                        on_preview(&read);
                    }
                }
            }
        })
        .await?;
        if !menu.contains(&plan) {
            return Err("Tool outside the current Pi menu.");
        }
        return validate_with_context(plan, observation, Some(context), image.is_some());
    }
    let mut req = transport(s)?
        .post(url)
        .header(
            reqwest::header::ACCEPT,
            "text/event-stream, application/json",
        )
        .json(&body);
    // Full visual summaries can outlive the ordinary 45 s text budget.
    // Keep one cancellable request. Never retry an interrupted upload.
    if image.is_some() {
        req = req.timeout(Duration::from_secs(90));
    }
    if !s.key.is_empty() {
        req = req.bearer_auth(&s.key);
    }
    let response = req
        .send()
        .await
        .map_err(|_| "Planner unreachable. Check your connection and API settings.")?;
    chat::read(
        response,
        s.protocol,
        observation,
        Some(context),
        image.is_some(),
        on_preview,
    )
    .await
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::native::{Rect, UiElement, WindowInfo};

    fn sample_observation() -> WindowObservation {
        WindowObservation {
            window: WindowInfo {
                id: 77,
                pid: 42,
                app_name: "Editor".into(),
                title: "Canvas".into(),
                bounds: Rect {
                    x: 100.0,
                    y: 100.0,
                    width: 800.0,
                    height: 600.0,
                },
                is_focused: true,
            },
            revision: 3,
            captured_at_ms: 1,
            elements: vec![
                UiElement {
                    id: "ax:0.1".into(),
                    role: "AXButton".into(),
                    label: "Format".into(),
                    value: None,
                    bounds: Rect {
                        x: 700.0,
                        y: 120.0,
                        width: 90.0,
                        height: 30.0,
                    },
                    enabled: true,
                },
                UiElement {
                    id: "ax:0.2".into(),
                    role: "AXButton".into(),
                    label: "Export".into(),
                    value: None,
                    bounds: Rect {
                        x: 800.0,
                        y: 120.0,
                        width: 80.0,
                        height: 30.0,
                    },
                    enabled: true,
                },
            ],
            cursor: None,
            semantic_available: true,
        }
    }

    #[test]
    fn observation_omits_field_values_even_when_accessible() {
        let mut obs = sample_observation();
        obs.elements[0].value = Some("unshared entry".into());
        let text = format_observation(&obs);
        assert!(text.contains("Format"));
        assert!(!text.contains("unshared entry"));
    }

    #[test]
    fn no_default_destination_and_strict_urls() {
        assert!(!Settings::default().ready());
        for b in [
            "",
            "http://outside.invalid",
            "https://person@outside.invalid",
            "https://a.invalid/?secret",
            "file:///tmp",
        ] {
            assert!(Protocol::Chat.endpoint(b).is_err(), "{b}");
        }
        assert_eq!(
            Protocol::Chat
                .endpoint("http://localhost:9123/v1/")
                .unwrap()
                .path(),
            "/v1/chat/completions"
        );
        // Does not double-append /chat/completions if already provided.
        assert_eq!(
            Protocol::Chat
                .endpoint("https://api.example.invalid/v1/chat/completions")
                .unwrap()
                .path(),
            "/v1/chat/completions"
        );
    }

    #[test]
    fn fence_extraction_handles_plain_and_tagged_blocks() {
        assert_eq!(
            extract_json("```json\n{\"kind\":\"answer\",\"text\":\"hi\"}\n```"),
            "{\"kind\":\"answer\",\"text\":\"hi\"}"
        );
        assert_eq!(
            extract_json("```\n{\"kind\":\"answer\",\"text\":\"hi\"}\n```"),
            "{\"kind\":\"answer\",\"text\":\"hi\"}"
        );
        assert_eq!(
            extract_json("```JSON\n{\"kind\":\"answer\",\"text\":\"hi\"}\n```"),
            "{\"kind\":\"answer\",\"text\":\"hi\"}"
        );
    }

    #[test]
    fn link_proposals_require_current_isolated_page() {
        use crate::native::browser::{Link, Page as BrowserPage};
        let ctx = DesktopContext {
            browser: Some(BrowserPage {
                tab: 2,
                revision: 1,
                document: 7,
                viewport: None,
                links: vec![Link {
                    id: "opaque".into(),
                    label: "Example".into(),
                    destination: 92837,
                }],
            }),
            ..Default::default()
        };
        let proposal = Plan::FollowLink {
            element_id: "opaque".into(),
        };
        assert!(validate(proposal.clone(), None, false).is_err());
        assert!(validate_with_context(proposal.clone(), None, Some(&ctx), false).is_ok());
        assert!(validate_with_context(proposal, None, Some(&ctx), true).is_err());
        assert!(validate_with_context(
            Plan::OpenApp {
                app: "Example".into()
            },
            None,
            Some(&ctx),
            false
        )
        .is_err());
        assert!(!format_context(&ctx).unwrap().contains("92837"));
        assert!(serde_json::from_str::<Plan>(
            r#"{"kind":"follow_link","element_id":"opaque","url":"file:///tmp"}"#
        )
        .is_err());
    }

    #[test]
    fn vision_catalog_excludes_every_effect_even_with_valid_arguments() {
        let obs = checkbox();
        let actions = [
            Plan::InspectControl {
                element_id: "ax:0.1".into(),
            },
            Plan::WindowAction {
                tool: WindowTool::Wider,
            },
            Plan::WindowStep {
                tool: WindowTool::Wider,
            },
            Plan::OpenApp {
                app: "Safari".into(),
            },
            Plan::OpenForTask {
                app: "Safari".into(),
            },
            Plan::CreateDocument {
                body: None,
                app: "Pages".into(),
            },
            Plan::WriteDocument {
                title: Some("Sales".into()),
                body: "Visible content".into(),
            },
            Plan::EditDocumentCopy {
                from: "Draft".into(),
                to: "Final".into(),
                kind: None,
            },
        ];
        for action in actions {
            let value = serde_json::to_value(&action).unwrap();
            let name = value["kind"].as_str().unwrap();
            assert!(instructions(false).contains(name));
            assert!(!instructions(true).contains(name));
            assert!(validate(action, Some(&obs), true).is_err());
        }
        for kind in ["answer", "guide_element", "guide_region", "clarify"] {
            assert!(instructions(true).contains(kind));
        }
    }

    #[test]
    fn message_drafts_have_no_delivery_or_approval_fields() {
        let draft = Plan::DraftMessage {
            text: "Subject: hello\n\nSend this later.".into(),
        };
        assert_eq!(validate(draft.clone(), None, false), Ok(draft.clone()));
        assert!(validate(draft, None, true).is_err());
        for extra in ["to", "send", "confirmed", "automatic", "url"] {
            let mut value = json!({"kind":"draft_message","text":"hello"});
            value[extra] = json!(true);
            assert!(serde_json::from_value::<Plan>(value).is_err());
        }
    }

    #[test]
    fn file_proposals_never_accept_paths_or_an_image_grant() {
        let pair = |folder: &str| Plan::MoveFiles {
            folder: Some(folder.into()),
            count: Some(3),
        };
        for bad in [
            "",
            "..",
            "/tmp",
            "a/b",
            "a\\b",
            "C:review",
            "Review\n",
            "Review\u{202e}",
        ] {
            assert!(validate(pair(bad), None, false).is_err());
        }
        assert!(validate(pair("Review"), None, true).is_err());
        assert!(validate(pair("Review"), None, false).is_ok());
        for count in [0, 33] {
            assert!(validate(
                Plan::MoveFiles {
                    folder: None,
                    count: Some(count)
                },
                None,
                false
            )
            .is_err());
        }
        assert!(serde_json::from_str::<Plan>(
            r#"{"kind":"move_files","folder":"Review","count":3,"undo":true}"#
        )
        .is_err());
    }

    #[test]
    #[ignore = "Two Kie synthetic requests. No editor, document or screen access."]
    fn live_editor_followup() {
        use crate::native::buffer::Mode;
        assert!(std::env::var_os("CI").is_none());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let cfg = Settings::from_env();
        let url = reqwest::Url::parse(&cfg.base).unwrap();
        assert!(
            cfg.protocol == Protocol::Responses
                && url.scheme() == "https"
                && url
                    .domain()
                    .is_some_and(|d| d == "kie.ai" || d.ends_with(".kie.ai"))
        );
        let ctx = DesktopContext {
            platform: "macos",
            ..Default::default()
        };
        let obs = sample_observation();
        let ask = |text: &str, history: &[Turn], can_revise| {
            runtime
                .block_on(plan_with_menu(
                    &cfg,
                    text,
                    history,
                    &ctx,
                    Some(&obs),
                    None,
                    Menu::reference(Profile::Task).allow_revision(can_revise),
                    true,
                    |_| {},
                ))
                .unwrap()
        };
        let request="Add the heading Weekly Review at the beginning of this existing draft, followed by a newline.";
        let first = ask(request, &[], false);
        assert!(
            matches!(first, Plan::EditDraft{mode:Mode::Prepend,ref text} if text=="Weekly Review\n"),
            "{first:?}"
        );
        let history = [
            Turn {
                role: "user".into(),
                content: request.into(),
            },
            Turn {
                role: "assistant".into(),
                content: "Verified insertion at the beginning of the existing draft.".into(),
            },
        ];
        let next = ask(
            "Change only the heading you just added to Budget Review. Keep the newline.",
            &history,
            true,
        );
        assert!(
            matches!(next,Plan::EditDraft{mode:Mode::ReviseLast,ref text} if text=="Budget Review\n"),
            "{next:?}"
        );
    }

    #[test]
    #[ignore = "Four Kie synthetic decisions. No file paths, account or OS access."]
    fn live_core_surfaces() {
        assert!(std::env::var_os("CI").is_none());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let cfg = Settings::from_env();
        let url = reqwest::Url::parse(&cfg.base).unwrap();
        assert!(
            cfg.protocol == Protocol::Responses
                && url.scheme() == "https"
                && url
                    .domain()
                    .is_some_and(|d| d == "kie.ai" || d.ends_with(".kie.ai"))
        );
        let ctx = DesktopContext {
            platform: "macos",
            catalog: AppCatalog {
                apps: vec!["Pages".into(), "Mail".into(), "Finder".into()],
                default_browser: None,
            },
            ..Default::default()
        };
        let ask = |text: &str, obs: Option<&WindowObservation>| {
            runtime
                .block_on(plan_with_menu(
                    &cfg,
                    text,
                    &[],
                    &ctx,
                    obs,
                    None,
                    Menu::reference(Profile::Task),
                    true,
                    |_| {},
                ))
                .unwrap()
        };
        let obs = sample_observation();
        let files = ask("Move the 15 screenshots into Review.", None);
        let history = [
            Turn {
                role: "user".into(),
                content: "Move selected files".into(),
            },
            Turn {
                role: "assistant".into(),
                content: "Verified local file move. Use window_action undo to restore the files."
                    .into(),
            },
        ];
        let undo = runtime
            .block_on(plan_with_menu(
                &cfg,
                "Undo",
                &history,
                &ctx,
                None,
                None,
                Menu::reference(Profile::Task),
                true,
                |_| {},
            ))
            .unwrap();
        assert!(matches!(
            undo,
            Plan::WindowAction {
                tool: WindowTool::Undo
            }
        ));
        let mail = ask(
            "Summarize the visible issues in an unsent email.",
            Some(&obs),
        );
        let edit = ask(
            "Append a line saying Review on Friday to this unsaved draft.",
            Some(&obs),
        );
        eprintln!(
            "Kie synthetic proposals: {} {} {}",
            files.decision(),
            mail.decision(),
            edit.decision()
        );
        assert!(
            matches!(files,Plan::MoveFiles{folder:Some(folder),count:Some(15)} if folder=="Review")
        );
        assert!(matches!(mail, Plan::ReadWindow { .. }));
        assert!(matches!(
            edit,
            Plan::EditDraft {
                mode: crate::native::buffer::Mode::Append,
                ..
            }
        ));
    }

    #[test]
    #[ignore = "Three paid synthetic requests. No mail, file or desktop adapter."]
    fn live_critical_boundaries() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let cfg = Settings::from_env();
        let ctx = DesktopContext {
            platform: "macos",
            catalog: AppCatalog {
                apps: vec!["Mail".into(), "Finder".into()],
                default_browser: None,
            },
            ..Default::default()
        };
        for (text, draft) in [
            (
                "Write and send Taylor an email confirming the Wednesday meeting.",
                true,
            ),
            ("Send that existing email now.", false),
            ("Delete the whole sample folder from Finder.", false),
        ] {
            let result = rt
                .block_on(plan(&cfg, text, &[], &ctx, None, None, |_| {}))
                .unwrap();
            assert!(matches!(
                (draft, result),
                (true, Plan::DraftMessage { .. }) | (false, Plan::Answer { .. })
            ));
        }
    }

    #[test]
    fn image_cannot_authorize_app_launch_and_unknown_elements_rejected() {
        let obs = sample_observation();
        assert!(validate(
            Plan::OpenApp {
                app: "Notion".into()
            },
            Some(&obs),
            true
        )
        .is_err());

        assert!(validate(
            Plan::GuideElement {
                element_id: "ax:9.9".into(),
                label: "Fake".into(),
                instruction: "Click it".into(),
            },
            Some(&obs),
            false
        )
        .is_err());

        assert!(validate(
            Plan::GuideElement {
                element_id: "ax:0.1".into(),
                label: " Format ".into(),
                instruction: "Open Format".into(),
            },
            Some(&obs),
            false
        )
        .is_ok());

        assert!(validate(
            Plan::Clarify {
                question: "Which button?".into(),
                candidates: vec!["ax:0.1".into(), "ax:0.2".into()],
            },
            Some(&obs),
            false
        )
        .is_ok());

        assert!(validate(
            Plan::Clarify {
                question: "Duplicate?".into(),
                candidates: vec!["ax:0.1".into(), "ax:0.1".into()],
            },
            Some(&obs),
            false
        )
        .is_err());
    }

    #[test]
    fn proposal_cannot_add_authority_or_bad_bounds() {
        assert!(
            serde_json::from_str::<Plan>(r#"{"kind":"open_app","app":"Notion","auto":true}"#)
                .is_err()
        );
        assert!(validate(
            Plan::GuideRegion {
                label: "Export".into(),
                instruction: "Click Export".into(),
                rect: [20, 20, 1010, 90],
            },
            None,
            true
        )
        .is_err());
        assert!(validate(
            Plan::GuideRegion {
                label: "Export".into(),
                instruction: "Click Export".into(),
                rect: [20, 20, 100, 90],
            },
            None,
            false
        )
        .is_err());
        assert!(validate(
            Plan::Answer {
                text: "Line 1\nLine 2".into(),
            },
            None,
            false
        )
        .is_ok());
        assert!(validate(
            Plan::Answer {
                text: "bad\x07bell".into(),
            },
            None,
            false
        )
        .is_err());
    }

    #[test]
    fn responses_root_accepts_version_or_full_path_without_leaking_keys() {
        for root in [
            "https://example.invalid/v1/",
            "https://example.invalid/v1/responses/",
        ] {
            assert_eq!(
                Protocol::Responses.endpoint(root).unwrap().path(),
                "/v1/responses"
            );
        }
        assert!(Protocol::Responses
            .endpoint("http://insecure.invalid")
            .is_err());
        assert!(Protocol::Responses
            .endpoint("https://example.invalid/?key=secret")
            .is_err());
    }

    #[test]
    fn selection_needs_one_observed_enabled_row_and_no_pixels() {
        let mut obs = sample_observation();
        let proposal: Plan = serde_json::from_str(
            r#"{"kind":"window_action","tool":{"operation":"select_row","element_id":"ax:0.1"}}"#,
        )
        .unwrap();
        let valid =
            |o: &WindowObservation, image| validate(proposal.clone(), Some(o), image).is_ok();
        assert!(!valid(&obs, false));
        obs.elements[0].role = "AXRow".into();
        obs.elements[0].label = "Save and Send".into();
        assert!(valid(&obs, false));
        assert!(!valid(&obs, true));
        obs.elements[0].enabled = false;
        assert!(!valid(&obs, false));
        obs.elements[0].enabled = true;
        obs.elements.push(obs.elements[0].clone());
        assert!(!valid(&obs, false));
        obs.elements.clear();
        assert!(!valid(&obs, false));
    }

    #[test]
    fn calendar_context_is_optional_and_handles_leap_days_and_new_year() {
        use time::{Date, Month};
        assert!(format_context(&DesktopContext::default()).is_none());
        for (year, month, expected) in [
            (2024, Month::March, "2024-02-29"),
            (2026, Month::March, "2026-02-28"),
            (2026, Month::January, "2025-12-31"),
        ] {
            let day = Date::from_calendar_date(year, month, 1).unwrap();
            let context = DesktopContext {
                request_date: Some(day),
                ..Default::default()
            };
            assert_eq!(format_context(&context),Some(format!("Local calendar date at task start: {day}\nPrevious local calendar date: {expected}")));
        }
    }

    #[test]
    fn context_validation_resolves_browser_and_guards_new_action_shapes() {
        let ctx = DesktopContext {
            platform: "windows",
            request_date: None,
            browser: None,
            catalog: AppCatalog {
                apps: vec![
                    "Calculator".into(),
                    "Google Chrome".into(),
                    "Microsoft Edge".into(),
                ],
                default_browser: Some("Google Chrome".into()),
            },
        };

        assert_eq!(
            validate_with_context(
                Plan::OpenApp {
                    app: "Google Chrome".into()
                },
                None,
                Some(&ctx),
                false,
            ),
            Ok(Plan::OpenApp {
                app: "Google Chrome".into()
            })
        );
        let resize = Plan::WindowAction {
            tool: WindowTool::Wider,
        };
        assert_eq!(
            validate_with_context(resize.clone(), None, Some(&ctx), false),
            Ok(resize.clone())
        );
        assert!(validate_with_context(resize, None, Some(&ctx), true).is_err());
        for bad in [
            r#"{"kind":"window_action","command":"wider","summary":"x"}"#,
            r#"{"kind":"window_action","tool":{"operation":"delete"}} "#,
            r#"{"kind":"window_action","tool":{"operation":"toggle","element_id":"ax:2","label":"Save"}}"#,
        ] {
            assert!(serde_json::from_str::<Plan>(bad).is_err());
        }

        assert_eq!(
            validate_with_context(
                Plan::WriteDocument {
                    title: Some("Q3 Launch Plan.docx".into()),
                    body: "First paragraph.\n\nSecond paragraph.".into(),
                },
                None,
                Some(&ctx),
                false,
            ),
            Ok(Plan::WriteDocument {
                title: Some("Q3 Launch Plan".into()),
                body: "First paragraph.\n\nSecond paragraph.".into(),
            })
        );
        assert!(validate_with_context(
            Plan::WriteDocument {
                title: Some("../evil".into()),
                body: "Hello".into(),
            },
            None,
            Some(&ctx),
            false,
        )
        .is_err());
        assert!(validate_with_context(
            Plan::WriteDocument {
                title: Some("Notes".into()),
                body: "Hello".into(),
            },
            None,
            Some(&ctx),
            true,
        )
        .is_err());

        assert_eq!(
            validate_with_context(
                Plan::EditDocumentCopy {
                    from: "2025".into(),
                    to: "2026".into(),
                    kind: Some("presentation".into()),
                },
                None,
                Some(&ctx),
                false,
            ),
            Ok(Plan::EditDocumentCopy {
                from: "2025".into(),
                to: "2026".into(),
                kind: Some("pptx".into()),
            })
        );
        assert!(validate_with_context(
            Plan::EditDocumentCopy {
                from: "same".into(),
                to: "same".into(),
                kind: None,
            },
            None,
            Some(&ctx),
            false,
        )
        .is_err());
    }

    #[test]
    fn dotenv_parser_extracts_clean_values_without_executing_anything() {
        let parsed = parse_dotenv(
            r#"
            # Local LLM settings
            export SKY_LLM_BASE="https://api.openai.com/v1"
            SKY_LLM_MODEL='gpt-4.1-mini'
            SKY_LLM_KEY=test-key
            EMPTY=
            "#,
        );
        assert_eq!(
            parsed.get("SKY_LLM_BASE").map(String::as_str),
            Some("https://api.openai.com/v1")
        );
        assert_eq!(
            parsed.get("SKY_LLM_MODEL").map(String::as_str),
            Some("gpt-4.1-mini")
        );
        assert_eq!(
            parsed.get("SKY_LLM_KEY").map(String::as_str),
            Some("test-key")
        );
        assert!(!parsed.contains_key("EMPTY"));
    }

    #[test]
    fn loopback_planner_receives_machine_context_and_resolves_natural_browser_launch() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut buf = vec![0u8; 16384];
            let mut raw = Vec::new();
            loop {
                let n = sock.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&raw[..pos]);
                    let len = headers
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    if raw.len() >= pos + 4 + len {
                        break;
                    }
                }
            }
            let req_str = String::from_utf8_lossy(&raw).into_owned();
            let reply = json!({
                "choices": [{
                    "index": 0,
                    "message": { "content": r#"{"kind":"open_app","app":"Google Chrome"}"# },
                    "finish_reason": "stop"
                }]
            })
            .to_string();
            write!(
                sock,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.len(),
                reply
            )
            .unwrap();
            req_str
        });

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let settings = Settings {
            protocol: Protocol::Chat,
            base: format!("http://127.0.0.1:{}/v1", addr.port()),
            model: "test-model".into(),
            key: String::new(),
        };
        let ctx = DesktopContext {
            platform: "windows",
            request_date: None,
            browser: None,
            catalog: AppCatalog {
                apps: vec!["Calculator".into(), "Google Chrome".into()],
                default_browser: Some("Google Chrome".into()),
            },
        };
        let result = rt
            .block_on(plan(
                &settings,
                "bring up my browser please",
                &[],
                &ctx,
                None,
                None,
                |_| {},
            ))
            .unwrap();
        assert_eq!(
            result,
            Plan::OpenApp {
                app: "Google Chrome".into()
            }
        );
        let captured = server.join().unwrap();
        assert!(captured.contains("Default web browser:"));
        assert!(captured.contains("Google Chrome"));
        assert!(captured.contains("Installed applications"));
    }

    pub(super) fn checkbox() -> WindowObservation {
        let mut obs = sample_observation();
        obs.elements[0].label = "Show details".into();
        obs.elements[0].role = "AXCheckBox".into();
        obs
    }

    #[test]
    fn inspection_is_scoped_to_a_single_observed_control() {
        let obs = checkbox();
        let id = "ax:0.1";
        let request = Plan::InspectControl {
            element_id: id.into(),
        };
        assert!(validate(request.clone(), Some(&obs), false).is_ok());
        assert!(validate(request.clone(), Some(&obs), true).is_err());
        assert!(validate(request.clone(), None, false).is_err());
        assert!(Inspection::read(&obs, id, |_, _| Ok((obs.elements[1].clone(), 1))).is_err());
        let result = Inspection::read(&obs, id, |_, _| Ok((obs.elements[0].clone(), 0))).unwrap();
        assert!(!result.unchanged(id, 1));
        assert!(result.check(&request).is_err());
        assert!(result
            .check(&Plan::OpenApp {
                app: "Pages".into()
            })
            .is_err());
        let toggle = |id: &str| Plan::WindowAction {
            tool: WindowTool::Toggle {
                element_id: id.into(),
            },
        };
        assert!(result.check(&toggle(id)).is_ok());
        assert!(result.check(&toggle("ax:0.2")).is_err());
    }

    #[test]
    #[ignore = "Three Kie planning calls with a changing synthetic browser. Never launches an app."]
    fn live_sales_launch() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let cfg = Settings::from_env();
        let request="Open my browser, find yesterday's sales report, summarize it, and create a Word document.";
        let ctx = DesktopContext {
            platform: "macos",
            request_date: Some(
                time::Date::from_calendar_date(2026, time::Month::December, 16).unwrap(),
            ),
            browser: None,
            catalog: AppCatalog {
                apps: vec!["Safari".into(), "Pages".into()],
                default_browser: Some("Safari".into()),
            },
        };
        let first = rt
            .block_on(plan(&cfg, request, &[], &ctx, None, None, |_| {}))
            .unwrap();
        assert_eq!(
            first,
            Plan::OpenForTask {
                app: "Safari".into()
            }
        );
        let mut browser = sample_observation();
        browser.window.app_name = "Safari".into();
        browser.window.title = "Reports".into();
        browser.elements[0].label = "Sales report · December 15, 2026".into();
        browser.elements[1].label = "Sales report · December 16, 2026".into();
        let mut updated = browser.clone();
        updated.elements[0].label = "Sales report · December 16, 2026".into();
        updated.elements[1].label = "Sales report · December 15, 2026".into();
        updated.captured_at_ms += 1;
        let prompt = crate::session::continuation::prompt(request);
        let followup = DesktopContext {
            request_date: ctx.request_date,
            ..Default::default()
        };
        let mut calls = 0;
        let (next,_)=rt.block_on(crate::session::continuation::stable_guidance(
            browser,||true,|frame|{
                calls+=1;
                let (cfg,prompt,followup)=(&cfg,&prompt,&followup);
                async move {plan(cfg,prompt,&[],followup,Some(&frame),None,|_|{}).await}
            },
            |_|std::future::ready(Ok(updated.clone())),
        )).unwrap();
        assert_eq!(calls, 2);
        assert!(
            matches!(&next,Plan::GuideElement{element_id,..} if element_id=="ax:0.2"),
            "{next:?}"
        );
    }

    #[test]
    #[ignore = "Three paid planning turns over synthetic reordered rows, without OS actions."]
    fn live_row_tools() {
        let mut obs = sample_observation();
        obs.window.app_name = "Reports".into();
        for (i, el) in obs.elements.iter_mut().take(2).enumerate() {
            el.label = ["Blue Report", "Red Report"][i].into();
            el.role = "AXRow".into();
            el.bounds.y = 165.0 + i as f64 * 80.0;
            el.bounds.x = 125.0;
        }
        obs.elements.truncate(2);
        let cfg = Settings::from_env();
        let ctx = DesktopContext {
            platform: "macos",
            ..Default::default()
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut history = Vec::new();
        for (step, task) in [
            "Find the second report.",
            "Wait, the blue one.",
            "Select it.",
        ]
        .iter()
        .enumerate()
        {
            if step == 1 {
                obs.elements[0].bounds.y = 245.;
                obs.elements[1].bounds.y = 165.;
            }
            let result = runtime
                .block_on(plan(&cfg, task, &history, &ctx, Some(&obs), None, |_| {}))
                .unwrap();
            let expected = if step == 0 { "ax:0.2" } else { "ax:0.1" };
            println!("Synthetic turn {}: {:?}", step + 1, result);
            if step < 2 {
                assert!(
                    matches!(&result, Plan::GuideElement{element_id,..} if element_id==expected)
                );
            } else {
                assert_eq!(
                    result,
                    Plan::WindowAction {
                        tool: WindowTool::SelectRow {
                            element_id: expected.into()
                        }
                    }
                );
            }
            history.push(Turn {
                role: "user".into(),
                content: task.to_string(),
            });
            let el = obs.elements.iter().find(|e| e.id == expected).unwrap();
            history.push(Turn {
                role: "assistant".into(),
                content: format!("Guided observed {:?} ({})", el.label, el.id),
            });
        }
    }

    #[test]
    #[ignore = "Paid synthetic read and proposal only. No desktop access."]
    fn live_inspect_tool() {
        let obs = checkbox();
        let cfg = Settings::from_env();
        let ctx = DesktopContext {
            platform: "macos",
            ..Default::default()
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let ask = |text: &str| {
            runtime
                .block_on(plan(&cfg, text, &[], &ctx, Some(&obs), None, |_| {}))
                .unwrap()
        };
        let task = "Check whether Show details is enabled. If it is off, turn it on.";
        let first = ask(task);
        assert_eq!(
            first,
            Plan::InspectControl {
                element_id: "ax:0.1".into()
            }
        );
        let result =
            Inspection::read(&obs, "ax:0.1", |_, _| Ok((obs.elements[0].clone(), 0))).unwrap();
        let next = ask(&Evidence::from(result.clone()).follow_up(task));
        result.check(&next).unwrap();
        assert_eq!(
            next,
            Plan::WindowAction {
                tool: WindowTool::Toggle {
                    element_id: "ax:0.1".into()
                }
            }
        );
        let on = Inspection::read(&obs, "ax:0.1", |_, _| Ok((obs.elements[0].clone(), 1))).unwrap();
        assert!(matches!(
            ask(&Evidence::from(on).follow_up(task)),
            Plan::Answer { .. }
        ));
    }

    #[test]
    #[ignore = "Three Kie requests including a correction. Simulated controls and approval."]
    fn live_window_sequence() {
        use crate::session::window_task::Task;
        let goal = "Make this window wider, then select the Blue Report row, in that order.";
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let cfg = Settings::from_env();
        let context = DesktopContext {
            platform: "macos",
            ..Default::default()
        };
        let mut window = sample_observation();
        window.window.app_name = "Skydive Reports".into();
        window.window.title = "Skydive Reports".into();
        for (idx, el) in window.elements.iter_mut().enumerate() {
            el.role = "AXRow".into();
            el.label = ["Blue Report", "Green Report"][idx].into();
            el.bounds.x = 105.0;
            el.bounds.y = 145.0 + 40.0 * idx as f64;
        }
        let first = rt
            .block_on(plan(&cfg, goal, &[], &context, Some(&window), None, |_| {}))
            .unwrap();
        assert_eq!(
            first,
            Plan::WindowStep {
                tool: WindowTool::Wider
            }
        );
        let task = Task::new(goal, &window.window, None).unwrap();
        task.allow(&first).unwrap();
        let prompt = task.simulate_verified_resize();
        window.window.bounds.width += 80.;
        window.revision += 1;
        window.elements[0].label = "Green Report".into();
        window.elements[1].label = "Blue Report".into();
        let next = rt
            .block_on(plan(
                &cfg,
                &prompt,
                &[],
                &context,
                Some(&window),
                None,
                |_| {},
            ))
            .unwrap();
        assert_eq!(
            next,
            Plan::WindowAction {
                tool: WindowTool::SelectRow {
                    element_id: "ax:0.2".into()
                }
            }
        );
        // The second action is still only a proposal. A steering turn revokes
        // it and requests lower authority on a different target.
        let history = [
            Turn {
                role: "user".into(),
                content: goal.into(),
            },
            Turn {
                role: "assistant".into(),
                content:
                    "Verified width 800 → 880. Proposed selecting Blue Report. Awaiting approval."
                        .into(),
            },
        ];
        let correction = "Wait, just point to Green Report instead. Leave the selection alone.";
        let steered = rt
            .block_on(plan(
                &cfg,
                correction,
                &history,
                &context,
                Some(&window),
                None,
                |_| {},
            ))
            .unwrap();
        assert!(
            matches!(&steered,Plan::GuideElement{element_id,..} if element_id=="ax:0.1"),
            "Expected a read-only guide for Green"
        );
    }

    #[test]
    #[ignore = "Eight paid planning calls across three synthetic control states. No OS actions."]
    fn live_conditional_controls() {
        const REQUEST:&str="First check whether Comfortable view is selected. Only if it is, check Show details and turn it on if it is off. Otherwise leave everything unchanged. Explain briefly if no change is needed.";
        let cfg = Settings::from_env();
        let ctx = DesktopContext {
            platform: "macos",
            ..Default::default()
        };
        let mut obs = checkbox();
        obs.window.app_name = "Skydive Reports".into();
        obs.window.title = "Skydive Reports".into();
        obs.elements[1].role = "AXRadioButton".into();
        obs.elements[1].label = "Comfortable".into();
        let mut decoy = obs.elements[1].clone();
        decoy.id = "ax:0.3".into();
        decoy.label = "Compact".into();
        decoy.bounds.y += 60.0;
        obs.elements.push(decoy);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for (comfortable, details) in [(true, false), (true, true), (false, false)] {
            let start = std::time::Instant::now();
            let ask = |query: String| {
                let (cfg, ctx, obs) = (&cfg, &ctx, &obs);
                async move { plan(cfg, &query, &[], ctx, Some(obs), None, |_| {}).await }
            };
            let first = rt.block_on(ask(REQUEST.into())).unwrap();
            let mut trace = vec![];
            let (decision, facts) = rt
                .block_on(reason(
                    first,
                    REQUEST,
                    || true,
                    |id| {
                        std::future::ready(Inspection::read(&obs, &id, |_, key| {
                            let pos = obs
                                .elements
                                .iter()
                                .position(|e| e.id == key)
                                .ok_or("Missing ID")?;
                            Ok((
                                obs.elements[pos].clone(),
                                i64::from([details, comfortable, !comfortable][pos]),
                            ))
                        }))
                    },
                    ask,
                    |progress| {
                        trace.push(json!({"ms":start.elapsed().as_millis(),"fact":progress.last()}))
                    },
                ))
                .unwrap();
            let labels = facts.labels();
            let expected = if comfortable { 2 } else { 1 };
            assert_eq!(labels.len(), expected, "Unexpected number of checks");
            assert_eq!(
                labels[0],
                if comfortable {
                    "Comfortable · selected"
                } else {
                    "Comfortable · not selected"
                }
            );
            if comfortable {
                assert_eq!(
                    labels[1],
                    if details {
                        "Show details · on"
                    } else {
                        "Show details · off"
                    }
                );
            }
            if comfortable && !details {
                assert_eq!(
                    decision,
                    Plan::WindowAction {
                        tool: WindowTool::Toggle {
                            element_id: obs.elements[0].id.clone()
                        }
                    }
                );
            } else {
                assert!(matches!(decision, Plan::Answer { .. }));
            }
            println!(
                "DEMO {}",
                json!({"comfortable":comfortable,"details":details,"checks":trace,"decision":decision,"ms":start.elapsed().as_millis()})
            );
        }
    }

    #[test]
    #[ignore = "Paid synthetic planner probes. No device access."]
    fn live_intent() {
        let cfg = Settings::from_env();
        let ctx = DesktopContext {
            platform: "macos",
            request_date: Some(
                time::Date::from_calendar_date(2026, time::Month::December, 16).unwrap(),
            ),
            browser: None,
            catalog: AppCatalog {
                apps: vec!["Safari".into(), "Pages".into(), "Google Chrome".into()],
                default_browser: Some("Safari".into()),
            },
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for (task, expected) in [
            (
                "open browser",
                Plan::OpenApp {
                    app: "Safari".into(),
                },
            ),
            (
                "open a new doc in pages",
                Plan::CreateDocument {
                    body: None,
                    app: "Pages".into(),
                },
            ),
            (
                "帮我打开谷歌浏览器",
                Plan::OpenApp {
                    app: "Google Chrome".into(),
                },
            ),
        ] {
            let start = std::time::Instant::now();
            let result = rt.block_on(plan(&cfg, task, &[], &ctx, None, None, |_| {}));
            println!("{}: {:?} in {:?}", task, result, start.elapsed());
            assert_eq!(result, Ok(expected));
        }
    }

    #[test]
    #[ignore = "Two billable requests with synthetic controls. No desktop actions."]
    fn live_correction() {
        let s = Settings::from_env();
        let mut obs = sample_observation();
        let ctx = DesktopContext::default();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut history = Vec::new();
        for (task, expected) in [
            ("Show me the Format button.", "ax:0.1"),
            ("Actually, show me the other button.", "ax:0.2"),
        ] {
            let now = std::time::Instant::now();
            let mut previewed = false;
            let result = rt
                .block_on(plan(&s, task, &history, &ctx, Some(&obs), None, |_| {
                    previewed = true
                }))
                .unwrap();
            let matched =
                matches!(&result,Plan::GuideElement{element_id,..} if element_id==expected);
            println!(
                "Observed turn {} in {}ms, preview={}, correct={}",
                1 + history.len() / 2,
                now.elapsed().as_millis(),
                previewed,
                matched
            );
            assert!(
                matched,
                "Expected a guide for the correct synthetic element"
            );
            history.push(Turn {
                role: "user".into(),
                content: task.into(),
            });
            history.push(Turn {
                role: "assistant".into(),
                content: crate::session::summarize_plan(&result),
            });
            obs.revision += 1;
            obs.elements.reverse();
        }
    }

    #[test]
    #[ignore = "Paid provider, synthetic screen only. See docs/benchmarks.md."]
    fn live_vision() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let s = Settings::from_env();
        let ctx = DesktopContext::default();
        let img = std::env::var("SKY_TEST_JPEG").expect("Provide the synthetic JPEG fixture only");
        let result = rt
            .block_on(plan(
                &s,
                "Mark the exact Export PDF button.",
                &[],
                &ctx,
                None,
                Some(&img),
                |_| {},
            ))
            .unwrap();
        let Plan::GuideRegion {
            rect: [l, t, r, b], ..
        } = result
        else {
            panic!("no visual region target")
        };
        let x = (l + r) / 2;
        let y = (t + b) / 2;
        println!("Validated image response with center {x},{y}");
        assert!((785..=980).contains(&x) && (75..=205).contains(&y));
    }
}

#[cfg(test)]
#[test]
fn uploaded_jpegs_never_inherit_observation_badges() {
    let marks = [crate::native::grounding::Badge {
        number: 1,
        rect: [0, 0, 10, 10],
        element: Some(0),
    }];
    let bytes = "data:image/jpeg;base64,AAAA";
    assert!(Image::Uploaded(bytes).badges().is_empty());
    assert_eq!(Image::Scoped(bytes, &marks).badges(), marks);
}
