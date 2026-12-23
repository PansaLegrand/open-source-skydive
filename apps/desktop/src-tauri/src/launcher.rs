//! Local app launcher. A name is a lookup key, never a path, URI or command line.
use std::{
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

// This reserved value is unreachable via the public app-name parser.
pub const REPORTS_REQUEST: &str = ":bundled-reports:";
const SYNTAX: &str = "Use “open Notion” or “launch” followed by an installed app name.";
const MISSING: &str = "No exact match. Check the installed app’s name.";
const AMBIGUOUS: &str = "Several installed apps share this name. Nothing was opened.";
const FAILED: &str = "The operating system could not open that app.";
const CATALOG_TTL: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppCatalog {
    pub apps: Vec<String>,
    pub default_browser: Option<String>,
}

pub(crate) fn validate_name(input: &str) -> Result<String, &'static str> {
    if input.len() > 250 || input.chars().any(char::is_control) {
        return Err(SYNTAX);
    }
    let name = input.split_whitespace().collect::<Vec<_>>().join(" ");
    if !name.starts_with(char::is_alphanumeric)
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || " .-+_()'’".contains(c))
        || name.contains("..")
        || name.contains(" -")
        || name.eq_ignore_ascii_case("Open Source Skydive")
    {
        return Err(SYNTAX);
    }
    Ok(name)
}

// Only an exact installed name can be proposed. The model resolves app roles.
pub(crate) fn resolve_in_catalog(requested: &str, catalog: &AppCatalog) -> Option<String> {
    let name = validate_name(requested).ok()?;
    let mut matches = catalog
        .apps
        .iter()
        .filter(|a| a.eq_ignore_ascii_case(&name));
    match matches.next() {
        Some(first) => matches.next().is_none().then(|| first.clone()),
        None => catalog
            .default_browser
            .as_ref()
            .filter(|entry| entry.eq_ignore_ascii_case(&name))
            .cloned(),
    }
}

#[cfg(any(target_os = "windows", test))]
fn match_windows_browser(registered_name: &str, apps: &[String]) -> Option<String> {
    let mut matches = apps
        .iter()
        .filter(|app| app.eq_ignore_ascii_case(registered_name));
    let first = matches.next()?;
    matches.next().is_none().then(|| first.clone())
}

