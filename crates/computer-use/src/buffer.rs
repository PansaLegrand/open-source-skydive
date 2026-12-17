//! Local, ephemeral UTF-16 editor proof. Text and selection offsets never
//! enter the provider observation. Undo is a scoped inverse, never global Cmd-Z.
use crate::{editor::valid_text, Rect, Scope, UiElement, WindowInfo};
use serde::{Deserialize, Serialize};
use std::{
    hash::{BuildHasher, RandomState},
    sync::OnceLock,
    time::{Duration, Instant},
};
pub(crate) const STALE: &str =
    "The focused field, text or selection changed or cannot be verified. No text sent.";
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Insert,
    ReplaceSelection,
    Append,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Snapshot {
    pub document: u64,
    pub text: Vec<u16>,
    pub selection: (usize, usize),
    pub bounds: Rect,
}

impl Snapshot {
    fn id(&self, w: &WindowInfo) -> String {
        static HASH: OnceLock<RandomState> = OnceLock::new();
        let hash = HASH.get_or_init(RandomState::new).hash_one((
            w.id,
            w.pid,
            self.document,
            self.selection,
            &self.text,
        ));
        format!("draft:{hash:016x}")
    }
    fn valid(&self) -> bool {
        let (start, end) = self.selection;
        self.document != 0
            && self.bounds.is_valid()
            && start <= end
            && end <= self.text.len()
            && self.text.len() <= 16384
            && !self.text.contains(&0)
            && String::from_utf16(&self.text).is_ok()
            && String::from_utf16(&self.text[..start]).is_ok()
            && String::from_utf16(&self.text[end..]).is_ok()
    }
    pub(crate) fn matches(&self, other: &Self) -> bool {
        self.document == other.document && self.text == other.text && self.bounds == other.bounds
    }
}
pub(crate) fn read(w: &WindowInfo, focused: bool) -> Option<Snapshot> {
    #[cfg(target_os = "macos")]
    let state = crate::macos::actions::read_buffer(w, focused)?;
    #[cfg(windows)]
    let state = crate::windows::editor::read_buffer(w, focused)?;
    #[cfg(not(any(target_os = "macos", windows)))]
    let state: Snapshot = None?;
    state.valid().then_some(state)
}
pub fn element(w: &WindowInfo) -> Result<UiElement, &'static str> {
    let snapshot = read(w, false).ok_or(STALE)?;
    let label = if snapshot.selection.0 == snapshot.selection.1 {
        "Focused field with caret"
    } else {
        "Focused field with selection"
    };
    Ok(UiElement {
        id: snapshot.id(w),
        role: "DraftBuffer".into(),
        label: label.into(),
        value: None,
        bounds: snapshot.bounds,
        enabled: true,
    })
}

