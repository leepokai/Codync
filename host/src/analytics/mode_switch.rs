//! A permission mode the user picks while a turn runs: whether the turn took it (`mode_switched_in_turn`), and what came
//! of stopping the turn to apply it (`mode_applied_now`); never the mode itself.

use super::turns::obj;
use super::{Event, capture};
use crate::hub::Hub;
use serde_json::json;

/// Where a mode the user picked while a turn ran went (`agent::bot::modes::waits`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidTurn {
    /// The running turn works in it now.
    Reached,
    /// It waits for the next turn: the agent takes no other mode mid-turn.
    NextTurn,
    /// The agent refused it; it waits for the next turn.
    Failed,
    /// The agent never answered; it waits for the next turn.
    Unanswered,
}

/// `mode_switched_in_turn`: the user picked another mode while `agent` ran a turn.
pub fn mode_switched_in_turn(hub: &Hub, agent: &str, went: MidTurn) {
    let outcome = match went {
        MidTurn::Reached => "reached",
        MidTurn::NextTurn => "next_turn",
        MidTurn::Failed => "failed",
        MidTurn::Unanswered => "unanswered",
    };
    capture(hub, Event::ModeSwitchedInTurn, obj(json!({"agent": agent, "outcome": outcome})));
}

/// How *Stop and apply now* went on with the turn it stopped (`agent::bot::apply_mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeApplied {
    /// In the same session, from where it was.
    Continued,
    /// Its message went out again: the agent had done nothing with it yet.
    Resent,
    /// In a new session told what was done, as the agent's own keeps the mode it began in.
    HandedOver,
    /// It had just ended by itself.
    Ended,
    /// It couldn't go on: the agent didn't start again, or not in its session.
    Failed,
}

/// `mode_applied_now`: a turn of a `chat` (`BotConfig::chat_kind`) on `agent` stopped to go on in the mode picked.
pub fn mode_applied_now(hub: &Hub, agent: &str, chat: &str, went: ModeApplied) {
    let outcome = match went {
        ModeApplied::Continued => "continued",
        ModeApplied::Resent => "resent",
        ModeApplied::HandedOver => "handed_over",
        ModeApplied::Ended => "ended",
        ModeApplied::Failed => "failed",
    };
    capture(hub, Event::ModeAppliedNow, obj(json!({"agent": agent, "chat": chat, "outcome": outcome})));
}
