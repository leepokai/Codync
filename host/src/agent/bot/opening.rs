//! A turn's start waits on its agent for the session it works in, then for the bot's model, mode and Fast mode there.
//! An agent may ask the user before it answers one of these requests (Hermes before a switch to a model that would
//! read a long conversation again), and one that hangs answers none. So the start goes on listening: what the agent
//! asks is a card as in a running turn, and what would end a running turn cuts the start short
//! ([`Actor::open_session`]).

use super::updates::allows;
use super::{Actor, Cmd, Done, recv_incoming, rewind};
use crate::analytics::{self, StalledStart};
use crate::chat::work::SetupTimedOut;
use anyhow::Result;
use codync_agent::acp::{Incoming, Request, opens_session};
use futures::future::{BoxFuture, OptionFuture};
use serde_json::{Value, json};
use std::pin::pin;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// How long an agent may take to answer a session request, not counting the time a card waits on the user.
pub(super) const SESSION_TIMEOUT: Duration = Duration::from_mins(3);
/// A start cut short after an agent kept one of its requests this long is counted (`session_start_stalled`): the user had
/// waited on it.
const STALLED: Duration = Duration::from_secs(10);

/// A request of a turn's start the agent hasn't answered.
#[derive(Clone, Copy)]
pub(super) struct Unanswered {
    method: &'static str,
    since: Instant,
    /// It asked the user something before it answers.
    asked: bool,
}

/// The user turned down what the agent asked before it answered a request of a turn's start (the context of the error
/// it answered).
#[derive(Debug)]
pub(crate) struct TurnedDown;

impl std::fmt::Display for TurnedDown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("you turned it down")
    }
}

impl std::error::Error for TurnedDown {}

/// How opening a turn's session went.
pub(super) enum Opened {
    /// It is up. The prompt rebuilt for it, if it was (`settle_session`).
    Up(Option<String>),
    /// The start was cut short: what ends the turn waits in the inbox ([`Actor::end_cut_start`]).
    Cut,
}

impl Actor {
    /// Whether a turn starts: no prompt of the host's went out in it, and the agent didn't begin it by itself.
    pub(super) fn starts(&self) -> bool {
        self.turn.is_some() && self.prompt_id.is_none() && self.agent_turn.is_none()
    }

    /// Opens the session of the turn that starts and readies it ([`Self::ready_session`]), unless something ends the
    /// turn first or its time limit passes. What is cut short leaves no session behind the host doesn't know
    /// ([`Self::drop_unanswered`]), and the agent is still owed the restart it was.
    pub(super) async fn open_session(&mut self, entry_ids: &[String], hidden: bool) -> Result<Opened> {
        let (restart, when_free, moved) = (self.restart_before_turn, self.restart_when_free, self.model_moved);
        let (inbox, ends) = (self.inbox.clone(), self.ends_start());
        let time_is_up = OptionFuture::from(self.routine_deadline.map(|at| tokio::time::sleep_until(at.into())));
        // Behind a pointer: all a start goes through is too deep for the compiler to check as part of what starts it.
        let ready: BoxFuture<'_, _> = Box::pin(self.ready_session(entry_ids, hidden));
        let (opened, whole) = tokio::select! {
            biased;
            () = inbox.until(ends) => (Ok(Opened::Cut), false),
            Some(()) = time_is_up => (Err(SetupTimedOut.into()), false),
            opened = ready => (opened.map(Opened::Up), true),
        };
        if opened.is_err() {
            // Nobody can answer them any more: the turn ends here, or starts again on another agent.
            self.expire_perms();
        }
        if !whole {
            self.restart_before_turn |= restart;
            self.restart_when_free = self.restart_when_free.or(when_free);
            self.model_moved |= moved;
            self.start_cut = opened.is_ok();
            self.drop_unanswered().await;
        }
        self.hear_early().await;
        opened
    }

    /// What ends the turn that starts, as it would end once it runs.
    fn ends_start(&self) -> impl Fn(&Cmd) -> bool + use<> {
        let (hub, bot, step) = (self.hub.clone(), self.cfg.id.clone(), self.active_workflow.clone());
        // Any other turn a rewind waits for (`Actor::rewind`).
        let in_chat = self.lane.chat == bot && self.slot().is_none();
        move |cmd| match cmd {
            Cmd::Stop { .. } | Cmd::CancelGroup | Cmd::NewSession | Cmd::Shutdown => true,
            Cmd::WorkflowStop { step_id } => step.as_ref() == Some(step_id),
            Cmd::Rewind { entry_id, .. } => in_chat && rewind::target(&hub, &bot, entry_id).is_ok(),
            _ => false,
        }
    }

    /// A turn whose start was cut short ends once what cut it was heard, as a running one does once its agent stopped.
    /// Not as the host stops: the next one starts it again.
    pub(super) async fn end_cut_start(&mut self, done_tx: &mpsc::UnboundedSender<Done>) {
        if self.start_cut && !self.inbox.waits(self.ends_start()) {
            self.start_cut = false;
            self.turn_ended(Ok(json!({"stopReason": "cancelled"})), done_tx).await;
        }
    }

    /// A start was cut short while its agent hadn't answered a request, or before the session it opened was the turn's.
    /// An agent that can resume stops, so a session it might still open goes with its process, and so does what keeps
    /// it from answering; one that can't keeps running rather than lose the sessions it has.
    async fn drop_unanswered(&mut self) {
        let Some(conn) = self.conn.as_mut() else { return };
        let unanswered = conn.unanswered.take();
        let opening = std::mem::take(&mut conn.opening);
        if unanswered.is_none() && !opening {
            return;
        }
        let resumes = conn.sessions.reopen().is_some();
        if let Some(unanswered) = unanswered.filter(|held| held.asked || held.since.elapsed() >= STALLED) {
            self.report_stalled(unanswered, StalledStart::Stopped);
        }
        if resumes {
            return self.kill_agent().await;
        }
        // ponytail: that session lasts until the agent next stops; keep the cut-short request's Answer past the
        // time limit and session/close the id it returns, if that ever matters.
        tracing::warn!(bot = %self.cfg.id, "a session request was cut short; the agent can't resume, so it keeps running");
    }

