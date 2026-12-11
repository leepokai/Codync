//! `side_asked` / `side_answered`: `/side` questions (`chat::side`), never their text or an error's.

use super::{Event, capture};
use crate::chat::oneshot::Held;
use crate::hub::Hub;
use serde_json::{Value, json};

/// How a `/side` question ended, as `chat::side` told the user.
#[derive(Debug)]
pub enum SideEnd<'a> {
    /// The throwaway agent answered, held as [`Held`] says.
    Answered(Held),
    /// It answered nothing.
    NoAnswer(Held),
    /// Nothing holds the bot's agent read only, so it wasn't asked (`chat::oneshot::Unheld`).
    Unheld,
    /// The agent failed or ran out of time.
    Failed(&'a anyhow::Error),
    /// The bot is paused: nothing was spent, and the question was not answered.
    Paused,
}

/// A `/side` question started: the agent that will answer it, never the question.
pub fn side_asked(hub: &Hub, agent: &str) {
    let p = json!({"agent": agent});
    capture(hub, Event::SideAsked, p.as_object().cloned().unwrap_or_default());
}

/// A `/side` question ended as `end` says. `ms` is how long the throwaway agent took.
pub fn side_answered(hub: &Hub, agent: &str, end: &SideEnd, ms: u64) {
    capture(hub, Event::SideAnswered, answered(agent, end, ms).as_object().cloned().unwrap_or_default());
}

/// `side_answered`'s properties: `outcome`, what `held` the agent read only where it ran, and a failure's category.
fn answered(agent: &str, end: &SideEnd, ms: u64) -> Value {
    let (outcome, held, failure) = match end {
        SideEnd::Answered(held) => ("answered", Some(held), None),
        SideEnd::NoAnswer(held) => ("failed", Some(held), Some("no_answer")),
        SideEnd::Unheld => ("unsupported", None, None),
        SideEnd::Failed(error) => ("failed", None, Some(super::turns::failure_kind(error).0)),
        SideEnd::Paused => ("paused", None, None),
    };
    let mut p = json!({"agent": agent, "outcome": outcome, "ms": ms});
    if let Some(held) = held {
        p["held"] = json!(held);
    }
    if let Some(failure) = failure {
        p["failure"] = failure.into();
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_says_what_held_the_agent_and_a_failure_its_category() {
        assert_eq!(
            answered("claude", &SideEnd::Answered(Held::NoTools), 5),
            json!({"agent": "claude", "outcome": "answered", "held": "no_tools", "ms": 5})
        );
        assert_eq!(
            answered("codex", &SideEnd::NoAnswer(Held::Mode), 5),
            json!({"agent": "codex", "outcome": "failed", "held": "mode", "failure": "no_answer", "ms": 5})
        );
        assert_eq!(
            answered("goose", &SideEnd::Unheld, 5),
            json!({"agent": "goose", "outcome": "unsupported", "ms": 5})
        );
        let error = anyhow::anyhow!("the background job timed out");
        let p = answered("gemini", &SideEnd::Failed(&error), 5);
        assert_eq!(p["outcome"], "failed");
        assert!(p["failure"].is_string(), "a failure carries its category: {p}");
        assert!(p.get("held").is_none(), "nothing is known to have held it");
    }
}
