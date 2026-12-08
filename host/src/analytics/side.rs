//! `side_asked` / `side_answered`: `/side` questions (`chat::side`), never their text.

use super::{Event, capture};
use crate::hub::Hub;
use serde_json::json;

/// How a `/side` question ended (`chat::side`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SideOutcome {
    /// The throwaway agent answered.
    Answered,
    /// The bot's harness can't open a session without tools.
    Unsupported,
    /// The agent failed or ran out of time.
    Failed,
}

/// A `/side` question started: the agent that will answer it, never the question.
pub fn side_asked(hub: &Hub, agent: &str) {
    let p = json!({"agent": agent});
    capture(hub, Event::SideAsked, p.as_object().cloned().unwrap_or_default());
}

/// A side question from the desktop panel started; `source` tells it from the chat's `/side` command.
pub fn panel_side_asked(hub: &Hub, agent: &str) {
    let p = json!({"agent": agent, "source": "panel"});
    capture(hub, Event::SideAsked, p.as_object().cloned().unwrap_or_default());
}

/// A `/side` question ended. `ms` is how long the throwaway agent took.
pub fn side_answered(hub: &Hub, agent: &str, outcome: SideOutcome, ms: u64) {
    let p = json!({"agent": agent, "outcome": outcome, "ms": ms});
    capture(hub, Event::SideAnswered, p.as_object().cloned().unwrap_or_default());
}

/// A panel side question ended; the same outcomes as `/side`, with the panel as its source.
pub fn panel_side_answered(hub: &Hub, agent: &str, outcome: SideOutcome, ms: u64) {
    let p = json!({"agent": agent, "outcome": outcome, "ms": ms, "source": "panel"});
    capture(hub, Event::SideAnswered, p.as_object().cloned().unwrap_or_default());
}
