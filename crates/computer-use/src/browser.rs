//! Host-bound navigation for isolated browsers. The driver supplies opaque,
//! allowlisted destinations. The planner receives only element IDs and labels.
mod list;
pub mod search;
pub use list::{ListTool, Viewport};
use serde::Deserialize;
use skydive_controller::{ActionPermit, Armed, Controller, Decision, Mode, View};
use std::collections::HashSet;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub id: String,
    pub label: String,
    pub destination: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub tab: u64,
    pub revision: u64,
    pub document: u64,
    #[serde(default)]
    pub viewport: Option<Viewport>,
    pub links: Vec<Link>,
}

pub struct Review {
    turn: u64,
    page: Page,
    ticket: Armed<Link>,
}

impl skydive_controller::ActionPolicy for Link {
    fn risk_tier(&self) -> skydive_controller::RiskTier {
        skydive_controller::RiskTier::Bounded
    }
}

impl Page {
    pub fn resolve(&self, id: &str) -> Option<&Link> {
        let mut seen = HashSet::new();
        if self.tab == 0
            || self.document == 0
            || self.revision == 0
            || self.links.len() > 100
            || self.links.iter().any(|l| {
                l.id.is_empty()
                    || l.id.len() > 96
                    || l.id.chars().any(char::is_control)
                    || l.label.trim().is_empty()
                    || l.label.len() > 512
                    || l.label.chars().any(char::is_control)
                    || l.destination == 0
                    || l.destination == self.document
                    || !seen.insert(&l.id)
            })
        {
            return None;
        }
        self.links.iter().find(|l| l.id == id)
    }

    fn view(&self) -> View {
        View {
            window: self.tab,
            revision: self.revision,
            target: self.document,
        }
    }

    /// Call only after the host has approved the named destination.
    pub fn arm(&self, controller: &mut Controller, turn: u64, id: &str) -> Option<Review> {
        let link = self.resolve(id)?;
        let ticket =
            controller.arm_action(turn, Mode::Act, self.view(), link.destination, link.clone())?;
        Some(Review {
            turn,
            page: self.clone(),
            ticket,
        })
    }
}

impl Review {
    pub fn authorize(
        self,
        controller: &mut Controller,
        fresh: &Page,
    ) -> Result<ActionPermit<Link>, Decision> {
        if &self.page != fresh {
            controller.cancel_through(self.turn);
            return Err(Decision::Refresh);
        }
        controller.authorize(self.ticket, fresh.view())
    }
}

/// A receipt retains the original source view, even after navigation.
pub struct Receipt {
    turn: u64,
    source: View,
}
impl Receipt {
    pub fn dispatch(permit: ActionPermit<Link>, send: impl FnOnce(Link)) -> Self {
        let receipt = Self {
            turn: permit.id(),
            source: permit.view(),
        };
        send(permit.into_operation());
        receipt
    }

    pub fn settle(self, controller: &mut Controller, after: Option<&Page>) -> Decision {
        let valid = after.filter(|p| {
            p.tab == self.source.window && p.revision > self.source.revision && p.document != 0
        });
        let view = View {
            revision: valid.map_or(self.source.revision, |p| p.revision),
            ..self.source
        };
        controller.observe(self.turn, view, valid.map(|p| p.document))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn index() -> Page {
        Page {
            tab: 1,
            revision: 1,
            document: 4,
            viewport: None,
            links: vec![Link {
                id: "link-1".into(),
                label: "Reports".into(),
                destination: 8,
            }],
        }
    }
    #[test]
    fn review_rejects_changed_target_duplicate_ids_and_late_stop() {
        let page = index();
        let mut dup = page.clone();
        dup.links.push(dup.links[0].clone());
        assert!(dup.resolve("link-1").is_none());
        assert!(page.resolve("Reports").is_none());
        for mode in 0..5 {
            let mut c = Controller::default();
            let r = page.arm(&mut c, 1, "link-1").unwrap();
            let mut fresh = page.clone();
            match mode {
                0 => fresh.links[0].destination = 9,
                1 => fresh.links[0].label = "Other".into(),
                2 => fresh.tab = 8,
                3 => fresh.revision += 1,
                _ => {
                    c.cancel_through(1);
                }
            }
            assert!(r.authorize(&mut c, &fresh).is_err());
            assert_eq!(c.state(), skydive_controller::ControllerState::Idle);
        }
    }

    #[test]
    fn browser_receipt_requires_fresh_same_tab_destination() {
        let page = index();
        for mode in 0..5 {
            let mut c = Controller::default();
            let permit = page
                .arm(&mut c, 1, "link-1")
                .unwrap()
                .authorize(&mut c, &page)
                .unwrap();
            let mut count = 0;
            let receipt = Receipt::dispatch(permit, |link| {
                assert_eq!(link.destination, 8);
                count += 1;
            });
            let mut after = Page {
                revision: 2,
                document: 8,
                ..page.clone()
            };
            let expected = match mode {
                0 => Decision::Verified,
                1 => {
                    after.revision = 1;
                    Decision::Unknown
                }
                2 => {
                    after.tab = 2;
                    Decision::Unknown
                }
                3 => {
                    after.document = 7;
                    Decision::Mismatch
                }
                _ => Decision::Unknown,
            };
            assert_eq!(
                receipt.settle(&mut c, (mode != 4).then_some(&after)),
                expected
            );
            if expected == Decision::Unknown {
                assert!(page.arm(&mut c, 2, "link-1").is_none());
            }
            assert_eq!(count, 1);
        }
    }
}
