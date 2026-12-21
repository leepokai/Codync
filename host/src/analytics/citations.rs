//! `message_citations`: the web citations an agent writes in a form of its own.

use super::{Event, capture};
use crate::hub::Hub;
use serde::Serialize;
use serde_json::json;

/// How a message with the agent's own citation markers came: written as its reply, or sent through `send_message` or
/// with a voice note.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CitedVia {
    Written,
    Sent,
}

/// What became of those markers.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Citations {
    /// Each is a link to its page.
    Linked,
    /// Some were left out: their pages aren't known.
    Dropped,
    /// The user reads the markers: the bug (#782).
    Raw,
}

/// `message_citations`: a bot's message held web citations in its agent's own form, and what became of them. Never
/// the pages.
pub fn message_citations(hub: &Hub, agent: &str, via: CitedVia, outcome: Citations) {
    let p = json!({"agent": agent, "via": via, "outcome": outcome});
    capture(hub, Event::MessageCitations, p.as_object().cloned().unwrap_or_default());
}
