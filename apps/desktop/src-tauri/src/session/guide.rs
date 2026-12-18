//! Render a validated plan as review text or marks on the same observation.
use super::{OverlayMark, Plan, Rect, WindowObservation};

#[derive(Clone)]
pub(super) struct TrackedRegion;

pub(crate) fn summarize_plan(plan: &Plan) -> String {
    match plan {
        Plan::GuideElement {
            element_id,
            label,
            instruction,
        } => format!("Guided element {element_id} ({label}): {instruction}"),
        Plan::GuideRegion {
            label, instruction, ..
        } => format!("Guided region ({label}): {instruction}"),
        Plan::Clarify {
            question,
            candidates,
        } => format!("Clarified ({}): {question}", candidates.join(", ")),
        Plan::MoveFiles { .. } => "Proposed a reviewed local file move".into(),
        Plan::ReadWindow { .. } => "Proposed reading the selected window".into(),
        Plan::EditDraft { .. } => "Proposed an unsaved text edit".into(),
        Plan::OpenForTask { app } => format!("Proposed opening {app} as a first step"),
        Plan::FollowLink { .. } => "Proposed following a scoped link".into(),
        Plan::OpenApp { app } => format!("Proposed opening {app}"),
        Plan::CreateDocument { app, .. } => format!("Requested a new document in {app}"),
        Plan::InspectControl { .. } => "Inspecting selected control".into(),
        Plan::WindowAction {
            tool: crate::agent::WindowTool::RequestSearchScope { host, query },
        } => format!("Searched {host} for “{query}”"),
        Plan::WindowAction {
            tool: crate::agent::WindowTool::ReadFolder { path, file },
        } => match file {
            Some(f) => format!("Read “{f}” in {path}"),
            None => format!("Read files in {path}"),
        },
        Plan::WindowAction {
            tool: crate::agent::WindowTool::ExportExcel { filename, .. },
        } => format!("Exported Excel workbook “{filename}”"),
        Plan::WindowStep { tool } | Plan::WindowAction { tool } => format!("Proposed {tool:?}"),
        Plan::WriteDocument { title, .. } => match title {
            Some(t) => format!("Prepared Word document “{t}.docx”"),
            None => "Prepared blank Word document".into(),
        },
        Plan::EditDocumentCopy { from, to, .. } => {
            format!("Prepared replacement “{from}” → “{to}”")
        }
        Plan::DraftMessage { .. } => "Prepared an unsent local message draft".into(),
        Plan::Answer { text } => text.clone(),
    }
}

pub(super) fn build_marks(
    plan: &Plan,
    obs: Option<&WindowObservation>,
    revision: u64,
    ink_color: &str,
) -> (Vec<OverlayMark>, Option<TrackedRegion>) {
    let Some(obs) = obs else {
        return (Vec::new(), None);
    };
    let mut marks = Vec::new();
    let mut tracked_region = None;
    match plan {
        Plan::GuideElement {
            element_id,
            label,
            instruction,
        } => {
            if let Some(el) = crate::agent::unique_element(obs, element_id) {
                marks.push(OverlayMark {
                    revision,
                    window_id: obs.window.id,
                    element_id: Some(el.id.clone()),
                    label: label.clone(),
                    instruction: instruction.clone(),
                    bounds: el.bounds,
                    color: ink_color.to_owned(),
                    badge: None,
                });
            }
        }
        Plan::Clarify {
            question,
            candidates,
        } => {
            for (idx, cid) in candidates.iter().enumerate() {
                if let Some(el) = crate::agent::unique_element(obs, cid) {
                    marks.push(OverlayMark {
                        revision,
                        window_id: obs.window.id,
                        element_id: Some(el.id.clone()),
                        label: el.label.clone(),
                        instruction: if idx == 0 {
                            question.clone()
                        } else {
                            String::new()
                        },
                        bounds: el.bounds,
                        color: ink_color.to_owned(),
                        badge: Some((idx + 1) as u8),
                    });
                }
            }
        }
        Plan::GuideRegion {
            label,
            instruction,
            rect,
        } => {
            let bounds = Rect::from_normalized_in(obs.window.bounds, *rect);
            if bounds.is_valid() {
                marks.push(OverlayMark {
                    revision,
                    window_id: obs.window.id,
                    element_id: None,
                    label: label.clone(),
                    instruction: instruction.clone(),
                    bounds,
                    color: ink_color.to_owned(),
                    badge: None,
                });
                tracked_region = Some(TrackedRegion);
            }
        }
        Plan::MoveFiles { .. }
        | Plan::ReadWindow { .. }
        | Plan::EditDraft { .. }
        | Plan::OpenApp { .. }
        | Plan::FollowLink { .. }
        | Plan::OpenForTask { .. }
        | Plan::CreateDocument { .. }
        | Plan::InspectControl { .. }
        | Plan::WindowStep { .. }
        | Plan::WindowAction { .. }
        | Plan::DraftMessage { .. }
        | Plan::WriteDocument { .. }
        | Plan::EditDocumentCopy { .. }
        | Plan::Answer { .. } => {}
    }
    (marks, tracked_region)
}

pub(super) fn attach_row_labels(o: &mut WindowObservation, rows: &[(String, Rect)]) {
    for el in o.elements.iter_mut().filter(|e| e.role == "AXRow") {
        let mut matches = rows.iter().filter(|(_, bounds)| *bounds == el.bounds);
        if let Some((name, _)) = matches.next().filter(|(name, _)| {
            matches.next().is_none() && name.len() <= 192 && !name.chars().any(char::is_control)
        }) {
            el.label = name.clone();
        } else {
            el.enabled = false;
        }
    }
}