// Only HTTPS registration metadata enters this function, never user text.
// An indirect ApplicationName can be a resource reference rather than an
// installed display name. Do not expand a resource path or launch a ProgID.
#[cfg(any(target_os = "windows", test))]
fn registered_browser(name: &str, prog_id: &str, apps: &[String]) -> Option<String> {
    let name = name.trim();
    if !name.is_empty() && !name.starts_with('@') {
        return match_windows_browser(name, apps);
    }
    if prog_id.is_empty() || prog_id.len() > 128 {
        return None;
    }
    let (family, suffix) = prog_id
        .split_once(['.', '-'])
        .map_or((prog_id, None), |(a, b)| (a, Some(b)));
    if suffix.is_some_and(|s| {
        s.is_empty()
            || !s.bytes().all(|b| b.is_ascii_alphanumeric())
            || ["dev", "beta", "canary", "nightly", "esr"]
                .iter()
                .any(|v| s.eq_ignore_ascii_case(v))
    }) {
        return None;
    }
    let expected = match family.to_ascii_lowercase().as_str() {
        "chromehtml" => "Google Chrome",
        "msedgehtm" => "Microsoft Edge",
        "firefoxurl" => "Firefox",
        _ => return None,
    };
    match_windows_browser(expected, apps)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{AppCatalog, AMBIGUOUS, FAILED, MISSING};
    use std::{
        collections::{BTreeMap, HashSet},
        fs,
        path::{Path, PathBuf},
        process::Command,
    };

    unsafe extern "C" {
        fn skydive_default_browser_path(buffer: *mut u8, capacity: isize) -> isize;
    }

    /// Extract a top-level string value for an XML Info.plist key without external deps.
    fn plist_string(plist: &str, key: &str) -> Option<String> {
        let needle = format!("<key>{key}</key>");
        let after = plist.split_once(&needle)?.1.trim_start();
        let rest = after.strip_prefix("<string>")?;
        let val = rest.split_once("</string>")?.0.trim();
        if val.is_empty() {
            None
        } else {
            Some(val.to_owned())
        }
    }

    fn bundle_display_name(bundle: &Path) -> Option<String> {
        if bundle.extension().and_then(|x| x.to_str()) != Some("app") {
            return None;
        }
        let plist_path = bundle.join("Contents/Info.plist");
        if !plist_path.is_file() {
            return None;
        }
        if let Ok(raw) = fs::read_to_string(&plist_path) {
            for key in ["CFBundleDisplayName", "CFBundleName"] {
                if let Some(val) = plist_string(&raw, key) {
                    if super::validate_name(&val).is_ok() {
                        return Some(val);
                    }
                }
            }
        }
        let stem = bundle.file_stem()?.to_str()?.trim();
        super::validate_name(stem).ok()
    }

    fn bundle_matches(bundle: &Path, target_lower: &str) -> bool {
        if bundle.extension().and_then(|x| x.to_str()) != Some("app") {
            return false;
        }
        let plist_path = bundle.join("Contents/Info.plist");
        if !plist_path.is_file() {
            return false;
        }
        if bundle
            .file_stem()
            .and_then(|v| v.to_str())
            .is_some_and(|s| s.to_lowercase() == target_lower)
        {
            return true;
        }
        if let Ok(raw) = fs::read_to_string(&plist_path) {
            for key in ["CFBundleDisplayName", "CFBundleName"] {
                if plist_string(&raw, key).is_some_and(|v| v.to_lowercase() == target_lower) {
                    return true;
                }
            }
        }
        false
    }

    fn scan_dir(
        dir: &Path,
        depth: usize,
        target_lower: &str,
        found: &mut Option<PathBuf>,
    ) -> Result<(), &'static str> {
        let Ok(items) = fs::read_dir(dir) else {
            return Ok(());
        };
        for item in items.flatten() {
            let p = item.path();
            if p.extension().and_then(|x| x.to_str()) == Some("app") {
                if !bundle_matches(&p, target_lower) {
                    continue;
                }
                let Ok(file) = p.canonicalize() else {
                    continue;
                };
                if file.extension().and_then(|x| x.to_str()) != Some("app") {
                    continue;
                }
                if found.as_ref().is_some_and(|other| other != &file) {
                    return Err(AMBIGUOUS);
                }
                *found = Some(file);
            } else if depth > 0 && p.is_dir() {
                // Scan one level into vendor folders (e.g. /Applications/Adobe Illustrator ...).
                let hidden = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('.'));
                if !hidden {
                    scan_dir(&p, depth - 1, target_lower, found)?;
                }
            }
        }
        Ok(())
    }

    fn collect_dir(
        dir: &Path,
        depth: usize,
        seen_paths: &mut HashSet<PathBuf>,
        by_lower: &mut BTreeMap<String, Option<String>>,
    ) {
        let Ok(items) = fs::read_dir(dir) else {
            return;
        };
        for item in items.flatten() {
            let p = item.path();
            if p.extension().and_then(|x| x.to_str()) == Some("app") {
                let Ok(canonical) = p.canonicalize() else {
                    continue;
                };
                if canonical.extension().and_then(|x| x.to_str()) != Some("app")
                    || !seen_paths.insert(canonical.clone())
                {
                    continue;
                }
                let Some(name) = bundle_display_name(&canonical) else {
                    continue;
                };
                if name.eq_ignore_ascii_case("Skydive Reports") {
                    continue;
                }
                let key = name.to_lowercase();
                by_lower
                    .entry(key)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(name));
            } else if depth > 0 && p.is_dir() {
                let hidden = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('.'));
                if !hidden {
                    collect_dir(&p, depth - 1, seen_paths, by_lower);
                }
            }
        }
    }

    pub(super) fn resolve(
        name: &str,
        roots: impl IntoIterator<Item = PathBuf>,
    ) -> Result<PathBuf, &'static str> {
        let target_lower = name.to_lowercase();
        let mut found = None;
        for root in roots {
            scan_dir(&root, 1, &target_lower, &mut found)?;
        }
        found.ok_or(MISSING)
    }

    fn default_roots() -> Vec<PathBuf> {
        let mut roots = vec![
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(home).join("Applications"));
        }
        roots
    }

    fn detect_default_browser() -> Option<String> {
        let mut buf = [0u8; 1024];
        // SAFETY: Swift writes at most `buf.len()` UTF-8 bytes into `buf`.
        let len = unsafe { skydive_default_browser_path(buf.as_mut_ptr(), buf.len() as isize) };
        if len > 0 && (len as usize) <= buf.len() {
            if let Ok(path_str) = std::str::from_utf8(&buf[..len as usize]) {
                let bundle = PathBuf::from(path_str);
                if let Some(name) = bundle_display_name(&bundle) {
                    if resolve(&name, default_roots()).ok().is_some_and(|path| {
                        path.canonicalize()
                            .ok()
                            .is_some_and(|path| Some(path) == bundle.canonicalize().ok())
                    }) {
                        return Some(name);
                    }
                }
            }
        }
        None
    }

    pub fn discover_catalog() -> AppCatalog {
        let mut seen_paths = HashSet::new();
        let mut by_lower = BTreeMap::new();
        for root in default_roots() {
            collect_dir(&root, 1, &mut seen_paths, &mut by_lower);
        }
        let mut apps: Vec<String> = by_lower.into_values().flatten().take(220).collect();
        apps.sort_by_key(|a| a.to_lowercase());
        let default_browser = detect_default_browser();
        AppCatalog {
            apps,
            default_browser,
        }
    }

    pub fn exists(name: &str) -> bool {
        resolve(name, default_roots()).is_ok()
    }

    pub fn open(
        name: &str,
        current: impl FnOnce() -> bool,
    ) -> Result<super::Receipt, &'static str> {
        let file = if name == super::REPORTS_REQUEST {
            crate::native::reports_bundle()
                .ok_or("Keep the matching Skydive Reports app beside Open Source Skydive.")?
        } else {
            resolve(name, default_roots())?
        };
        if !current() {
            return Err("Launch cancelled.");
        }
        // Pass only the installed application's resolved path to Launch Services.
        let status = Command::new("/usr/bin/open")
            .arg(&file)
            .output()
            .map_err(|_| FAILED)?
            .status;
        if status.success() {
            Ok(super::Receipt(file))
        } else {
            Err(FAILED)
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{AppCatalog, AMBIGUOUS, FAILED, MISSING};
    use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};

    // Only these constants enter PowerShell's command argument. Untrusted names
    // travel as environment data. Activate the registered item itself, never a path.
    const LOOKUP: &str = r#"
