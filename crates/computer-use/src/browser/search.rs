//! A search is a new disclosure. A model can propose a site and literal query,
//! never a URL, a form action, a selector, or authority to use an existing tab.
use skydive_controller::{ActionPermit, ActionPolicy, RiskTier};
#[cfg(target_os = "macos")]
mod chrome;
#[cfg(target_os = "macos")]
pub use chrome::Chrome;

type Result<T> = std::result::Result<T, &'static str>;
pub const INVALID: &str = "Name the public site and the exact words to search for in your request.";
pub const CHANGED: &str = "The search page changed or lost focus. I stopped here.";
pub const NO_FIELD: &str =
    "I couldn’t identify one safe search box. You can continue in the browser.";
pub const UNKNOWN: &str = "I couldn’t verify the results. Check the browser before trying again.";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Goal {
    host: String,
    query: String,
}

impl Goal {
    pub fn new(host: &str, query: &str) -> Result<Self> {
        let host = host.to_ascii_lowercase();
        let domain = host.strip_prefix("www.").unwrap_or(&host);
        let (label, suffix) = domain.split_once('.').ok_or(INVALID)?;
        if !(2..=63).contains(&label.len())
            || label.starts_with('-') || label.ends_with('-') || label.starts_with("xn--")
            || !label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || !matches!(suffix, "com" | "net" | "org" | "edu" | "io" | "dev")
            || query.is_empty() || query.len() > 256 || query.trim() != query
            || query.chars().any(|c| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
            || crate::privacy::sensitive(query) || crate::privacy::sensitive(&host)
        {
            return Err(INVALID);
        }
        Ok(Self {
            host,
            query: query.into(),
        })
    }
    // Argument provenance only. No local inference or choice of a website.
    pub fn check_request(&self, request: &str) -> Result<()> {
        let domain = self.host.strip_prefix("www.").unwrap_or(&self.host);
        let short = domain.strip_suffix(".com");
        let text = request.to_lowercase();
        let named = text
            .split(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '-' | '_')))
            .map(|s| s.trim_end_matches('.'))
            .any(|s| s == self.host || s == domain || Some(s) == short);
        (named && text.contains(&self.query.to_lowercase()))
            .then_some(())
            .ok_or(INVALID)
    }
    pub fn host(&self) -> &str {
        &self.host
    }
    pub fn query(&self) -> &str {
        &self.query
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Phase {
    Start,
    Blank,
    Home,
    Focus,
    Fill,
    Results,
}

/// The field token is private to one document. The page driver re-resolves
/// the pinned object (including its form) immediately before each change.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Observation {
    pub tab: u64,
    pub document: u64,
    pub field: u64,
    pub state: Phase,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Operation {
    goal: Goal,
    before: Observation,
    phase: Phase,
}
impl ActionPolicy for Operation {
    fn risk_tier(&self) -> RiskTier {
        RiskTier::Bounded
    }
}

impl Observation {
    pub fn start() -> Self {
        Self {
            tab: 0,
            document: 0,
            field: 0,
            state: Phase::Start,
        }
    }
    pub fn next(&self, goal: &Goal) -> Option<Operation> {
        let phase = match self.state {
            Phase::Start => Phase::Blank,
            Phase::Blank => Phase::Home,
            Phase::Home => Phase::Focus,
            Phase::Focus => Phase::Fill,
            Phase::Fill => Phase::Results,
            Phase::Results => return None,
        };
        Some(Operation {
            goal: goal.clone(),
            before: self.clone(),
            phase,
        })
    }
}

impl Operation {
    pub fn before(&self) -> &Observation {
        &self.before
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn verified(&self, after: &Observation) -> bool {
        (after.state == self.phase || (self.phase == Phase::Home && after.state == Phase::Focus))
            && after.tab != 0
            && after.document != 0
            && (self.phase == Phase::Blank || after.field != 0)
            && match self.phase {
                Phase::Blank => self.before == Observation::start(),
                Phase::Home => {
                    self.before.tab == after.tab && self.before.document != after.document
                }
                Phase::Focus | Phase::Fill => {
                    self.before.tab == after.tab
                        && self.before.document == after.document
                        && self.before.field == after.field
                }
                Phase::Results => {
                    self.before.tab == after.tab && self.before.document != after.document
                }
                Phase::Start => false,
            }
    }
}

pub trait Driver {
    fn observe(&mut self, goal: &Goal) -> Result<Observation>;
    fn perform(
        &mut self,
        permit: ActionPermit<Operation>,
        current: &dyn Fn() -> bool,
    ) -> Result<()>;
    fn readback(&mut self, op: &Operation, current: &dyn Fn() -> bool) -> Result<Observation>;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_public_sites_and_current_request_words() {
        for bad in [
            "localhost",
            "127.0.0.1",
            "file:///tmp",
            "www.demo.com/redirect",
            "x@demo.com",
            "a.b.com",
            "xn--foo.com",
            "demo.com:443",
            "127.0.0.1.nip.io",
        ] {
            assert!(Goal::new(bad, "sample").is_err());
        }
        let g = Goal::new("www.example.com", "山 & Sea").unwrap();
        g.check_request("find 山 & Sea on Example").unwrap();
        for bad in [
            "find 山 & Sea on example.evil",
            "example look up something",
            "山 & Sea on notexample",
        ] {
            assert!(g.check_request(bad).is_err());
        }
        assert!(Goal::new("www.example.com", "a\nb").is_err());
        assert!(Goal::new("www.example.com", "credit card").is_err());
        assert!(Goal::new("example.org", "cats")
            .unwrap()
            .check_request("example cats")
            .is_err());
    }
}
