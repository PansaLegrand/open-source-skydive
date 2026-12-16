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
fn sensitive(name: &str) -> bool {
    let key = name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>();
    [
        "password",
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
        "验证码",
        "Mot de passe",
    ] {
        assert!(sensitive(name));
    }
    assert!(!sensitive("Export PDF"));
}
