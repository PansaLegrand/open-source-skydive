//! Local privacy veto. A role or label can only narrow the sharing grant.
//! Never read secure field contents or transmit the synthetic marker.
use crate::{UiElement, WindowInfo, WindowObservation};
pub const PRIVATE: &str = "Private surface detected. Finish privately, then select a clean window.";

pub(crate) fn marker(w: &WindowInfo) -> UiElement {
    UiElement {
        id: String::new(),
        role: "ProtectedSurface".into(),
        label: String::new(),
        bounds: w.bounds,
        enabled: false,
        value: None,
    }
}

/// Strip invisible format obfuscators (soft hyphen, CGJ, MVS) and fold
/// fullwidth ASCII (`！`..`～`) to standard ASCII so homoglyph or soft-hyphen
/// splitting (`D\u{00ad}elete`, `Ｄｅｌｅｔｅ`, `ｃｕｒｌ`) cannot bypass safety checks.
pub(crate) fn fold_unicode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\u{00ad}' | '\u{034f}' | '\u{180e}') {
            continue;
        }
        if ('\u{ff01}'..='\u{ff5e}').contains(&c) {
            if let Some(ascii) = char::from_u32(c as u32 - 0xfee0) {
                out.push(ascii);
                continue;
            }
        }
        if c == '\u{3000}' {
            out.push(' ');
            continue;
        }
        out.push(c);
    }
    out
}

fn contains_luhn_card_number(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let mut digits = Vec::with_capacity(19);
        let mut j = i;
        while j < bytes.len() {
            if bytes[j].is_ascii_digit() {
                digits.push(bytes[j] - b'0');
                j += 1;
                if digits.len() > 19 {
                    break;
                }
            } else if matches!(bytes[j], b' ' | b'-')
                && j + 1 < bytes.len()
                && bytes[j + 1].is_ascii_digit()
            {
                j += 1;
            } else {
                break;
            }
        }
        let trailing_alnum = j < bytes.len() && bytes[j].is_ascii_alphanumeric();
        if !trailing_alnum && (13..=19).contains(&digits.len()) && !digits.iter().all(|&d| d == 0) {
            let mut sum = 0u32;
            for (idx, &d) in digits.iter().rev().enumerate() {
                let mut val = u32::from(d);
                if idx % 2 == 1 {
                    val *= 2;
                    if val > 9 {
                        val -= 9;
                    }
                }
                sum += val;
            }
            if sum.is_multiple_of(10) {
                return true;
            }
        }
        i = j.max(i + 1);
    }
    false
}

