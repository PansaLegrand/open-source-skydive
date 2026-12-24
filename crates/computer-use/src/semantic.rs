//! Bounded OS actions. The planner and the renderer never hold a permit.
use crate::{InputActuator, Rect, UiElement, WindowInfo};
use skydive_controller::ActionPermit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKind {
    /// A boolean toggle candidate.
    Toggle,
    /// A single-selection candidate.
    Select,
}

/// Classifies UI shape only. The native driver separately authorizes specific effects.
/// Arbitrary push buttons, links, menu items, and text inputs are excluded.
pub fn control_kind(role: &str) -> Option<ControlKind> {
    match role {
        "AXCheckBox" | "AXDisclosureTriangle" | "CheckBox" => Some(ControlKind::Toggle),
        "AXRadioButton" | "AXTab" | "AXTabButton" | "RadioButton" | "TabItem" => {
            Some(ControlKind::Select)
        }
        _ => None,
    }
}

/// Preliminary shape check only. This must never authorize an operation.
pub fn has_binary_control_shape(el: &UiElement) -> bool {
    el.enabled
        && el.bounds.is_valid()
        && !el.id.is_empty()
        && !el.label.trim().is_empty()
        && control_kind(&el.role).is_some()
}

#[derive(Clone, Debug, PartialEq)]
pub enum SemanticOp {
    Edit(crate::buffer::Edit),
    Press(UiElement),
    FocusField(UiElement),
    PressKey(crate::keys::KeyPress),
    TypeText(crate::input::TextInput),
    ClickPoint(crate::input::PointClick),
    RightClickPoint(crate::input::RightClick),
    DragPoint(crate::input::PointDrag),
    Scroll(crate::Scroll),
    SelectRow {
        name: String,
        bounds: Rect,
        binding: u64,
    },
    Resize {
        width: u32,
    },
    InvokeElement {
        element_id: String,
        role: String,
        label: String,
        bounds: Rect,
        before_state: i64,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticAction {
    pub window: WindowInfo,
    pub op: SemanticOp,
}

// Match the host's native width contract. AX allows a small inverse in
// points. Windows operates on 80-pixel steps within a supported work area.
pub(crate) fn allowed_size(before: Rect, width: u32) -> bool {
    if !before.is_valid() || !(320..=4096).contains(&width) {
        return false;
    }
    let delta = (f64::from(width) - before.width).abs();
    if cfg!(target_os = "macos") {
        (1.0..=256.0).contains(&delta)
    } else {
        (320.0..=4096.0).contains(&before.width) && delta == 80.0
    }
}

// Narrow the *effect* by semantic role first, then apply token-level
// consequential-action vetoes so benign labels like "Accessibility",
// "Sort Order", or "Saved Views" are never blocked by substring collisions.
pub(crate) fn eligible_binary_control(role: &str, label: &str) -> bool {
    control_kind(role).is_some() && safe_control_label(label)
}

fn collapse_single_char_runs(words: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut run = String::new();
    for w in words {
        if w.chars().count() == 1 {
            run.push_str(w);
        } else {
            if run.chars().count() > 1 {
                out.push(std::mem::take(&mut run));
            } else {
                run.clear();
            }
        }
    }
    if run.chars().count() > 1 {
        out.push(run);
    }
    out
}

pub(crate) fn safe_control_label(label: &str) -> bool {
    if label.trim().is_empty()
        || label.len() > 192
        || label.chars().any(|c| {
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
        return false;
    }
    let folded = crate::privacy::fold_unicode(label);
    let lower = folded.to_lowercase();
    let words: Vec<String> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    if words.is_empty() {
        return false;
    }
    if [
        "提交", "付款", "确认", "购买", "移除", "发送", "删除", "支付", "发布", "共享", "分享",
        "密码", "登录", "授权",
    ]
    .iter()
    .any(|cjk| lower.contains(cjk))
    {
        return false;
    }
    let collapsed = collapse_single_char_runs(&words);
    let has_word =
        |target: &str| words.iter().any(|w| w == target) || collapsed.iter().any(|w| w == target);
    let has_pair = |a: &str, b: &str| words.windows(2).any(|pair| pair[0] == a && pair[1] == b);
    let is_signature_commit = words == ["sign"]
        || (has_word("adopt") && has_word("sign"))
        || has_pair("sign", "document")
        || has_pair("sign", "here");
    !is_signature_commit
        && ![
            "send",
            "resend",
            "post",
            "save",
            "checkout",
            "confirm",
            "donate",
            "grant",
            "allow",
            "discard",
            "uninstall",
            "envoyer",
            "soumettre",
            "supprimer",
            "partager",
            "publier",
            "payer",
            "acheter",
            "signer",
            "connexion",
            "enviar",
            "eliminar",
            "pagar",
            "comprar",
            "firmar",
            "contraseña",
            "senden",
            "löschen",
            "anmelden",
            "abmelden",
            "unterschreiben",
            "bezahlen",
            "kaufen",
            "passwort",
            "submit",
            "delete",
            "remove",
            "erase",
            "pay",
            "payment",
            "buy",
            "purchase",
            "publish",
            "share",
            "password",
            "passcode",
            "signin",
            "login",
            "authenticate",
            "authorize",
            "approve",
            "permission",
            "access",
            "transfer",
            "overwrite",
            "invite",
            "logout",
            "install",
        ]
        .iter()
        .any(|word| has_word(word))
        && !has_pair("sign", "in")
        && !has_pair("sign", "out")
        && !has_pair("log", "in")
        && !has_pair("log", "out")
        && !has_pair("se", "connecter")
        && !has_pair("iniciar", "sesión")
        && !has_pair("iniciar", "sesion")
        && !has_pair("place", "order")
}

/// True when a button label unambiguously backs out of or dismisses a dialog
/// without committing any destructive, financial, or credential side effect.
pub(crate) fn backs_out_label(label: &str) -> bool {
    let clean: String = crate::privacy::fold_unicode(label)
        .trim()
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    matches!(
        clean.as_str(),
        "cancel"
            | "close"
            | "back"
            | "no"
            | "not now"
            | "later"
            | "maybe later"
            | "no thanks"
            | "remind me later"
            | "got it"
            | "never mind"
            | "dismiss"
            | "go back"
            | "annuler"
            | "fermer"
            | "abbrechen"
            | "schließen"
            | "cancelar"
            | "cerrar"
            | "取消"
            | "关闭"
            | "返回"
    )
}

/// True when the title or static body text of an enclosing `AXSheet` / `AXDialog`
/// / ARIA `alertdialog` describes an irreversible, financial, or credential
/// operation, so neutral buttons like `"OK"` or `"Yes"` inside it inherit
/// consequential Tier-2 risk while `"Cancel"` (`backs_out_label`) remains safe.
pub(crate) fn dialog_text_is_consequential(text: &str) -> bool {
    let folded = crate::privacy::fold_unicode(text);
    if folded.trim().is_empty() {
        return false;
    }
    if crate::privacy::sensitive(&folded) {
        return true;
    }
    let lower = folded.to_lowercase();
    if [
        "删除",
        "移除",
        "无法撤销",
        "不可恢复",
        "付款",
        "支付",
        "购买",
        "发送",
        "密码",
        "授权",
    ]
    .iter()
    .any(|cjk| lower.contains(cjk))
    {
        return true;
    }
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has_word = |target: &str| words.contains(&target);
    let has_pair = |a: &str, b: &str| words.windows(2).any(|p| p[0] == a && p[1] == b);
    [
        "delete",
        "deleting",
        "remove",
        "erase",
        "permanently",
        "irreversible",
        "undone",
        "uninstall",
        "overwrite",
        "replace",
        "pay",
        "payment",
        "purchase",
        "subscribe",
        "checkout",
        "donate",
        "transfer",
        "password",
        "passcode",
        "authenticate",
        "authorize",
        "supprimer",
        "effacer",
        "payer",
        "eliminar",
        "borrar",
        "pagar",
        "löschen",
    ]
    .iter()
    .any(|w| has_word(w))
        || (has_word("send")
            && [
                "message",
                "messages",
                "email",
                "mail",
                "recipients",
                "invite",
                "money",
            ]
            .iter()
            .any(|t| has_word(t)))
        || has_pair("sign", "in")
        || has_pair("log", "in")
        || has_pair("place", "order")
        || has_pair("empty", "trash")
        || has_pair("grant", "access")
}

impl skydive_controller::ActionPolicy for SemanticAction {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        match &self.op {
            SemanticOp::Edit(edit) if !edit.allowed(&self.window) => {
                skydive_controller::RiskTier::Consequential
            }
            SemanticOp::Press(el) if !crate::press::eligible(el) => {
                skydive_controller::RiskTier::Consequential
            }
            SemanticOp::FocusField(el) if !crate::input::focusable_field(el) => {
                skydive_controller::RiskTier::Consequential
            }
            SemanticOp::PressKey(chord)
                if crate::keys::KeyPress::parse(&chord.key, &chord.modifiers).is_err() =>
            {
                skydive_controller::RiskTier::Consequential
            }
            SemanticOp::TypeText(input)
                if crate::input::TextInput::parse(&input.text, input.submit).is_err() =>
            {
                skydive_controller::RiskTier::Consequential
            }
            SemanticOp::ClickPoint(click)
                if crate::input::PointClick::parse(click.x, click.y, click.double_click)
                    .is_err() =>
            {
                skydive_controller::RiskTier::Consequential
            }
            SemanticOp::RightClickPoint(click)
                if crate::input::RightClick::parse(click.x, click.y).is_err() =>
            {
                skydive_controller::RiskTier::Consequential
            }
            SemanticOp::DragPoint(drag)
                if crate::input::PointDrag::parse(
                    drag.from_x,
                    drag.from_y,
                    drag.to_x,
                    drag.to_y,
                )
                .is_err() =>
            {
                skydive_controller::RiskTier::Consequential
            }
            SemanticOp::Scroll(op) if op.next().is_none() => {
                skydive_controller::RiskTier::Consequential
            }
            SemanticOp::InvokeElement {
                role,
                label,
                element_id,
                bounds,
                before_state,
            } if !eligible_binary_control(role, label)
                || element_id.is_empty()
                || !bounds.is_valid()
                || !matches!(before_state, 0 | 1) =>
            {
                skydive_controller::RiskTier::Consequential
            }
            _ => skydive_controller::RiskTier::Bounded,
        }
    }
}

pub struct SemanticDriver<F>(pub F);
impl<F: Fn() -> bool> InputActuator for SemanticDriver<F> {
    type Op = SemanticAction;
    type Receipt = Result<Option<u64>, &'static str>;
    fn execute(&mut self, permit: ActionPermit<Self::Op>) -> Self::Receipt {
        #[cfg(target_os = "macos")]
        {
            crate::macos::execute_semantic(permit, &self.0)
        }
        #[cfg(target_os = "windows")]
        {
            crate::windows::execute_semantic(permit, &self.0)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = permit;
            Err("Native Assist is unavailable on this platform.")
        }
    }
}

pub fn review_row(window: &WindowInfo, name: &str) -> Result<(Rect, u64), &'static str> {
    review_choices(window, &[name])?
        .pop()
        .ok_or("Row selection unavailable.")
}
/// Resolve all proposed file names against one native list scan. Reading a
/// separate snapshot per option could combine unrelated folder states.
pub fn review_choices(
    window: &WindowInfo,
    names: &[&str],
) -> Result<Vec<(Rect, u64)>, &'static str> {
    if !(1..=4).contains(&names.len()) {
        return Err("Expected one to four visible files.");
    }
    #[cfg(target_os = "macos")]
    {
        crate::macos::review_choices(window, names)
    }
    #[cfg(windows)]
    {
        crate::windows::explorer::review_choices(window, names)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (window, names);
        Err("Row selection unavailable.")
    }
}
pub fn review_rows(window: &WindowInfo) -> Result<Vec<(String, Rect)>, &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::review_rows(window)
    }
    #[cfg(windows)]
    {
        crate::windows::explorer::rows(window, false)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = window;
        Err("Row lookup unavailable.")
    }
}
/// One native scan for a local row guide. File identity never enters a mark or prompt.
pub struct TrackedRow {
    pub visible: Vec<(String, Rect)>,
    pub bounds: Rect,
    pub binding: u64,
}

