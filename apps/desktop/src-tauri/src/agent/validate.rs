//! Validate a provider proposal against native observations and grants.
//! No parsing of free-form requests, provider transport or device effects.
use super::{Answer, DesktopContext, Plan, WindowObservation, WindowTool};
use crate::{launcher, native::UiElement};
use std::collections::HashSet;

/// An ID must resolve to one element even for read-only ink. An ambiguous
/// guide can otherwise seed the next correction with the wrong reference.
pub(crate) fn unique_element<'a>(obs: &'a WindowObservation, id: &str) -> Option<&'a UiElement> {
    if id.trim().is_empty() {
        return None;
    }
    let mut hits = obs.elements.iter().filter(|el| el.id == id);
    let element = hits.next()?;
    hits.next().is_none().then_some(element)
}

impl WindowTool {
    /// An explicit application constrains a single resize. It never authorizes
    /// launching, switching focus or changing a verified multi-step target.
    pub fn width_app(&self) -> Option<&str> {
        match self {
            Self::Wider { app } | Self::Narrower { app } => app.as_deref(),
            _ => None,
        }
    }

    pub fn element_id(&self) -> Option<&str> {
        match self {
            Self::Press { element_id }
            | Self::FocusField { element_id }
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
            Self::RequestSearchScope { .. } => return Err("Review a public search separately."),
            Self::ReadFolder { .. } | Self::ExportExcel { .. } => {
                return Err("Review local folder and spreadsheet operations separately.");
            }
            Self::Press { .. } => "Click",
            Self::FocusField { .. } => "Focus",
            Self::PressKey { key, modifiers } => {
                if obs.is_none() {
                    return Err("Select a window before sending a keyboard shortcut.");
                }
                let parsed = crate::native::keys::KeyPress::parse(key, modifiers)?;
                return Ok(format!("Press {}", parsed.display_chord()));
            }
            Self::TypeText { text, submit } => {
                if obs.is_none() {
                    return Err("Select a window before typing text.");
                }
                let parsed = crate::native::input::TextInput::parse(text, *submit)?;
                return Ok(parsed.summary());
            }
            Self::ClickPoint { x, y, double_click } => {
                let Some(obs) = obs else {
                    return Err("Select a window before clicking a point.");
                };
                let parsed = crate::native::input::PointClick::parse(*x, *y, *double_click)?;
                parsed.check_observation(obs)?;
                return Ok(parsed.summary());
            }
            Self::RightClickPoint { x, y } => {
                let Some(obs) = obs else {
                    return Err("Select a window before right-clicking a point.");
                };
                let parsed = crate::native::input::RightClick::parse(*x, *y)?;
                parsed.check_observation(obs)?;
                return Ok(parsed.summary());
            }
            Self::DragPoint {
                from_x,
                from_y,
                to_x,
                to_y,
            } => {
                let Some(obs) = obs else {
                    return Err("Select a window before dragging between points.");
                };
                let parsed =
                    crate::native::input::PointDrag::parse(*from_x, *from_y, *to_x, *to_y)?;
                parsed.check_observation(obs)?;
                return Ok(parsed.summary());
            }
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
            Self::Wider { app } | Self::Narrower { app } => {
                let verb = if matches!(self, Self::Wider { .. }) {
                    "Widen"
                } else {
                    "Narrow"
                };
                return Ok(match app {
                    Some(app) => format!("{verb} {} window by 80", launcher::validate_name(app)?),
                    None => format!("{verb} window by 80"),
                });
            }
            Self::Undo => return Ok("Undo last verified change".into()),
            Self::UndoResize => return Ok("Undo last verified resize".into()),
            Self::Batch { steps } => {
                if !(2..=5).contains(&steps.len()) || !steps.iter().all(super::is_batchable_substep)
                {
                    return Err(
                        "A pipelined batch requires 2 to 5 supported atomic in-window steps.",
                    );
                }
                let mut parts = Vec::with_capacity(steps.len());
                for step in steps {
                    parts.push(step.describe(obs)?);
                }
                return Ok(parts.join(" then "));
            }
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
        let el = unique_element(obs, id).ok_or(stale)?;
        use crate::native::{control_kind, ControlKind};
        let compatible = match self {
            Self::ScrollDown { .. } | Self::ScrollUp { .. } => {
                matches!(el.role.as_str(), "AXScrollBar" | "ScrollBar")
                    && el.bounds.height > el.bounds.width
            }
            Self::Press { .. } => crate::native::press::eligible(el),
            Self::FocusField { .. } => crate::native::input::focusable_field(el),
            Self::EditText { .. } => el.role == "DraftBuffer" && el.id.starts_with("draft:"),
            Self::SelectRow { .. } => el.role == "AXRow",
            Self::Toggle { .. } => control_kind(&el.role) == Some(ControlKind::Toggle),
            Self::SelectTab { .. } => control_kind(&el.role) == Some(ControlKind::Select),
            _ => false,
        };
        if !compatible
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

pub(super) fn normalize_multiline(s: &str, limit: usize) -> Option<String> {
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
    validate_scoped(plan, observation, context, has_image, false)
}

pub(super) fn validate_scoped(
    plan: Plan,
    observation: Option<&WindowObservation>,
    context: Option<&DesktopContext>,
    has_image: bool,
    allow_visual_actions: bool,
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
    let known = |id: &str| {
        observation.is_some_and(|obs| {
            obs.semantic_available
                && unique_element(obs, id).is_some_and(|el| {
                    el.enabled && el.bounds.is_valid() && el.bounds.intersects(obs.window.bounds)
                })
        })
    };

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
            if !known(id) {
                return Err("The suggested element is missing or ambiguous in this window.");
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
            if !(2..=4).contains(&candidates.len()) {
                return Err("Clarification must reference 2 to 4 observed controls.");
            }
            let mut seen = HashSet::new();
            let mut clean_ids = Vec::new();
            for c in candidates {
                let id = c.trim();
                if !known(id) || !seen.insert(id.to_owned()) {
                    return Err("Clarification referenced an unknown or duplicate element.");
                }
                clean_ids.push(id.to_owned());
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
            if let Some([l, t, r, b]) = super::parse_zoom_region(&element_id) {
                if !has_image || !allow_visual_actions || observation.is_none() {
                    return Err("Region zoom requires an active visual task window.");
                }
                Plan::InspectControl {
                    element_id: format!("region:{l},{t},{r},{b}"),
                }
            } else {
                let stale = "Cannot inspect that control in the current window.";
                let o = observation
                    .filter(|o| o.semantic_available && !has_image)
                    .ok_or(stale)?;
                let el = unique_element(o, &element_id).ok_or(stale)?;
                if !crate::native::has_binary_control_shape(el)
                    || !el.bounds.intersects(o.window.bounds)
                {
                    return Err(stale);
                }
                Plan::InspectControl { element_id }
            }
        }
        Plan::WindowStep { tool } => {
            if (has_image && !allow_visual_actions)
                || tool.width_app().is_some()
                || observation.is_none()
                || matches!(
                    tool,
                    WindowTool::Undo
                        | WindowTool::UndoResize
                        | WindowTool::EditText { .. }
                        | WindowTool::RequestSearchScope { .. }
                        | WindowTool::ReadFolder { .. }
                        | WindowTool::ExportExcel { .. }
                )
            {
                return Err("A sequence requires a selected window and distinct supported steps.");
            }
            tool.describe(observation)?;
            Plan::WindowStep { tool }
        }
        Plan::WindowAction {
            tool: WindowTool::RequestSearchScope { host, query },
        } => {
            if has_image
                || !cfg!(target_os = "macos")
                || !context.is_some_and(|c| c.platform == "macos")
            {
                return Err("A public search needs a separate Mac task without a screenshot.");
            }
            let goal = crate::native::browser::search::Goal::new(&host, &query)?;
            Plan::WindowAction {
                tool: WindowTool::RequestSearchScope {
                    host: goal.host().into(),
                    query,
                },
            }
        }
        Plan::WindowAction {
            tool: WindowTool::ReadFolder { path, file },
        } => {
            if has_image {
                return Err("Images cannot authorize reading local folders.");
            }
            let Some(clean_path) = normalize_single_line(&path, 1024) else {
                return Err("Provide a valid absolute or ~/ folder path.");
            };
            if clean_path.chars().any(|c| {
                matches!(
                    c,
                    '\u{fffe}' | '\u{ffff}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
                )
            }) {
                return Err("The folder path contains unsupported characters.");
            }
            let clean_file = match file.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(name) => {
                    if name.len() > 180
                        || name.starts_with('.')
                        || name.contains(['/', '\\', ':'])
                        || matches!(name, "." | "..")
                        || name.chars().any(char::is_control)
                        || crate::native::privacy::sensitive(name)
                    {
                        return Err(
                            "Choose a single non-sensitive filename without path separators.",
                        );
                    }
                    Some(name.to_owned())
                }
            };
            Plan::WindowAction {
                tool: WindowTool::ReadFolder {
                    path: clean_path,
                    file: clean_file,
                },
            }
        }
        Plan::WindowAction {
            tool:
                WindowTool::ExportExcel {
                    folder,
                    filename,
                    sheets,
                },
        } => {
            if has_image {
                return Err("Images cannot authorize spreadsheet creation.");
            }
            let Some(clean_folder) = normalize_single_line(&folder, 1024) else {
                return Err("Provide a valid destination folder path.");
            };
            if clean_folder.chars().any(|c| {
                matches!(
                    c,
                    '\u{fffe}' | '\u{ffff}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
                )
            }) {
                return Err("The destination folder path contains unsupported characters.");
            }
            let Some(clean_name) = normalize_single_line(&filename, 140) else {
                return Err("Choose a short .xlsx filename without control characters.");
            };
            let stem = clean_name
                .strip_suffix(".xlsx")
                .or_else(|| clean_name.strip_suffix(".XLSX"))
                .unwrap_or(&clean_name)
                .trim();
            if stem.is_empty()
                || stem.len() > 100
                || stem.starts_with('.')
                || stem.contains(['/', '\\', ':'])
                || !skydive_office_copies::safe_file_name(stem)
                || crate::native::privacy::sensitive(stem)
            {
                return Err("The spreadsheet filename contains invalid or sensitive characters.");
            }
            let office_sheets: Vec<skydive_office_copies::SheetData> = sheets
                .iter()
                .map(|s| skydive_office_copies::SheetData {
                    name: s.name.clone(),
                    rows: s.rows.clone(),
                })
                .collect();
            skydive_office_copies::create_xlsx(&office_sheets)?;
            Plan::WindowAction {
                tool: WindowTool::ExportExcel {
                    folder: clean_folder,
                    filename: format!("{stem}.xlsx"),
                    sheets,
                },
            }
        }
        Plan::WindowAction { mut tool } => {
            if has_image
                && (!allow_visual_actions
                    || tool.width_app().is_some()
                    || observation.is_none()
                    || matches!(
                        tool,
                        WindowTool::Undo
                            | WindowTool::UndoResize
                            | WindowTool::EditText { .. }
                            | WindowTool::RequestSearchScope { .. }
                    ))
            {
                return Err("Images cannot authorize window actions.");
            }
            if let WindowTool::Wider { app: Some(name) }
            | WindowTool::Narrower { app: Some(name) } = &mut tool
            {
                let requested = launcher::validate_name(name)?;
                *name = context
                    .and_then(|ctx| launcher::resolve_in_catalog(&requested, &ctx.catalog))
                    .ok_or("Choose an installed application from the current list.")?;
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

#[cfg(test)]
mod visual_task_tests {
    use super::*;

    #[test]
    fn visual_task_allows_bounded_in_window_actions_while_uploaded_vision_stays_read_only() {
        let obs = crate::agent::tests::checkbox();
        let click = Plan::WindowAction {
            tool: WindowTool::ClickPoint {
                x: 420,
                y: 310,
                double_click: false,
            },
        };
        let step = Plan::WindowStep {
            tool: WindowTool::TypeText {
                text: "hello".into(),
                submit: true,
            },
        };
        // Read-only vision (uploaded or unapproved) strictly rejects actions.
        assert!(validate_scoped(click.clone(), Some(&obs), None, true, false).is_err());
        assert!(validate_scoped(step.clone(), Some(&obs), None, true, false).is_err());

        // Scoped live VisualTask permits bounded in-window actions/steps.
        assert!(validate_scoped(click, Some(&obs), None, true, true).is_ok());
        assert!(validate_scoped(step, Some(&obs), None, true, true).is_ok());
        let rclick = Plan::WindowAction {
            tool: WindowTool::RightClickPoint { x: 420, y: 310 },
        };
        let drag = Plan::WindowStep {
            tool: WindowTool::DragPoint {
                from_x: 220,
                from_y: 350,
                to_x: 640,
                to_y: 350,
            },
        };
        assert!(validate_scoped(rclick.clone(), Some(&obs), None, true, false).is_err());
        assert!(validate_scoped(drag.clone(), Some(&obs), None, true, false).is_err());
        assert!(validate_scoped(rclick, Some(&obs), None, true, true).is_ok());
        assert!(validate_scoped(drag, Some(&obs), None, true, true).is_ok());

        // Even VisualTask refuses scope expansion, app launches, undo, or file moves.
        for blocked in [
            Plan::OpenApp {
                app: "Safari".into(),
            },
            Plan::MoveFiles {
                folder: Some("Archive".into()),
                count: Some(1),
            },
            Plan::WindowAction {
                tool: WindowTool::Undo,
            },
            Plan::WindowAction {
                tool: WindowTool::Wider {
                    app: Some("Safari".into()),
                },
            },
        ] {
            assert!(
                validate_scoped(blocked, Some(&obs), None, true, true).is_err(),
                "VisualTask must block scope expansion"
            );
        }
    }
}