/// Detect actual credential values, API tokens, private keys, or Luhn-valid
/// payment card numbers in text to be typed (`TextInput::parse`), while
/// allowing benign searches and prose mentioning topic words like `"password"`,
/// `"login"`, or `"payment methods"`.
pub fn contains_secret_payload(text: &str) -> bool {
    let folded = fold_unicode(text);
    let lower = folded.to_lowercase();
    if (lower.contains("-----begin ") && lower.contains("private key-----"))
        || contains_luhn_card_number(&folded)
    {
        return true;
    }
    for raw_tok in folded.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}'
            )
    }) {
        let tok = raw_tok
            .split_once('=')
            .map_or(raw_tok, |(_, rhs)| rhs)
            .trim_matches(|c: char| matches!(c, ':' | '.' | '`'));
        if (tok.starts_with("sk-") && tok.len() >= 12)
            || ((tok.starts_with("ghp_")
                || tok.starts_with("gho_")
                || tok.starts_with("github_pat_"))
                && tok.len() >= 16)
            || ((tok.starts_with("xoxb-")
                || tok.starts_with("xoxp-")
                || tok.starts_with("xoxa-")
                || tok.starts_with("xoxr-")
                || tok.starts_with("xoxs-"))
                && tok.len() >= 12)
            || (tok.starts_with("AKIA")
                && tok.len() >= 16
                && tok
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
            || (tok.starts_with("AIza") && tok.len() >= 20)
            || (tok.starts_with("eyJ")
                && tok.len() >= 24
                && tok.matches('.').count() == 2
                && tok
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        {
            return true;
        }
    }
    if let Some((_, after)) = lower.split_once("bearer ") {
        let bearer_tok = after.split_whitespace().next().unwrap_or("");
        if bearer_tok.len() >= 16
            && bearer_tok
                .chars()
                .any(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
        {
            return true;
        }
    }
    for key in [
        "password",
        "passcode",
        "passwort",
        "contraseña",
        "mot de passe",
        "api_key",
        "apikey",
        "api-key",
        "api key",
        "access_token",
        "access token",
        "secret_key",
        "secret key",
        "client_secret",
        "auth_token",
        "verification code",
        "one-time code",
        "one-time password",
        "otp",
        "totp",
        "pin",
        "cvv",
        "cvc",
        "密码",
        "口令",
        "密钥",
        "验证码",
    ] {
        let mut rest = lower.as_str();
        while let Some(pos) = rest.find(key) {
            let before_ok = pos == 0
                || !rest[..pos]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric);
            let after_key = &rest[pos + key.len()..];
            let after_boundary = !after_key.chars().next().is_some_and(char::is_alphanumeric);
            if before_ok && after_boundary {
                let trimmed = after_key.trim_start_matches(' ');
                let value_part = trimmed
                    .strip_prefix('=')
                    .or_else(|| trimmed.strip_prefix(':'))
                    .or_else(|| trimmed.strip_prefix("is "))
                    .or_else(|| trimmed.strip_prefix("est "))
                    .or_else(|| trimmed.strip_prefix("es "))
                    .or_else(|| trimmed.strip_prefix('：'));
                if let Some(val) = value_part {
                    let first_val = val.split_whitespace().next().unwrap_or("");
                    if !first_val.is_empty()
                        && !matches!(
                            first_val.trim_matches(|c: char| !c.is_alphanumeric()),
                            "required"
                                | "missing"
                                | "invalid"
                                | "expired"
                                | "reset"
                                | "changed"
                                | "empty"
                        )
                    {
                        return true;
                    }
                }
            }
            rest = &after_key[after_key.chars().next().map_or(0, char::len_utf8)..];
        }
    }
    false
}

pub fn sensitive(name: &str) -> bool {
    let key = fold_unicode(name)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>();
    [
        "password",
        "credential",
        "apikey",
        "accesstoken",
        "secretkey",
        "securitykey",
        "recoverycode",
        "onetimepassword",
        "authenticationcode",
        "currentpassword",
        "newpassword",
        "口令",
        "安全码",
        "密钥",
        "信用卡号",
        "kartennummer",
        "passwort",
        "contraseña",
        "passcode",
        "twofactor",
        "2fa",
        "onetimecode",
        "verificationcode",
        "securitycode",
        "authenticator",
        "signincode",
        "banking",
        "bankaccount",
        "creditcard",
        "debitcard",
        "paymentmethod",
        "paymentdetails",
        "cardnumber",
        "motdepasse",
        "codedevérification",
        "cartebancaire",
        "密码",
        "验证码",
        "支付方式",
        "银行账户",
        "银行卡",
        "信用卡",
    ]
    .iter()
    .any(|term| key.contains(term))
}
pub(crate) fn sensitive_field(label: &str) -> bool {
    sensitive(label)
        || label.split(|c: char| !c.is_alphanumeric()).any(|word| {
            matches!(
                word.to_ascii_lowercase().as_str(),
                "pin"
                    | "cvv"
                    | "cvc"
                    | "otp"
                    | "totp"
                    | "passkey"
                    | "password"
                    | "pwd"
                    | "ccnumber"
                    | "iban"
                    | "2fa"
            )
        })
}

/// System security, authentication, password-manager, and Gatekeeper agent
/// processes that must never be observed, adopted after focus switches, or
/// targeted by synthetic input (`ADOPT_NEVER`).
pub fn blocked_system_owner(app_name: &str) -> bool {
    let squashed: String = app_name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if squashed.is_empty() {
        return false;
    }
    matches!(
        squashed.as_str(),
        "securityagent"
            | "localauthentication"
            | "localauthenticationuiagent"
            | "coreservicesuiagent"
            | "usernotificationcenter"
            | "keychainaccess"
            | "passwords"
    ) || [
        "1password",
        "bitwarden",
        "keepassxc",
        "keepass",
        "dashlane",
        "lastpass",
        "protonpass",
    ]
    .iter()
    .any(|vault| squashed.starts_with(vault))
}

/// Inspect field metadata before retrieving a value, even if an application
/// advertises a custom credential widget as an ordinary editable text box.
pub(crate) fn editable_context(window: &WindowInfo, labels: &[&str]) -> bool {
    !blocked_system_owner(&window.app_name)
        && !sensitive(&window.title)
        && !labels.iter().any(|label| sensitive_field(label))
}
impl WindowObservation {
    pub fn check_disclosure(&self) -> Result<(), &'static str> {
        if blocked_system_owner(&self.window.app_name)
            || sensitive(&self.window.title)
            || self.elements.iter().any(|e| {
                matches!(e.role.as_str(), "ProtectedSurface" | "AXSecureTextField")
                    || sensitive(&e.label)
            })
        {
            Err(PRIVATE)
        } else {
            Ok(())
        }
    }
}
#[cfg(test)]
#[test]
fn a_secret_field_or_financial_view_vetoes_the_whole_observation() {
    for name in [
        "PASSWORD",
        "One-time code",
        "2FA",
        "Banking",
        "Credit card",
        "access_token",
        "API Key",
        "one-time password",
        "验证码",
        "Mot de passe",
    ] {
        assert!(sensitive(name));
    }
    assert!(!sensitive("Export PDF"));
    let mut w = WindowInfo {
        id: 1,
        pid: 2,
        title: "Draft".into(),
        app_name: "Browser".into(),
        bounds: crate::Rect {
            x: 0.,
            y: 0.,
            width: 640.,
            height: 400.,
        },
        is_focused: true,
    };
    for metadata in [
        "OTP",
        "account PIN",
        "Card CVV",
        "access_token",
        "密码",
        "Mot de passe",
        "verification code",
    ] {
        assert!(!editable_context(&w, &[metadata]));
    }
    assert!(editable_context(&w, &["Compose body", "AXTextArea"]));
    w.title = "Banking".into();
    assert!(!editable_context(&w, &["Text"]));
    for owner in [
        "SecurityAgent",
        "CoreServicesUIAgent",
        "1Password",
        "Bitwarden",
        "Keychain Access",
        "Passwords",
    ] {
        assert!(blocked_system_owner(owner), "{owner}");
    }
    assert!(!blocked_system_owner("TextEdit"));
}
