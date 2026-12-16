//! A local list filter and a single viewport move. The driver exposes only
//! disposable, non-submitting fields, never a selector, URL or arbitrary key.
use super::*;
use serde::Serialize;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Viewport {
    pub filter_id: String,
    pub query: String,
    pub offset: u32,
    pub next: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum ListTool {
    Filter { element_id: String, text: String },
    ScrollDown,
}

impl skydive_controller::ActionPolicy for ListTool {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        match self {
            Self::Filter { .. } | Self::ScrollDown => skydive_controller::RiskTier::Bounded,
        }
    }
}

impl ListTool {
    pub fn available(&self, source: &Page) -> bool {
        let Some(view) = source.viewport.as_ref() else {
            return false;
        };
        if source.document == 0
            || source.tab == 0
            || source.revision == 0
            || view.filter_id.is_empty()
            || view.filter_id.len() > 96
            || view.filter_id.chars().any(char::is_control)
        {
            return false;
        }
        match self {
            Self::Filter { element_id, text } => {
                view.query.is_empty()
                    && element_id == &view.filter_id
                    && text.trim() == text
                    && !text.is_empty()
                    && text.len() <= 96
                    && !text.chars().any(char::is_control)
            }
            Self::ScrollDown => view
                .next
                .is_some_and(|next| next > view.offset && next - view.offset <= 2048),
        }
    }

    /// Check the complete original observation before issuing. The caller
    /// supplies a new observation after the input, never an acknowledgement.
    pub fn apply(
        self,
        c: &mut Controller,
        turn: u64,
        source: &Page,
        fresh: &Page,
        current: impl Fn() -> bool,
        send: impl FnOnce(ActionPermit<Self>) -> Option<Page>,
    ) -> Result<Page, Decision> {
        if !self.available(source) || source != fresh {
            return Err(Decision::Refresh);
        }
        if !current() {
            return Err(Decision::Cancelled);
        }
        let old = source.viewport.as_ref().ok_or(Decision::Refresh)?;
        let ticket = c
            .arm_action(turn, Mode::Act, source.view(), 1, self.clone())
            .ok_or(Decision::Pending)?;
        if !current() {
            c.cancel_through(turn);
            return Err(Decision::Cancelled);
        }
        let permit = c.authorize(ticket, fresh.view())?;
        let after = send(permit);
        let evidence = after.as_ref().filter(|p| {
            p.tab == source.tab && p.document == source.document && p.revision > source.revision
        });
        let observed = evidence
            .and_then(|p| p.viewport.as_ref())
            .filter(|v| v.filter_id == old.filter_id)
            .map(|v| {
                u64::from(match &self {
                    Self::Filter { text, .. } => v.query == *text && v.offset == old.offset,
                    Self::ScrollDown => Some(v.offset) == old.next && v.query == old.query,
                })
            });
        let decision = c.observe(turn, evidence.map_or(source.view(), Page::view), observed);
        if decision != Decision::Verified {
            return Err(decision);
        }
        if !current() {
            return Err(Decision::Cancelled);
        }
        after.ok_or(Decision::Unknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    fn page() -> Page {
        Page {
            tab: 1,
            document: 1,
            revision: 1,
            links: Vec::new(),
            viewport: Some(Viewport {
                filter_id: "f".into(),
                query: String::new(),
                offset: 0,
                next: Some(400),
            }),
        }
    }
    fn filter() -> ListTool {
        ListTool::Filter {
            element_id: "f".into(),
            text: "sales".into(),
        }
    }
    #[test]
    fn list_input_requires_fresh_target_and_readback_and_stop_wins() {
        for mode in 0..10 {
            let mut c = Controller::default();
            let source = page();
            let mut fresh = source.clone();
            let mut after = source.clone();
            after.revision += 1;
            after.viewport.as_mut().unwrap().query = "sales".into();
            let active = Cell::new(true);
            match mode {
                0 => fresh.revision += 1,
                1 => fresh.tab += 1,
                2 => active.set(false),
                3 => after.document += 1,
                4 => after.viewport.as_mut().unwrap().query.clear(),
                5 => after.revision -= 1,
                6 => after.viewport.as_mut().unwrap().filter_id = "other".into(),
                _ => (),
            }
            let mut calls = 0;
            let result = filter().apply(
                &mut c,
                1,
                &source,
                &fresh,
                || active.get(),
                |permit| {
                    calls += 1;
                    assert_eq!(permit.into_operation(), filter());
                    if mode == 8 {
                        active.set(false);
                    }
                    (mode != 7).then_some(after)
                },
            );
            assert_eq!(calls, usize::from(mode >= 3));
            assert_eq!(result.is_ok(), mode == 9);
            if matches!(mode, 3 | 5 | 6 | 7) {
                assert_eq!(result, Err(Decision::Unknown));
                assert_eq!(
                    filter().apply(&mut c, 2, &source, &fresh, || true, |_| panic!()),
                    Err(Decision::Pending)
                );
            }
        }
    }
    #[test]
    fn bounded_scroll_and_non_submitting_filter_cannot_expand_scope() {
        let source = page();
        for text in ["", "x\n", "\t", "a\rb"] {
            assert!(!ListTool::Filter {
                element_id: "f".into(),
                text: text.into()
            }
            .available(&source));
        }
        assert!(!ListTool::Filter {
            element_id: "other".into(),
            text: "sales".into()
        }
        .available(&source));
        let mut after = source.clone();
        after.revision += 1;
        after.viewport.as_mut().unwrap().offset = 400;
        let result = ListTool::ScrollDown
            .apply(
                &mut Controller::default(),
                1,
                &source,
                &source,
                || true,
                |_| Some(after),
            )
            .unwrap();
        assert!(!ListTool::ScrollDown.available(&result));
    }
}
