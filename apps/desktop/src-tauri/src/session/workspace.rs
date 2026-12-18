//! Scoped local folder reading (`read_folder`) and Microsoft Excel workbook
//! creation (`export_excel`) governed by turn-bound authority, canonical path
//! vetoes, no-overwrite enforcement, single-use controller permits, and
//! independent on-disk readback.
use super::*;
use agent::{ExcelSheet, WindowTool};
use serde_json::{json, Value};
use skydive_controller::{ActionPolicy, Decision, Mode, RiskTier, View};
use skydive_office_copies::{create_xlsx, read_docx, read_xlsx, SheetData};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

const STALE: &str = "This workspace step expired or changed. Ask again.";
const BAD_DIR: &str = "Choose an existing non-system folder without private or hidden directories.";
const BAD_FILE: &str = "That file is missing, unsupported, or protected.";
const EXISTS: &str = "Target .xlsx file already exists; overwriting is disabled.";
const MAX_FOLDER_BYTES: usize = 24 * 1024;
const MAX_RAW_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_LISTED_FILES: usize = 64;

#[derive(Debug)]
struct ExportExcelPolicy;

impl ActionPolicy for ExportExcelPolicy {
    fn risk_tier(&self) -> RiskTier {
        RiskTier::Bounded
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Op {
    ReadFolder {
        path: String,
        file: Option<String>,
    },
    ExportExcel {
        folder: String,
        filename: String,
        sheets: Vec<ExcelSheet>,
    },
}

pub(super) struct Pending {
    turn: u64,
    request: String,
    op: Op,
    expires: Instant,
    settings: std::sync::Weak<Settings>,
    scope: Option<Scope>,
}

impl Pending {
    fn current(&self, session: &Session, id: u64) -> bool {
        self.turn == id
            && self.expires > Instant::now()
            && self.scope == session.scope()
            && self.settings.ptr_eq(&Arc::downgrade(&session.settings))
    }

    pub(super) fn matches(&self, session: &Session, id: u64, tool: &WindowTool) -> bool {
        self.current(session, id) && Op::from_tool(tool).as_ref() == Some(&self.op)
    }
}

impl Op {
    fn from_tool(tool: &WindowTool) -> Option<Self> {
        match tool {
            WindowTool::ReadFolder { path, file } => Some(Self::ReadFolder {
                path: path.clone(),
                file: file.clone(),
            }),
            WindowTool::ExportExcel {
                folder,
                filename,
                sheets,
            } => Some(Self::ExportExcel {
                folder: folder.clone(),
                filename: filename.clone(),
                sheets: sheets.clone(),
            }),
            _ => None,
        }
    }
}

pub(super) fn stage(s: &mut Session, turn: u64, task: &str, tool: &WindowTool) -> Answer<()> {
    if native::privacy::sensitive(task) {
        return Err(native::privacy::PRIVATE);
    }
    let op = Op::from_tool(tool).ok_or(STALE)?;
    if !s.current(turn)
        || s.execution.issuing
        || s.target.capture.is_some()
        || s.controller.state() != ControllerState::Idle
        || s.reviews.workspace.is_some()
        || !s.execution.goal.room()
    {
        return Err(STALE);
    }
    s.reviews.workspace = Some(Pending {
        turn,
        request: task.into(),
        op,
        expires: Instant::now() + Duration::from_secs(60),
        settings: Arc::downgrade(&s.settings),
        scope: s.scope(),
    });
    Ok(())
}

fn take(s: &mut Session, id: u64, supplied: Option<&str>) -> Answer<(Op, String)> {
    if !s.current(id)
        || s.execution.issuing
        || s.execution.in_flight.is_some()
        || s.execution.assist.is_some()
        || s.voice.handsfree.is_some()
        || s.voice.live.is_some()
        || s.target.capture.is_some()
        || s.controller.state() != ControllerState::Idle
    {
        return Err(STALE);
    }
    let pending = s.reviews.workspace.take().ok_or(STALE)?;
    if supplied.is_some() || !pending.current(s, id) || !s.execution.goal.room() {
        return Err(STALE);
    }
    Ok((pending.op, pending.request))
}

fn expand_home(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 1024 || trimmed.chars().any(char::is_control) {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = std::env::var_os("HOME")?;
        return Some(PathBuf::from(home).join(rest));
    }
    let p = PathBuf::from(trimmed);
    p.is_absolute().then_some(p)
}

fn forbidden_dir_component(name: &str, under_os_temp_bucket: bool) -> bool {
    let lower = name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        ".ssh"
            | ".aws"
            | ".gnupg"
            | ".kube"
            | ".docker"
            | ".npm"
            | ".cargo"
            | ".rustup"
            | ".git"
            | ".config"
            | ".local"
            | ".netrc"
            | ".trash"
            | "keychains"
            | "application support"
            | "cookies"
            | "caches"
            | "containers"
            | "group containers"
            | "passwords"
            | "wallet"
    ) {
        return true;
    }
    if lower.starts_with('.') && !lower.starts_with(".tmp") {
        return true;
    }
    if !under_os_temp_bucket && !lower.starts_with(".tmp") && native::privacy::sensitive(name) {
        return true;
    }
    false
}

pub(crate) fn resolve_safe_dir(raw: &str) -> Answer<PathBuf> {
    let expanded = expand_home(raw).ok_or(BAD_DIR)?;
    let canon = fs::canonicalize(&expanded).map_err(|_| BAD_DIR)?;
    if !fs::metadata(&canon).is_ok_and(|m| m.is_dir()) {
        return Err(BAD_DIR);
    }
    let as_str = canon.to_string_lossy();
    for blocked_prefix in [
        "/System",
        "/Library",
        "/Applications",
        "/etc",
        "/private/etc",
        "/var/db",
        "/private/var/db",
        "/bin",
        "/sbin",
        "/usr",
        "/dev",
        "/proc",
    ] {
        if as_str == blocked_prefix || as_str.starts_with(&format!("{blocked_prefix}/")) {
            return Err(BAD_DIR);
        }
    }
    if matches!(
        as_str.as_ref(),
        "/" | "/Users" | "/home" | "/tmp" | "/private" | "/private/tmp" | "/var" | "/private/var"
    ) {
        return Err(BAD_DIR);
    }
    if let Some(home) = std::env::var_os("HOME").and_then(|h| fs::canonicalize(h).ok()) {
        if canon == home {
            return Err("Choose a specific project or document subfolder rather than your entire home folder.");
        }
    }
    let in_var_folders =
        as_str.starts_with("/private/var/folders/") || as_str.starts_with("/var/folders/");
    let comps: Vec<String> = canon
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => os.to_str().map(str::to_owned),
            _ => None,
        })
        .collect();
    if comps.len() < 2 {
        return Err(BAD_DIR);
    }
    for (idx, comp) in comps.iter().enumerate() {
        // Skip random macOS /private/var/folders/<b1>/<b2>/T bucket tokens.
        let temp_bucket = in_var_folders && idx <= 5;
        if forbidden_dir_component(comp, temp_bucket) {
            return Err(BAD_DIR);
        }
    }
    Ok(canon)
}