pub fn tracked_row(window: &WindowInfo, name: &str) -> Result<TrackedRow, &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::tracked_row(window, name)
    }
    #[cfg(windows)]
    {
        crate::windows::explorer::tracked(window, name)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (window, name);
        Err("Row tracking unavailable.")
    }
}

pub fn row_target(window: &WindowInfo, name: &str) -> Result<(Rect, u64), &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::row_target(window, name)
    }
    #[cfg(windows)]
    {
        crate::windows::explorer::target(window, name, true)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (window, name);
        Err("Row selection unavailable.")
    }
}
pub fn visible_rows(window: &WindowInfo) -> Result<Vec<(String, Rect)>, &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::visible_rows(window)
    }
    #[cfg(windows)]
    {
        crate::windows::explorer::rows(window, true)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = window;
        Err("Row lookup unavailable.")
    }
}
pub fn visible_controls(window: &WindowInfo) -> Result<Vec<(UiElement, i64)>, &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::visible_controls(window)
    }
    #[cfg(target_os = "windows")]
    {
        crate::windows::uia::tabs(window, true)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = window;
        Err("Control lookup unavailable.")
    }
}
/// Read-only preflight for a Guide hint. Reuse the same identity and complete
/// scan rules as Assist, without requiring the user to leave the launcher.
pub fn review_control(
    window: &WindowInfo,
    element_id: &str,
) -> Result<(UiElement, i64), &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::review_control(window, element_id)
    }
    #[cfg(target_os = "windows")]
    {
        crate::windows::uia::tabs(window, false)?
            .into_iter()
            .find(|(el, _)| el.id == element_id)
            .ok_or("Tab changed.")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (window, element_id);
        Err("Control lookup unavailable.")
    }
}