#[derive(Clone, PartialEq)]
pub struct Edit {
    scope: Scope,
    pub(crate) before: Snapshot,
    pub(crate) range: (usize, usize),
    pub(crate) replacement: Vec<u16>,
    expires: Instant,
    inverse: bool,
}
impl std::fmt::Debug for Edit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Edit")
            .field("scope", &self.scope)
            .field("undo", &self.inverse)
            .finish_non_exhaustive()
    }
}
impl Edit {
    pub fn prepare(w: &WindowInfo, id: &str, mode: Mode, text: &str) -> Result<Self, &'static str> {
        let before = read(w, true).filter(|v| v.id(w) == id).ok_or(STALE)?;
        Self::bind(w, before, mode, text)
    }
    pub(crate) fn bind(
        w: &WindowInfo,
        before: Snapshot,
        mode: Mode,
        text: &str,
    ) -> Result<Self, &'static str> {
        if !w.is_focused || !before.valid() || !valid_text(text) {
            return Err(STALE);
        }
        let (start, end) = before.selection;
        let range = match mode {
            Mode::Insert if start == end => (start, end),
            Mode::ReplaceSelection if start < end => (start, end),
            Mode::Append => (before.text.len(), before.text.len()),
            _ => return Err("Use a caret for insertion or select the exact text to replace."),
        };
        let replacement = if cfg!(windows) && w.app_name.eq_ignore_ascii_case("winword") {
            text.replace('\n', "\r")
        } else if cfg!(windows) && w.app_name.eq_ignore_ascii_case("notepad") {
            text.replace('\n', "\r\n")
        } else {
            text.into()
        }
        .encode_utf16()
        .collect();
        let op = Self {
            scope: Scope::from(w),
            before,
            range,
            replacement,
            expires: Instant::now() + Duration::from_secs(30),
            inverse: false,
        };
        if op.allowed(w) {
            Ok(op)
        } else {
            Err(STALE)
        }
    }
    pub fn bounds(&self) -> Rect {
        self.before.bounds
    }
    pub(crate) fn allowed(&self, w: &WindowInfo) -> bool {
        self.scope == Scope::from(w)
            && w.is_focused
            && self.expires > Instant::now()
            && self.before.valid()
            && self.range.0 <= self.range.1
            && self.range.1 <= self.before.text.len()
            && self.before.text.len() + self.replacement.len() - (self.range.1 - self.range.0)
                <= 16384
            && (self.inverse || !self.replacement.is_empty())
    }
    pub(crate) fn expected(&self) -> Snapshot {
        let mut after = self.before.clone();
        after
            .text
            .splice(self.range.0..self.range.1, self.replacement.iter().copied());
        let caret = self.range.0 + self.replacement.len();
        after.selection = (caret, caret);
        after
    }
    pub fn inverse(&self) -> Self {
        Self {
            scope: self.scope,
            before: self.expected(),
            range: (self.range.0, self.range.0 + self.replacement.len()),
            replacement: self.before.text[self.range.0..self.range.1].to_vec(),
            expires: Instant::now() + Duration::from_secs(90),
            inverse: true,
        }
    }
    pub fn check(&self, w: &WindowInfo) -> Result<(), &'static str> {
        if self.allowed(w) && read(w, true).as_ref() == Some(&self.before) {
            Ok(())
        } else {
            Err(STALE)
        }
    }
    pub(crate) fn verified(&self, after: &Snapshot) -> Option<u64> {
        (after.valid() && self.expected() == *after).then_some(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replace_selection_retains_unicode_and_inverse_refuses_stale_state() {
        let bounds = Rect {
            x: 5.,
            y: 5.,
            width: 700.,
            height: 300.,
        };
        let w = WindowInfo {
            pid: 7,
            id: 9,
            app_name: "Editor".into(),
            title: "Draft".into(),
            bounds,
            is_focused: true,
        };
        let mut before = Snapshot {
            document: 5,
            text: "a😄bc".encode_utf16().collect(),
            selection: (1, 3),
            bounds,
        };
        assert!(Edit::bind(&w, before.clone(), Mode::Insert, "x").is_err());
        let edit = Edit::bind(&w, before.clone(), Mode::ReplaceSelection, "蓝").unwrap();
        let after = edit.expected();
        assert_eq!(String::from_utf16(&after.text).unwrap(), "a蓝bc");
        assert_eq!(edit.verified(&after), Some(1));
        assert_eq!(edit.verified(&before), None);
        let inverse = edit.inverse();
        assert!(inverse.expected().matches(&before));
        assert!(!inverse.allowed(&WindowInfo {
            pid: 8,
            ..w.clone()
        }));
        before.selection = (1, 2);
        assert!(Edit::bind(&w, before.clone(), Mode::ReplaceSelection, "x").is_err());
        before.selection = (1, 1);
        for mode in [Mode::Append, Mode::Insert] {
            let op = Edit::bind(&w, before.clone(), mode, "X").unwrap();
            assert!(op.inverse().expected().matches(&before));
            assert!(!format!("{op:?}").contains('😄'));
        }
    }
}

#[cfg(all(test, any(target_os = "macos", windows)))]
#[test]
#[ignore = "Run only through the disposable field fixture in scripts/b10/field.mjs"]
fn focused_field_trial() {
    use crate::{InputActuator, SemanticAction, SemanticDriver, SemanticOp};
    use skydive_controller::{Controller, Decision, Mode as ControlMode, View};
    let nonce = std::env::var("SKY_TEST_FIELD_NONCE").unwrap();
    assert!(nonce.len() == 32 && nonce.bytes().all(|c| c.is_ascii_hexdigit()));
    let pid = std::env::var("SKY_TEST_FIELD_PID")
        .unwrap()
        .parse::<u32>()
        .unwrap();
    let title = format!("Skydive field {nonce}");
    let target = || {
        crate::list_windows().into_iter().find(|w| {
            w.pid == pid
                && w.is_focused
                && (w.title == title || w.title == format!("{title} - Google Chrome"))
        })
    };
    let w = target().expect("Fixture has no foreground window");
    let operation = std::env::var("SKY_TEST_FIELD_CASE").unwrap();
    if operation == "protected" {
        assert!(element(&w).is_err());
        return;
    }
    let proof = element(&w).expect("No editable field proof");
    let edit = Edit::prepare(&w, &proof.id, Mode::Append, " · reviewed").unwrap();
    assert_eq!(
        String::from_utf16(&edit.before.text).unwrap(),
        format!("Draft {nonce}")
    );
    let inverse = edit.inverse();
    let mut controller = Controller::default();
    let start = Instant::now();
    let mut run = |id, op| {
        let view = View {
            window: w.id,
            revision: id,
            target: 1,
        };
        let task = SemanticAction {
            window: w.clone(),
            op: SemanticOp::Edit(op),
        };
        let ticket = controller
            .arm_action(id, ControlMode::Act, view, 1, task)
            .unwrap();
        let permit = controller.authorize(ticket, view).unwrap();
        let result = SemanticDriver(|| {
            target().as_ref() == Some(&w)
                && crate::physical_input_age_ms()
                    .is_some_and(|a| u128::from(a) > start.elapsed().as_millis())
        })
        .execute(permit);
        assert_eq!(result, Ok(Some(1)));
        assert_eq!(
            controller.observe(
                id,
                View {
                    revision: id + 1,
                    ..view
                },
                Some(1)
            ),
            Decision::Verified
        );
    };
    run(1, edit);
    println!("field_change=verified");
    run(2, inverse);
    println!("field_restore=verified");
}
