//! Local app launcher. A name is a lookup key, never a path, URI or command line.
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
    use std::{fs, path::PathBuf, process::Command};

    pub(super) fn resolve(
        name: &str,
        roots: impl IntoIterator<Item = PathBuf>,
    ) -> Result<PathBuf, &'static str> {
        let mut found = None;
        for root in roots {
            let Ok(items) = fs::read_dir(root) else {
                continue;
            };
            for item in items.flatten() {
                let p = item.path();
                if p.extension().and_then(|x| x.to_str()) != Some("app")
                    || !p
                        .file_stem()
                        .and_then(|v| v.to_str())
                        .is_some_and(|s| s.to_lowercase() == name.to_lowercase())
                    || !p.join("Contents/Info.plist").is_file()
                {
                    continue;
                }
                let Ok(file) = p.canonicalize() else { continue };
                if file.extension().and_then(|x| x.to_str()) != Some("app") {
                    continue;
                }
                if found.as_ref().is_some_and(|other| other != &file) {
                    return Err(AMBIGUOUS);
                }
                found = Some(file)
            }
        }
        found.ok_or(MISSING)
    }

    pub fn open(name: &str) -> Result<(), &'static str> {
        let mut roots = vec![
            PathBuf::from("/Applications"),
            PathBuf::from("/Applications/Utilities"),
            PathBuf::from("/System/Applications"),
            PathBuf::from("/System/Applications/Utilities"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(home).join("Applications"));
        }
        let file = resolve(name, roots)?;
        // Pass only the installed application's resolved path to Launch Services.
        let status = Command::new("/usr/bin/open")
            .arg(file)
            .output()
            .map_err(|_| FAILED)?
            .status;
        if status.success() {
            Ok(())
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
$found[0].InvokeVerb()
exit 0
"#;
    pub fn open(name: &str) -> Result<(), &'static str> {
        let exe = PathBuf::from(std::env::var_os("SystemRoot").ok_or(FAILED)?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let status = Command::new(exe)
            .creation_flags(0x08000000)
            .args(["-NoProfile", "-NonInteractive", "-Command", LOOKUP])
            .env("SKYDIVE_LOOKUP_NAME", name)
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
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    pub fn open(_: &str) -> Result<(), &'static str> {
        Err("App launching is available on macOS and Windows.")
    }
}

pub fn submit(input: &str, smoke: bool) -> Result<String, &'static str> {
    let name = parse(input)?;
    if smoke {
        return Ok(format!("Simulated {name}"));
    }
    platform::open(&name)?;
    Ok(format!("Requested launch of {name}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_notion_and_multiword_names() {
        assert_eq!(parse("open notion").unwrap(), "notion");
        assert_eq!(
            parse("  LAUNCH   Visual Studio Code ").unwrap(),
            "Visual Studio Code"
        );
        assert_eq!(parse("start 计算器").unwrap(), "计算器");
        assert_eq!(submit("Open Notion", true).unwrap(), "Simulated Notion");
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
    fn exact_bundle_match_and_ambiguity() {
        let base = std::env::temp_dir().join(format!("skydive-fixture-{}", std::process::id()));
        std::fs::create_dir(&base).unwrap();
        let a = base.join("a");
        let b = base.join("b");
        for root in [&a, &b] {
            let dir = root.join("Notion.app/Contents");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("Info.plist"), b"fixture").unwrap();
        }
        assert_eq!(
            platform::resolve("notion", [a.clone()]).unwrap(),
            a.join("Notion.app").canonicalize().unwrap()
        );
        assert_eq!(platform::resolve("Not", [a.clone()]), Err(MISSING));
        assert_eq!(platform::resolve("Notion", [a, b]), Err(AMBIGUOUS));
        std::fs::remove_dir_all(base).unwrap();
    }
}
