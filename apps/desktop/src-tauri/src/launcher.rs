//! Local app launcher. A name is a lookup key, never a path, URI or command line.
// This reserved value is unreachable via the public app-name parser.
pub const REPORTS_REQUEST: &str = ":bundled-reports:";
const SYNTAX: &str = "Use “open Notion” or “launch” followed by an installed app name.";
const MISSING: &str = "No exact match. Check the installed app’s name.";
const AMBIGUOUS: &str = "Several installed apps share this name. Nothing was opened.";
const FAILED: &str = "The operating system could not open that app.";

pub(crate) fn parse(input: &str) -> Result<String, &'static str> {
    if input.len() > 256 || input.chars().any(char::is_control) {
        return Err(SYNTAX);
    }
    let mut parts = input.split_whitespace();
    let verb = parts.next().ok_or(SYNTAX)?;
    if !["open", "launch", "start"]
        .iter()
        .any(|v| verb.eq_ignore_ascii_case(v))
    {
        return Err(SYNTAX);
    }
    let name = parts.collect::<Vec<_>>().join(" ");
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

#[cfg(target_os = "macos")]
mod platform {
    use super::{AMBIGUOUS, FAILED, MISSING};
    use std::{
        fs,
        path::{Path, PathBuf},
        process::Command,
    };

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
    use super::{AMBIGUOUS, FAILED, MISSING};
    use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};

    // Only this constant enters PowerShell's command argument. The untrusted name
    // travels as data. Activate the registered item itself, never a supplied path.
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
    fn run_lookup(name: &str, dry_check: bool) -> Result<(), &'static str> {
        let exe = PathBuf::from(std::env::var_os("SystemRoot").ok_or(FAILED)?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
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

    pub fn exists(name: &str) -> bool {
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
    pub fn exists(_: &str) -> bool {
        false
    }
    pub fn open(_: &str, _: impl FnOnce() -> bool) -> Result<super::Receipt, &'static str> {
        Err("App launching is available on macOS and Windows.")
    }
}

/// Returns true only if `input` parses as a valid app launch command AND resolves
/// to a unique installed application (used to avoid hijacking planner requests
/// like "Start a project plan" when a planner is connected).
pub fn matches_installed(input: &str, smoke: bool) -> bool {
    let Ok(name) = parse(input) else {
        return false;
    };
    if smoke {
        return true;
    }
    platform::exists(&name)
}

#[cfg(target_os = "macos")]
pub struct Receipt(std::path::PathBuf);
#[cfg(not(target_os = "macos"))]
pub struct Receipt(String);

impl Receipt {
    pub fn verified(
        &self,
        before: &[crate::native::WindowInfo],
        after: &[crate::native::WindowInfo],
    ) -> bool {
        #[cfg(target_os = "macos")]
        {
            let _ = before;
            crate::native::frontmost_bundle_pid(&self.0)
                .is_some_and(|pid| after.iter().any(|w| w.pid == pid && w.bounds.is_valid()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            crate::native::observed_launch(&self.0, before, after)
        }
    }
}

pub fn execute(
    permit: skydive_controller::ActionPermit<String>,
    current: impl FnOnce() -> bool,
) -> Result<Receipt, &'static str> {
    platform::open(&permit.into_operation(), current)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_launch_cannot_come_from_text() {
        assert!(parse(&format!("open {REPORTS_REQUEST}")).is_err());
    }
    #[test]
    fn open_notion_and_multiword_names() {
        assert_eq!(parse("open notion").unwrap(), "notion");
        assert_eq!(
            parse("  LAUNCH   Visual Studio Code ").unwrap(),
            "Visual Studio Code"
        );
        assert_eq!(parse("start 计算器").unwrap(), "计算器");
    }

    #[test]
    fn never_accept_paths_urls_arguments_or_chained_shell_input() {
        for s in [
            "open",
            "open /Applications/Notion.app",
            "open https://example.org",
            "open ..",
            "open -a Notion",
            "open Notion --flag",
            "open Notion; echo",
            "open Notion & Safari",
            "open Notion\nopen Mail",
            "open $(echo)",
            "delete files",
            "open Open Source Skydive",
        ] {
            assert!(parse(s).is_err(), "{s}");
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
}