fn safe_readable_filename(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 180
        || name.starts_with('.')
        || name.starts_with("~$")
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
        || native::privacy::sensitive(name)
    {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    for secret_marker in [
        "id_rsa",
        "id_ed25519",
        "secret",
        "credentials",
        "keystore",
        "token",
        ".env",
    ] {
        if lower.contains(secret_marker) {
            return false;
        }
    }
    matches!(
        Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some(
            "txt"
                | "csv"
                | "tsv"
                | "json"
                | "md"
                | "yaml"
                | "yml"
                | "xml"
                | "html"
                | "log"
                | "docx"
                | "xlsx"
        )
    )
}

fn extract_safe_file(dir: &Path, name: &str) -> Answer<String> {
    if !safe_readable_filename(name) {
        return Err(BAD_FILE);
    }
    let candidate = dir.join(name);
    let sym = fs::symlink_metadata(&candidate).map_err(|_| BAD_FILE)?;
    if sym.file_type().is_symlink() || !sym.is_file() || sym.len() > MAX_RAW_FILE_BYTES {
        return Err(BAD_FILE);
    }
    let canon = fs::canonicalize(&candidate).map_err(|_| BAD_FILE)?;
    if canon.parent() != Some(dir) {
        return Err(BAD_FILE);
    }
    let bytes = fs::read(&canon).map_err(|_| BAD_FILE)?;
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let text = match ext.as_str() {
        "xlsx" => read_xlsx(&bytes)?,
        "docx" => read_docx(&bytes)?,
        _ => String::from_utf8(bytes).map_err(|_| "File is not valid UTF-8 text.")?,
    };
    if text.contains("-----BEGIN ") || native::privacy::sensitive(&text) {
        return Err(native::privacy::PRIVATE);
    }
    Ok(text)
}

pub(crate) fn read_folder_contents(raw_dir: &str, single_file: Option<&str>) -> Answer<Value> {
    let dir = resolve_safe_dir(raw_dir)?;
    if let Some(name) = single_file.map(str::trim).filter(|s| !s.is_empty()) {
        let content = extract_safe_file(&dir, name)?;
        let truncated = content.chars().count() > MAX_FOLDER_BYTES;
        let body: String = content.chars().take(MAX_FOLDER_BYTES).collect();
        return Ok(json!({
            "folder": dir.to_string_lossy(),
            "file": name,
            "truncated": truncated,
            "content": body,
        }));
    }

    let mut names = Vec::new();
    let mut skipped_protected = 0usize;
    for entry in fs::read_dir(&dir).map_err(|_| BAD_DIR)? {
        let Ok(entry) = entry else { continue };
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if safe_readable_filename(&name) {
            names.push(name);
        } else {
            skipped_protected += 1;
        }
    }
    names.sort();
    names.truncate(MAX_LISTED_FILES);

    let mut remaining = MAX_FOLDER_BYTES;
    let mut files = Vec::new();
    for name in &names {
        match extract_safe_file(&dir, name) {
            Ok(text) if remaining > 0 => {
                let take_chars = remaining.min(8_192);
                let snippet: String = text.chars().take(take_chars).collect();
                let truncated = text.chars().count() > take_chars;
                remaining = remaining.saturating_sub(snippet.len());
                files.push(json!({
                    "name": name,
                    "content": snippet,
                    "truncated": truncated,
                }));
            }
            Ok(_) => {
                files.push(json!({
                    "name": name,
                    "omitted": "budget_reached_read_individually",
                }));
            }
            Err(_) => {
                skipped_protected += 1;
            }
        }
    }

    Ok(json!({
        "folder": dir.to_string_lossy(),
        "readable_files": files,
        "skipped_non_readable_or_protected": skipped_protected,
    }))
}

fn build_office_sheets(sheets: &[ExcelSheet]) -> Vec<SheetData> {
    sheets
        .iter()
        .map(|s| SheetData {
            name: s.name.clone(),
            rows: s.rows.clone(),
        })
        .collect()
}

pub(super) async fn apply(
    app: AppHandle,
    rt: Runtime,
    id: u64,
    task: Option<String>,
) -> Answer<pi::tools::Report> {
    tokio::spawn(async move {
        let mut worker = pi::Bridge::for_task(&rt, &app, id)?;
        execute(&rt, id, task, &mut worker).await
    })
    .await
    .map_err(|_| "Workspace operation interrupted.")?
}

pub(super) async fn execute(
    rt: &Runtime,
    id: u64,
    task: Option<String>,
    worker: &mut impl pi::tools::Channel,
) -> Answer<pi::tools::Report> {
    let (op, task, cfg) = {
        let mut s = lock_session(rt);
        let (op, task) = take(&mut s, id, task.as_deref())?;
        s.execution.issuing = true;
        (op, task, s.settings.clone())
    };
    let _guard = IssuingGuard { rt: rt.clone() };

    let (scope_json, facts) = match op {
        Op::ReadFolder { path, file } => {
            let (p, f) = (path.clone(), file.clone());
            let facts = tokio::task::spawn_blocking(move || read_folder_contents(&p, f.as_deref()))
                .await
                .map_err(|_| "Folder read interrupted.")??;
            (
                json!({
                    "workspace_op": "read_folder",
                    "folder": path,
                    "file": file,
                }),
                facts,
            )
        }
        Op::ExportExcel {
            folder,
            filename,
            sheets,
        } => {
            let office_sheets = build_office_sheets(&sheets);
            let bytes = create_xlsx(&office_sheets)?;
            let dir = {
                let raw_folder = folder.clone();
                tokio::task::spawn_blocking(move || resolve_safe_dir(&raw_folder))
                    .await
                    .map_err(|_| "Folder check interrupted.")??
            };
            let target = dir.join(&filename);
            if fs::symlink_metadata(&target).is_ok() {
                return Err(EXISTS);
            }
            let (permit, before_view) = {
                let mut s = lock_session(rt);
                if !s.current(id) {
                    return Err(STALE);
                }
                let action_id = s.alloc_id();
                let view = View {
                    window: 0,
                    revision: s.execution.revision,
                    target: id,
                };
                let ticket = s
                    .controller
                    .arm_action(action_id, Mode::Act, view, 1, ExportExcelPolicy)
                    .ok_or(STALE)?;
                let permit = s.controller.authorize(ticket, view).map_err(|_| STALE)?;
                s.execution.revision += 1;
                (permit, view)
            };
            let permit_id = permit.id();
            drop(permit);

            let write_target = target.clone();
            let expected_sheets = office_sheets.len();
            let readback = tokio::task::spawn_blocking(move || -> Answer<(usize, String)> {
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&write_target)
                    .map_err(|e| {
                        if e.kind() == std::io::ErrorKind::AlreadyExists {
                            EXISTS
                        } else {
                            "Could not create the .xlsx file in the target folder."
                        }
                    })?;
                file.write_all(&bytes)
                    .and_then(|()| file.sync_all())
                    .map_err(|_| "Failed while writing the .xlsx workbook.")?;
                let disk_bytes = fs::read(&write_target)
                    .map_err(|_| "Could not re-read the saved .xlsx file.")?;
                let parsed = read_xlsx(&disk_bytes)?;
                let parsed_sheets = parsed.matches("### Sheet: ").count();
                if parsed_sheets != expected_sheets {
                    return Err("Saved .xlsx sheet count did not match expected workbook.");
                }
                Ok((disk_bytes.len(), parsed))
            })
            .await;

            let (byte_len, parsed_preview) = {
                let mut s = lock_session(rt);
                let after_view = View {
                    revision: before_view.revision + 1,
                    ..before_view
                };
                match readback {
                    Ok(Ok(pair)) => {
                        let decision = s.controller.observe(permit_id, after_view, Some(1));
                        if decision != Decision::Verified {
                            return Err("Could not verify the saved .xlsx file.");
                        }
                        pair
                    }
                    Ok(Err(err)) => {
                        let _ = s.controller.observe(permit_id, after_view, Some(0));
                        return Err(err);
                    }
                    Err(_) => {
                        let _ = s.controller.observe(permit_id, after_view, None);
                        return Err("Spreadsheet write interrupted.");
                    }
                }
            };
            let preview: String = parsed_preview.chars().take(4_000).collect();
            let sheet_counts: Vec<Value> = sheets
                .iter()
                .map(|sh| json!({"name": sh.name, "rows": sh.rows.len()}))
                .collect();
            (
                json!({
                    "workspace_op": "export_excel",
                    "folder": dir.to_string_lossy(),
                    "filename": filename,
                }),
                json!({
                    "verified": true,
                    "path": target.to_string_lossy(),
                    "filename": filename,
                    "bytes": byte_len,
                    "sheets": sheet_counts,
                    "readback_preview": preview,
                }),
            )
        }
    };

    let snapshot = agent::toolbox::Snapshot::verified(facts);
    let mut receipt = pi::tools::Receipt::from_snapshot(rt, id, snapshot);
    let result = pi::tools::drive(&task, scope_json, &mut receipt, worker, &*cfg).await;
    let mut s = lock_session(rt);
    if !s.current(id) {
        return Err(STALE);
    }
    s.execution.pi = None;
    if result.as_ref().is_ok_and(|r| r.verified) && s.target.selected_window.is_some() {
        s.target.resource_window = true;
    }
    s.record_tool_result(id, &result.as_ref().map(|r| r.text.clone()).map_err(|e| *e));
    result
}
