//! Build one provider-neutral prompt from the approved inputs. Never
//! serialize a raw observation or expose an editable field's value.
use super::{Answer, DesktopContext, Image, Menu, Turn, WindowObservation};
use serde_json::json;

pub(super) fn build(
    task: &str,
    history: &[Turn],
    context: &DesktopContext,
    observation: Option<&WindowObservation>,
    visual: Option<Image<'_>>,
    menu: &Menu,
) -> Answer<String> {
    if matches!(visual, Some(Image::Scoped(..))) && observation.is_none() {
        return Err("Image scope mismatch.");
    }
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
                let marks: Vec<_> = badges
                    .iter()
                    .map(|b| {
                        json!({
                            "number": b.number,
                            "rect": b.rect,
                            "id": b.element.map(|i| &obs.elements[i].id)
                        })
                    })
                    .collect();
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
    Ok(prompt_text)
}

pub(super) fn format_context(ctx: &DesktopContext) -> Option<String> {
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
    if let Some(fg) = ctx
        .foreground_app
        .as_deref()
        .filter(|name| !name.trim().is_empty() && !crate::native::privacy::sensitive(name))
    {
        lines.push(format!(
            "Foreground application active when user invoked Skydive: {fg:?}"
        ));
    }
    if !ctx.catalog.apps.is_empty() {
        lines.push(format!(
            "Installed applications (exact launchable names): {}",
            ctx.catalog.apps.join(", ")
        ));
        if ctx.platform == std::env::consts::OS {
            let editors = ctx
                .catalog
                .apps
                .iter()
                .filter_map(|app| {
                    crate::native::editor::Open::capability(app)
                        .map(|kind| json!({"app":app,"capability":kind}))
                })
                .collect::<Vec<_>>();
            lines.push(format!(
                "Registered unsaved editor adapters (local access checks still required): {}",
                json!(editors)
            ));
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub(super) fn format_observation(obs: &WindowObservation) -> String {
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
            if el.role != "DraftBuffer"
                && (!el.bounds.is_valid() || !el.bounds.intersects(obs.window.bounds))
            {
                continue;
            }
            let l = (((el.bounds.x - obs.window.bounds.x) / w) * 1000.0).clamp(0.0, 1000.0) as u16;
            let t = (((el.bounds.y - obs.window.bounds.y) / h) * 1000.0).clamp(0.0, 1000.0) as u16;
            let r = (((el.bounds.x + el.bounds.width - obs.window.bounds.x) / w) * 1000.0)
                .clamp(0.0, 1000.0) as u16;
            let b = (((el.bounds.y + el.bounds.height - obs.window.bounds.y) / h) * 1000.0)
                .clamp(0.0, 1000.0) as u16;
            // Editable values remain hidden; only non-secret state on binary/select controls is included.
            let state = el
                .value
                .as_deref()
                .filter(|v| {
                    !v.trim().is_empty()
                        && v.len() <= 48
                        && matches!(
                            el.role.as_str(),
                            "AXCheckBox"
                                | "AXRadioButton"
                                | "AXTab"
                                | "AXTabButton"
                                | "AXPopUpButton"
                                | "AXSlider"
                                | "CheckBox"
                                | "RadioButton"
                                | "TabItem"
                        )
                        && !crate::native::privacy::sensitive(v)
                })
                .map(|v| format!(" val={v:?}"))
                .unwrap_or_default();
            let layer_note = crate::native::top_layer_of_id(&el.id)
                .map(|layer| format!(" (in open {layer})"))
                .unwrap_or_default();
            lines.push(format!(
                "- {} | {} | {:?} | [{},{},{},{}]{}{}{}",
                el.id,
                el.role,
                el.label,
                l,
                t,
                r,
                b,
                state,
                layer_note,
                if el.enabled { "" } else { " (disabled)" }
            ));
        }
    }
    lines.join("\n")
}
