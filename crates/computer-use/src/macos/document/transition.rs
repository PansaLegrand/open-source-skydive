//! Structural before/after evidence only. Retained AX objects never leave this
//! module. An AX window identity is not a document version or creation receipt.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceChange {
    NoNewWindow,
    PriorSurfaceChanged,
    MultipleNewWindows,
    Unfocused,
    NotWritable,
    Nonempty,
    MissingEvidence,
    EmptySettableCandidate,
    EmptySettableUnknownEnablement,
}

struct Surface<K> {
    window: K,
    editor: K,
    focused: bool,
    settable: bool,
    enabled: Option<bool>,
    empty: Option<bool>,
}

fn classify<K: PartialEq>(before: &[Surface<K>], after: &[Surface<K>]) -> SurfaceChange {
    use SurfaceChange::*;
    for set in [before, after] {
        for (i, current) in set.iter().enumerate() {
            if set[..i]
                .iter()
                .any(|s| s.window == current.window || s.editor == current.editor)
                || current.empty.is_none()
            {
                return MissingEvidence;
            }
        }
    }
    for old in before {
        if !after.iter().any(|s| {
            s.window == old.window
                && s.editor == old.editor
                && s.settable == old.settable
                && s.enabled == old.enabled
                && s.empty == old.empty
        }) {
            return PriorSurfaceChanged;
        }
    }
    let mut added = after
        .iter()
        .filter(|s| before.iter().all(|p| p.window != s.window));
    let Some(new) = added.next() else {
        return NoNewWindow;
    };
    if added.next().is_some() {
        return MultipleNewWindows;
    }
    if !new.focused || after.iter().filter(|s| s.focused).count() != 1 {
        return Unfocused;
    }
    if !new.settable || new.enabled == Some(false) {
        return NotWritable;
    }
    if new.empty != Some(true) {
        return Nonempty;
    }
    if new.enabled.is_some() {
        EmptySettableCandidate
    } else {
        EmptySettableUnknownEnablement
    }
}

struct Key(CfOwned);
impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        actions::same_node(&self.0, &other.0)
    }
}

fn attr(node: &CfOwned, name: &str) -> Option<CfOwned> {
    // SAFETY: node is retained by the caller. The copied attribute owns its reference.
    unsafe { ax_attr(node.as_ptr(), name) }
}

fn role(node: &CfOwned, attribute: &str) -> Option<String> {
    // SAFETY: only structural role attributes are requested.
    unsafe { ax_string(node.as_ptr(), attribute) }
}

// TextEdit can report a small, nonmodal AXDialog for its title-bar
// accessory alongside the sole document. It has no file or editable body.
// Never discard another standard window or any modal dialog.
fn editor_windows(app: &CfOwned, focused: &CfOwned, path: &Path, pid: i32) -> Option<Vec<CfOwned>> {
    let mut windows = actions::children(app, "AXWindows", 32)?;
    if path == Path::new(TEXT_EDIT)
        && windows.len() == 2
        && role(focused, "AXSubrole").as_deref() == Some("AXStandardWindow")
    {
        let frame = unsafe { ax_bounds(focused.as_ptr()) }?;
        windows.retain(|w| {
            let accessory = owner(w, pid)
                && !actions::same_node(w, focused)
                && role(w, "AXSubrole").as_deref() == Some("AXDialog")
                && attr(w, "AXModal").and_then(|v| unsafe { cf_to_bool(v.as_ptr()) })
                    == Some(false)
                && matches!(
                    unsafe { ax_attr_result(w.as_ptr(), "AXDocument") },
                    Err(-25212)
                )
                && unsafe { ax_bounds(w.as_ptr()) }.is_some_and(|r| {
                    r.is_valid()
                        && r.width <= 96.
                        && r.height <= 32.
                        && r.x >= frame.x
                        && r.y >= frame.y
                        && r.x + r.width <= frame.x + frame.width
                        && r.y + r.height <= frame.y + 48.
                });
            !accessory
        });
    }
    Some(windows)
}

