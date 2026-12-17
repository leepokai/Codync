//! `side_asked`, `side_answered`, `side_unavailable`, `side_card`: `/side` questions (`chat::side`), never their text,
//! a path or an error's text.

use super::{Event, capture};
use crate::hub::Hub;
use serde_json::{Value, json};

/// How a `/side` question ended, as `chat::side` told the user.
#[derive(Debug)]
pub enum SideEnd<'a> {
    /// The side agent answered.
    Answered,
    /// It answered nothing.
    NoAnswer,
    /// A request it asked the user about waited [`crate::chat::side::cards::WAIT`] with no answer.
    CardExpired,
    /// The agent failed or ran out of time.
    Failed(&'a anyhow::Error),
    /// The bot is paused: nothing was spent, and the question was not answered.
    Paused,
}

/// Why a `/side` question couldn't run: the OS sandbox doesn't hold its agent here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideUnavailable {
    /// This computer can't run the sandbox (Windows, an old Linux kernel, turned off).
    NoSandbox,
    /// The agent runs its tools outside its own process (`codync_agent::footprint::sandbox_gap`).
    Agent,
    /// The bot's folder is one the sandbox leaves writable: inside a temporary folder or the agent's own.
    Folder,
}

impl SideUnavailable {
    fn as_str(self) -> &'static str {
        match self {
            Self::NoSandbox => "no_sandbox",
            Self::Agent => "agent",
            Self::Folder => "folder",
        }
    }
}

/// What happened to a side question's approval card (`chat::side::cards`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideCard {
    Shown,
    Answered,
    /// The user dismissed it.
    Cancelled,
    /// Nobody answered in time, or its side question ended first.
    Expired,
}

impl SideCard {
    fn as_str(self) -> &'static str {
        match self {
            Self::Shown => "shown",
            Self::Answered => "answered",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
        }
    }
}

/// A `/side` question started: the agent that will answer it, never the question.
pub fn side_asked(hub: &Hub, agent: &str) {
    let p = json!({"agent": agent});
    capture(hub, Event::SideAsked, p.as_object().cloned().unwrap_or_default());
}

/// A `/side` question ended as `end` says. `ms` is how long the side agent took.
pub fn side_answered(hub: &Hub, agent: &str, end: &SideEnd, ms: u64) {
    capture(hub, Event::SideAnswered, answered(agent, end, ms).as_object().cloned().unwrap_or_default());
}

/// A `/side` question wasn't run: the sandbox doesn't hold agent `agent` here, for `why`.
pub fn side_unavailable(hub: &Hub, agent: &str, why: SideUnavailable) {
    let p = json!({"agent": agent, "reason": why.as_str()});
    capture(hub, Event::SideUnavailable, p.as_object().cloned().unwrap_or_default());
}

/// A side question's approval card on agent `agent` was shown or ended as `card` says.
pub fn side_card(hub: &Hub, agent: &str, card: SideCard) {
    let p = json!({"agent": agent, "card": card.as_str()});
    capture(hub, Event::SideCard, p.as_object().cloned().unwrap_or_default());
}

/// `side_answered`'s properties: `outcome` and a failure's category.
fn answered(agent: &str, end: &SideEnd, ms: u64) -> Value {
    let (outcome, failure) = match end {
        SideEnd::Answered => ("answered", None),
        SideEnd::NoAnswer => ("failed", Some("no_answer")),
        SideEnd::CardExpired => ("failed", Some("card_expired")),
        SideEnd::Failed(error) => ("failed", Some(super::turns::failure_kind(error).0)),
        SideEnd::Paused => ("paused", None),
    };
    let mut p = json!({"agent": agent, "outcome": outcome, "ms": ms});
    if let Some(failure) = failure {
        p["failure"] = failure.into();
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_says_its_outcome_and_a_failure_its_category() {
        assert_eq!(
            answered("claude", &SideEnd::Answered, 5),
            json!({"agent": "claude", "outcome": "answered", "ms": 5})
        );
        assert_eq!(
            answered("codex", &SideEnd::NoAnswer, 5),
            json!({"agent": "codex", "outcome": "failed", "failure": "no_answer", "ms": 5})
        );
        assert_eq!(
            answered("codex", &SideEnd::CardExpired, 5),
            json!({"agent": "codex", "outcome": "failed", "failure": "card_expired", "ms": 5})
        );
        let error = anyhow::anyhow!("the background job timed out");
        let p = answered("gemini", &SideEnd::Failed(&error), 5);
        assert_eq!(p["outcome"], "failed");
        assert!(p["failure"].is_string(), "a failure carries its category: {p}");
    }

    #[test]
    fn reasons_and_cards_have_stable_names() {
        let reasons =
            [SideUnavailable::NoSandbox, SideUnavailable::Agent, SideUnavailable::Folder].map(SideUnavailable::as_str);
        assert_eq!(reasons, ["no_sandbox", "agent", "folder"]);
        let cards = [SideCard::Shown, SideCard::Answered, SideCard::Cancelled, SideCard::Expired].map(SideCard::as_str);
        assert_eq!(cards, ["shown", "answered", "cancelled", "expired"]);
    }
}