    /// The agent's answer to a request of a turn's start; none once it took [`SESSION_TIMEOUT`]. Its question to the
    /// user is a card meanwhile, and the time starts again once that is answered.
    pub(super) async fn answer_in_start(&mut self, method: &'static str, params: Value) -> Option<Result<Value>> {
        let conn = self.conn.as_mut()?;
        let (acp, inbox) = (conn.acp.clone(), self.inbox.clone());
        conn.unanswered = Some(Unanswered { method, since: Instant::now(), asked: false });
        let (mut listens, mut turned_down) = (true, false);
        let mut answer = pin!(acp.request(method, params));
        let mut limit = pin!(tokio::time::sleep(SESSION_TIMEOUT));
        let answered = loop {
            tokio::select! {
                biased;
                answered = &mut answer => break Some(answered),
                said = recv_incoming(&mut self.conn), if listens => match said {
                    Some(Incoming::Request(request)) => self.asked_in_start(method, request).await,
                    Some(Incoming::Update(update)) => {
                        if let Some(conn) = self.conn.as_mut() {
                            conn.early.push_back(update);
                        }
                    }
                    // Neither is about a turn that runs: this one's prompt isn't out yet.
                    Some(Incoming::Notification { .. } | Incoming::OwnTurn { .. }) => {}
                    // The request fails with it.
                    Some(Incoming::Closed { .. }) | None => listens = false,
                },
                Cmd::Permission { entry_id, option_id } = inbox.take(
                    |cmd| matches!(cmd, Cmd::Permission { entry_id, .. } if self.perms.contains_key(entry_id)),
                ) => {
                    let card = self.hub.store.entry(&entry_id);
                    turned_down |= !card.is_some_and(|card| allows(&card, option_id.as_deref()));
                    self.answer_permission(&entry_id, option_id).await;
                    limit.as_mut().reset(tokio::time::Instant::now() + SESSION_TIMEOUT);
                }
                () = &mut limit, if self.perms.is_empty() => break None,
            }
        };
        let outcome = match &answered {
            Some(Ok(_)) => StalledStart::Allowed,
            Some(Err(_)) if turned_down => StalledStart::TurnedDown,
            Some(Err(_)) => StalledStart::Failed,
            None => StalledStart::Timeout,
        };
        self.wait_over(outcome);
        match answered {
            Some(Err(error)) if turned_down => Some(Err(error.context(TurnedDown))),
            answered => answered,
        }
    }

    /// The wait for an answer ended in `outcome`: its cards go unless the agent did what was asked, and it is counted
    /// where the user was asked or no answer came.
    fn wait_over(&mut self, outcome: StalledStart) {
        let unanswered = self.conn.as_mut().and_then(|conn| conn.unanswered.take());
        let stalled = unanswered.filter(|held| held.asked || outcome == StalledStart::Timeout);
        let Some(unanswered) = stalled else { return };
        if unanswered.asked && outcome != StalledStart::Allowed {
            // It waits for no answer to what it asked any more.
            self.expire_perms();
            self.continue_when_answered();
        }
        self.report_stalled(unanswered, outcome);
    }

    /// The agent asks something before it answers `method`: a permission is a card, unless it comes with the history of
    /// a session that opens again. Anything else gets what it would with no turn running.
    async fn asked_in_start(&mut self, method: &str, request: Request) {
        let replays = opens_session(method) && method != "session/new";
        let Some(permission) = request.permission().filter(|_| !replays) else {
            return self.answer_outside_turn(request).await;
        };
        let cards = self.perms.len();
        self.on_permission(request, permission).await;
        if self.perms.len() > cards
            && let Some(unanswered) = self.conn.as_mut().and_then(|conn| conn.unanswered.as_mut())
        {
            unanswered.asked = true;
        }
    }

    /// What the agent said while the start waited on its answers.
    async fn hear_early(&mut self) {
        while let Some(update) = self.conn.as_mut().and_then(|conn| conn.early.pop_front()) {
            self.hear_before_prompt(Incoming::Update(update)).await;
        }
    }

    /// What came in before the turn's prompt: a permission gets the answer it would have had a moment ago, and of the
    /// chatter counts what does with no turn running. A turn the agent began by itself meanwhile goes on in this one.
    pub(super) async fn hear_before_prompt(&mut self, inc: Incoming) {
        match inc {
            inc @ (Incoming::Request(_) | Incoming::Update(_))
                if self.agent_turn.is_some() || self.goes_on_untold() =>
            {
                self.on_incoming(Some(inc)).await;
            }
            Incoming::Request(request) => self.answer_outside_turn(request).await,
            Incoming::Update(update) => self.on_update_at_rest(update).await,
            _ => {}
        }
    }

    fn report_stalled(&self, unanswered: Unanswered, outcome: StalledStart) {
        let Unanswered { method, since, asked } = unanswered;
        let (request, seconds) = (method.trim_start_matches("session/"), since.elapsed().as_secs());
        tracing::info!(bot = %self.cfg.id, request, ?outcome, asked, seconds, "a turn's start stalled");
        analytics::session_start_stalled(&self.hub, &self.cfg.backend, request, outcome, seconds, asked);
    }
}

#[cfg(all(test, unix))]
mod tests;
