//! Typed file operations and cross-platform filename checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Create {
        title: Option<String>,
        body: String,
    },
    Replace {
        from: String,
        to: String,
        kind: Option<&'static str>,
    },
}

/// Check a single filename component against the same restrictions on both platforms.
pub fn safe_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    !name.is_empty()
        && name.trim() == name
        && name.len() <= 180
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.chars().count() == 4
            && stem.ends_with(|c: char| c.is_numeric()))
}

#[test]
fn only_safe_file_components() {
    for bad in [
        "../Draft", "CON", "NUL.docx", "LPT1", "a/b", "a:b", "end.", "",
    ] {
        assert!(!safe_name(bad));
    }
    assert!(safe_name("Notes & plans"));
}
