//! A command for a bot's actor whose caller waits only so long (#1117): a message, a reaction, a file, a card. The
//! actor claims it before it acts, and a caller that stops waiting takes it back; one atomic swap decides which came
//! first. So a call that says it failed is never carried out later, and one the actor took is waited for to its end.

use super::Cmd;
use crate::analytics::{self, Event, Refused};
use crate::hub::Hub;
use anyhow::{Result, anyhow};
use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::oneshot;

/// The actor's end of a command: [`Self::claim`] it before acting on it.
pub struct Handover<T> {
    reply: oneshot::Sender<Result<T>>,
    settled: Arc<AtomicBool>,
}

impl<T> Handover<T> {
    /// Where the answer goes, unless the caller took the command back: then nothing may be done for it.
    pub fn claim(self) -> Option<oneshot::Sender<Result<T>>> {
        (!self.settled.swap(true, Ordering::AcqRel)).then_some(self.reply)
    }

    /// Claims it and answers with what `act` does; a command taken back is never acted on.
    pub fn answer(self, act: impl FnOnce() -> Result<T>) {
        if let Some(reply) = self.claim() {
            let _ = reply.send(act());
        }
    }
}

/// What a caller handed over; `bot_send_withdrawn`'s `tool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Handed {
    /// `send_message`.
    Message,
    /// `react`.
    Reaction,
    /// `send_file`.
    File,
    /// `publish_artifact`'s card.
    Artifact,
    /// `request_decision`'s card.
    Decision,
    /// An approval card of Codync's own action (`crate::actions`).
    Approval,
    /// The user's press on a card (`respondDecision`).
    Choice,
    /// `answer_thread`'s `forUser`.
    Answer,
}

/// The caller's end: past its time, or dropped before the actor claimed the command (the request went away: the
/// agent cancelled it, or its MCP server gave up), it takes it back.
struct Waiting<'a> {
    settled: Arc<AtomicBool>,
    hub: &'a Hub,
    handed: Handed,
}

impl Waiting<'_> {
    /// Whether the command was still unclaimed, and is now taken back (`bot_send_withdrawn`).
    fn take_back(&self) -> bool {
        let taken_back = !self.settled.swap(true, Ordering::AcqRel);
        if taken_back {
            let properties = serde_json::Map::from_iter([("tool".into(), serde_json::json!(self.handed))]);
            analytics::capture(self.hub, Event::BotSendWithdrawn, properties);
        }
        taken_back
    }

    /// An answer came: there is nothing left to take back.
    fn answered(&self) {
        self.settled.store(true, Ordering::Release);
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.take_back();
    }
}

/// Sends `bot`'s actor the command `cmd` makes, and waits up to `within` for the actor to take it. Past that it is taken
/// back, and the call says so: it will never happen. Once taken, what the actor does is quick, and its answer is the
/// call's.
pub async fn hand_over<T>(
    hub: &Hub,
    bot: &str,
    handed: Handed,
    within: Duration,
    cmd: impl FnOnce(Handover<T>) -> Cmd,
) -> Result<T> {
    let settled = Arc::new(AtomicBool::new(false));
    let (reply, mut answer) = oneshot::channel();
    hub.send_cmd(bot, cmd(Handover { reply, settled: settled.clone() }))?;
    let waiting = Waiting { settled, hub, handed };
    let answered = match tokio::time::timeout(within, &mut answer).await {
        Ok(answered) => answered,
        Err(_) if waiting.take_back() => return Err(Refused::error("busy", taken_back(within))),
        Err(_) => answer.await,
    };
    waiting.answered();
    answered.map_err(|_| anyhow!("the bot stopped before it took this: nothing was done"))?
}

/// What a call taken back says.
fn taken_back(within: Duration) -> String {
    format!(
        "the bot was too busy to take this within {} seconds, so it was taken back: nothing was done and nothing \
         will be, so it is safe to try again",
        within.as_secs()
    )
}
