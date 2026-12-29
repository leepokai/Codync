//! A turn its agent refused until the user signs in: the sign-in card that asks them to, in the chat they are in (a
//! background thread's goes to its bot's chat, marked as its task's, with a line in the thread's own transcript), holding
//! the turn's messages until they have. A thread's task isn't over then: it waits, needing the user, and goes on in
//! the same thread once they've signed in (`Held::SignIn`).

use super::held::Held;
use super::{Actor, NoticeStyle};
use crate::agent::login_profiles::Login;
use crate::analytics::{self, Event};
use crate::market::agent_sign_in;
use crate::remote::push::{self, AlertKind, AlertSource, Words};
use crate::store::{Lane, now_ms};
use serde_json::json;
use std::time::Duration;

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
            let env = crate::agent::auth::saved_vars(&self.hub.store, &login.backend).unwrap_or_default();
            codync_agent::backends::note_prompt_refused(&login.backend, &env);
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
            // A group chat asks in its room, as its bot.
            None => (self.author(), self.lane.for_user(&self.cfg.id)),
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

    /// A routine run's turn failed with `e` because its agent needs the user (a sign-in, an install): its routine
    /// waits for that agent instead of trying again (`routines::setup`).
    /// A sign-in counts only where it would ask for one (`invite_sign_in`): online, for an agent Codync signs in to.
    /// Whether the routine already waits for that login, so its sign-in card is in the chat already.
    pub(super) fn note_routine_setup(&self, e: &anyhow::Error) -> bool {
        use crate::routines::setup::{Need, Setup};
        let crate::chat::work::Source::Routine { run, .. } = &self.task_source else { return false };
        let setup = match Setup::of(e) {
            Some(Setup::SignIn)
                if self.relay.offline() || codync_agent::backends::harness(&self.cfg.backend).is_none() =>
            {
                return false;
            }
            Some(setup) => setup,
            None => return false,
        };
        let profile = Login::of(&self.hub.store, &self.cfg).profile;
        let need = Need { agent: self.cfg.backend.clone(), profile, setup };
        self.hub.routines.needs_setup(&self.hub.store, run, need)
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
                Words::Ours(&title),
                Words::Ours(&held.needs().unwrap_or_default()),
                AlertKind::NeedsInput,
                AlertSource::Card,
                None,
            );
        }
    }
}
