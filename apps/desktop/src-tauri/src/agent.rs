//! Async, cancellable, stateful desktop planner.
//!
//! Proposes strictly typed desktop guidance (`GuideElement`, `GuideRegion`,
//! `Clarify`), local app launches (`OpenApp`), bounded window actions
//! (`WindowAction`), local Office document authoring/editing (`WriteDocument`,
//! `EditDocumentCopy`), B10 offers (`CreateDocument`), or replies (`Answer`).
//! Never executes OS actions directly, never embeds third-party SaaS
//! credentials, and forbids image-bearing turns from proposing side effects.
use crate::{launcher::AppCatalog, native::WindowObservation};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::{path::PathBuf, sync::OnceLock, time::Duration};

mod catalog;
#[cfg(all(test, debug_assertions))]
pub(crate) mod composition;
pub(crate) mod registry;
pub(crate) mod toolbox;
use registry::desktop as desktop_tools;
pub(crate) mod feedback;
pub(crate) mod functions;
pub(crate) use catalog::{parse_zoom_region, ScrollScope};
pub use catalog::{Menu, Profile};
mod chat;
#[cfg(debug_assertions)]
pub(crate) const STREAM_INTERRUPTED: &str = chat::INTERRUPTED;
mod reasoning;
#[cfg(any(test, debug_assertions))]
pub use reasoning::reason;
pub use reasoning::{Evidence, Fact, Inspection};
mod prompt;
mod responses;
pub(crate) mod source;
mod stream_guard;
mod tool_stream;
mod validate;
pub(crate) use validate::unique_element;
#[cfg(test)]
pub use validate::validate;
pub use validate::validate_with_context;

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
    pub foreground_app: Option<String>,
    pub app_note: Option<(String, String)>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExcelSheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
}

/// The model can name an operation and an observed ID. Display text, scope,
/// permissions and coordinates are all derived independently by the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum WindowTool {
    RequestSearchScope {
        host: String,
        query: String,
    },
    ReadFolder {
        path: String,
        #[serde(default)]
        file: Option<String>,
    },
    ExportExcel {
        folder: String,
        filename: String,
        sheets: Vec<ExcelSheet>,
    },
    Press {
        #[serde(alias = "press_id", alias = "target_id")]
        element_id: String,
    },
    FocusField {
        #[serde(alias = "target_field_id", alias = "target_id")]
        element_id: String,
    },
    PressKey {
        key: String,
        #[serde(default)]
        modifiers: Vec<String>,
    },
    TypeText {
        text: String,
        #[serde(default)]
        submit: bool,
    },
    ClickPoint {
        x: u16,
        y: u16,
        #[serde(default)]
        double_click: bool,
    },
    RightClickPoint {
        x: u16,
        y: u16,
    },
    DragPoint {
        from_x: u16,
        from_y: u16,
        to_x: u16,
        to_y: u16,
    },
    EditText {
        element_id: String,
        mode: crate::native::buffer::Mode,
        text: String,
    },
    ScrollDown {
        #[serde(alias = "scroll_down_id", alias = "scrollbar_id", alias = "target_id")]
        element_id: String,
    },
    ScrollUp {
        #[serde(alias = "scroll_up_id", alias = "scrollbar_id", alias = "target_id")]
        element_id: String,
    },
    Wider {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    Narrower {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    Undo,
    UndoResize,
    SelectRow {
        #[serde(alias = "row_id", alias = "target_id")]
        element_id: String,
    },
    Toggle {
        #[serde(alias = "toggle_id", alias = "target_id")]
        element_id: String,
    },
    SelectTab {
        #[serde(alias = "tab_id", alias = "target_id")]
        element_id: String,
    },
    /// Execute 2..=5 sequential atomic in-window primitives under individual
    /// Controller permits in one LLM round-trip, halting immediately on divergence.
    Batch {
        steps: Vec<WindowTool>,
    },
}

pub fn is_batchable_substep(tool: &WindowTool) -> bool {
    matches!(
        tool,
        WindowTool::Press { .. }
            | WindowTool::FocusField { .. }
            | WindowTool::PressKey { .. }
            | WindowTool::TypeText { .. }
            | WindowTool::ClickPoint { .. }
            | WindowTool::RightClickPoint { .. }
            | WindowTool::DragPoint { .. }
    )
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

fn request_body(
    s: &Settings,
    history: &[Turn],
    prompt_text: &str,
    image: Option<&str>,
    system: &str,
) -> serde_json::Value {
    match s.protocol {
        Protocol::Responses => {
            responses::request(s.model.trim(), history, prompt_text, image, system)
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
    if menu.is_source() {
        return Err("Use the reviewed source reader.");
    }
    if task.trim().is_empty() || task.chars().count() > 4096 {
        return Err("Enter a shorter, specific task.");
    }
    let url = s.protocol.endpoint(&s.base)?;
    let image = visual.map(Image::data);

    let prompt_text = prompt::build(task, history, context, observation, visual, &menu)?;
    let system = if native_tools {
        menu.tool_instructions()
    } else {
        menu.instructions()
    };
    let body = request_body(s, history, &prompt_text, image, &system);

    if native_tools {
        let allow_visual_actions =
            matches!(visual, Some(Image::Scoped(..))) && menu.allows_visual_actions();
        let schemas = menu.offered(observation)?;
        #[cfg(not(test))]
        let max_attempts = if crate::smoke_requested() { 1 } else { 2 };
        #[cfg(test)]
        let max_attempts = 1usize;
        let mut last_err = "The provider returned no valid completed tool or answer.";
        let mut chosen = None;
        for attempt in 0..max_attempts {
            let res = functions::desktop(
                s,
                body.clone(),
                &schemas,
                desktop_tools::bind,
                |name, args| {
                    if !schemas.iter().any(|s| s["name"] == name) {
                        return;
                    }
                    if let Ok((_, p)) = desktop_tools::bind(name, args) {
                        if let Ok(read) = validate::validate_scoped(
                            p,
                            observation,
                            Some(context),
                            image.is_some(),
                            allow_visual_actions,
                        ) {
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
                },
            )
            .await;
            match res {
                Ok(plan) => {
                    chosen = Some(plan);
                    break;
                }
                Err(err)
                    if attempt + 1 < max_attempts
                        && matches!(
                            err,
                            "The provider returned no valid completed tool or answer."
                                | "Invalid desktop function or arguments. No action ran."
                        ) =>
                {
                    last_err = err;
                }
                Err(err) => return Err(err),
            }
        }
        let plan = chosen.ok_or(last_err)?;
        if !menu.contains(&plan) {
            return Err("Tool outside the current Pi menu.");
        }
        return validate::validate_scoped(
            plan,
            observation,
            Some(context),
            image.is_some(),
            allow_visual_actions,
        );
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
pub(super) mod tests;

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

#[cfg(all(test, debug_assertions))]
pub(crate) mod typed;
