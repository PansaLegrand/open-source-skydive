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
pub(crate) fn sensitive(name: &str) -> bool {
    let key = name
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
/// Inspect field metadata before retrieving a value, even if an application
/// advertises a custom credential widget as an ordinary editable text box.
pub(crate) fn editable_context(window: &WindowInfo, labels: &[&str]) -> bool {
    !sensitive(&window.title)
        && !labels.iter().any(|label| {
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
        })
}
impl WindowObservation {
    pub fn check_disclosure(&self) -> Result<(), &'static str> {
        if sensitive(&self.window.title)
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
}
