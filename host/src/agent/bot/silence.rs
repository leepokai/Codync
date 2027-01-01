//! A turn whose agent says nothing: its provider is down, or it hangs, and nothing else would end the turn (#1793). Some
//! agents think for minutes without a word, so a silent turn is never stopped by itself: past [`QUIET`] a card in its
//! chat says so and offers the ways out, and it goes again once the agent says something. What real turns take, and
//! where no card comes: docs/features/chat-messages/silent-turns.md.

use super::go_on::StoppedTo;
use super::{Actor, Done, Handover};
use crate::agent::fallback::Reason;
use crate::agent::fallback::carry::Cut;
use crate::analytics::{Retired, SilenceEnd, turn_went_silent};
use crate::chat::decision::{self, Answers};
use crate::store::{Entry, EntryKind};
use anyhow::{Result, anyhow, ensure};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// How long a turn's agent may say nothing before the card: longer than any working turn measured.
const QUIET: Duration = Duration::from_mins(15);
/// How many times as long while a call it runs, such as a build, is open.
const IN_A_CALL: u32 = 4;

/// [`QUIET`], or `CODYNC_SILENT_TURN_SECS` for the end-to-end test.
fn quiet() -> Duration {
    static SET: std::sync::LazyLock<Duration> = std::sync::LazyLock::new(|| {
        std::env::var("CODYNC_SILENT_TURN_SECS").ok().and_then(|s| s.parse().ok()).map_or(QUIET, Duration::from_secs)
    });
    *SET
}

/// The user gave up on an agent that said nothing: what moves its turn to the bot's next one.
#[derive(Debug)]
pub struct WentSilent;

impl std::fmt::Display for WentSilent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("nothing came from it for a long time")
    }
}

impl std::error::Error for WentSilent {}

/// The running turn's wait for a word of its agent.
pub(super) struct Silence {
    /// When the agent last said or did something, or the turn began to wait for it alone.
    since: Instant,
    /// How long it may last before it is looked at.
    allowed: Duration,
    /// How long it was worth the wait this turn: the user kept waiting, or the agent went on by itself.
    worth: Duration,
    card: Option<Card>,
}

/// The card that says so, waiting for a press.
struct Card {
    id: String,
    ways: Vec<(String, Way)>,
    /// How long the agent had been silent as it came.
    after: Duration,
}

/// A way out of a silent turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Wait,
    StartAgain,
    MoveOn,
}

impl Silence {
    /// A turn begins.
    pub(super) fn new() -> Self {
        Self { since: Instant::now(), allowed: quiet(), worth: Duration::ZERO, card: None }
    }

    /// Counts from now on.
    pub(super) fn starts_over(&mut self) {
        self.since = Instant::now();
        self.allowed = quiet().max(self.worth);
    }

    /// It was worth the wait so far: the next card comes after twice as long.
    fn was_worth_it(&mut self) {
        self.worth = self.since.elapsed() * 2;
        self.allowed = self.worth;
    }

    /// Whether entry `id` is the card that waits.
    pub(super) fn asks_on(&self, id: &str) -> bool {
        self.card.as_ref().is_some_and(|card| card.id == id)
    }
}

impl Actor {
    /// On the actor's tick: a turn whose agent has said nothing for too long says so on a card.
    pub(super) fn tend_silence(&mut self) {
        if !self.waits_for_its_agent() {
            return self.agent_moved();
        }
        let silent = self.silence.since.elapsed();
        if self.silence.card.is_some() || silent < self.silence.allowed {
            return;
        }
        let quiet = if self.calls_run() { quiet() * IN_A_CALL } else { quiet() };
        self.silence.allowed = quiet.max(self.silence.worth);
        if silent >= self.silence.allowed {
            self.tell_silence(silent);
        }
    }

    /// Whether the running turn waits for a word of its agent alone, in a chat someone waits in: the bot's own, or a
    /// thread the user started. A task of the bot's has its watchdog, a run and a workflow's step their time limit, and
    /// a page whoever asked there.
    fn waits_for_its_agent(&self) -> bool {
        self.turn.is_some()
            && self.prompt_id.is_some()
            && !self.stop_requested
            && self.held_done.is_none()
            && self.agent_turn.is_none()
            && self.compacting.is_none()
            && self.perms.is_empty()
            && self.asked.is_empty()
            && self.network_cards.is_empty()
            && self.action_cards.is_empty()
            && self.in_own_chat()
            && self.active_workflow.is_none()
            && (!self.cfg.is_thread() || self.task_source.is_user())
    }

