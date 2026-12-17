//! New-editor capabilities are minted from native observations, never deserialized.
//! Opening/focusing, New, and filling an empty buffer consume separate permits.
use crate::{blank::NewBlank, document::DocumentId, WindowInfo};
use skydive_controller::{ActionPermit, ActionPolicy, RiskTier, View};
use std::time::{Duration, Instant};
pub type Result<T> = std::result::Result<T, &'static str>;
const STALE: &str = "Editor changed or cannot be verified. No input was sent.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Editor {
    Pages,
    TextEdit,
    Notepad,
    Word,
}

pub struct Open {
    editor: Editor,
    expected: i32,
    source: u32,
}

pub enum Ready {
    #[cfg(target_os = "macos")]
    Startup(Startup),
    #[cfg(target_os = "macos")]
    NeedsAccess,
    Document(NewBlank),
    Blank(Empty),
    New(Shortcut),
}

pub struct Shortcut {
    pid: u32,
}
pub struct Empty {
    id: DocumentId,
    editor: Editor,
}
pub struct Insert {
    empty: Empty,
    text: String,
}

/// A local continuation may identify a document, but has no text, focus
/// authority or edit capability. Only a verified Empty can mint one.
#[derive(Clone, Copy)]
pub struct Draft {
    id: DocumentId,
    editor: Editor,
}
impl Draft {
    pub fn window(self) -> u64 {
        self.id.window
    }
    pub fn matches(self, w: &WindowInfo) -> bool {
        self.matches_document(w, |editor| {
            #[cfg(target_os = "macos")]
            if editor == Editor::Pages {
                return crate::blank::current_pages_document(w.pid, self.id)
                    .then_some(self.id.document);
            }
            let _ = editor;
            crate::buffer::read(w, false).map(|s| s.document)
        })
    }
    fn matches_document(self, w: &WindowInfo, observe: impl FnOnce(Editor) -> Option<u64>) -> bool {
        w.id == self.id.window
            && w.id != 0
            && w.pid != 0
            && self.id.document != 0
            && observe(self.editor) == Some(self.id.document)
    }
}

