//! Ends a stopped turn that Kilo is done with but doesn't answer (docs/upstream-agents/kilo.md).
//!
//! A cancel that comes before Kilo saved the turn's own reply message stops the turn, but its `session/prompt` then
//! waits on the previous turn's message and is answered only after 60 s, however often it is cancelled again.

use super::{Acp, StopReason};
use crate::LockExt;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// How long Kilo's own answer is waited for first: it answers a stop it doesn't lose within half a second or so.
/// Only how soon a held one ends hangs on it, never whether it is right to.
const ANSWER_FIRST: Duration = Duration::from_secs(1);
/// Between two looks at whether Kilo has taken the prompt.
const RECHECK: Duration = Duration::from_millis(250);

/// A prompt that was cancelled before the agent said anything to it.
#[derive(Clone, Debug)]
pub struct StoppedPrompt {
    /// Its request ([`Answer::id`](super::Answer::id)).
    pub id: i64,
    pub session: String,
    /// The session's folder, as it was opened with.
    pub cwd: String,
    /// When the prompt was sent, or just before.
    pub sent: SystemTime,
}

impl Acp {
    /// Answers `stopped` as `cancelled` once the agent has taken it and still owes its answer. Only for an agent that
    /// [answers early stops late](super::Capabilities::answers_early_stops_late). Returns at once; without a sign
    /// that the agent took the prompt it changes nothing, and the prompt waits on.
    pub fn end_late_stop(self: &Arc<Self>, stopped: StoppedPrompt) {
        // Not held while it waits: dropping the agent must still end it.
        let acp = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(ANSWER_FIRST).await;
            while let Some(acp) = acp.upgrade().filter(|acp| acp.owes(stopped.id)) {
                if acp.took(&stopped).await {
                    acp.answer_cancelled(&stopped).await;
                    return;
                }
                drop(acp);
                tokio::time::sleep(RECHECK).await;
            }
        });
    }

    /// Whether the agent still owes the answer to request `id`.
    pub fn owes(&self, id: i64) -> bool {
        self.pending.locked().contains_key(&id)
    }

    /// Whether the agent saved `stopped`'s message: its session's `updatedAt` moves then, and a cancel from there on
    /// can't come too early to stop the turn.
    async fn took(&self, stopped: &StoppedPrompt) -> bool {
        match self.request("session/list", json!({"cwd": stopped.cwd})).await {
            Ok(list) => updated_since(&list, &stopped.session, stopped.sent),
            Err(error) => {
                tracing::debug!(error = format!("{error:#}"), "couldn't list sessions after a stop");
                false
            }
        }
    }

    /// Cancels once more, in case the first came before the agent began the turn, and ends the prompt here. Nothing is
    /// written once the agent has answered: the cancel would stop the prompt after it.
    async fn answer_cancelled(&self, stopped: &StoppedPrompt) {
        let cancel = json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": stopped.session}});
        if !matches!(self.writer.write_if(cancel, || self.owes(stopped.id)).await, Ok(true)) {
            return;
        }
        if let Some(waiter) = self.pending.locked().remove(&stopped.id) {
            tracing::info!(session = stopped.session, "ended a stopped turn the agent didn't answer");
            let _ = waiter.send(Ok(json!({"stopReason": StopReason::Cancelled.as_str()})));
        }
    }
}

/// Whether `list` (a `session/list` answer) says `session` changed at `since` or later, to the millisecond it is told in.
fn updated_since(list: &Value, session: &str, since: SystemTime) -> bool {
    list["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["sessionId"] == session)
        .and_then(|s| DateTime::parse_from_rfc3339(s["updatedAt"].as_str()?).ok())
        .is_some_and(|updated| updated.timestamp_millis() >= DateTime::<Utc>::from(since).timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::Answer;

    #[test]
    fn a_session_changed_since_the_prompt_took_it() {
        let sent = SystemTime::from(DateTime::parse_from_rfc3339("2026-12-15T13:38:19.744Z").unwrap());
        let listed = |at: &str| {
            json!({"sessions": [{"sessionId": "s0", "updatedAt": "2030-01-01T00:00:00.000Z"},
            {"sessionId": "s1", "updatedAt": at}]})
        };
        assert!(updated_since(&listed("2026-12-15T13:38:19.744Z"), "s1", sent), "the same millisecond");
        assert!(!updated_since(&listed("2026-12-15T13:38:19.743Z"), "s1", sent), "the turn before");
        assert!(!updated_since(&listed("soon"), "s1", sent));
        assert!(!updated_since(&json!({}), "s1", sent));
    }

    /// The stand-in Kilo in `mode`, with a prompt sent and cancelled.
    async fn stopped(mode: &str) -> (Arc<Acp>, Answer) {
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/late_stop_agent.py");
        let command = format!("{} {mode}", crate::shell::python(&script));
        let (acp, _inbox) = Acp::spawn(&command, env!("CARGO_MANIFEST_DIR"), &[]).unwrap();
        acp.request("session/new", json!({})).await.unwrap();
        let sent = SystemTime::now();
        let answer = acp.session("s1").prompt(json!([])).await.unwrap();
        acp.session("s1").cancel().await.unwrap();
        acp.end_late_stop(StoppedPrompt { id: answer.id(), session: "s1".into(), cwd: "/w".into(), sent });
        (acp, answer)
    }

    /// Every method the stand-in got so far.
    async fn got(acp: &Acp) -> Vec<String> {
        serde_json::from_value(acp.request("got", json!({})).await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn a_held_stop_ends_once_the_agent_took_the_prompt() {
        let (acp, answer) = stopped("held").await;
        let ended = tokio::time::timeout(Duration::from_secs(10), answer.response()).await.expect("it ends").unwrap();
        assert_eq!(ended["stopReason"], "cancelled");
        assert_eq!(got(&acp).await[1..], ["session/prompt", "session/cancel", "session/list", "session/cancel", "got"]);
    }

    #[tokio::test]
    async fn a_stop_the_agent_answers_is_left_alone() {
        let (acp, answer) = stopped("answers").await;
        assert_eq!(answer.response().await.unwrap()["by"], "agent");
        tokio::time::sleep(ANSWER_FIRST + RECHECK).await;
        assert_eq!(got(&acp).await[1..], ["session/prompt", "session/cancel", "got"], "no cancel for the next prompt");
    }

    #[tokio::test]
    async fn a_prompt_the_agent_never_took_waits_on() {
        let (acp, answer) = stopped("untaken").await;
        let waited = tokio::time::timeout(ANSWER_FIRST + RECHECK * 4, answer.response()).await;
        assert!(waited.is_err(), "it may still begin, with no one to stop it");
        assert_eq!(got(&acp).await.iter().filter(|method| *method == "session/cancel").count(), 1);
    }
}
