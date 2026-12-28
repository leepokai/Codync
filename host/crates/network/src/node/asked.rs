//! The requests this computer sent, whose answers pass its rules.

use super::{HEARD_MAX, remember};
use iroh::EndpointId;
use std::collections::VecDeque;
use std::time::Duration;

/// How long a request's answer passes the rules: past the week an app may wait for one.
const ANSWER_WITHIN: Duration = Duration::from_hours(8 * 24);

/// The newest requests, those of the node before it among them ([`super::Node::still_asks`]).
#[derive(Default)]
pub(super) struct Requests(VecDeque<Asked>);

struct Asked {
    letter: String,
    computer: EndpointId,
    /// The agent here that sent it.
    agent: String,
    /// When (Unix ms).
    at: u64,
}

impl Requests {
    pub(super) fn add(&mut self, letter: &str, computer: EndpointId, agent: &str, now: u64) {
        let asked = Asked { letter: letter.to_owned(), computer, agent: agent.to_owned(), at: now };
        remember(&mut self.0, asked, HEARD_MAX);
    }

    /// Whether a letter `computer` sends `agent` here at `now` answers request `letter`, sent there by that agent.
    pub(super) fn answers(&self, letter: &str, computer: EndpointId, agent: &str, now: u64) -> bool {
        let within = u64::try_from(ANSWER_WITHIN.as_millis()).unwrap_or(u64::MAX);
        self.0.iter().any(|a| {
            a.letter == letter && a.computer == computer && a.agent == agent && now.saturating_sub(a.at) < within
        })
    }

    /// `computer` said how request `letter` ended.
    pub(super) fn ended(&mut self, letter: &str, computer: EndpointId) {
        self.0.retain(|a| a.letter != letter || a.computer != computer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_passes_until_the_request_ended_or_is_old() {
        const DAY: u64 = 24 * 60 * 60 * 1000;
        let [desk, other] = [(); 2].map(|()| iroh::SecretKey::generate().public());
        let mut asked = Requests::default();
        asked.add("question", desk, "lead", 0);
        assert!(asked.answers("question", desk, "lead", 7 * DAY), "an app waits a week for one");
        assert!(!asked.answers("question", other, "lead", 0) && !asked.answers("question", desk, "reviewer", 0));
        assert!(!asked.answers("question", desk, "lead", 8 * DAY));
        asked.ended("question", other);
        assert!(asked.answers("question", desk, "lead", 1));
        asked.ended("question", desk);
        assert!(!asked.answers("question", desk, "lead", 1));
    }
}
