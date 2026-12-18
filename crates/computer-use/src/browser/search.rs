//! A search is a new disclosure. A model can propose a site and literal query,
//! never a URL, a form action, a selector, or authority to use an existing tab.
use skydive_controller::{ActionPermit, ActionPolicy, RiskTier};
#[cfg(target_os = "macos")]
mod chrome;
#[cfg(target_os = "macos")]
mod normal;
#[cfg(target_os = "macos")]
pub use chrome::Chrome;
#[cfg(target_os = "macos")]
pub use normal::{find_web_search_field, verify_ax_search_for_pid, NormalChrome};

type Result<T> = std::result::Result<T, &'static str>;
pub const INVALID: &str = "Provide a valid public hostname and non-sensitive search query.";
pub const CHANGED: &str = "Search interrupted. Page changed or lost focus.";
pub const NO_FIELD: &str = "No unique, eligible search field. Check the browser.";
pub const UNFOCUSED: &str = "Browser window did not gain focus. Focus Chrome and try again.";
pub const UNKNOWN: &str = "Results unverified. Check the browser before trying again.";

fn valid_public_host(host: &str) -> bool {
    if !(4..=253).contains(&host.len())
        || [".nip.io", ".sslip.io", ".xip.io"]
            .iter()
            .any(|rebind| host.ends_with(rebind))
    {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let tld = *labels.last().unwrap();
    if !(2..=24).contains(&tld.len())
        || !tld.bytes().all(|b| b.is_ascii_alphabetic())
        || matches!(
            tld,
            "local"
                | "localhost"
                | "internal"
                | "invalid"
                | "test"
                | "lan"
                | "home"
                | "corp"
                | "evil"
        )
    {
        return false;
    }
    labels.iter().all(|label| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && !label.starts_with("xn--")
            && label
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Goal {
    host: String,
    query: String,
    allow_www: bool,
}

impl Goal {
    pub fn new(host: &str, query: &str) -> Result<Self> {
        let host = host.to_ascii_lowercase();
        if !valid_public_host(&host)
            || query.is_empty()
            || query.len() > 256
            || query.trim() != query
            || query.chars().any(|c| {
                c.is_control()
                    || matches!(
                        c,
                        '\u{200b}'..='\u{200f}'
                            | '\u{2028}'..='\u{202e}'
                            | '\u{2066}'..='\u{2069}'
                            | '\u{feff}'
                    )
            })
            || crate::privacy::sensitive(query)
            || crate::privacy::sensitive(&host)
        {
            return Err(INVALID);
        }
        let allow_www = !host.starts_with("www.");
        Ok(Self {
            host,
            query: query.into(),
            allow_www,
        })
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
    fn non_www_hosts_only_allow_the_exact_initial_www_redirect() {
        let site = Goal::new("example.com", "sport").unwrap();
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
        let explicit_www = Goal::new("www.example.com", "sport").unwrap();
        assert!(explicit_www.permits_home("www.example.com"));
        assert!(!explicit_www.permits_home("example.com"));
        assert!(!explicit_www.permits_home("www.www.example.com"));
    }

    #[test]
    fn general_public_domains_work_while_local_and_sensitive_inputs_fail() {
        for valid in [
            "www.youtube.com",
            "en.wikipedia.org",
            "bbc.co.uk",
            "arxiv.org",
            "claude.ai",
            "docs.rs",
        ] {
            assert!(Goal::new(valid, "山 & Sea").is_ok(), "{valid}");
        }
        for bad in [
            "localhost",
            "127.0.0.1",
            "demo.local",
            "demo.internal",
            "youtube.evil",
            "file:///tmp",
            "www.demo.com/redirect",
            "x@demo.com",
            "xn--foo.com",
            "demo.com:443",
            "127.0.0.1.nip.io",
        ] {
            assert!(Goal::new(bad, "sample").is_err(), "{bad}");
        }
        assert!(Goal::new("www.example.com", "a\nb").is_err());
        assert!(Goal::new("www.example.com", "credit card").is_err());
        assert!(Goal::new("password.example.com", "docs").is_err());
    }
}