fn snapshot(path: &Path, pid: u32) -> Result<Vec<Surface<Key>>, &'static str> {
    // SAFETY: non-prompting AX check and retained application handle for this PID.
    if unsafe { AXIsProcessTrusted() } == 0 || crate::frontmost_bundle_pid(path) != Some(pid) {
        return Err(CHANGED);
    }
    let expected = i32::try_from(pid).map_err(|_| MISSING)?;
    let app =
        unsafe { CfOwned::from_create(AXUIElementCreateApplication(expected)) }.ok_or(MISSING)?;
    if !owner(&app, expected) {
        return Err(MISSING);
    }
    let focused = attr(&app, "AXFocusedWindow").ok_or(MISSING)?;
    let active = attr(&app, "AXFocusedUIElement").ok_or(MISSING)?;
    if !owner(&focused, expected) || !owner(&active, expected) {
        return Err(MISSING);
    }
    let windows = editor_windows(&app, &focused, path, expected).ok_or(MISSING)?;
    let mut found = Vec::new();
    let started = Instant::now();
    let mut visited = 0usize;
    for window in windows {
        if !owner(&window, expected)
            || role(&window, "AXSubrole").as_deref() != Some("AXStandardWindow")
        {
            return Err(MISSING);
        }
        let mut todo = actions::children(&window, "AXChildren", 128).ok_or(MISSING)?;
        let mut editor = None;
        while let Some(node) = todo.pop() {
            visited += 1;
            if visited > 512
                || started.elapsed() >= Duration::from_secs(2)
                || !owner(&node, expected)
            {
                return Err(MISSING);
            }
            match role(&node, "AXRole").as_deref() {
                Some(
                    "AXGroup" | "AXScrollArea" | "AXSplitGroup" | "AXLayoutArea" | "AXLayoutItem",
                ) => {
                    let children = actions::children(&node, "AXChildren", 128).ok_or(MISSING)?;
                    if children.len() + todo.len() + visited > 512 {
                        return Err(MISSING);
                    }
                    todo.extend(children);
                }
                Some("AXTextArea") => {
                    let parent = attr(&node, "AXWindow").ok_or(MISSING)?;
                    if editor.is_some()
                        || !owner(&parent, expected)
                        || !actions::same_node(&parent, &window)
                    {
                        return Err(MISSING);
                    }
                    editor = Some(node);
                }
                Some("AXSheet" | "AXTabGroup" | "AXWindow" | "AXDialog") | None => {
                    return Err(MISSING)
                }
                _ => {}
            }
        }
        let editor = editor.ok_or(MISSING)?;
        // Only reduce a character count to an empty/nonempty bit. Never request
        // AXValue, names, URLs, selected text or the actual document contents.
        let empty = attr(&editor, "AXNumberOfCharacters")
            .and_then(|n| unsafe { cf_to_i64(n.as_ptr()) })
            .filter(|n| *n >= 0)
            .map(|n| n == 0);
        let settable = actions::writable(&editor, "AXValue").is_ok();
        let enabled = attr(&editor, "AXEnabled").and_then(|v| unsafe { cf_to_bool(v.as_ptr()) });
        let is_focused =
            actions::same_node(&window, &focused) && actions::same_node(&editor, &active);
        found.push(Surface {
            window: Key(window),
            editor: Key(editor),
            empty,
            settable,
            enabled,
            focused: is_focused,
        });
    }
    let final_windows = editor_windows(&app, &focused, path, expected).ok_or(MISSING)?;
    if final_windows.len() != found.len()
        || !found.iter().all(|surface| {
            final_windows
                .iter()
                .any(|w| actions::same_node(w, &surface.window.0))
        })
        || started.elapsed() >= Duration::from_secs(2)
        || crate::frontmost_bundle_pid(path) != Some(pid)
        || !attr(&app, "AXFocusedWindow").is_some_and(|w| actions::same_node(&focused, &w))
        || !attr(&app, "AXFocusedUIElement").is_some_and(|e| actions::same_node(&active, &e))
    {
        return Err(CHANGED);
    }
    Ok(found)
}

/// Observe a foreground editor across a caller-controlled interval. Always
/// discard the baseline on loss of the original process or an incomplete scan.
pub fn document_transition(
    path: &Path,
    between: impl FnOnce() -> bool,
) -> Result<SurfaceChange, &'static str> {
    let pid = crate::frontmost_bundle_pid(path).ok_or(CHANGED)?;
    let before = snapshot(path, pid)?;
    if before.is_empty() || !between() {
        return Err(CHANGED);
    }
    let after = snapshot(path, pid)?;
    Ok(classify(&before, &after))
}

fn edited(window: &CfOwned) -> Option<bool> {
    // Some AppKit releases expose the modified flag on AXCloseButton.
    match unsafe { ax_attr_result(window.as_ptr(), "AXEdited") } {
        Ok(v) => unsafe { cf_to_bool(v.as_ptr()) },
        Err(-25205) => attr(&attr(window, "AXCloseButton")?, "AXEdited")
            .and_then(|v| unsafe { cf_to_bool(v.as_ptr()) }),
        _ => None,
    }
}

