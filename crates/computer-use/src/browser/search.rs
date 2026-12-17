//! A search is a new disclosure. A model can propose a site and literal query,
//! never a URL, a form action, a selector, or authority to use an existing tab.
use skydive_controller::{ActionPermit, ActionPolicy, RiskTier};
#[cfg(target_os = "macos")]
mod chrome;
#[cfg(target_os = "macos")]
pub use chrome::Chrome;

type Result<T> = std::result::Result<T, &'static str>;
pub const INVALID: &str = "Name the public site and the exact words to search for in your request.";
pub const CHANGED: &str = "Search interrupted. Page changed or lost focus.";
pub const NO_FIELD: &str = "No unique, eligible search field. Check the browser.";
pub const UNKNOWN: &str = "Results unverified. Check the browser before trying again.";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Goal {
    host: String,
    query: String,
    allow_www: bool,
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
            allow_www: false,
        })
    }
    // Argument provenance only. No local inference or choice of a website.
    pub fn check_request(&self, request: &str) -> Result<()> {
        let domain = self.host.strip_prefix("www.").unwrap_or(&self.host);
        let short = domain.strip_suffix(".com");
        let text = request.to_lowercase();
        if crate::privacy::sensitive(request) {
            return Err(INVALID);
        }
        // Both the site and complete terms must occur in this request.
        // A fragment of a longer word or the site's own name is insufficient.
        let query = self.query.to_lowercase();
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let has_site = |part: &str| {
            part.split(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '-' | '_')))
                .map(|s| s.trim_end_matches('.'))
                .any(|s| s == self.host || s == domain || Some(s) == short)
        };
        if !has_site(&text) {
            return Err(INVALID);
        }
        let exact = text.match_indices(&query).any(|(index, matched)| {
            let before = &text[..index];
            let after = &text[index + matched.len()..];
            !before.ends_with(word)
                && !after.starts_with(word)
                && (has_site(before) || has_site(after))
        });
        exact.then_some(()).ok_or(INVALID)
    }
    // A bare service name can land on the standard www home page when
    // Chrome follows the initial HTTPS redirect. Explicit hostnames stay
    // exact. No other subdomain or later origin switch is eligible.
    pub fn for_request(host: &str, query: &str, request: &str) -> Result<Self> {
        let mut goal = Self::new(host, query)?;
        goal.check_request(request)?;
        let domain = goal.host.strip_prefix("www.").unwrap_or(&goal.host);
        let full = format!("www.{domain}");
        let text = request.to_lowercase();
        let mut explicit = false;
        for name in text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))) {
            let name = name.trim_end_matches('.');
            if name == full || name == domain {
                if name != goal.host {
                    return Err(INVALID);
                }
                explicit = true;
            }
        }
        goal.allow_www = !explicit && goal.host == domain && domain.ends_with(".com");
        Ok(goal)
    }
    pub fn permits_home(&self, candidate: &str) -> bool {
        candidate == self.host
            || (self.allow_www && candidate.strip_prefix("www.") == Some(self.host.as_str()))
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
    action: Action,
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
}

// These are primitive capabilities, not a plan. More than one may be safe
// for a given document. No driver chooses what the user wants to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    OpenWindow,
    Navigate,
    FocusField,
    FillField,
    SubmitForm,
}

impl Action {
    pub fn bind(self, before: &Observation, goal: &Goal) -> Option<Operation> {
        let allowed = match self {
            Self::OpenWindow => *before == Observation::start(),
            Self::Navigate => {
                before.tab != 0 && before.document != 0 && before.state == Phase::Blank
            }
            Self::FocusField => before.field != 0 && before.state == Phase::Home,
            Self::FillField => {
                before.field != 0 && matches!(before.state, Phase::Home | Phase::Focus)
            }
            Self::SubmitForm => before.field != 0 && before.state == Phase::Fill,
        };
        allowed.then(|| Operation {
            goal: goal.clone(),
            before: before.clone(),
            action: self,
        })
    }
}

impl Operation {
    pub fn before(&self) -> &Observation {
        &self.before
    }
    pub fn action(&self) -> Action {
        self.action
    }
    pub fn verified(&self, after: &Observation) -> bool {
        if after.tab == 0 || after.document == 0 {
            return false;
        }
        let same_tab = self.before.tab == after.tab;
        let new_document = same_tab && self.before.document != after.document;
        let same_field = same_tab
            && self.before.document == after.document
            && self.before.field == after.field
            && after.field != 0;
        match self.action {
            Action::OpenWindow => after.state == Phase::Blank && after.field == 0,
            Action::Navigate => {
                new_document
                    && after.field != 0
                    && matches!(after.state, Phase::Home | Phase::Focus)
            }
            Action::FocusField => same_field && after.state == Phase::Focus,
            Action::FillField => same_field && after.state == Phase::Fill,
            Action::SubmitForm => {
                new_document && self.before.field == after.field && after.state == Phase::Results
            }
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
    fn service_names_only_allow_the_exact_initial_www_redirect() {
        let site = Goal::for_request("example.com", "sport", "Find sport on Example.").unwrap();
        assert!(site.permits_home("example.com"));
        assert!(site.permits_home("www.example.com"));
        for other in [
            "other.org",
            "example.com.example.org",
            "example.com:443",
            "account.example.com",
            "www.www.example.com",
            "user@example.com",
        ] {
            assert!(!site.permits_home(other));
        }
        let explicit =
            Goal::for_request("example.com", "sport", "Find sport on example.com.").unwrap();
        assert!(!explicit.permits_home("www.example.com"));
        assert!(
            Goal::for_request("www.example.com", "sport", "Find sport on example.com").is_err()
        );
    }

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
        let sport = Goal::new("www.youtube.com", "sport").unwrap();
        sport.check_request("Search SPORT on YouTube.").unwrap();
        sport
            .check_request("On youtube.com, find “sport”.")
            .unwrap();
        for invalid in [
            "youtube sports",
            "youtube passport",
            "sport on notyoutube",
            "sport on youtube.evil",
            "password sport youtube",
        ] {
            assert!(sport.check_request(invalid).is_err());
        }
        assert!(Goal::new("www.youtube.com", "youtube")
            .unwrap()
            .check_request("Search youtube")
            .is_err());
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