$ErrorActionPreference = 'Stop'
$folder = (New-Object -ComObject Shell.Application).NameSpace('shell:AppsFolder')
if ($null -eq $folder) { exit 4 }
$found = @($folder.Items() | Where-Object { $_.Name -eq $env:SKYDIVE_LOOKUP_NAME })
if ($found.Count -eq 0) { exit 2 }
if ($found.Count -ne 1) { exit 3 }
if ($env:SKYDIVE_DRY_CHECK -ne '1') { $found[0].InvokeVerb() }
exit 0
"#;

    const DISCOVER_CATALOG: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$prog = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice').ProgId
if ($prog -and !$prog.Contains('\') -and !$prog.Contains('/') -and $prog -notmatch '[\r\n]') {
  Write-Output "PROGID:$prog"
  $registered = (Get-ItemProperty -LiteralPath "Registry::HKEY_CLASSES_ROOT\$prog\Application").ApplicationName
  if ($registered -and $registered -notmatch '[\r\n]') { Write-Output "DEFAULT:$registered" }
}
$folder = (New-Object -ComObject Shell.Application).NameSpace('shell:AppsFolder')
if ($null -ne $folder) {
  $counts = @{}
  $canonical = @{}
  foreach ($item in $folder.Items()) {
    $n = $item.Name
    if (![string]::IsNullOrWhiteSpace($n) -and $n -notmatch '[\r\n]') {
      $trimmed = $n.Trim()
      $key = $trimmed.ToLowerInvariant()
      if ($counts.ContainsKey($key)) {
        $counts[$key] += 1
      } else {
        $counts[$key] = 1
        $canonical[$key] = $trimmed
      }
    }
  }
  foreach ($kv in $counts.GetEnumerator()) {
    if ($kv.Value -eq 1) { Write-Output "APP:$($canonical[$kv.Key])" }
  }
}
"#;

    fn powershell_exe() -> Result<PathBuf, &'static str> {
        Ok(PathBuf::from(std::env::var_os("SystemRoot").ok_or(FAILED)?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
    }

    fn run_lookup(name: &str, dry_check: bool) -> Result<(), &'static str> {
        let exe = powershell_exe()?;
        let status = Command::new(exe)
            .creation_flags(0x08000000)
            .args(["-NoProfile", "-NonInteractive", "-Command", LOOKUP])
            .env("SKYDIVE_LOOKUP_NAME", name)
            .env("SKYDIVE_DRY_CHECK", if dry_check { "1" } else { "0" })
            .output()
            .map_err(|_| FAILED)?
            .status;
        match status.code() {
            Some(0) => Ok(()),
            Some(2) => Err(MISSING),
            Some(3) => Err(AMBIGUOUS),
            _ => Err(FAILED),
        }
    }

    pub fn discover_catalog() -> AppCatalog {
        let Ok(exe) = powershell_exe() else {
            return AppCatalog::default();
        };
        let Ok(out) = Command::new(exe)
            .creation_flags(0x08000000)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                DISCOVER_CATALOG,
            ])
            .output()
        else {
            return AppCatalog::default();
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let mut registered_name = String::new();
        let mut prog_id = String::new();
        let mut apps = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if let Some(p) = line.strip_prefix("PROGID:") {
                prog_id = p.trim().to_owned();
            } else if let Some(p) = line.strip_prefix("DEFAULT:") {
                registered_name = p.trim().to_owned();
            } else if let Some(app) = line.strip_prefix("APP:") {
                let app = app.trim();
                if let Ok(valid) = super::validate_name(app) {
                    if !valid.eq_ignore_ascii_case("Skydive Reports") {
                        apps.push(valid);
                    }
                }
            }
        }
        apps.sort_by_key(|a| a.to_lowercase());
        let default_browser = super::registered_browser(&registered_name, &prog_id, &apps);
        apps.truncate(220);
        AppCatalog {
            apps,
            default_browser,
        }
    }

    pub fn exists(name: &str) -> bool {
        if super::cached_catalog_contains(name) {
            return true;
        }
        run_lookup(name, true).is_ok()
    }

    pub fn open(
        name: &str,
        current: impl FnOnce() -> bool,
    ) -> Result<super::Receipt, &'static str> {
        if !current() {
            return Err("Launch cancelled.");
        }
        run_lookup(name, false)?;
        Ok(super::Receipt(name.to_owned()))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::AppCatalog;
    pub fn discover_catalog() -> AppCatalog {
        AppCatalog::default()
    }
    pub fn exists(_: &str) -> bool {
        false
    }
    pub fn open(_: &str, _: impl FnOnce() -> bool) -> Result<super::Receipt, &'static str> {
        Err("App launching is available on macOS and Windows.")
    }
}

