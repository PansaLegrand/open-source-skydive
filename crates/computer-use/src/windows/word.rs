//! Warm Word only. Use the running native object model, never scripts,
//! keystrokes, filenames or model-provided COM members. An ambiguous
//! process, protected editor, saved document or multiple views veto a write.
use crate::{
    buffer::{Edit, Snapshot},
    document::{DocumentId, Editor, Origin},
    editor::Result,
    WindowInfo,
};
use ::windows::{
    core::{Interface, BSTR, GUID, PCWSTR},
    Win32::System::{
        Com::{
            CoInitializeEx, CoUninitialize, IDispatch, COINIT_APARTMENTTHREADED, DISPATCH_FLAGS,
            DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS,
        },
        Ole::{GetActiveObject, DISPID_PROPERTYPUT},
        Variant::VARIANT,
    },
};
use std::{
    collections::HashSet,
    hash::{BuildHasher, RandomState},
    sync::OnceLock,
};
const STALE: &str = "Word has no unique editable unsaved document in the selected window.";
const WORD: GUID = GUID::from_u128(0x000209ff_0000_0000_c000_000000000046);

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Object(IDispatch);
impl Object {
    // Only fixed, native member names from this module reach IDispatch.
    fn call(
        &self,
        member: &'static str,
        flags: DISPATCH_FLAGS,
        args: &mut [VARIANT],
        current: &dyn Fn() -> bool,
    ) -> Option<VARIANT> {
        let text: Vec<_> = member.encode_utf16().chain([0]).collect();
        let name = PCWSTR(text.as_ptr());
        let mut id = 0;
        let mut put = DISPID_PROPERTYPUT;
        let mut params = DISPPARAMS {
            cArgs: args.len() as u32,
            rgvarg: args.as_mut_ptr(),
            ..Default::default()
        };
        if flags == DISPATCH_PROPERTYPUT {
            params.cNamedArgs = 1;
            params.rgdispidNamedArgs = &raw mut put;
        }
        let mut result = VARIANT::default();
        // SAFETY: the argument array, name, result and property DISPID remain
        // live until Invoke returns. No COM interfaces leave this apartment.
        unsafe {
            self.0
                .GetIDsOfNames(&GUID::zeroed(), &raw const name, 1, 0x409, &raw mut id)
                .ok()?;
            if !current() {
                return None;
            }
            self.0
                .Invoke(
                    id,
                    &GUID::zeroed(),
                    0x409,
                    flags,
                    &raw const params,
                    Some(&raw mut result),
                    None,
                    None,
                )
                .ok()?;
        }
        Some(result)
    }
    fn property(&self, member: &'static str) -> Option<VARIANT> {
        self.call(member, DISPATCH_PROPERTYGET, &mut [], &|| true)
    }
    fn object(&self, member: &'static str) -> Option<Object> {
        Some(Object(IDispatch::try_from(&self.property(member)?).ok()?))
    }
    fn number(&self, member: &'static str) -> Option<i32> {
        i32::try_from(&self.property(member)?).ok()
    }
    fn boolean(&self, member: &'static str) -> Option<bool> {
        bool::try_from(&self.property(member)?).ok()
    }
    fn string(&self, member: &'static str) -> Option<String> {
        let value = BSTR::try_from(&self.property(member)?).ok()?;
        String::from_utf16(&value).ok()
    }
}
fn session<T>(body: impl FnOnce(&Object) -> Option<T>) -> Option<T> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
    }
    let _guard = Apartment;
    let mut running = None;
    unsafe {
        GetActiveObject(&WORD, None, &raw mut running).ok()?;
    }
    let app = Object(running?.cast().ok()?);
    if !app.boolean("Visible")? || app.object("ProtectedViewWindows")?.number("Count")? != 0 {
        return None;
    }
    body(&app)
}
fn hash<T: std::hash::Hash>(v: T) -> u64 {
    static HASH: OnceLock<RandomState> = OnceLock::new();
    HASH.get_or_init(RandomState::new).hash_one(v)
}
pub(super) fn is_word(pid: u32) -> bool {
    let path = super::process_path(pid).to_ascii_lowercase();
    path.ends_with(r"\microsoft office\root\office16\winword.exe")
        || path.ends_with(r"\microsoft office\office16\winword.exe")
}
fn window(doc: &Object, pid: u32) -> Option<WindowInfo> {
    if !is_word(pid)
        || doc.object("Windows")?.number("Count")? != 1
        || !doc.string("Path")?.is_empty()
        || doc.boolean("ReadOnly")?
        || doc.boolean("TrackRevisions")?
        || doc.number("ProtectionType")? != -1
    {
        return None;
    }
    let raw = doc.object("ActiveWindow")?.number("Hwnd")? as u32;
    crate::find_window(u64::from(raw)).filter(|w| w.pid == pid)
}
fn read(doc: &Object, pid: u32) -> Option<(Editor, Vec<u16>)> {
    let w = window(doc, pid)?;
    let content = doc.object("Content")?;
    if !(1..=16385).contains(&content.number("End")?) {
        return None;
    }
    let text = content.string("Text")?;
    let body: Vec<_> = text.strip_suffix('\r')?.encode_utf16().collect();
    let id = DocumentId {
        window: w.id,
        document: hash((pid, w.id, doc.string("Name")?)),
    };
    let version = hash((&body, doc.boolean("Saved")?));
    Some((
        Editor {
            id,
            version,
            origin: Origin::Unknown,
            blank: body.is_empty(),
            unsaved: true,
            editable: true,
        },
        body,
    ))
}
fn all(app: &Object, pid: u32) -> Option<Vec<Editor>> {
    let collection = app.object("Documents")?;
    let count = collection.number("Count")?;
    if !(1..=8).contains(&count) {
        return None;
    }
    let mut ids = HashSet::new();
    let mut list = Vec::new();
    for i in 1..=count {
        let item = collection.call(
            "Item",
            DISPATCH_PROPERTYGET | DISPATCH_METHOD,
            &mut [i.into()],
            &|| true,
        )?;
        let doc = Object(IDispatch::try_from(&item).ok()?);
        let (editor, _) = read(&doc, pid)?;
        if !ids.insert(editor.id.window) {
            return None;
        }
        list.push(editor);
    }
    list.sort_by_key(|e| e.id.document);
    (collection.number("Count")? == count).then_some(list)
}

