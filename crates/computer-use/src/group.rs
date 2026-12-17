//! Read-only walkthrough scope. A same-process sibling is never sufficient.
//! Each OS must re-prove ownership on both sides of the accessibility scan.
use crate::{Desktop, DisplaySurface, Scope, WindowInfo, WindowObservation};

pub(crate) const LOST: &str = "The selected window or its owned surface changed.";
pub fn root(expected: &WindowInfo) -> Result<WindowInfo, &'static str> {
    let current = Desktop.resolve_window(Scope::from(expected))?;
    if current.app_name != expected.app_name || current.title != expected.title {
        return Err(LOST);
    }
    Ok(current)
}
pub fn snapshot(
    expected: &WindowInfo,
    revision: u64,
) -> Result<Option<WindowObservation>, &'static str> {
    observe(expected, revision, None)
}

/// A read-only walkthrough owns its own window inventory. Only the activated
/// parent may extend the inventory, and only to one non-document panel.
pub struct Walk {
    pub owner: WindowInfo,
    #[cfg(target_os = "macos")]
    pub(crate) panel: std::sync::Mutex<Panel>,
}
impl Walk {
    pub fn start(owner: WindowInfo) -> Result<Self, &'static str> {
        root(&owner)?;
        #[cfg(target_os = "macos")]
        let panel = {
            let before = crate::list_windows()
                .into_iter()
                .filter(|w| w.pid == owner.pid)
                .map(|w| w.id)
                .collect::<Vec<_>>();
            if !before.contains(&owner.id) {
                return Err(LOST);
            }
            Panel {
                before,
                pinned: None,
                last: None,
            }
        };
        Ok(Self {
            owner,
            #[cfg(target_os = "macos")]
            panel: std::sync::Mutex::new(panel),
        })
    }
    pub fn snapshot(&self, revision: u64) -> Result<Option<WindowObservation>, &'static str> {
        observe(&self.owner, revision, Some(self))
    }
}

#[cfg(any(target_os = "macos", test))]
pub(crate) struct Panel {
    pub(crate) before: Vec<u64>,
    pub(crate) pinned: Option<u64>,
    pub(crate) last: Option<(std::time::Instant, bool)>,
}

#[cfg(any(target_os = "macos", test))]
impl Panel {
    pub(crate) fn observe_root(
        &mut self,
        at: std::time::Instant,
        menu: bool,
        age: Option<u64>,
        pointer: bool,
    ) {
        // AX can report the root again while a menu dismisses or the dialog
        // is opening. Retain the pre-activation sample for that transition.
        if let Some((prior, was_menu)) = self.last {
            if prior >= at {
                return;
            }
            if (!pointer || was_menu)
                && !menu
                && prior.elapsed().as_millis() <= 1200
                && age.is_some_and(|ms| u128::from(ms) <= prior.elapsed().as_millis() + 2)
            {
                return;
            }
        }
        self.last = Some((at, menu));
    }
    pub(crate) fn admit(
        &mut self,
        id: u64,
        fresh: &[u64],
        age: Option<u64>,
        pointer: bool,
    ) -> bool {
        if self.before.contains(&id) || fresh != [id] {
            return false;
        }
        if let Some(known) = self.pinned {
            return known == id;
        }
        let Some((last, menu)) = self.last else {
            return false;
        };
        // A pointer event on an ordinary sibling window never qualifies.
        // Keyboard shortcuts can be invoked directly from the active root.
        if (pointer && !menu)
            || last.elapsed().as_millis() > 1200
            || !age.is_some_and(|a| a <= 1200 && u128::from(a) <= last.elapsed().as_millis() + 2)
        {
            return false;
        }
        self.pinned = Some(id);
        true
    }
}

fn observe(
    expected: &WindowInfo,
    revision: u64,
    _grant: Option<&Walk>,
) -> Result<Option<WindowObservation>, &'static str> {
    let anchor = root(expected)?;
    #[cfg(target_os = "macos")]
    let surface = crate::macos::guide_surface(&anchor, revision, _grant)?;
    #[cfg(windows)]
    let surface = crate::windows::guide_surface(&anchor, revision)?;
    #[cfg(not(any(target_os = "macos", windows)))]
    let surface: Option<WindowObservation> = None;
    let Some(view) = surface else { return Ok(None) };
    if view.window.pid != anchor.pid
        || !view.window.is_focused
        || !view.window.bounds.is_valid()
        || !view.semantic_available
        || root(expected)?.bounds != anchor.bounds
    {
        return Err(LOST);
    }
    view.check_disclosure()?;
    Ok(Some(view))
}
pub fn activation_age_ms() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::actions::activation_age_ms()
    }
    #[cfg(not(target_os = "macos"))]
    {
        crate::physical_input_age_ms()
    }
}
pub fn pointer_activation() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::macos::actions::pointer_activation()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

// Every visible native menu must belong to one highlighted submenu chain.
#[cfg(any(windows, test))]
pub(crate) fn deepest(menus: &[(usize, Option<usize>)]) -> Option<usize> {
    if menus.is_empty() || menus.len() > 12 {
        return None;
    }
    let mut leaf = None;
    let mut roots = 0;
    for (id, child) in menus {
        if *id == 0 || menus.iter().filter(|m| m.0 == *id).count() != 1 {
            return None;
        }
        match menus.iter().filter(|m| m.1 == Some(*id)).count() {
            0 => roots += 1,
            1 => {}
            _ => return None,
        }
        if child.is_none_or(|c| !menus.iter().any(|m| m.0 == c)) && leaf.replace(*id).is_some() {
            return None;
        }
    }
    if roots != 1 {
        return None;
    }
    let mut node = leaf?;
    for _ in 1..menus.len() {
        node = menus.iter().find(|m| m.1 == Some(node))?.0;
    }
    leaf
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cascade_requires_one_connected_chain() {
        assert_eq!(
            deepest(&[(30, None), (10, Some(20)), (20, Some(30))]),
            Some(30)
        );
        assert_eq!(deepest(&[(10, None), (20, None)]), None);
        assert_eq!(deepest(&[(10, Some(20)), (20, Some(10)), (30, None)]), None);
        assert_eq!(deepest(&[(10, Some(20)), (30, Some(20)), (20, None)]), None);
    }
    #[test]
    fn panel_needs_prior_activation_and_pins_one_new_id() {
        let mut p = Panel {
            before: vec![1, 2],
            pinned: None,
            last: None,
        };
        assert!(!p.admit(3, &[3], Some(0), false));
        p.last = Some((std::time::Instant::now(), false));
        assert!(!p.admit(3, &[3], Some(0), true));
        assert!(!p.admit(3, &[3], Some(4000), false));
        p.observe_root(std::time::Instant::now(), true, None, false);
        p.observe_root(std::time::Instant::now(), false, Some(0), true);
        assert!(!p.admit(2, &[2], Some(0), true));
        assert!(!p.admit(3, &[3, 4], Some(0), true));
        assert!(p.admit(3, &[3], Some(0), true));
        assert!(p.admit(3, &[3], None, false));
        assert!(!p.admit(4, &[4], Some(0), false));
    }
}
