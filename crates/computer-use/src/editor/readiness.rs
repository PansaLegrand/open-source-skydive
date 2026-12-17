//! No user text or document contents enter these checks. A failed check is
//! never authority to change the goal or to request an OS permission.
use super::{Editor, Open};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Blocker {
    MacAccess { accessibility: bool, input: bool },
    PagesAutomation,
    EditorIdentity,
    EditorRunning,
    InputUnavailable,
    Unsupported,
}

impl Blocker {
    fn permissions(
        mac: bool,
        accessibility: bool,
        global_stop: bool,
        input_available: bool,
    ) -> Option<Self> {
        if mac && (!accessibility || !global_stop) {
            return Some(Self::MacAccess {
                accessibility: !accessibility,
                input: accessibility && !global_stop,
            });
        }
        (!global_stop || !input_available).then_some(Self::InputUnavailable)
    }
    pub fn access() -> Option<Self> {
        let caps = crate::capabilities();
        Self::permissions(
            caps.platform == "macos",
            caps.accessibility,
            caps.global_stop,
            caps.global_stop && crate::physical_input_age_ms().is_some(),
        )
    }
}

impl Open {
    fn adapter(app: &str) -> Option<Editor> {
        Some(match app {
            "TextEdit" if cfg!(target_os = "macos") => Editor::TextEdit,
            "Pages" if cfg!(target_os = "macos") => Editor::Pages,
            "Notepad" if cfg!(windows) => Editor::Notepad,
            "Word" | "Microsoft Word" if cfg!(windows) => Editor::Word,
            _ => return None,
        })
    }
    // Describe a registered adapter without opening an app or inspecting files.
    pub fn capability(app: &str) -> Option<&'static str> {
        Some(match Self::adapter(app)? {
            Editor::TextEdit | Editor::Notepad => "simple text editor",
            Editor::Pages | Editor::Word => "formatted document editor",
        })
    }

    pub fn prepare(app: &str) -> Option<Self> {
        Self::prepare_checked(app).ok()
    }
    pub fn prepare_checked(app: &str) -> Result<Self, Blocker> {
        let editor = Self::adapter(app).ok_or(Blocker::Unsupported)?;
        if let Some(issue) = Blocker::access() {
            return Err(issue);
        }
        #[cfg(target_os = "macos")]
        let expected = unsafe { super::skydive_editor_pid(editor == Editor::Pages) };
        #[cfg(windows)]
        let expected = if editor == Editor::Word {
            crate::windows::word::candidate().ok_or(Blocker::EditorIdentity)?
        } else {
            0
        };
        #[cfg(not(any(windows, target_os = "macos")))]
        let expected = 0;
        if expected < 0 {
            return Err(Blocker::EditorIdentity);
        }
        if expected > 0 && !matches!(editor, Editor::Pages | Editor::Word) {
            return Err(Blocker::EditorRunning);
        }
        #[cfg(target_os = "macos")]
        if editor == Editor::Pages && expected > 0 {
            unsafe extern "C" {
                fn skydive_pages_automation_ready(pid: i32) -> bool;
            }
            // SAFETY: the checked process identity is verified again in Swift.
            if !unsafe { skydive_pages_automation_ready(expected) } {
                return Err(Blocker::PagesAutomation);
            }
        }
        let source = crate::list_windows()
            .into_iter()
            .find(|w| w.is_focused)
            .map_or(0, |w| w.pid);
        Ok(Self {
            editor,
            expected,
            source,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_access_is_distinct_from_an_unavailable_editor() {
        for (ax, listen) in [(false, false), (true, false), (false, true)] {
            assert_eq!(
                Blocker::permissions(true, ax, listen, listen),
                Some(Blocker::MacAccess {
                    accessibility: !ax,
                    input: ax && !listen
                })
            );
        }
        assert_eq!(
            Blocker::permissions(true, true, true, false),
            Some(Blocker::InputUnavailable)
        );
        assert_eq!(Blocker::permissions(true, true, true, true), None);
        assert_eq!(Blocker::permissions(false, false, true, true), None);
        assert!(matches!(
            Open::prepare_checked("Unavailable"),
            Err(Blocker::Unsupported)
        ));
    }
}