pub(crate) fn inventory(pid: u32) -> Option<Vec<Editor>> {
    session(|app| all(app, pid))
}
pub(crate) fn candidate() -> Option<i32> {
    let pids: HashSet<_> = crate::list_windows()
        .into_iter()
        .filter(|w| w.app_name.eq_ignore_ascii_case("winword") && is_word(w.pid))
        .map(|w| w.pid)
        .collect();
    if pids.len() != 1 {
        return None;
    }
    let pid = pids.into_iter().next()?;
    (inventory(pid)?.len() < 8).then_some(pid as i32)
}
pub(crate) fn activate(pid: u32, current: &dyn Fn() -> bool) -> Result<Option<u32>> {
    if !current() || candidate() != Some(pid as i32) {
        return Err(STALE);
    }
    Ok(session(|app| {
        let win = window(&app.object("ActiveDocument")?, pid)?;
        if !win.is_focused {
            app.call("Activate", DISPATCH_METHOD, &mut [], current)?;
        }
        Some(pid)
    }))
}
pub(crate) fn create(
    pid: u32,
    before: &[Editor],
    current: &dyn Fn() -> bool,
) -> Result<Option<DocumentId>> {
    if !current() {
        return Err(STALE);
    }
    Ok(session(|app| {
        let docs = app.object("Documents")?;
        if all(app, pid)? != before || !window(&app.object("ActiveDocument")?, pid)?.is_focused {
            return None;
        }
        let result = docs.call("Add", DISPATCH_METHOD, &mut [], current)?;
        let doc = Object(IDispatch::try_from(&result).ok()?);
        let (new, _) = read(&doc, pid)?;
        if !new.blank || !window(&doc, pid)?.is_focused || before.iter().any(|e| e.id == new.id) {
            return None;
        }
        let (active, _) = read(&app.object("ActiveDocument")?, pid)?;
        (active.id == new.id).then_some(new.id)
    }))
}
fn snapshot(app: &Object, w: &WindowInfo, focus: bool) -> Option<Snapshot> {
    let doc = app.object("ActiveDocument")?;
    let (editor, text) = read(&doc, w.pid)?;
    let actual = window(&doc, w.pid)?;
    if actual.id != w.id || actual.bounds != w.bounds || (focus && !actual.is_focused) {
        return None;
    }
    let selection = app.object("Selection")?;
    if selection.number("StoryType")? != 1 {
        return None;
    }
    let start = usize::try_from(selection.number("Start")?).ok()?;
    let end = usize::try_from(selection.number("End")?).ok()?;
    if start > end || end > text.len() {
        return None;
    }
    Some(Snapshot {
        document: editor.id.document,
        text,
        selection: (start, end),
        bounds: w.bounds,
    })
}
pub(crate) fn buffer(w: &WindowInfo, focus: bool) -> Option<Snapshot> {
    session(|app| snapshot(app, w, focus))
}
pub(crate) fn edit(
    w: &WindowInfo,
    edit: &Edit,
    current: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    if !current() || !edit.allowed(w) {
        return Err(STALE);
    }
    let value = String::from_utf16(&edit.replacement).map_err(|_| STALE)?;
    Ok(session(|app| {
        let doc = app.object("ActiveDocument")?;
        let before = all(app, w.pid)?;
        let (from, to) = edit.range;
        // Automation takes positional parameters in reverse order.
        let range = doc.call(
            "Range",
            DISPATCH_METHOD,
            &mut [(to as i32).into(), (from as i32).into()],
            &|| true,
        )?;
        let range = Object(IDispatch::try_from(&range).ok()?);
        if snapshot(app, w, true)? != edit.before || !window(&doc, w.pid)?.is_focused {
            return None;
        }
        let _ = range.call(
            "Text",
            DISPATCH_PROPERTYPUT,
            &mut [value.as_str().into()],
            current,
        );
        let other = |items: Vec<Editor>| {
            items
                .into_iter()
                .filter(|e| e.id.window != w.id)
                .collect::<Vec<_>>()
        };
        if other(before) != other(all(app, w.pid)?) {
            return None;
        }
        edit.verified(&snapshot(app, w, true)?)
    }))
}

pub(crate) mod outlook;