pub fn control_target(
    window: &WindowInfo,
    element_id: &str,
) -> Result<(UiElement, i64), &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::control_target(window, element_id)
    }
    #[cfg(target_os = "windows")]
    {
        crate::windows::uia::tabs(window, true)?
            .into_iter()
            .find(|(el, _)| el.id == element_id)
            .ok_or("Tab changed.")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (window, element_id);
        Err("Control lookup unavailable.")
    }
}
pub fn physical_input_age_ms() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::physical_input_age_ms()
    }
    #[cfg(target_os = "windows")]
    {
        crate::windows::physical_input_age_ms()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

/// Prevent a replacement at the same screen location from inheriting the
/// reference seen by the planner. Only Explorer rows use these opaque IDs.
pub fn row_binding_matches(_w: &WindowInfo, id: &str, _binding: u64) -> bool {
    #[cfg(windows)]
    {
        !id.starts_with("file:") || crate::file_rows::matches(_w, id, _binding)
    }
    #[cfg(not(windows))]
    {
        !id.starts_with("file:")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(role: &str, enabled: bool) -> UiElement {
        UiElement {
            id: "ax:0123456789abcdef".into(),
            role: role.into(),
            label: "Wrap to Page".into(),
            value: None,
            bounds: Rect {
                x: 20.0,
                y: 30.0,
                width: 120.0,
                height: 24.0,
            },
            enabled,
        }
    }

    #[test]
    fn resize_bounds_follow_the_local_driver_in_both_directions() {
        let before = Rect {
            x: -400.,
            y: 0.,
            width: 400.,
            height: 300.,
        };
        assert!(allowed_size(before, 320));
        assert!(allowed_size(before, 480));
        assert_eq!(allowed_size(before, 401), cfg!(target_os = "macos"));
        assert_eq!(allowed_size(before, 656), cfg!(target_os = "macos"));
        for width in [319, 400, 657, u32::MAX] {
            assert!(!allowed_size(before, width));
        }
        assert!(!allowed_size(
            Rect {
                height: f64::NAN,
                ..before
            },
            480
        ));
        let upper = Rect {
            width: 4016.,
            ..before
        };
        assert!(allowed_size(upper, 4096));
        assert!(!allowed_size(upper, 4097));
    }

    #[test]
    fn an_unverified_file_id_cannot_be_used_as_a_regular_accessibility_row() {
        let w = WindowInfo {
            id: 12,
            pid: 31,
            app_name: "Reports".into(),
            title: "Reports".into(),
            bounds: sample("AXRow", true).bounds,
            is_focused: true,
        };
        assert!(row_binding_matches(&w, "ax:0.1", 8));
        assert!(!row_binding_matches(&w, "file:unverified", 8));
    }

    #[test]
    fn consequential_lookalikes_cannot_acquire_a_permit() {
        use skydive_controller::{ActionPolicy, RiskTier};
        for (role, label) in [
            ("AXButton", "Next"),
            ("AXSecureTextField", "Name"),
            ("AXTab", "S e n d"),
            ("TabItem", "Delete"),
            ("AXTab", "Pay now"),
            ("AXRadioButton", "Publish"),
            ("AXDisclosureTriangle", "Share"),
            ("AXTab", "Password"),
            ("TabItem", "Sign in"),
            ("AXCheckBox", "Allow"),
            ("AXCheckBox", "Grant access"),
        ] {
            let bounds = sample(role, true).bounds;
            let action = SemanticAction {
                window: WindowInfo {
                    id: 1,
                    pid: 2,
                    app_name: "Test".into(),
                    title: "Test".into(),
                    bounds,
                    is_focused: true,
                },
                op: SemanticOp::InvokeElement {
                    element_id: "a".into(),
                    role: role.into(),
                    label: label.into(),
                    bounds,
                    before_state: 0,
                },
            };
            assert_eq!(
                action.risk_tier(),
                RiskTier::Consequential,
                "{role} {label}"
            );
        }
        assert!(eligible_binary_control("TabItem", "General"));
        assert!(eligible_binary_control("TabItem", "Accessibility"));
        assert!(eligible_binary_control("AXCheckBox", "Show details"));
        assert!(eligible_binary_control("CheckBox", "Wrap to Page"));
        assert!(eligible_binary_control("AXRadioButton", "Sort Order"));

        let win = WindowInfo {
            id: 1,
            pid: 2,
            app_name: "Test".into(),
            title: "Test".into(),
            bounds: sample("AXButton", true).bounds,
            is_focused: true,
        };
        for invalid in [
            SemanticOp::TypeText(crate::input::TextInput {
                text: "my password is secret".into(),
                submit: false,
            }),
            SemanticOp::TypeText(crate::input::TextInput {
                text: "tab\there".into(),
                submit: false,
            }),
            SemanticOp::FocusField(UiElement {
                label: "Password".into(),
                ..sample("AXTextField", true)
            }),
            SemanticOp::FocusField(sample("AXSecureTextField", true)),
            SemanticOp::ClickPoint(crate::input::PointClick {
                x: 0,
                y: 500,
                double_click: false,
            }),
            SemanticOp::ClickPoint(crate::input::PointClick {
                x: 500,
                y: 1000,
                double_click: true,
            }),
            SemanticOp::RightClickPoint(crate::input::RightClick { x: 0, y: 400 }),
            SemanticOp::DragPoint(crate::input::PointDrag {
                from_x: 300,
                from_y: 300,
                to_x: 300,
                to_y: 300,
            }),
        ] {
            let action = SemanticAction {
                window: win.clone(),
                op: invalid,
            };
            assert_eq!(action.risk_tier(), RiskTier::Consequential);
        }
        let valid_type = SemanticAction {
            window: win.clone(),
            op: SemanticOp::TypeText(crate::input::TextInput::parse("hello", true).unwrap()),
        };
        assert_eq!(valid_type.risk_tier(), RiskTier::Bounded);
        let valid_click = SemanticAction {
            window: win.clone(),
            op: SemanticOp::ClickPoint(crate::input::PointClick::parse(500, 400, false).unwrap()),
        };
        assert_eq!(valid_click.risk_tier(), RiskTier::Bounded);
        let valid_rclick = SemanticAction {
            window: win.clone(),
            op: SemanticOp::RightClickPoint(crate::input::RightClick::parse(500, 400).unwrap()),
        };
        assert_eq!(valid_rclick.risk_tier(), RiskTier::Bounded);
        let valid_drag = SemanticAction {
            window: win,
            op: SemanticOp::DragPoint(crate::input::PointDrag::parse(200, 300, 600, 300).unwrap()),
        };
        assert_eq!(valid_drag.risk_tier(), RiskTier::Bounded);
    }

    #[test]
    fn candidate_roles_exclude_arbitrary_buttons_and_inputs() {
        for role in ["AXCheckBox", "AXDisclosureTriangle", "CheckBox"] {
            assert_eq!(control_kind(role), Some(ControlKind::Toggle));
            assert!(has_binary_control_shape(&sample(role, true)));
            assert!(!has_binary_control_shape(&sample(role, false)));
        }
        for role in [
            "AXRadioButton",
            "AXTab",
            "AXTabButton",
            "RadioButton",
            "TabItem",
        ] {
            assert_eq!(control_kind(role), Some(ControlKind::Select));
            assert!(has_binary_control_shape(&sample(role, true)));
        }
        for blocked in [
            "AXButton",
            "AXMenuItem",
            "AXLink",
            "AXTextField",
            "AXSecureTextField",
            "AXRow",
            "Button",
            "MenuItem",
        ] {
            assert_eq!(control_kind(blocked), None);
            assert!(!has_binary_control_shape(&sample(blocked, true)));
        }
    }

    #[test]
    fn enclosing_dialog_risk_inherits_onto_ok_but_leaves_cancel_safe() {
        assert!(dialog_text_is_consequential(
            "Delete “Report 12”? This action cannot be undone."
        ));
        assert!(dialog_text_is_consequential(
            "Confirm payment of $49.00 to Acme?"
        ));
        assert!(!dialog_text_is_consequential(
            "Filter options: choose sort order and layout."
        ));
        assert!(backs_out_label("Cancel"));
        assert!(backs_out_label("Not Now"));
        assert!(backs_out_label("取消"));
        assert!(!backs_out_label("OK"));
        assert!(!backs_out_label("Yes"));
        assert!(!backs_out_label("Continue"));
    }
}
