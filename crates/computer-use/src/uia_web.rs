//! Safe Windows web/browser UIA editable field classification.
//!
//! Classic Win32 `HWND`-backed `EDIT` and `COMBOBOX` controls map `UIA_Name`
//! (`CurrentName`) directly to `WM_GETTEXT`, exposing the user's raw typed text
//! buffer. This policy strictly rejects any `HWND`-backed or classic Win32 edit
//! class, never reads `ValuePattern::CurrentValue` or `TextPattern`, and admits
//! only windowless web-document (`UIA_Document`) or browser-omnibox UIA fields
//! using non-value accessibility metadata (`Name`, `AriaProperties` placeholder,
//! or `HelpText`) after full credential and privacy vetoes.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WebFieldRole {
    Edit,
    ComboBox,
}

impl WebFieldRole {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Edit => "Edit",
            Self::ComboBox => "ComboBox",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct WebFieldInput<'a> {
    pub role: WebFieldRole,
    pub in_document: bool,
    pub has_native_hwnd: bool,
    pub is_password: bool,
    pub is_offscreen: bool,
    pub is_enabled: bool,
    pub is_keyboard_focusable: bool,
    pub is_read_only: bool,
    pub class_name: &'a str,
    pub aria_role: &'a str,
    pub aria_properties: &'a str,
    pub name: &'a str,
    pub help_text: &'a str,
    pub automation_id: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WebFieldOutcome {
    /// Field is a password or privacy-sensitive surface; caller must emit
    /// `ProtectedSurface` so `WindowObservation::check_disclosure` vetoes sharing.
    Protected,
    /// Not an eligible web/browser field (e.g., raw Win32 `EDIT`, read-only,
    /// unlabeled, or credential-adjacent token like `PIN`/`CVV`/`OTP`).
    Skip,
    /// Verified non-sensitive focusable web/browser input field (`value: None`).
    Emit { role: &'static str, label: String },
}

fn is_classic_win32_edit_class(class_name: &str) -> bool {
    let lower = class_name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "edit"
            | "combobox"
            | "comboboxex32"
            | "richedit"
            | "richedit20a"
            | "richedit20w"
            | "richedit50w"
            | "msftedit_class"
            | "static"
    )
}

fn is_windowless_web_or_omnibox(in_document: bool, class_name: &str, aria_role: &str) -> bool {
    if in_document {
        return true;
    }
    let cls = class_name.trim();
    if cls.eq_ignore_ascii_case("OmniboxViewViews") {
        return true;
    }
    matches!(
        aria_role.trim().to_ascii_lowercase().as_str(),
        "textbox" | "searchbox" | "combobox"
    )
}

fn aria_prop_is_true(aria_properties: &str, key: &str) -> bool {
    aria_properties.split(';').any(|entry| {
        let Some((k, v)) = entry.split_once('=') else {
            return false;
        };
        k.trim().eq_ignore_ascii_case(key) && v.trim().eq_ignore_ascii_case("true")
    })
}

pub(crate) fn extract_aria_placeholder(aria_properties: &str) -> Option<String> {
    for entry in aria_properties.split(';') {
        let Some((k, v)) = entry.split_once('=') else {
            continue;
        };
        if k.trim().eq_ignore_ascii_case("placeholder") {
            if let Some(clean) = clean_field_label(v) {
                return Some(clean);
            }
        }
    }
    None
}

fn clean_field_label(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    // Reject empty strings, control characters (including multi-line buffers),
    // bidi spoofing overrides, and overlong strings (> 96 chars).
    if trimmed.is_empty()
        || trimmed.chars().count() > 96
        || trimmed.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '\u{200b}'..='\u{200f}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{feff}'
                )
        })
    {
        return None;
    }
    let collapsed = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    (!collapsed.is_empty() && collapsed.chars().count() <= 96).then_some(collapsed)
}