fn text_surface(pid: u32, expected: &str) -> Option<(CfOwned, u64)> {
    let mut windows = snapshot(Path::new(TEXT_EDIT), pid).ok()?;
    if windows.len() != 1 {
        return None;
    }
    let surface = windows.pop()?;
    let window = &surface.window.0;
    let node = surface.editor.0;
    if !surface.focused
        || !surface.settable
        || surface.enabled == Some(false)
        || surface.empty != Some(expected.is_empty())
        || role(&node, "AXSubrole").as_deref() == Some("AXSecureTextField")
        || !matches!(
            unsafe { ax_attr_result(window.as_ptr(), "AXDocument") },
            Err(-25212)
        )
        || !matches!(
            unsafe { ax_attr_result(window.as_ptr(), "AXURL") },
            Err(-25212 | -25205)
        )
        || (expected.is_empty() && edited(window) != Some(false))
        || !unsafe { cf_to_string(attr(&node, "AXValue")?.as_ptr()) }.is_some_and(|v| v == expected)
    {
        return None;
    }
    let mut key = DefaultHasher::new();
    unsafe {
        (pid, CFHash(window.as_ptr()), CFHash(node.as_ptr())).hash(&mut key);
    }
    Some((node, key.finish()))
}

pub(crate) fn text_editor(pid: u32, expected: &str) -> Option<u64> {
    text_surface(pid, expected).map(|(_, id)| id)
}

pub(crate) fn fill_text(
    pid: u32,
    id: u64,
    text: &str,
    active: &dyn Fn() -> bool,
) -> Result<(), &'static str> {
    unsafe extern "C" {
        fn AXUIElementSetAttributeValue(
            el: *const c_void,
            key: *const c_void,
            value: *const c_void,
        ) -> i32;
    }
    let value = cf_str(text).ok_or(MISSING)?;
    let (node, observed) = text_surface(pid, "").ok_or(CHANGED)?;
    let key = actions::writable(&node, "AXValue")?;
    if observed != id
        || crate::frontmost_bundle_pid(Path::new(TEXT_EDIT)) != Some(pid)
        || attr(&node, "AXNumberOfCharacters").and_then(|v| unsafe { cf_to_i64(v.as_ptr()) })
            != Some(0)
        || !active()
    {
        return Err(CHANGED);
    }
    // Only the revalidated editor receives the string. The caller reacquires
    // the window and compares the entire actual buffer even on AX timeout.
    unsafe {
        AXUIElementSetAttributeValue(node.as_ptr(), key.as_ptr(), value.as_ptr());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transition_distinguishes_ambiguous_or_missing_evidence() {
        use SurfaceChange::*;
        let surface = |id| Surface {
            window: id,
            editor: id + 10,
            focused: id == 2,
            settable: true,
            enabled: Some(true),
            empty: Some(id == 2),
        };
        let before = [surface(1)];
        assert_eq!(
            classify(&before, &[surface(2), surface(1)]),
            EmptySettableCandidate
        );
        assert_eq!(classify(&before, &before), NoNewWindow);
        assert_eq!(classify(&before, &[surface(2)]), PriorSurfaceChanged);
        assert_eq!(
            classify(&before, &[surface(1), surface(2), surface(3)]),
            MultipleNewWindows
        );
        for (added, expected) in [
            (
                Surface {
                    enabled: None,
                    ..surface(2)
                },
                EmptySettableUnknownEnablement,
            ),
            (
                Surface {
                    enabled: Some(false),
                    ..surface(2)
                },
                NotWritable,
            ),
            (
                Surface {
                    focused: false,
                    ..surface(2)
                },
                Unfocused,
            ),
            (
                Surface {
                    empty: None,
                    ..surface(2)
                },
                MissingEvidence,
            ),
            (
                Surface {
                    empty: Some(false),
                    ..surface(2)
                },
                Nonempty,
            ),
            (
                Surface {
                    settable: false,
                    ..surface(2)
                },
                NotWritable,
            ),
            (
                Surface {
                    editor: 11,
                    ..surface(2)
                },
                MissingEvidence,
            ),
        ] {
            assert_eq!(classify(&before, &[surface(1), added]), expected);
        }
        for original in [
            Surface {
                editor: 35,
                ..surface(1)
            },
            Surface {
                empty: Some(true),
                ..surface(1)
            },
        ] {
            assert_eq!(
                classify(&before, &[original, surface(2)]),
                PriorSurfaceChanged
            );
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "Check a disposable blank TextEdit, no keystrokes."]
fn textedit_blank_probe() {
    let pid = crate::frontmost_bundle_pid(Path::new(TEXT_EDIT)).unwrap();
    let id = text_editor(pid, "").expect("No verified blank TextEdit document");
    let window = crate::list_windows()
        .into_iter()
        .find(|w| w.pid == pid && w.is_focused)
        .unwrap();
    let state = crate::buffer::read(&window, true).unwrap();
    assert!(state.text.is_empty());
    assert_eq!(state.document, id);
    assert!(fill_text(pid, id, "Not written", &|| false).is_err());
    assert_eq!(text_editor(pid, ""), Some(id));
}
