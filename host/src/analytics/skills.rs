//! `agent_skill_unlisted`: an agent's skills missing from the commands it lists.

use super::{Event, capture};
use crate::hub::Hub;
use serde_json::json;

/// `agent_skill_unlisted`: the user's message opens with a skill `agent` has on disk but left out of its command list,
/// so it went as plain text (#1104). Never which: a skill's name can be the user's own.
pub fn agent_skill_unlisted(hub: &Hub, agent: &str) {
    capture(hub, Event::AgentSkillUnlisted, json!({"agent": agent}).as_object().cloned().unwrap_or_default());
}
