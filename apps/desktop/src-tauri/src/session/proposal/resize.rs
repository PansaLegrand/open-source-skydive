//! A named resize is either already in scope or a request to change it.
//! Window metadata stays local. Never silently apply it to the previous app.
use super::*;
use agent::WindowTool;
use native::focus::Focus;

const MISSING: &str = "Select one visible window of the requested app and try again.";
const STALE: &str = "The requested window changed. No resize was sent.";

fn local_width(plan: &Plan, destination: &WindowInfo) -> Answer<Plan> {
    let Plan::WindowAction { tool } = plan else {
        return Err(STALE);
    };
    if !tool
        .width_app()
        .is_some_and(|app| app.eq_ignore_ascii_case(&destination.app_name))
    {
        return Err(STALE);
    }
    let tool = match tool {
        WindowTool::Wider { .. } => WindowTool::Wider { app: None },
        WindowTool::Narrower { .. } => WindowTool::Narrower { app: None },
        _ => return Err(STALE),
    };
    assist::resize_target(destination, &tool, None)?;
    Ok(Plan::WindowAction { tool })
}

pub(super) fn prepare(
    plan: &mut Plan,
    current: Option<&WindowInfo>,
    windows: &[WindowInfo],
) -> Answer<Option<Focus>> {
    let Plan::WindowAction { tool } = plan else {
        return Err(STALE);
    };
    let name = tool.width_app().ok_or(STALE)?;
    if let Some(window) = current.filter(|w| w.app_name.eq_ignore_ascii_case(name)) {
        *plan = local_width(plan, window)?;
        return Ok(None);
    }
    let target = windows
        .iter()
        .find(|w| w.app_name.eq_ignore_ascii_case(name))
        .ok_or(MISSING)?;
    let binding = Focus::bind(target, windows)?;
    local_width(plan, target)?;
    Ok(Some(binding))
}

pub(super) fn approved(
    plan: &Plan,
    destination: &Focus,
    obs: &WindowObservation,
    windows: &[WindowInfo],
) -> Answer<Plan> {
    destination.recheck(windows)?;
    let target = destination.window();
    focus::check_identity(target, &obs.window)?;
    if target.bounds != obs.window.bounds || !obs.semantic_available {
        return Err(STALE);
    }
    obs.check_disclosure()?;
    local_width(plan, target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resize() -> Plan {
        Plan::WindowAction {
            tool: WindowTool::Narrower {
                app: Some("Editor".into()),
            },
        }
    }

    #[test]
    fn a_named_width_cannot_fall_back_to_the_previous_window() {
        let prior = assist::tests::target();
        let editor = WindowInfo {
            app_name: "Editor".into(),
            id: 80,
            pid: 42,
            ..prior.clone()
        };
        let sibling = WindowInfo {
            id: 81,
            ..editor.clone()
        };
        let mut plan = resize();
        for windows in [vec![prior.clone()], vec![editor.clone(), sibling]] {
            assert!(prepare(&mut plan, Some(&prior), &windows).is_err());
            assert_eq!(plan, resize());
        }
        let binding = prepare(&mut plan, None, std::slice::from_ref(&editor))
            .unwrap()
            .unwrap();
        assert_eq!(binding.window(), &editor);
        assert_eq!(plan, resize());
        // An already selected window needs no wider grant.
        assert!(
            prepare(&mut plan, Some(&editor), std::slice::from_ref(&editor))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            plan,
            Plan::WindowAction {
                tool: WindowTool::Narrower { app: None }
            }
        );
        assert!(local_width(&resize(), &prior).is_err());
    }
}