static CATALOG_CACHE: OnceLock<Mutex<Option<(Instant, AppCatalog)>>> = OnceLock::new();

#[cfg(target_os = "windows")]
fn cached_catalog_contains(name: &str) -> bool {
    let Some(lock) = CATALOG_CACHE.get() else {
        return false;
    };
    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().is_some_and(|(at, cat)| {
        at.elapsed() < CATALOG_TTL && cat.apps.iter().any(|a| a.eq_ignore_ascii_case(name))
    })
}

pub fn catalog() -> AppCatalog {
    if crate::smoke_requested() {
        return AppCatalog::default();
    }
    let lock = CATALOG_CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((captured, cat)) = guard.as_ref() {
            if captured.elapsed() < CATALOG_TTL {
                return cat.clone();
            }
        }
    }
    let fresh = platform::discover_catalog();
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some((Instant::now(), fresh.clone()));
    fresh
}

/// Recheck a proposed app name with the native OS before arming launch.
pub fn resolve_installed(input: &str, smoke: bool) -> Result<String, &'static str> {
    let name = validate_name(input)?;
    if smoke {
        return Ok(name);
    }
    let cat = catalog();
    if let Some(resolved) = resolve_in_catalog(&name, &cat) {
        if platform::exists(&resolved) {
            return Ok(resolved);
        }
    }
    if platform::exists(&name) {
        return Ok(name);
    }
    Err(MISSING)
}

