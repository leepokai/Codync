//! A turn whose agent said nothing for long, and how its card ended (`agent::bot::silence`).

use super::turns::obj;
use super::{Event, capture};
use crate::hub::Hub;
use serde::Serialize;
use serde_json::json;
use std::time::Duration;

/// How the card of a silent turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SilenceEnd {
    /// The agent went on by itself.
    Spoke,
    /// The user kept waiting.
    KeptWaiting,
    /// The user had the agent started again.
    StartedAgain,
    /// The user moved the turn to the bot's next agent.
    MovedOn,
    /// The turn was stopped.
    Stopped,
    /// The turn ended by itself.
    Ended,
}

/// `turn_went_silent`: a turn of a `chat` (`BotConfig::chat_kind`) said on a card that nothing had come from `agent` for
/// so long (`after`), and the card ended as `how` says.
pub fn turn_went_silent(hub: &Hub, agent: &str, chat: &str, after: Duration, how: SilenceEnd) {
    let minutes = after.as_secs() / 60;
    let properties = json!({"agent": agent, "chat": chat, "minutes": minutes, "outcome": how});
    capture(hub, Event::TurnWentSilent, obj(properties));
}
