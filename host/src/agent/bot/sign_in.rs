//! A turn its agent refused until the user signs in: the sign-in card that asks them to, in the chat they are in (a
//! background thread's goes to its bot's chat, marked as its task's, with a line in the thread's own transcript), holding
//! the turn's messages until they have. A thread's task isn't over then: it waits, needing the user, and goes on in
//! the same thread once they've signed in. [`Held`] names the other way a task goes on past its turn's end too: what
//! the turn left running in the background (#634).

use super::{Actor, NoticeStyle};
use crate::agent::login_profiles::Login;
use crate::analytics::{self, Event};
use crate::chat::work::Outcome;
use crate::market::agent_sign_in;
use crate::remote::push::{self, AlertKind};
use crate::store::{Lane, now_ms};
use serde_json::json;
use std::time::Duration;

/// Why a thread's task goes on past its turn's end: the messages of a turn that failed for a sign-in, held or sent
/// again, or what the turn left running in the background.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Held {
    /// They went out again at once, to a new agent process.
    Again,
    /// A sign-in card holds them until the user signs in to agent `backend` (as the chat names it: `name`).
    SignIn { name: String, backend: String },
    /// The turn ended while work it started in the background still ran: a message from the host asks the thread to
    /// wait for it and report then, or one the user wrote takes the turn first (`work::finished`, #634).
    Background,
    /// Every agent of its chain rests: its messages go out again at `at` (ms), when the first one recovers
    /// (`fallback::resend`), unless the user cancels it.
    Resend { at: i64 },
    /// It failed offline: its messages go out again once the computer is back online (`fallback::resend`).
    Network,
    /// Its turn ended while its `request_decision` card waits (`question`): the user's choice comes as its next
    /// message, and its task goes on with it.
    Choice { question: String },
    /// Its turn ended while its `ask_chat` question waits: the chat's answer comes as its next message.
    Question,
}

impl Held {
    /// What a thread whose task waits on this reads as its activity: the sign-in it needs (the network: what it waits
    /// for, working on, `turn`). None once its messages went out again.
    pub(super) fn needs(&self) -> Option<String> {
        match self {
            Self::SignIn { name, .. } => Some(format!("Needs {name} sign-in")),
            Self::Resend { .. } => Some("Waiting for a usage limit to reset".into()),
            Self::Network => Some("Waiting for the network to come back".into()),
            Self::Choice { question } => Some(format!("Asks: {question}")),
            // It waits on its chat, not the user: its phase says so (`awaiting: chat`).
            Self::Again | Self::Background | Self::Question => None,
        }
    }
}

impl Actor {
    /// When `e` asks for signing in: marks the harness signed out and puts a sign-in card in the
    /// chat, which sends this turn's messages again once the user has signed in. Whether it did.
    /// A process older than the turn may hold a sign-in replaced since: a new one tries its messages first.
    pub(super) fn invite_sign_in(&mut self, e: &anyhow::Error) -> bool {
        let backend = self.cfg.backend.clone();
        // Offline, a sign-in can't be told from the network failing: the turn waits for the network.
        if self.relay.offline()
            || codync_agent::backends::harness(&backend).is_none()
            || !codync_agent::acp::needs_sign_in(e)
        {
            return false;
        }
        // The process keeps the credentials it started with (Claude's revoked token).
        self.restart_stale();
        let held = self.held_for_sign_in().to_vec();
        if self.process_predates_turn() && !held.is_empty() {
            match agent_sign_in::send_again(&self.hub, held.iter().map(String::as_str)) {
                Ok(()) => {
                    self.relay.held = Some(Held::Again);
                    return true;
                }
                Err(error) => tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't retry"),
            }
        }
        let login = Login::of(&self.hub.store, &self.cfg);
        self.note_signed_out(&login);
        // An agent above this one recovers by itself: the turn goes back to the top then (its failure notice says
        // when), and the card is there for whoever wants this agent too.
        if self.go_back_to_top_when_ready() {
            self.sign_in_card(&login, &[]);
            return false;
        }
        self.sign_in_card(&login, &held)
    }

