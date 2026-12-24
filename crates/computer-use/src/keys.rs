//! Bounded keyboard chord specification for safe navigation, media, dialog,
//! and non-destructive app shortcuts on a verified focused window.
use serde::{Deserialize, Serialize};

/// Allowed canonical key names exposed to the planner schema.
pub const ALLOWED_KEYS: &[&str] = &[
    "space",
    "return",
    "escape",
    "tab",
    "backspace",
    "delete",
    "left",
    "right",
    "up",
    "down",
    "page_up",
    "page_down",
    "home",
    "end",
    "f",
    "k",
    "m",
    "j",
    "l",
    "t",
    "n",
    "r",
    "[",
    "]",
    "plus",
    "minus",
    "0",
    "z",
    "c",
    "a",
];

pub const INVALID_KEY: &str = "That keyboard shortcut is not permitted or unsupported.";

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyPress {
    pub key: String,
    #[serde(default)]
    pub modifiers: Vec<String>,
}

impl KeyPress {
    /// Validate and canonicalize a key chord. Destructive, quit, save, print,
    /// send (`cmd+return`), paste, and OS-escape shortcuts are strictly refused.
    pub fn parse(key: &str, modifiers: &[String]) -> Result<Self, &'static str> {
        let key = key.trim().to_ascii_lowercase();
        if !ALLOWED_KEYS.contains(&key.as_str()) {
            return Err(INVALID_KEY);
        }
        let mut mods = Vec::with_capacity(modifiers.len());
        for raw in modifiers {
            let m = raw.trim().to_ascii_lowercase();
            let canon = match m.as_str() {
                "cmd" | "command" | "meta" => "cmd",
                "shift" => "shift",
                "alt" | "option" => "alt",
                "ctrl" | "control" => "ctrl",
                _ => return Err(INVALID_KEY),
            };
            if mods.contains(&canon) {
                return Err(INVALID_KEY);
            }
            mods.push(canon);
        }
        mods.sort_unstable();
        let allowed = match (mods.as_slice(), key.as_str()) {
            // Bare navigation, field-editing, dialog, and media playback keys.
            (
                [],
                "space" | "return" | "escape" | "tab" | "backspace" | "delete" | "left" | "right"
                | "up" | "down" | "page_up" | "page_down" | "home" | "end" | "f" | "k" | "m" | "j"
                | "l",
            ) => true,
            // Reverse tab focus navigation.
            (["shift"], "tab") => true,
            // Word / line backspace inside an editable text field (Shift+Delete remains blocked).
            (["alt"] | ["cmd"] | ["ctrl"], "backspace") => true,
            // Non-destructive app navigation, find, address bar, new tab/doc,
            // reload, zoom, copy, select-all, undo (macOS `cmd` or Windows `ctrl`).
            (
                ["cmd"] | ["ctrl"],
                "l" | "f" | "t" | "n" | "r" | "[" | "]" | "left" | "right" | "plus" | "minus" | "0"
                | "z" | "c" | "a",
            ) => true,
            // Browser / Explorer back & forward navigation (`alt+left`, `alt+right`).
            (["alt"], "left" | "right") => true,
            // Redo (`cmd+shift+z` on macOS, `ctrl+shift+z` on Windows).
            (["cmd", "shift"] | ["ctrl", "shift"], "z") => true,
            _ => false,
        };
        if !allowed {
            return Err(INVALID_KEY);
        }
        Ok(Self {
            key,
            modifiers: mods.into_iter().map(str::to_owned).collect(),
        })
    }

    pub fn display_chord(&self) -> String {
        if self.modifiers.is_empty() {
            self.key.clone()
        } else {
            format!("{}+{}", self.modifiers.join("+"), self.key)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_safe_navigation_media_and_shortcuts() {
        for (key, mods, expected) in [
            ("space", vec![], "space"),
            ("Escape", vec![], "escape"),
            ("backspace", vec![], "backspace"),
            ("delete", vec![], "delete"),
            ("backspace", vec!["alt"], "alt+backspace"),
            ("backspace", vec!["cmd"], "cmd+backspace"),
            ("f", vec![], "f"),
            ("tab", vec!["shift"], "shift+tab"),
            ("l", vec!["cmd"], "cmd+l"),
            ("l", vec!["ctrl"], "ctrl+l"),
            ("f", vec!["control"], "ctrl+f"),
            ("left", vec!["alt"], "alt+left"),
            ("[", vec!["command"], "cmd+["),
            ("z", vec!["shift", "cmd"], "cmd+shift+z"),
            ("z", vec!["shift", "ctrl"], "ctrl+shift+z"),
        ] {
            let mods: Vec<String> = mods.into_iter().map(str::to_owned).collect();
            let parsed = KeyPress::parse(key, &mods).unwrap();
            assert_eq!(parsed.display_chord(), expected);
        }
    }

    #[test]
    fn blocks_destructive_quit_send_and_os_escape_chords() {
        for (key, mods) in [
            ("q", vec!["cmd"]),
            ("w", vec!["cmd"]),
            ("s", vec!["cmd"]),
            ("p", vec!["cmd"]),
            ("v", vec!["cmd"]),
            ("q", vec!["ctrl"]),
            ("w", vec!["ctrl"]),
            ("s", vec!["ctrl"]),
            ("v", vec!["ctrl"]),
            ("return", vec!["cmd"]),
            ("return", vec!["ctrl"]),
            ("tab", vec!["cmd"]),
            ("tab", vec!["alt"]),
            ("space", vec!["cmd"]),
            ("escape", vec!["cmd", "alt"]),
            ("f4", vec!["alt"]),
            ("delete", vec!["shift"]),
            ("delete", vec!["cmd"]),
            ("l", vec!["cmd", "cmd"]),
            ("t", vec![]),
            ("n", vec![]),
        ] {
            let mods: Vec<String> = mods.into_iter().map(str::to_owned).collect();
            assert!(
                KeyPress::parse(key, &mods).is_err(),
                "must reject {mods:?}+{key}"
            );
        }
    }
}
