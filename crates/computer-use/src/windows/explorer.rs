//! File Explorer selection. Resolve the unique Shell view for the selected
//! HWND and correlate visible UIA list items with local filesystem identities.
//! A proposal can select one row. No Invoke, file opening or input posting.
use super::{process_path, uia};
use crate::{
    file_rows::{self, Row},
    Rect, TrackedRow, UiElement, WindowInfo,
};
use ::windows::{
    core::Interface,
    Win32::{
        Foundation::{HANDLE, HWND},
        Storage::FileSystem::{
            GetDriveTypeW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        },
        System::{
            Com::{CoCreateInstance, CLSCTX_LOCAL_SERVER},
            SystemInformation::GetWindowsDirectoryW,
            Variant::VARIANT,
        },
        UI::{
            Accessibility::*,
            Shell::{
                Folder2, FolderItem, IShellFolderViewDual, IShellWindows, IWebBrowser2,
                ShellWindows,
            },
            WindowsAndMessaging::{GetClassNameW, GetForegroundWindow},
        },
    },
};
use std::{
    collections::HashMap,
    fs,
    hash::{BuildHasher, RandomState},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{Duration, Instant},
};
const LOST: &str = "File Explorer changed or cannot verify a unique local file. Ask again.";
type Result<T> = std::result::Result<T, &'static str>;
const LIMIT: usize = 128;
// REPARSE_POINT, OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS.
const UNSUPPORTED_ATTRIBUTES: u32 = 0x400 | 0x1000 | 0x40000 | 0x400000;
const BUDGET: Duration = Duration::from_millis(800);

fn handle(w: &WindowInfo) -> HWND {
    HWND(w.id as u32 as i32 as isize as *mut _)
}

pub(super) fn eligible(w: &WindowInfo) -> bool {
    if !w.app_name.eq_ignore_ascii_case("explorer")
        || w.id == 0
        || w.id > u32::MAX as u64
        || w.pid == 0
    {
        return false;
    }
    let mut class = [0u16; 64];
    let mut dir = [0u16; 512];
    unsafe {
        let n = GetClassNameW(handle(w), &mut class);
        let len = GetWindowsDirectoryW(Some(&mut dir)) as usize;
        n > 0
            && len > 0
            && len < dir.len()
            && String::from_utf16_lossy(&class[..n as usize]) == "CabinetWClass"
            && process_path(w.pid).eq_ignore_ascii_case(&format!(
                "{}\\explorer.exe",
                String::from_utf16_lossy(&dir[..len])
            ))
    }
}

fn shell(w: &WindowInfo, until: Instant) -> Option<IShellFolderViewDual> {
    // SAFETY: the caller owns the COM apartment. Obtain only the public
    // HWND for each registration before inspecting the matching view.
    unsafe {
        let windows: IShellWindows =
            CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER).ok()?;
        let count = windows.Count().ok()?;
        if !(1..=64).contains(&count) {
            return None;
        }
        let mut matched = None;
        for i in 0..count {
            if Instant::now() >= until {
                return None;
            }
            let entry = windows.Item(&VARIANT::from(i)).ok()?;
            let Ok(browser) = entry.cast::<IWebBrowser2>() else {
                continue;
            };
            if browser.HWND().ok()?.0 as u32 as u64 == w.id && matched.replace(browser).is_some() {
                return None;
            }
        }
        if windows.Count().ok()? != count {
            return None;
        }
        matched?.Document().ok()?.cast().ok()
    }
}

fn file_path(item: &FolderItem) -> Option<PathBuf> {
    unsafe {
        if !item.IsFileSystem().ok()?.as_bool() || item.IsLink().ok()?.as_bool() {
            return None;
        }
        let path = PathBuf::from(String::from_utf16(&item.Path().ok()?).ok()?);
        let mut parts = path.components();
        if !matches!(parts.next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
            || !matches!(parts.next(), Some(std::path::Component::RootDir))
            || !parts.all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            return None;
        }
        Some(path)
    }
}