    /// `login` refused the bot's prompt for auth: a login profile, or the computer's own login. Only that one
    /// reads signed out, also over a check that still says signed in (`claude auth
    /// status` with a revoked token).
    pub(super) fn note_signed_out(&self, login: &Login) {
        if let Some(profile) = &login.profile {
            if crate::agent::login_profiles::note_signed_in(&self.hub.store, profile, false) {
                // Signed out, it leaves the Usage screens.
                crate::usage::login_profiles_changed(&self.hub);
            }
        } else {
            codync_agent::backends::set_signed_in(&login.backend, Some(false));
            codync_agent::backends::note_prompt_refused(&login.backend);
        }
    }

    /// The agent's process was already running when this turn started.
    fn process_predates_turn(&self) -> bool {
        let (Some(conn), Some(started_at)) = (&self.conn, self.hub.runtime(&self.id()).started_at) else {
            return false;
        };
        let turn_age = Duration::from_millis(u64::try_from(now_ms() - started_at).unwrap_or(0));
        conn.started.elapsed() > turn_age
    }

    /// `login`'s sign-in card where the user is, holding `entries`: in the chat, or, from a thread, in its bot's chat
    /// with a line in the thread's own saying so. Whether it's there.
    pub(super) fn sign_in_card(&mut self, login: &Login, entries: &[String]) -> bool {
        if codync_agent::backends::harness(&login.backend).is_none() {
            return false;
        }
        let mark = crate::chat::work::mark(&self.hub.store, &self.cfg);
        let (bot, lane) = match &mark {
            Some(mark) => (mark.bot.as_str(), Lane::main(&mark.bot)),
            // A group reply thread asks in its room, as its bot.
            None => (self.author(), self.lane.clone()),
        };
        if let Err(error) = agent_sign_in::invite(&self.hub, bot, &lane, login, entries, mark.as_ref()) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't ask to sign in");
            return false;
        }
        let name = self.named(&login.backend, login.profile.as_deref());
        if mark.is_some() {
            self.notice(&format!("Asked in the chat to sign in to {name}."), NoticeStyle::Info);
        }
        if !entries.is_empty() {
            self.relay.held = Some(Held::SignIn { name, backend: login.backend.clone() });
        }
        true
    }

    /// The turn is over: a thread's task ends with `outcome` (its last message is its report to its bot), unless it
    /// goes on past a sign-in (its message held for one, or sent again) or waits on what it left running in the
    /// background, which this returns. The bot's own turns always end.
    pub(super) fn end_task(&mut self, outcome: impl FnOnce() -> Outcome) -> Option<Held> {
        let held = self.relay.held.take().filter(|_| self.cfg.is_thread());
        if held.is_some() {
            return held;
        }
        let outcome = outcome();
        if let Some(waits) = self.waits_for_answer(&outcome) {
            return Some(waits);
        }
        self.turn_over(outcome).then_some(Held::Background)
    }

    /// A thread's turn that ended well while its question is open (`request_decision`'s card, `ask_chat`): its task
    /// isn't over, it waits for the answer, which comes as its next message and goes on in a turn of its own.
    fn waits_for_answer(&self, outcome: &Outcome) -> Option<Held> {
        if !self.cfg.cards_in_chat() || !self.cfg.in_box() || !matches!(outcome, Outcome::Done(_)) {
            return None;
        }
        if let Some(question) = self.open_question() {
            return Some(Held::Choice { question });
        }
        crate::chat::work::ask_chat::waits(&self.hub, &self.cfg.id).then_some(Held::Question)
    }

    /// After a thread's turn ended (its runtime reads `held.needs()`): a task that waits for a sign-in needs the
    /// user, who is told so in its bot's chat.
    pub(super) fn wait_for_sign_in(&self, held: Option<&Held>) {
        let Some(held @ Held::SignIn { backend, .. }) = held else { return };
        let properties = json!({"agent": backend, "source": self.task_source.kind()});
        analytics::capture(&self.hub, Event::WorkNeedsSignIn, properties.as_object().cloned().unwrap_or_default());
        if let Ok(Some(chat)) = self.hub.store.bot(self.cfg.owner()) {
            let title = format!("{} needs you", self.cfg.name);
            push::notify(
                &self.hub,
                &self.alert_target(chat.config),
                None,
                &title,
                &held.needs().unwrap_or_default(),
                AlertKind::NeedsInput,
                None,
            );
        }
    }
}
