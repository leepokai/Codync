//! `dream_failed`: a dreaming run that failed (`chat::memory::dream`), never the error's text (#772).

use super::{Event, capture};
use crate::hub::Hub;
use serde_json::json;

/// A dreaming run failed on the bot's `agent`: why, as `turn_finished`'s category, and how many runs in a row have.
pub fn dream_failed(hub: &Hub, agent: &str, error: &anyhow::Error, failures: u32) {
    let p = json!({"agent": agent, "failure": super::turns::failure_kind(error).0, "failures": failures});
    capture(hub, Event::DreamFailed, p.as_object().cloned().unwrap_or_default());
}
