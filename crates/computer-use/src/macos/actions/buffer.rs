//! Focused text field proofs, replacement and independent UTF-16 readback.
use super::*;

#[repr(C)]
#[derive(Default)]
struct Selection {
    start: isize,
    length: isize,
}
const CF_RANGE: u32 = 4;
// No AXValue reads until the selected control and privacy metadata pass.
fn field_metadata(editor: &CfOwned, w: &WindowInfo) -> Option<Vec<String>> {
    let mut labels = vec![];
    for key in [
        "AXRole",
        "AXSubrole",
        "AXTitle",
        "AXDescription",
        "AXHelp",
        "AXIdentifier",
        "AXDOMIdentifier",
        "AXPlaceholderValue",
    ] {
        match unsafe { ax_attr_result(editor.as_ptr(), key) } {
            Ok(v) => labels.push(unsafe { cf_to_string(v.as_ptr()) }?),
            Err(-25212 | AX_ERROR_ATTRIBUTE_UNSUPPORTED) => {}
            _ => return None,
        }
    }
    if let Some(label) = unsafe { ax_attr(editor.as_ptr(), "AXTitleUIElement") } {
        if !identity(&label, w.pid) {
            return None;
        }
        for key in ["AXTitle", "AXDescription"] {
            if let Some(value) = text(&label, key) {
                labels.push(value);
            }
        }
    }
    if labels.iter().any(|v| {
        v.len() > 512 || v == "AXSecureTextField" || !crate::privacy::editable_context(w, &[v])
    }) {
        return None;
    }
    Some(labels)
}

fn buffer_node(w: &WindowInfo, focus: bool) -> Option<(CfOwned, crate::buffer::Snapshot)> {
    unsafe extern "C" {
        fn skydive_editor_pid(pages: bool) -> i32;
        fn skydive_pages_body(
            pid: i32,
            window: u64,
            focused: bool,
            text: *const u16,
            len: i32,
        ) -> u64;
    }
    let pages = unsafe { skydive_editor_pid(true) } == w.pid as i32;
    let textedit = unsafe { skydive_editor_pid(false) } == w.pid as i32;
    if !crate::privacy::editable_context(w, &[]) {
        return None;
    }
    let root = check_scope(w, focus).ok()?;
    // Require explicit evidence of no represented file. AX timeouts are
    // never an unsaved-state signal.
    let unsaved = match unsafe { ax_attr_result(root.as_ptr(), "AXDocument") } {
        Err(-25212) => true,
        Err(-25205) => pages,
        _ => false,
    };
    if (textedit || pages)
        && (!unsaved
            || !matches!(
                unsafe { ax_attr_result(root.as_ptr(), "AXURL") },
                Err(-25212 | -25205)
            ))
    {
        return None;
    }
    let app = unsafe { CfOwned::from_create(AXUIElementCreateApplication(w.pid as i32)) }?;
    if !prepare_ax(app.as_ptr()) {
        return None;
    }
    let editor = unsafe { ax_attr(app.as_ptr(), "AXFocusedUIElement") }?;
    if !prepare_ax(editor.as_ptr())
        || !identity(&editor, w.pid)
        || !matches!(
            text(&editor, "AXRole").as_deref(),
            Some("AXTextArea" | "AXTextField" | "AXSearchField" | "AXComboBox")
        )
        || text(&editor, "AXSubrole").as_deref() == Some("AXSecureTextField")
        || !unsafe { ax_attr(editor.as_ptr(), "AXWindow") }
            .is_some_and(|parent| same_node(&parent, &root))
        || unsafe { ax_attr(editor.as_ptr(), "AXEnabled").and_then(|v| cf_to_bool(v.as_ptr())) }
            == Some(false)
    {
        return None;
    }
    let metadata = field_metadata(&editor, w)?;
    if !textedit && !pages {
        let enabled = match unsafe { ax_attr_result(editor.as_ptr(), "AXEnabled") } {
            Ok(flag) => (unsafe { cf_to_bool(flag.as_ptr()) }) == Some(true),
            // Native NSTextView can omit AXEnabled. Require the writable
            // selection pattern as well as actual keyboard focus at dispatch.
            Err(AX_ERROR_ATTRIBUTE_UNSUPPORTED) => writable(&editor, "AXSelectedText").is_ok(),
            _ => false,
        };
        if !enabled
            || (focus
                && unsafe {
                    ax_attr(editor.as_ptr(), "AXFocused").and_then(|v| cf_to_bool(v.as_ptr()))
                } != Some(true))
        {
            return None;
        }
    }
    if pages {
        // A blank sidebar or header cannot stand in for the document body.
        let parent = unsafe { ax_attr(editor.as_ptr(), "AXParent") }?;
        if !identity(&parent, w.pid)
            || text(&parent, "AXRole").as_deref() != Some("AXPage")
            || unsafe { ax_attr(editor.as_ptr(), "AXEnabled").and_then(|v| cf_to_bool(v.as_ptr())) }
                != Some(true)
        {
            return None;
        }
    }
    if writable(&editor, "AXSelectedText").is_err()
        && (pages
            || textedit
            || !matches!(
                text(&editor, "AXRole").as_deref(),
                Some("AXTextField" | "AXTextArea" | "AXSearchField")
            )
            || writable(&editor, "AXValue").is_err()
            || writable(&editor, "AXSelectedTextRange").is_err())
    {
        return None;
    }

    let mut range = Selection::default();
    let p = editor.as_ptr();
    let snapshot = unsafe {
        let selected = ax_attr(p, "AXSelectedTextRange")?;
        if CFGetTypeID(selected.as_ptr()) != AXValueGetTypeID()
            || AXValueGetValue(selected.as_ptr(), CF_RANGE, (&raw mut range).cast()) == 0
        {
            return None;
        }
        let start = usize::try_from(range.start).ok()?;
        let end = start.checked_add(usize::try_from(range.length).ok()?)?;
        let value = cf_to_string(ax_attr(p, "AXValue")?.as_ptr())?;
        let bounds = ax_bounds(p)?;
        if !bounds.intersects(w.bounds) {
            return None;
        }
        let mut key = DefaultHasher::new();
        let text: Vec<_> = value.encode_utf16().collect();
        if pages {
            if text.len() > 16384 {
                return None;
            }
            let token =
                skydive_pages_body(w.pid as i32, w.id, focus, text.as_ptr(), text.len() as i32);
            if token == 0 {
                return None;
            }
            token.hash(&mut key);
        }
        if !textedit && !pages {
            metadata.hash(&mut key);
        }
        (w.pid, CFHash(root.as_ptr()), CFHash(p)).hash(&mut key);
        crate::buffer::Snapshot {
            document: key.finish(),
            text,
            selection: (start, end),
            bounds,
        }
    };
    Some((editor, snapshot))
}
// Pages lazily publishes the AXPage subtree. Request the application's
// enhanced accessibility tree only for this existing automation session.
// This is a per-process AX attribute, not an OS permission or a user default.
struct PagesTree {
    app: CfOwned,
    key: CfOwned,
}
impl PagesTree {
    fn set(&self, enabled: bool) {
        unsafe extern "C" {
            static kCFBooleanTrue: *const c_void;
            static kCFBooleanFalse: *const c_void;
        }
        unsafe {
            let value = if enabled {
                kCFBooleanTrue
            } else {
                kCFBooleanFalse
            };
            AXUIElementSetAttributeValue(self.app.as_ptr(), self.key.as_ptr(), value);
        }
    }
}
impl Drop for PagesTree {
    fn drop(&mut self) {
        self.set(false);
    }
}