    /// The agent says or does something: its card goes, and it may be silent for twice as long before the next.
    pub(super) fn agent_moved(&mut self) {
        if self.silence.card.is_some() {
            self.silence.was_worth_it();
            self.silence_over(SilenceEnd::Spoke);
        }
        self.silence.starts_over();
    }

    /// The card, if one waits, goes from the chat: the silence ended as `how` says.
    pub(super) fn silence_over(&mut self, how: SilenceEnd) {
        let Some(card) = self.silence.card.take() else { return };
        if let Some(mut entry) = self.hub.store.entry(&card.id) {
            decision::mark_expired(&mut entry.data, "it is over");
            entry.data["removed"] = true.into();
            self.hub.set_entry(&card.id, &entry.data);
        }
        self.report_silence(card.after, how);
    }

    fn report_silence(&self, after: Duration, how: SilenceEnd) {
        turn_went_silent(&self.hub, &self.cfg.backend, self.cfg.chat_kind(), after, how);
    }

    /// Puts up the card of a turn whose agent has been `silent` for that long.
    fn tell_silence(&mut self, silent: Duration) {
        let agent = self.called(&self.cfg);
        let mut ways = vec![("Keep waiting".to_owned(), Way::Wait), (format!("Restart {agent}"), Way::StartAgain)];
        if let Some(next) = self.next_agent_after(Reason::Silent) {
            ways.push((format!("Go on with {next}"), Way::MoveOn));
        }
        let minutes = silent.as_secs() / 60;
        let question =
            format!("{agent} has sent nothing for {minutes} minutes. It may still be at work, or it may be stuck.");
        let choices: Vec<String> = ways.iter().map(|(choice, _)| choice.clone()).collect();
        let mut data = decision::pressed_only(decision::card(&question, &choices, None, Answers::OptionsOnly));
        data["ours"] = true.into();
        self.close_seg();
        // One that couldn't be saved is tried again after as long.
        match self.add_for_user(EntryKind::Notice, data) {
            Some(Entry { id, .. }) => self.silence.card = Some(Card { id, ways, after: silent }),
            None => self.silence.starts_over(),
        }
    }

    /// The user's press on the card (`respondDecision`), `wanted` one of its choices.
    pub(super) async fn answer_silence(&mut self, wanted: &str, reply: Handover<Value>) {
        let Some(reply) = reply.claim() else { return };
        let picked = self.pick_way(wanted);
        let way = picked.as_ref().ok().map(|(_, way)| *way);
        // Before the stop, which may take the agent its whole grace.
        let _ = reply.send(picked.map(|(choice, _)| json!({"choice": choice})));
        match way {
            Some(Way::StartAgain) => {
                let reopens = self.conn.as_ref().is_some_and(|conn| conn.sessions.reopen().is_some());
                self.stop_to(StoppedTo::StartAgain { reopens }, "Starting the agent again…").await;
            }
            Some(Way::MoveOn) => self.stop_to(StoppedTo::MoveOn, "Moving on to the next agent…").await,
            Some(Way::Wait) | None => {}
        }
    }

    /// Marks the card answered with its choice `wanted`.
    fn pick_way(&mut self, wanted: &str) -> Result<(String, Way)> {
        let card = self.silence.card.as_ref().ok_or_else(|| anyhow!("that card expired"))?;
        let mut entry = decision::pending_card(&self.hub.store, &card.id)?;
        let choice = decision::pick(&decision::choices(&entry), wanted, false);
        let picked = choice.and_then(|choice| card.ways.iter().find(|(label, _)| *label == choice).cloned());
        let (choice, way) = picked.ok_or_else(|| anyhow!("no such option on that card"))?;
        decision::mark_answered(&mut entry.data, &choice);
        ensure!(self.hub.set_entry(&entry.id, &entry.data).is_some(), "couldn't save the choice");
        let how = match way {
            Way::Wait => SilenceEnd::KeptWaiting,
            Way::StartAgain => SilenceEnd::StartedAgain,
            Way::MoveOn => SilenceEnd::MovedOn,
        };
        self.report_silence(card.after, how);
        self.silence.card = None;
        if way == Way::Wait {
            self.silence.was_worth_it();
        }
        Ok((choice, way))
    }

    /// The turn stopped to start its silent agent again, having said `text` last, goes on with a new process of it.
    pub(super) async fn start_again(&mut self, reopens: bool, text: &str, done_tx: &mpsc::UnboundedSender<Done>) {
        let untouched = self.untouched(text);
        self.requeue_unheard();
        self.retire(Retired::WentSilent).await;
        if untouched && self.resend_attempt(done_tx).await {
            return;
        }
        let cut = Cut::Failed(Reason::Silent);
        if reopens || !self.hand_to_new_session(cut, done_tx).await {
            self.go_on(cut, done_tx).await;
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