// No reads of file contents. Exclude cloud placeholders, links, reparse
// points, virtual folders and non-fixed volumes, including redirected parents.
fn local(path: &Path) -> bool {
    let Some(root) = path.ancestors().last().and_then(Path::to_str) else {
        return false;
    };
    let root: Vec<u16> = root.encode_utf16().chain([0]).collect();
    if unsafe { GetDriveTypeW(::windows::core::PCWSTR(root.as_ptr())) } != 3 {
        return false;
    }
    let mut parts = PathBuf::new();
    for component in path.components() {
        parts.push(component);
        if parts.is_absolute()
            && !fs::symlink_metadata(&parts)
                .is_ok_and(|m| m.file_attributes() & UNSUPPORTED_ATTRIBUTES == 0)
        {
            return false;
        }
    }
    true
}
fn key(path: &Path, directory: bool) -> Option<(u32, u64, u64)> {
    let mut opts = fs::OpenOptions::new();
    opts.access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0);
    let file = opts.open(path).ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the open file owns this live handle for the duration of the call.
    unsafe {
        GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &raw mut info).ok()?;
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    if index == 0
        || (info.dwFileAttributes & 0x10 != 0) != directory
        || info.dwFileAttributes & UNSUPPORTED_ATTRIBUTES != 0
        || (!directory && info.nNumberOfLinks != 1)
    {
        return None;
    }
    let created = (u64::from(info.ftCreationTime.dwHighDateTime) << 32)
        | u64::from(info.ftCreationTime.dwLowDateTime);
    Some((info.dwVolumeSerialNumber, index, created))
}

struct Folder {
    path: PathBuf,
    identity: (u32, u64, u64),
    view: IShellFolderViewDual,
}
impl Folder {
    fn from_window(w: &WindowInfo, until: Instant) -> Option<Self> {
        let view = shell(w, until)?;
        let directory = unsafe { view.Folder().ok()?.cast::<Folder2>().ok()?.Self_().ok()? };
        let path = file_path(&directory)?;
        if !local(&path) {
            return None;
        }
        let identity = key(&path, true)?;
        Some(Self {
            view,
            path,
            identity,
        })
    }
    fn binding(&self, item: &FolderItem) -> Option<u64> {
        let path = file_path(item)?;
        if path.parent() != Some(&self.path) || !local(&path) {
            return None;
        }
        let id = key(&path, false)?;
        static SECRET: OnceLock<RandomState> = OnceLock::new();
        Some(
            SECRET
                .get_or_init(RandomState::new)
                .hash_one((self.identity, id, path)),
        )
    }
    fn selected(&self) -> Option<Vec<u64>> {
        unsafe {
            let items = self.view.SelectedItems().ok()?;
            match items.Count().ok()? {
                0 => Some(Vec::new()),
                1 => Some(vec![self.binding(&items.Item(&VARIANT::from(0)).ok()?)?]),
                _ => None,
            }
        }
    }
}