impl ActionPolicy for Open {
    fn risk_tier(&self) -> RiskTier {
        if self.expected == 0
            || (matches!(self.editor, Editor::Pages | Editor::Word) && self.expected > 0)
        {
            RiskTier::Bounded
        } else {
            RiskTier::Consequential
        }
    }
}
impl ActionPolicy for Shortcut {
    fn risk_tier(&self) -> RiskTier {
        if self.pid > 0 {
            RiskTier::Bounded
        } else {
            RiskTier::Consequential
        }
    }
}
impl ActionPolicy for Insert {
    fn risk_tier(&self) -> RiskTier {
        if self.empty.id.window == 0 || self.empty.id.document == 0 || !valid_text(&self.text) {
            RiskTier::Consequential
        } else {
            RiskTier::Bounded
        }
    }
}
pub fn valid_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= 8192
        && !text.chars().any(|c| {
            c.is_control() && !matches!(c, '\n' | '\t')
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn skydive_editor_pid(pages: bool) -> i32;
    fn skydive_pages_access_ready(pid: i32) -> bool;
    fn skydive_editor_start(
        pages: bool,
        expected: i32,
        data: *const std::ffi::c_void,
        active: extern "C" fn(*const std::ffi::c_void) -> bool,
    ) -> i32;
}

fn unique(pid: u32) -> Option<WindowInfo> {
    let mut wins = crate::list_windows().into_iter().filter(|w| w.pid == pid);
    let w = wins.next()?;
    (w.is_focused && wins.next().is_none()).then_some(w)
}

impl Open {
    pub fn supports(app: &str) -> bool {
        (cfg!(target_os = "macos") && matches!(app, "Pages" | "TextEdit"))
            || (cfg!(windows) && matches!(app, "Notepad" | "Word" | "Microsoft Word"))
    }
    pub fn prepare(app: &str) -> Option<Self> {
        if !crate::capabilities().global_stop || crate::physical_input_age_ms().is_none() {
            return None;
        }
        let editor = match app {
            "TextEdit" if cfg!(target_os = "macos") => Editor::TextEdit,
            "Pages" if cfg!(target_os = "macos") => Editor::Pages,
            "Notepad" if cfg!(windows) => Editor::Notepad,
            "Word" | "Microsoft Word" if cfg!(windows) => Editor::Word,
            _ => return None,
        };
        #[cfg(target_os = "macos")]
        let expected = unsafe { skydive_editor_pid(editor == Editor::Pages) };
        #[cfg(windows)]
        let expected = if editor == Editor::Word {
            crate::windows::word::candidate()?
        } else {
            0
        };
        #[cfg(not(any(windows, target_os = "macos")))]
        let expected = 0;
        if expected < 0 || (expected > 0 && !matches!(editor, Editor::Pages | Editor::Word)) {
            return None;
        }
        let source = crate::list_windows()
            .into_iter()
            .find(|w| w.is_focused)
            .map_or(0, |w| w.pid);
        Some(Self {
            editor,
            expected,
            source,
        })
    }
    pub fn view(&self, revision: u64) -> View {
        View {
            window: 0,
            revision,
            target: ((self.expected as u64) << 8) | (self.editor as u64 + 1),
        }
    }
    // Focus and readiness may fail, but this operation cannot issue the
    // document creation event. Only the subsequent permit can do so.
    pub fn execute(permit: ActionPermit<Self>, active: &dyn Fn() -> bool) -> Result<Option<Ready>> {
        let op = permit.operation();
        let source = || {
            crate::list_windows()
                .into_iter()
                .find(|w| w.is_focused)
                .map_or(0, |w| w.pid)
        };
        if permit.view() != op.view(permit.view().revision) || source() != op.source || !active() {
            return Err(STALE);
        }
        let Some(pid) = op.start(active)? else {
            return Err(STALE);
        };
        if pid == 0 || pid == std::process::id() || (op.expected > 0 && op.expected as u32 != pid) {
            return Err(STALE);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut arrived = false;
        while Instant::now() < deadline && active() {
            let front = source();
            if front != 0 && front != pid && (arrived || front != op.source) {
                return Err(STALE);
            }
            if front == pid {
                arrived = true;
            }
            #[cfg(target_os = "macos")]
            {
                let pages = op.editor == Editor::Pages;
                if unsafe { skydive_editor_pid(pages) } != pid as i32 {
                    return Err(STALE);
                }
                if op.expected == 0 && front == pid {
                    if let Some(target) = crate::macos::document::startup_id(pid, pages) {
                        if pages && !unsafe { skydive_pages_access_ready(pid as i32) } {
                            return Ok(Some(Ready::NeedsAccess));
                        }
                        return Ok(Some(Ready::Startup(Startup { pid, pages, target })));
                    }
                }
                if pages {
                    if let Some(blank) = NewBlank::prepare("Pages", permit.view().revision + 1) {
                        return Ok(Some(Ready::Document(blank)));
                    }
                } else if crate::macos::document::empty_app(pid) {
                    std::thread::sleep(Duration::from_millis(300));
                    if crate::macos::document::empty_app(pid) && active() {
                        return Ok(Some(Ready::New(Shortcut { pid })));
                    }
                }
            }
            #[cfg(windows)]
            if op.editor == Editor::Word && front == pid {
                if let Some(blank) = NewBlank::prepare("Word", permit.view().revision + 1) {
                    return Ok(Some(Ready::Document(blank)));
                }
            }
            if !matches!(op.editor, Editor::Pages | Editor::Word) {
                if let Some(blank) = observe(pid, op.editor, "") {
                    return Ok(Some(Ready::Blank(blank)));
                }
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        Err(STALE)
    }

    #[cfg(target_os = "macos")]
    fn start(&self, current: &dyn Fn() -> bool) -> Result<Option<u32>> {
        extern "C" fn check(data: *const std::ffi::c_void) -> bool {
            // SAFETY: synchronous, stack-owned reference, never retained by Swift.
            unsafe { (&*data.cast::<&dyn Fn() -> bool>())() }
        }
        let pid = unsafe {
            skydive_editor_start(
                self.editor == Editor::Pages,
                self.expected,
                (&raw const current).cast(),
                check,
            )
        };
        match pid {
            -1 => Err(STALE),
            0 => Ok(None),
            n => Ok(Some(n as u32)),
        }
    }
    #[cfg(windows)]
    fn start(&self, current: &dyn Fn() -> bool) -> Result<Option<u32>> {
        if self.editor == Editor::Word {
            return crate::windows::word::activate(self.expected as u32, current);
        }
        crate::windows::editor::launch(current)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    fn start(&self, _: &dyn Fn() -> bool) -> Result<Option<u32>> {
        Err(STALE)
    }
}

fn observe(pid: u32, editor: Editor, expected: &str) -> Option<Empty> {
    let w = unique(pid)?;
    #[cfg(target_os = "macos")]
    let document = crate::macos::document::text_editor(pid, expected)?;
    #[cfg(windows)]
    let document = crate::windows::editor::buffer(&w, expected)?;
    #[cfg(not(any(windows, target_os = "macos")))]
    let document = None::<u64>?;
    if document == 0 || unique(pid).as_ref() != Some(&w) {
        return None;
    }
    Some(Empty {
        id: DocumentId {
            window: w.id,
            document,
        },
        editor,
    })
}

#[cfg(target_os = "macos")]
pub struct Startup {
    pid: u32,
    pages: bool,
    target: u64,
}
#[cfg(target_os = "macos")]
impl ActionPolicy for Startup {
    fn risk_tier(&self) -> RiskTier {
        RiskTier::Bounded
    }
}
#[cfg(target_os = "macos")]
impl Startup {
    pub fn view(&self, revision: u64) -> View {
        View {
            window: u64::from(self.pid),
            revision,
            target: self.target,
        }
    }
    pub fn proceed(permit: ActionPermit<Self>, active: &dyn Fn() -> bool) -> Result<Option<Ready>> {
        let op = permit.operation();
        if op.view(permit.view().revision) != permit.view()
            || !active()
            || unsafe { skydive_editor_pid(op.pages) } != op.pid as i32
        {
            return Err(STALE);
        }
        crate::macos::document::handle_startup(op.pid, op.pages, op.target, active)?;
        // Only TextEdit's New button may already have created a document.
        let missing = || if op.pages { Err(STALE) } else { Ok(None) };
        for _ in 0..50 {
            if !active() || unsafe { skydive_editor_pid(op.pages) } != op.pid as i32 {
                return missing();
            }
            if op.pages {
                if let Some(blank) = NewBlank::prepare("Pages", permit.view().revision + 1) {
                    if blank.is_empty_session(op.pid) {
                        return Ok(Some(Ready::Document(blank)));
                    }
                    return missing();
                }
            } else if let Some(empty) = observe(op.pid, Editor::TextEdit, "") {
                return Ok(Some(Ready::Blank(empty)));
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        missing()
    }
}

impl Shortcut {
    pub fn view(&self, revision: u64) -> View {
        View {
            window: 0,
            revision,
            target: u64::from(self.pid),
        }
    }
    pub fn press_shortcut(
        permit: ActionPermit<Self>,
        current: &dyn Fn() -> bool,
    ) -> Result<Option<Empty>> {
        let op = permit.operation();
        if permit.view() != op.view(permit.view().revision) || !current() {
            return Err(STALE);
        }
        #[cfg(target_os = "macos")]
        {
            crate::macos::document::new_text_window(op.pid, current)?;
            for _ in 0..35 {
                if !current() {
                    return Ok(None);
                }
                if let Some(editor) = observe(op.pid, Editor::TextEdit, "") {
                    return Ok(Some(editor));
                }
                std::thread::sleep(Duration::from_millis(60));
            }
        }
        Ok(None)
    }
}
impl Empty {
    pub fn create_document(
        permit: ActionPermit<NewBlank>,
        active: &dyn Fn() -> bool,
    ) -> Result<Option<Self>> {
        use crate::{blank::BlankDriver, InputActuator};
        Ok(BlankDriver(active).execute(permit)?.map(|id| Self {
            id,
            editor: if cfg!(windows) {
                Editor::Word
            } else {
                Editor::Pages
            },
        }))
    }
    pub fn id(&self) -> DocumentId {
        self.id
    }
    pub fn draft(&self) -> Draft {
        Draft {
            id: self.id,
            editor: self.editor,
        }
    }
    pub fn bind(self, text: String) -> Result<Insert> {
        if !valid_text(&text) {
            return Err("The draft is empty, too long or contains unsupported controls.");
        }
        Ok(Insert { empty: self, text })
    }
}
impl Insert {
    pub fn view(&self, revision: u64) -> View {
        View {
            window: self.empty.id.window,
            revision,
            target: self.empty.id.document,
        }
    }
    pub fn type_text(
        permit: ActionPermit<Self>,
        active: &dyn Fn() -> bool,
    ) -> Result<Option<DocumentId>> {
        let op = permit.operation();
        if permit.view() != op.view(permit.view().revision) || !active() {
            return Err(STALE);
        }
        let w = crate::find_window(op.empty.id.window)
            .filter(|w| w.is_focused)
            .ok_or(STALE)?;
        let id = op.empty.id;
        #[cfg(target_os = "macos")]
        if op.empty.editor == Editor::Pages {
            use std::ffi::{c_void, CString};
            unsafe extern "C" {
                fn skydive_pages_fill(
                    pid: i32,
                    id: u64,
                    text: *const std::ffi::c_char,
                    context: *const c_void,
                    active: extern "C" fn(*const c_void) -> bool,
                ) -> i32;
            }
            extern "C" fn check(context: *const c_void) -> bool {
                // SAFETY: Swift invokes this synchronously while the reference is live.
                unsafe { (&*context.cast::<&dyn Fn() -> bool>())() }
            }
            let text = CString::new(op.text.as_bytes()).map_err(|_| STALE)?;
            let outcome = unsafe {
                skydive_pages_fill(
                    w.pid as i32,
                    id.document,
                    text.as_ptr(),
                    (&raw const active).cast(),
                    check,
                )
            };
            return match outcome {
                0 => Err(STALE),
                2 if active()
                    && crate::find_window(id.window)
                        .is_some_and(|next| next.is_focused && next.pid == w.pid) =>
                {
                    Ok(Some(id))
                }
                _ => Ok(None),
            };
        }
        #[cfg(windows)]
        if op.empty.editor == Editor::Word {
            let state = crate::windows::word::buffer(&w, true)
                .filter(|s| s.text.is_empty() && s.document == id.document)
                .ok_or(STALE)?;
            let edit = crate::buffer::Edit::bind(&w, state, crate::buffer::Mode::Insert, &op.text)?;
            return Ok(crate::windows::word::edit(&w, &edit, &active)?
                .filter(|v| *v == 1)
                .map(|_| id));
        }
        if observe(w.pid, op.empty.editor, "").is_none_or(|v| v.id != id) || !active() {
            return Err(STALE);
        }
        #[cfg(target_os = "macos")]
        crate::macos::document::fill_text(w.pid, id.document, &op.text, active)?;
        #[cfg(windows)]
        crate::windows::editor::fill(&w, id.document, &op.text, active)?;
        Ok(observe(w.pid, op.empty.editor, &op.text)
            .filter(|v| v.id == id && active())
            .map(|v| v.id))
    }
}

#[cfg(test)]
#[test]
fn content_is_never_a_keystroke_sequence_or_existing_buffer() {
    use skydive_controller::{Controller, Mode};
    let draft = || Empty {
        id: DocumentId {
            window: 42,
            document: 7,
        },
        editor: Editor::TextEdit,
    };
    for invalid in ["", "\0", "draft\u{1b}", "test\u{202e}", "\r"] {
        assert!(draft().bind(invalid.into()).is_err());
    }
    let op = draft().bind("Agenda\n1. Review".into()).unwrap();
    let view = op.view(2);
    let mut c = Controller::default();
    let ticket = c.arm_action(1, Mode::Act, view, 1, op).unwrap();
    let permit = c.authorize(ticket, view).unwrap();
    assert!(Insert::type_text(permit, &|| false).is_err());
}

#[test]
fn pre_creation_refusal_leaves_no_unknown_document_receipt() {
    use skydive_controller::{Controller, ControllerState, Decision, Mode};
    let op = Open {
        editor: Editor::Pages,
        expected: 17,
        source: 0,
    };
    let view = op.view(1);
    let mut c = Controller::default();
    let ticket = c.arm_action(1, Mode::Act, view, 1, op).unwrap();
    let refused = Open::execute(c.authorize(ticket, view).unwrap(), &|| false);
    assert!(matches!(refused, Err(STALE)));
    assert_eq!(
        c.observe(
            1,
            View {
                revision: 2,
                ..view
            },
            Some(0)
        ),
        Decision::Mismatch
    );
    assert_eq!(c.state(), ControllerState::Idle);
}

#[cfg(test)]
#[test]
fn draft_continuation_requires_the_same_document_even_in_the_same_window() {
    let draft = Empty {
        id: DocumentId {
            window: 42,
            document: 7,
        },
        editor: Editor::TextEdit,
    }
    .draft();
    let mut w = WindowInfo {
        id: 42,
        pid: 21,
        app_name: "TextEdit".into(),
        title: "Untitled".into(),
        is_focused: false,
        bounds: crate::Rect {
            x: 10.,
            y: 10.,
            width: 400.,
            height: 500.,
        },
    };
    assert!(draft.matches_document(&w, |editor| (editor == Editor::TextEdit).then_some(7)));
    assert!(!draft.matches_document(&w, |_| Some(8)));
    assert!(!draft.matches_document(&w, |_| None));
    w.id += 1;
    assert!(!draft.matches_document(&w, |_| unreachable!()));
}