pub(crate) fn verify_pages_body(w: &WindowInfo, current: &impl Fn() -> bool) -> Option<()> {
    let matches =
        || crate::buffer::read(w, true).is_some_and(|b| b.text.is_empty() && b.selection == (0, 0));
    if matches() {
        return Some(());
    }
    let app = unsafe { CfOwned::from_create(AXUIElementCreateApplication(w.pid as i32)) }?;
    if !prepare_ax(app.as_ptr()) {
        return None;
    }
    let key = "AXEnhancedUserInterface";
    let original = unsafe { ax_attr(app.as_ptr(), key).and_then(|v| cf_to_bool(v.as_ptr())) }?;
    let _tree = if original {
        None
    } else {
        let key = writable(&app, key).ok()?;
        if !current()
            || crate::frontmost_bundle_pid(std::path::Path::new("/Applications/Pages.app"))
                != Some(w.pid)
        {
            return None;
        }
        let tree = PagesTree { key, app };
        tree.set(true);
        Some(tree)
    };
    let start = std::time::Instant::now();
    while current() && start.elapsed() < std::time::Duration::from_secs(2) {
        if matches() {
            return Some(());
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    None
}

pub(crate) fn read_buffer(w: &WindowInfo, focus: bool) -> Option<crate::buffer::Snapshot> {
    buffer_node(w, focus).map(|(_, s)| s)
}

// AX discovery and changing the selection can take long enough for the
// approval to expire, the target to change, or the user to take over.
fn check_before_replace(
    w: &WindowInfo,
    op: &crate::buffer::Edit,
    current: Option<&crate::buffer::Snapshot>,
    whole: bool,
    active: &impl Fn() -> bool,
) -> Result<()> {
    let current = current.ok_or(CHANGED)?;
    let selection = if whole { op.before.selection } else { op.range };
    if !op.allowed(w) || !op.before.matches(current) || current.selection != selection {
        return Err(CHANGED);
    }
    if !active() {
        return Err(STOPPED);
    }
    Ok(())
}

pub(super) fn edit(
    w: &WindowInfo,
    op: &crate::buffer::Edit,
    active: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    let (node, before) = buffer_node(w, true).ok_or(CHANGED)?;
    if op.before != before || !op.allowed(w) {
        return Err(CHANGED);
    }
    // Web text boxes may advertise AXSelectedText but ignore its setter.
    // Choose exactly one write method from the field capabilities up front.
    let scalar = matches!(
        text(&node, "AXRole").as_deref(),
        Some("AXTextField" | "AXSearchField")
    ) || text(&node, "AXDOMIdentifier").is_some()
        || unsafe { ax_attr(node.as_ptr(), "AXDOMClassList") }.is_some();
    let selected = if scalar
        && writable(&node, "AXValue").is_ok()
        && writable(&node, "AXSelectedTextRange").is_ok()
    {
        None
    } else {
        writable(&node, "AXSelectedText").ok()
    };
    let whole = selected.is_none();
    let key = match selected {
        Some(key) => key,
        None => writable(&node, "AXValue")?,
    };
    let expected = op.expected();
    let data = if whole {
        &expected.text
    } else {
        &op.replacement
    };
    let value = cf_str(&String::from_utf16(data).map_err(|_| BLOCKED)?).ok_or(BLOCKED)?;
    let change_selection = !whole && before.selection != op.range;
    if change_selection {
        let range = Selection {
            start: op.range.0 as isize,
            length: (op.range.1 - op.range.0) as isize,
        };
        let selected =
            unsafe { CfOwned::from_create(AXValueCreate(CF_RANGE, (&raw const range).cast())) }
                .ok_or(BLOCKED)?;
        let range_key = writable(&node, "AXSelectedTextRange")?;
        if !op.allowed(w) {
            return Err(CHANGED);
        }
        guard(active)?;
        unsafe {
            AXUIElementSetAttributeValue(node.as_ptr(), range_key.as_ptr(), selected.as_ptr());
        }
    }
    let current = buffer_node(w, true)
        .filter(|(fresh, _)| same_node(&node, fresh))
        .map(|(_, snapshot)| snapshot);
    if let Err(error) = check_before_replace(w, op, current.as_ref(), whole, active) {
        // A selection write may already have landed. Only a refusal before
        // the first setter is known to have left the field untouched.
        return if change_selection {
            Ok(None)
        } else {
            Err(error)
        };
    }
    unsafe {
        AXUIElementSetAttributeValue(node.as_ptr(), key.as_ptr(), value.as_ptr());
    }
    let deadline = Instant::now() + Duration::from_millis(700);
    // A late value must not trigger a caret write or settle the receipt.
    let observe = || {
        if !live_before(deadline, active) {
            return None;
        }
        let (fresh, snapshot) = buffer_node(w, true)?;
        (same_node(&node, &fresh) && live_before(deadline, active)).then_some((fresh, snapshot))
    };
    if whole {
        let (next, after) = loop {
            let Some((next, after)) = observe() else {
                return Ok(None);
            };
            if expected.matches(&after) {
                break (next, after);
            }
            if !before.matches(&after) {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(35));
        };
        if expected.selection != after.selection {
            let caret = Selection {
                start: expected.selection.0 as isize,
                length: 0,
            };
            let Some(value) = (unsafe {
                CfOwned::from_create(AXValueCreate(CF_RANGE, (&raw const caret).cast()))
            }) else {
                return Ok(None);
            };
            let Ok(range_key) = writable(&next, "AXSelectedTextRange") else {
                return Ok(None);
            };
            if !op.allowed(w) || !live_before(deadline, active) {
                return Ok(None);
            }
            unsafe {
                AXUIElementSetAttributeValue(next.as_ptr(), range_key.as_ptr(), value.as_ptr());
            }
        }
    }
    // Some remote AX providers publish the new value asynchronously.
    // Only re-read. Never issue the replacement a second time.
    loop {
        let Some((_, after)) = observe() else {
            return Ok(None);
        };
        if let Some(result) = op.verified(&after) {
            return Ok(Some(result));
        }
        if !expected.matches(&after) && !before.matches(&after) {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(35));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::{Edit, Mode, Snapshot};

    #[test]
    fn final_check_requires_live_origin_and_the_exact_selection_for_each_setter() {
        let bounds = Rect {
            x: 0.,
            y: 0.,
            width: 400.,
            height: 300.,
        };
        let mut window = WindowInfo {
            id: 31,
            pid: 5,
            app_name: "Editor".into(),
            title: "Draft".into(),
            bounds,
            is_focused: true,
        };
        let mut seen = Snapshot {
            document: 12,
            text: "abc".encode_utf16().collect(),
            selection: (1, 1),
            bounds,
        };
        let op = Edit::bind(&window, seen.clone(), Mode::Prepend, "new").unwrap();
        let check = |now: Option<&Snapshot>, whole, active| {
            check_before_replace(&window, &op, now, whole, &|| active)
        };
        assert_eq!(check(None, true, true), Err(CHANGED));
        assert_eq!(check(Some(&seen), true, true), Ok(()));
        assert_eq!(check(Some(&seen), false, true), Err(CHANGED));
        seen.selection = op.range;
        assert_eq!(check(Some(&seen), true, true), Err(CHANGED));
        assert_eq!(check(Some(&seen), false, true), Ok(()));
        assert_eq!(check(Some(&seen), false, false), Err(STOPPED));
        seen.document += 1;
        assert_eq!(check(Some(&seen), false, true), Err(CHANGED));
        window.id += 1;
        assert_eq!(
            check_before_replace(&window, &op, Some(&op.before), true, &|| true),
            Err(CHANGED)
        );
    }
}