struct View {
    rows: Vec<Row>,
    controls: Vec<(IUIAutomationElement, FolderItem)>,
    folder: Folder,
}
fn scan(client: &IUIAutomation2, w: &WindowInfo, until: Instant, focus: bool) -> Option<View> {
    if !eligible(w) || !uia::current(w, handle(w)) || Instant::now() >= until {
        return None;
    }
    let folder = Folder::from_window(w, until)?;
    // SAFETY: all COM objects are used synchronously inside this apartment.
    unsafe {
        if focus && GetForegroundWindow() != handle(w) {
            return None;
        }
        let root = client.ElementFromHandle(handle(w)).ok()?;
        let condition = client
            .CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from("ItemsView"))
            .ok()?;
        let lists = root.FindAll(TreeScope_Descendants, &condition).ok()?;
        if lists.Length().ok()? != 1 {
            return None;
        }
        let list = lists.GetElement(0).ok()?;
        if list.CurrentProcessId().ok()? as u32 != w.pid
            || list.CurrentIsOffscreen().ok()?.as_bool()
            || list.CurrentIsPassword().ok()?.as_bool()
            || !list.CurrentIsEnabled().ok()?.as_bool()
        {
            return None;
        }
        let item_type = |kind: UIA_CONTROLTYPE_ID| {
            client
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0))
                .ok()
        };
        let condition = client
            .CreateOrCondition(
                &item_type(UIA_ListItemControlTypeId)?,
                &item_type(UIA_DataItemControlTypeId)?,
            )
            .ok()?;
        let items = list.FindAll(TreeScope_Descendants, &condition).ok()?;
        let n = items.Length().ok()?;
        if !(1..=LIMIT as i32).contains(&n) {
            return None;
        }
        let files = folder.view.Folder().ok()?.Items().ok()?;
        let count = files.Count().ok()?;
        if !(1..=LIMIT as i32).contains(&count) {
            return None;
        }
        let mut by_name = HashMap::new();
        for i in 0..count {
            if Instant::now() >= until {
                return None;
            }
            let file = files.Item(&VARIANT::from(i)).ok()?;
            let name = String::from_utf16(&file.Name().ok()?).ok()?;
            if by_name.insert(name, file).is_some() {
                return None;
            }
        }
        let mut rows = Vec::new();
        let mut controls = Vec::new();
        for i in 0..n {
            if Instant::now() >= until {
                return None;
            }
            let node = items.GetElement(i).ok()?;
            if node.CurrentIsOffscreen().ok()?.as_bool() {
                continue;
            }
            if node.CurrentProcessId().ok()? as u32 != w.pid
                || !node.CurrentIsEnabled().ok()?.as_bool()
                || node.CurrentIsPassword().ok()?.as_bool()
            {
                return None;
            }
            let name = String::from_utf16(&node.CurrentName().ok()?).ok()?;
            let item = by_name.remove(&name)?;
            let binding = folder.binding(&item)?;
            let rect = node.CurrentBoundingRectangle().ok()?;
            let bounds = Rect {
                x: rect.left.into(),
                y: rect.top.into(),
                width: f64::from(rect.right) - f64::from(rect.left),
                height: f64::from(rect.bottom) - f64::from(rect.top),
            };
            if !uia::inside(w.bounds, bounds) {
                return None;
            }
            let pattern: IUIAutomationSelectionItemPattern =
                node.GetCurrentPatternAs(UIA_SelectionItemPatternId).ok()?;
            if !client
                .CompareElements(&list, &pattern.CurrentSelectionContainer().ok()?)
                .ok()?
                .as_bool()
            {
                return None;
            }
            rows.push(Row {
                name,
                bounds,
                binding,
                selected: pattern.CurrentIsSelected().ok()?.as_bool(),
            });
            controls.push((node, item));
        }
        if !file_rows::valid(&rows)
            || !uia::current(w, handle(w))
            || Instant::now() >= until
            || (focus && GetForegroundWindow() != handle(w))
        {
            return None;
        }
        let again = Folder::from_window(w, until)?;
        if again.identity != folder.identity || again.path != folder.path {
            return None;
        }
        Some(View {
            rows,
            controls,
            folder: again,
        })
    }
}
pub(super) fn elements(
    client: &IUIAutomation2,
    w: &WindowInfo,
    until: Instant,
) -> Option<Vec<UiElement>> {
    Some(
        scan(client, w, until, false)?
            .rows
            .iter()
            .map(|row| row.element(w))
            .collect(),
    )
}
fn visible(rows: Vec<Row>) -> Vec<(String, Rect)> {
    rows.into_iter().map(|r| (r.name, r.bounds)).collect()
}
fn review(w: &WindowInfo, focus: bool) -> Result<Vec<Row>> {
    uia::with_client(|client| {
        scan(client, w, Instant::now() + BUDGET, focus)
            .map(|v| v.rows)
            .ok_or(LOST)
    })
}
pub(crate) fn rows(w: &WindowInfo, focus: bool) -> Result<Vec<(String, Rect)>> {
    Ok(visible(review(w, focus)?))
}
pub(crate) fn review_choices(w: &WindowInfo, names: &[&str]) -> Result<Vec<(Rect, u64)>> {
    let rows = review(w, false)?;
    names
        .iter()
        .map(|&name| {
            rows.iter()
                .find(|r| r.name == name)
                .map(|r| (r.bounds, r.binding))
                .ok_or(LOST)
        })
        .collect()
}
pub(crate) fn target(w: &WindowInfo, name: &str, focus: bool) -> Result<(Rect, u64)> {
    review(w, focus)?
        .iter()
        .find(|r| r.name == name)
        .map(|r| (r.bounds, r.binding))
        .ok_or(LOST)
}
pub(crate) fn tracked(w: &WindowInfo, name: &str) -> Result<TrackedRow> {
    let rows = review(w, true)?;
    let row = rows.iter().find(|r| r.name == name).ok_or(LOST)?;
    Ok(TrackedRow {
        bounds: row.bounds,
        binding: row.binding,
        visible: visible(rows),
    })
}
pub(super) fn select(
    w: &WindowInfo,
    name: &str,
    bounds: Rect,
    binding: u64,
    active: impl Fn() -> bool,
) -> Result<Option<u64>> {
    let start = Instant::now();
    let valid = || {
        active()
            && super::physical_input_age_ms()
                .is_some_and(|ms| u128::from(ms) > start.elapsed().as_millis())
    };
    let target = Row {
        name: name.to_owned(),
        bounds,
        binding,
        selected: false,
    };
    uia::with_client(|client| {
        if !valid() {
            return Err(LOST);
        }
        let view = scan(client, w, start + BUDGET, true).ok_or(LOST)?;
        let index = file_rows::preflight(&view.rows, &target).ok_or(LOST)?;
        let selected = view.folder.selected().ok_or(LOST)?;
        if selected
            != view
                .rows
                .iter()
                .filter(|r| r.selected)
                .map(|r| r.binding)
                .collect::<Vec<_>>()
        {
            return Err(LOST);
        }
        let (node, item) = &view.controls[index];
        // Never invoke an Explorer item. Select on the already validated
        // item and require an independent shell readback of its file ID.
        unsafe {
            let pattern: IUIAutomationSelectionItemPattern = node
                .GetCurrentPatternAs(UIA_SelectionItemPatternId)
                .map_err(|_| LOST)?;
            let rect = node.CurrentBoundingRectangle().map_err(|_| LOST)?;
            let latest = Rect {
                x: rect.left.into(),
                y: rect.top.into(),
                width: f64::from(rect.right) - f64::from(rect.left),
                height: f64::from(rect.bottom) - f64::from(rect.top),
            };
            if latest != bounds
                || view.folder.binding(item) != Some(binding)
                || GetForegroundWindow() != handle(w)
                || !uia::current(w, handle(w))
                || node.CurrentIsEnabled().map_or(true, |b| !b.as_bool())
                || node.CurrentIsOffscreen().map_or(true, |b| b.as_bool())
                || node
                    .CurrentName()
                    .ok()
                    .and_then(|s| String::from_utf16(&s).ok())
                    .as_deref()
                    != Some(name)
                || pattern.CurrentIsSelected().map_or(true, |v| v.as_bool())
                || Instant::now() >= start + BUDGET
                || !valid()
            {
                return Err(LOST);
            }
            let _ = pattern.Select();
        }
        let until = Instant::now() + BUDGET;
        while Instant::now() < until && valid() {
            let Some(after) = scan(client, w, until, true) else {
                return Ok(None);
            };
            let Some(selected) = after.folder.selected() else {
                return Ok(None);
            };
            if file_rows::verified(&after.rows, &target, &selected) {
                return Ok(Some(1));
            }
            if selected.iter().any(|&id| id != target.binding) {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(None)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_path_replacement_and_multiple_links_are_not_the_original_file() {
        let dir = std::env::temp_dir().join(format!(
            "skydive-row-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("blue.txt");
        fs::write(&path, b"fixture").unwrap();
        let before = key(&path, false).unwrap();
        assert!(key(&dir, true).is_some());
        assert!(key(&dir, false).is_none());
        let moved = dir.join("earlier.txt");
        fs::rename(&path, &moved).unwrap();
        assert_eq!(key(&moved, false), Some(before));
        fs::write(&path, b"fixture").unwrap();
        assert_ne!(key(&path, false).unwrap(), before);
        fs::hard_link(&path, dir.join("alias.txt")).unwrap();
        assert!(key(&path, false).is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}