pub(crate) fn evaluate_web_field(input: &WebFieldInput<'_>) -> WebFieldOutcome {
    if input.is_offscreen {
        return WebFieldOutcome::Skip;
    }
    if input.is_password
        || aria_prop_is_true(input.aria_properties, "password")
        || matches!(
            input.aria_role.trim().to_ascii_lowercase().as_str(),
            "password"
        )
    {
        return WebFieldOutcome::Protected;
    }
    // Never expose raw HWND-backed Win32 EDIT/COMBOBOX controls, whose UIA Name
    // falls back to WM_GETTEXT buffer contents.
    if input.has_native_hwnd || is_classic_win32_edit_class(input.class_name) {
        return WebFieldOutcome::Skip;
    }
    if !is_windowless_web_or_omnibox(input.in_document, input.class_name, input.aria_role) {
        return WebFieldOutcome::Skip;
    }

    let placeholder = extract_aria_placeholder(input.aria_properties);
    for meta in [
        input.name,
        input.help_text,
        input.automation_id,
        placeholder.as_deref().unwrap_or(""),
    ] {
        let trimmed = meta.trim();
        if !trimmed.is_empty() && crate::privacy::sensitive(trimmed) {
            return WebFieldOutcome::Protected;
        }
    }

    if !input.is_enabled
        || !input.is_keyboard_focusable
        || input.is_read_only
        || aria_prop_is_true(input.aria_properties, "readonly")
    {
        return WebFieldOutcome::Skip;
    }

    let Some(label) = clean_field_label(input.name)
        .or(placeholder)
        .or_else(|| clean_field_label(input.help_text))
    else {
        return WebFieldOutcome::Skip;
    };

    if crate::privacy::sensitive_field(&label)
        || (!input.automation_id.trim().is_empty()
            && crate::privacy::sensitive_field(input.automation_id.trim()))
    {
        return WebFieldOutcome::Skip;
    }

    WebFieldOutcome::Emit {
        role: input.role.as_str(),
        label,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_web_input<'a>() -> WebFieldInput<'a> {
        WebFieldInput {
            role: WebFieldRole::Edit,
            in_document: true,
            has_native_hwnd: false,
            is_password: false,
            is_offscreen: false,
            is_enabled: true,
            is_keyboard_focusable: true,
            is_read_only: false,
            class_name: "Chrome_RenderWidgetHostHWND",
            aria_role: "searchbox",
            aria_properties: "",
            name: "Search",
            help_text: "",
            automation_id: "search-input",
        }
    }

    #[test]
    fn discovers_windowless_web_inputs_placeholders_and_browser_omnibox() {
        let search = base_web_input();
        assert_eq!(
            evaluate_web_field(&search),
            WebFieldOutcome::Emit {
                role: "Edit",
                label: "Search".into(),
            }
        );

        // Placeholder fallback via UIA AriaProperties when HTML input omits aria-label.
        let placeholder_only = WebFieldInput {
            name: "",
            aria_properties: "readonly=false;placeholder=Rechercher sur YouTube;required=false",
            automation_id: "",
            ..base_web_input()
        };
        assert_eq!(
            evaluate_web_field(&placeholder_only),
            WebFieldOutcome::Emit {
                role: "Edit",
                label: "Rechercher sur YouTube".into(),
            }
        );

        // HelpText fallback for web ComboBox.
        let combo = WebFieldInput {
            role: WebFieldRole::ComboBox,
            aria_role: "combobox",
            name: "",
            help_text: "Filter by assignee",
            ..base_web_input()
        };
        assert_eq!(
            evaluate_web_field(&combo),
            WebFieldOutcome::Emit {
                role: "ComboBox",
                label: "Filter by assignee".into(),
            }
        );

        // Windowless browser toolbar omnibox outside Document subtree is discovered.
        let omnibox = WebFieldInput {
            in_document: false,
            class_name: "OmniboxViewViews",
            aria_role: "",
            name: "Address and search bar",
            automation_id: "view_1012",
            ..base_web_input()
        };
        assert_eq!(
            evaluate_web_field(&omnibox),
            WebFieldOutcome::Emit {
                role: "Edit",
                label: "Address and search bar".into(),
            }
        );
    }

    #[test]
    fn never_exposes_hwnd_backed_win32_edit_buffers_or_non_web_controls() {
        // Classic HWND-backed Win32 EDIT whose Name contains user buffer text.
        let win32_edit = WebFieldInput {
            in_document: false,
            has_native_hwnd: true,
            class_name: "Edit",
            aria_role: "",
            name: "Private user draft buffer",
            ..base_web_input()
        };
        assert_eq!(evaluate_web_field(&win32_edit), WebFieldOutcome::Skip);

        // Even inside a Document host (e.g. embedded OLE/Win32 child HWND), any
        // native HWND or RichEdit class is strictly skipped.
        let embedded_hwnd = WebFieldInput {
            in_document: true,
            has_native_hwnd: true,
            name: "Embedded Win32 buffer",
            ..base_web_input()
        };
        assert_eq!(evaluate_web_field(&embedded_hwnd), WebFieldOutcome::Skip);

        let richedit = WebFieldInput {
            has_native_hwnd: false,
            class_name: "RICHEDIT50W",
            name: "Document buffer",
            ..base_web_input()
        };
        assert_eq!(evaluate_web_field(&richedit), WebFieldOutcome::Skip);

        // Multi-line or overlong Name (defensive guard against buffer echo) is skipped.
        let multiline = WebFieldInput {
            name: "Line 1\nLine 2",
            ..base_web_input()
        };
        assert_eq!(evaluate_web_field(&multiline), WebFieldOutcome::Skip);

        // Non-document windowless desktop native Edit without web ARIA/omnibox role is skipped.
        let desktop_custom = WebFieldInput {
            in_document: false,
            class_name: "TextBox",
            aria_role: "",
            name: "Local buffer",
            ..base_web_input()
        };
        assert_eq!(evaluate_web_field(&desktop_custom), WebFieldOutcome::Skip);
    }

    #[test]
    fn password_and_sensitive_fields_fail_closed() {
        let pwd = WebFieldInput {
            is_password: true,
            name: "Account",
            ..base_web_input()
        };
        assert_eq!(evaluate_web_field(&pwd), WebFieldOutcome::Protected);

        let aria_pwd = WebFieldInput {
            aria_properties: "password=true",
            name: "Login",
            ..base_web_input()
        };
        assert_eq!(evaluate_web_field(&aria_pwd), WebFieldOutcome::Protected);

        for secret in ["Enter password", "Credit card number", "API key", "验证码"] {
            let field = WebFieldInput {
                name: secret,
                ..base_web_input()
            };
            assert_eq!(evaluate_web_field(&field), WebFieldOutcome::Protected);
        }

        // Short credential-adjacent field labels (PIN/CVV/OTP) are skipped from focusable fields.
        for token in ["Security PIN", "Card CVV", "Enter OTP"] {
            let field = WebFieldInput {
                name: token,
                ..base_web_input()
            };
            assert_eq!(evaluate_web_field(&field), WebFieldOutcome::Skip);
        }

        // Read-only web fields are skipped.
        let readonly = WebFieldInput {
            is_read_only: true,
            ..base_web_input()
        };
        assert_eq!(evaluate_web_field(&readonly), WebFieldOutcome::Skip);
    }
}
