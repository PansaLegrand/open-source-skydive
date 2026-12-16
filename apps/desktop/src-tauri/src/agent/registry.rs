//! Shared registration contract for Pi desktop tools and isolated browser tools.
//! Only the wire schema leaves the host. Dispatch rechecks the concrete operation.
use super::{Answer, Plan, WindowObservation, WindowTool};
use serde::Deserialize;
use serde_json::{json, Value};
use skydive_controller::RiskTier;
pub(crate) mod desktop;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Registration<E> {
    pub(crate) tier: u8,
    pub(crate) executor: E,
    pub(crate) schema: Value,
}
impl<E> Registration<E> {
    pub(crate) fn allows(&self, risk: RiskTier) -> bool {
        matches!(
            (self.tier, risk),
            (0, RiskTier::ReadOnly) | (1, RiskTier::Bounded)
        )
    }
    pub(crate) fn validate(&self) -> Answer<()> {
        let s = &self.schema;
        let p = &s["parameters"];
        if self.tier > 1
            || s.as_object().is_none_or(|obj| obj.len() != 5)
            || s["name"].as_str().is_none_or(|s| s.is_empty())
            || s["type"] != "function"
            || s["strict"] != true
            || s["description"]
                .as_str()
                .is_none_or(|s| s.trim().is_empty())
            || p["type"] != "object"
            || p["additionalProperties"] != false
        {
            return Err("Invalid native tool registration.");
        }
        let keys = p["properties"].as_object().ok_or("Missing tool fields.")?;
        let required = p["required"]
            .as_array()
            .ok_or("Missing tool requirements.")?;
        if keys.len() != required.len() || keys.keys().any(|key| !required.iter().any(|r| r == key))
        {
            return Err("Incomplete native tool registration.");
        }
        Ok(())
    }
}