#[cfg(target_os = "macos")]
pub struct Receipt(std::path::PathBuf);
#[cfg(not(target_os = "macos"))]
pub struct Receipt(String);

// The launch itself is single-shot. Recheck only independent window evidence.
// Probe quickly at first, then back off through slow application startup.
// A late observation cannot prove what happened within the time budget.
fn await_visible(
    mut elapsed: impl FnMut() -> std::time::Duration,
    mut current: impl FnMut() -> bool,
    mut visible: impl FnMut() -> bool,
    mut sleep: impl FnMut(std::time::Duration),
) -> Option<u64> {
    use std::time::Duration;
    const LIMIT: Duration = Duration::from_secs(5);
    loop {
        if !current() || elapsed() >= LIMIT {
            return None;
        }
        if visible() {
            return (elapsed() < LIMIT).then_some(1);
        }
        let now = elapsed();
        let interval = match now.as_millis() {
            0..500 => 50,
            500..1500 => 100,
            _ => 250,
        };
        let mut wait = Duration::from_millis(interval).min(LIMIT.saturating_sub(now));
        while !wait.is_zero() && current() {
            let slice = wait.min(Duration::from_millis(25));
            sleep(slice);
            wait -= slice;
        }
    }
}

// A successful app launch and a safe window to share are separate facts.
fn focused_target(
    windows: &[crate::native::WindowInfo],
    belongs: impl Fn(&crate::native::WindowInfo) -> bool,
) -> Option<crate::native::WindowInfo> {
    let mut focused = windows.iter().filter(|w| w.is_focused);
    let w = focused.next()?;
    (focused.next().is_none()
        && w.id != 0
        && w.pid != 0
        && w.bounds.is_valid()
        && !w.title.trim().is_empty()
        && !w.app_name.trim().is_empty()
        && windows.iter().filter(|other| other.id == w.id).count() == 1
        && belongs(w))
    .then(|| w.clone())
}
impl Receipt {
    pub fn matched_pid(&self) -> Option<u32> {
        #[cfg(target_os = "macos")]
        {
            crate::native::frontmost_bundle_pid(&self.0)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = &self.0;
            None
        }
    }

    pub fn observe(
        &self,
        before: &[crate::native::WindowInfo],
        current: impl FnMut() -> bool,
    ) -> (Option<u64>, Option<crate::native::WindowInfo>) {
        let start = Instant::now();
        let mut target = None;
        let evidence = await_visible(
            || start.elapsed(),
            current,
            || {
                let after = crate::native::list_windows();
                #[cfg(target_os = "macos")]
                {
                    let _ = before;
                    let Some(pid) = crate::native::frontmost_bundle_pid(&self.0) else {
                        return false;
                    };
                    target = focused_target(&after, |w| w.pid == pid);
                    let has_window = after.iter().any(|w| w.pid == pid && w.bounds.is_valid());
                    if has_window
                        && target.is_none()
                        && start.elapsed() < Duration::from_millis(750)
                    {
                        crate::native::focus_pid(pid);
                        return false;
                    }
                    has_window
                }
                #[cfg(not(target_os = "macos"))]
                {
                    target = focused_target(&after, |w| w.app_name.eq_ignore_ascii_case(&self.0));
                    crate::native::observed_launch(&self.0, before, &after)
                }
            },
            std::thread::sleep,
        );
        (evidence, target.filter(|_| evidence == Some(1)))
    }
}
#[test]
fn only_one_identified_foreground_window_can_be_offered() {
    let w = crate::native::WindowInfo {
        id: 3,
        pid: 5,
        title: "Reports".into(),
        app_name: "Browser".into(),
        bounds: crate::native::Rect {
            x: 0.,
            y: 0.,
            width: 500.,
            height: 300.,
        },
        is_focused: true,
    };
    let check =
        |ws: &[crate::native::WindowInfo]| focused_target(ws, |candidate| candidate.pid == 5);
    assert_eq!(check(std::slice::from_ref(&w)), Some(w.clone()));
    assert!(check(&[crate::native::WindowInfo {
        pid: 9,
        ..w.clone()
    }])
    .is_none());
    assert!(check(&[w.clone(), w.clone()]).is_none());
    assert!(check(&[crate::native::WindowInfo {
        title: String::new(),
        ..w.clone()
    }])
    .is_none());
    assert!(check(&[crate::native::WindowInfo {
        is_focused: false,
        ..w
    }])
    .is_none());
}

#[derive(Debug)]
pub(crate) struct Launch(pub(crate) String);

impl skydive_controller::ActionPolicy for Launch {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        skydive_controller::RiskTier::Bounded
    }
}

pub fn execute(
    permit: skydive_controller::ActionPermit<Launch>,
    current: impl FnOnce() -> bool,
) -> Result<Receipt, &'static str> {
    platform::open(&permit.into_operation().0, current)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_window_is_observed_without_a_second_dispatch() {
        use std::{cell::Cell, time::Duration};
        for (appears, stop, expected) in [
            (0, 6000, Some(1)),
            (50, 6000, Some(1)),
            (3200, 6000, Some(1)),
            (5000, 6000, None),
            (9000, 6000, None),
            (3200, 2070, None),
            (0, 0, None),
        ] {
            let now = Cell::new(Duration::ZERO);
            let mut reads = 0;
            let result = await_visible(
                || now.get(),
                || now.get().as_millis() < stop,
                || {
                    reads += 1;
                    assert!(now.get().as_millis() < stop);
                    now.get().as_millis() >= appears
                },
                |delay| now.set(now.get() + delay),
            );
            assert_eq!(result, expected);
            assert!(reads <= 35 && now.get().as_millis() <= 5000.min(stop + 25));
            if stop == 0 {
                assert_eq!(reads, 0);
            }
        }
    }

    #[test]
    fn slow_observation_after_the_deadline_is_inconclusive() {
        use std::{cell::Cell, time::Duration};
        let now = Cell::new(Duration::ZERO);
        assert_eq!(
            await_visible(
                || now.get(),
                || true,
                || {
                    now.set(Duration::from_secs(6));
                    true
                },
                |_| panic!("No retry after timeout")
            ),
            None
        );
    }

    #[test]
    fn installed_names_are_data() {
        for name in [
            "Notion",
            "Visual Studio Code",
            "计算器",
            "Send Anywhere",
            "Save and Share",
        ] {
            assert_eq!(validate_name(name).unwrap(), name);
        }
        for invalid in [
            REPORTS_REQUEST,
            "",
            "/Applications/X",
            "https://example.org",
            "..",
            "-a Notion",
            "Notion --flag",
            "Notion; echo",
            "Notion & Safari",
            "Notion\nMail",
            "$(echo)",
            "Open Source Skydive",
        ] {
            assert!(validate_name(invalid).is_err(), "{invalid}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn exact_bundle_match_nested_display_name_and_ambiguity() {
        let base = std::env::temp_dir().join(format!(
            "skydive-fixture-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&base).unwrap();
        let a = base.join("a");
        let b = base.join("b");
        for root in [&a, &b] {
            let dir = root.join("Notion.app/Contents");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("Info.plist"), b"fixture").unwrap();
        }
        // Vendor subfolder + CFBundleDisplayName match
        let vendor = a.join("Adobe Suite/Illustrator.app/Contents");
        std::fs::create_dir_all(&vendor).unwrap();
        std::fs::write(
            vendor.join("Info.plist"),
            b"<plist><dict><key>CFBundleDisplayName</key><string>Adobe Illustrator</string></dict></plist>",
        )
        .unwrap();

        assert_eq!(
            platform::resolve("notion", [a.clone()]).unwrap(),
            a.join("Notion.app").canonicalize().unwrap()
        );
        assert_eq!(
            platform::resolve("Adobe Illustrator", [a.clone()]).unwrap(),
            a.join("Adobe Suite/Illustrator.app")
                .canonicalize()
                .unwrap()
        );
        assert_eq!(platform::resolve("Not", [a.clone()]), Err(MISSING));
        assert_eq!(platform::resolve("Notion", [a, b]), Err(AMBIGUOUS));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn catalog_resolves_only_exact_names() {
        let catalog = AppCatalog {
            apps: vec![
                "Adobe Acrobat".into(),
                "Adobe Illustrator".into(),
                "Calculator".into(),
                "Google Chrome".into(),
                "Google Chrome Canary".into(),
                "Microsoft Edge".into(),
                "Microsoft PowerPoint".into(),
                "Microsoft Word".into(),
                "Notion".into(),
                "Visual Studio Code".into(),
            ],
            default_browser: Some("Google Chrome".into()),
        };

        assert_eq!(resolve_in_catalog("browser", &catalog), None);
        assert_eq!(
            resolve_in_catalog("google chrome", &catalog),
            Some("Google Chrome".into())
        );
        for alias in ["my browser", "chrome", "word", "vscode", "studio code"] {
            assert_eq!(resolve_in_catalog(alias, &catalog), None);
        }
        // Never partial-prefix match "Not" -> "Notion", or guess ambiguous vendor "adobe".
        assert_eq!(resolve_in_catalog("Not", &catalog), None);
        assert_eq!(resolve_in_catalog("adobe", &catalog), None);
        assert_eq!(resolve_in_catalog("../Chrome", &catalog), None);
        assert_eq!(resolve_in_catalog("https://google.com", &catalog), None);
    }

    #[test]
    fn windows_indirect_browser_names_need_a_registered_family_and_unique_install() {
        let mut apps = vec![
            "Google Chrome".into(),
            "Microsoft Edge".into(),
            "Firefox".into(),
        ];
        for (id, expected) in [
            ("MSEdgeHTM", "Microsoft Edge"),
            ("ChromeHTML.ABC123", "Google Chrome"),
            ("firefoxurl-308046B0AF4A39CB", "Firefox"),
            ("msedgehtm.1223", "Microsoft Edge"),
        ] {
            for name in ["", "@{Browser_resource}", r"@C:\App\app.exe,-7"] {
                assert_eq!(
                    registered_browser(name, id, &apps).as_deref(),
                    Some(expected)
                );
            }
        }
        assert_eq!(
            registered_browser("Firefox", "MSEdgeHTM", &apps).as_deref(),
            Some("Firefox")
        );
        assert_eq!(registered_browser("Unlisted", "MSEdgeHTM", &apps), None);
        for id in [
            "MSEdgeHTMDev",
            "ChromeHTML.",
            "ChromeHTML-X/Y",
            "ChromeHTML-beta",
            "FirefoxURL-Nightly",
            "AppX.1",
            "open browser",
        ] {
            assert_eq!(registered_browser("@resource", id, &apps), None);
        }
        apps.push("google chrome".into());
        assert_eq!(registered_browser("", "ChromeHTML", &apps), None);
        assert_eq!(registered_browser("", "MSEdgeHTM", &[]), None);
    }

    #[test]
    fn windows_registered_browser_requires_exact_installed_name() {
        let apps = vec![
            "Calculator".to_string(),
            "Google Chrome".to_string(),
            "Microsoft Edge".to_string(),
        ];
        assert_eq!(
            match_windows_browser("Microsoft Edge", &apps),
            Some("Microsoft Edge".into())
        );
        assert_eq!(
            match_windows_browser("Google Chrome", &apps),
            Some("Google Chrome".into())
        );
        assert_eq!(match_windows_browser("", &apps), None);
        assert_eq!(match_windows_browser("ChromeHTML.ABC123", &apps), None);
        assert_eq!(match_windows_browser("Edge", &apps), None);
    }
}
