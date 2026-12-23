//! What a session that should have begun as a fork of its home's (`super::super::fork`) is told instead when it can't:
//! on another agent or login than its home runs, on an agent that can't fork, or after a refused fork. It hears what
//! the home's own next agent would (`carry::Recap`), read as the home's chat stands now, so a group chat answers and a
//! thread works knowing its chat on every agent of the chain.

use super::super::Actor;
use super::{fallback, park, window};
use crate::agent::fallback::carry::{self, Change};
use crate::agent::login_profiles::Login;
use crate::analytics::Carried;
use crate::hub::Hub;
use crate::prompt::{NoteKind, note};
use crate::store::{BotConfig, EntryKind, Lane};

/// Told a group chat's new session when its home has nothing to hand over.
const NOTHING: &str = "This session is new and holds nothing of your own chat (with the user, or your thread's): there \
was nothing to pass on. Don't guess at what was said or done there: look it up with your tools, or say you don't know.";

/// Bot `base` as the agent its main session is on now runs it; none on an agent that left its chain.
fn running(hub: &Hub, base: &BotConfig) -> Option<BotConfig> {
    let step = park::on_step(&hub.store, base)?;
    let mut cfg = fallback::effective(base, step);
    // On another model of that login while its own is used up (`settle_model`).
    if let Some(on) = hub.runtime(&base.id).agent_step.filter(|on| on.step == step) {
        cfg.model = on.model;
    }
    Some(cfg)
}

impl Actor {
    /// Whether this chat runs the agent `home`'s main session is on now, on the same login, whichever step of their
    /// chains that is: what a fork of that session needs. A thread also needs its model, which its settings can pick
    /// apart from its chat's.
    pub(in crate::agent::bot) fn runs_as(&self, home: &BotConfig) -> bool {
        running(&self.hub, home).is_some_and(|on| {
            fallback::login::of(&on) == fallback::login::of(&self.cfg)
                && (self.cfg.is_group_chat() || on.model == self.cfg.model)
        })
    }

    /// Owes this chat's new session, which isn't a fork, what its home's chat holds now: the next message carries it
    /// (`carry_in`). A group chat whose home has nothing to tell is told that. Whether there was something.
    pub(in crate::agent::bot) fn owe_home(&mut self) -> bool {
        let told = self.home_recap();
        let handed = told.is_some();
        self.relay.home = told.or_else(|| self.cfg.is_group_chat().then(|| note(NoteKind::NewChat, NOTHING)));
        handed
    }

    /// This chat's new session is a fork: what one before it was still owed is in there.
    pub(in crate::agent::bot) fn owe_no_home(&mut self) {
        self.relay.home = None;
    }

    fn home_recap(&self) -> Option<String> {
        let home = self.hub.store.bot(&self.fork_home()).ok().flatten()?;
        let id = &home.config.id;
        let window = self.agent_window().or_else(|| window(&self.hub.store, id, &fallback::login::of(&self.cfg)));
        // This chat's own recap goes too: the home's is the background to it.
        let share = if self.relay.recap.is_some() || self.owed().is_some() { 2 } else { 1 };
        let room = window.map(|w| carry::room(w) / share);
        let doing = self.home_note(id);
        let (text, _) =
            self.recap_text(id, &self.cfg.backend, home.session_id.as_deref(), room, Change::Chat, doing.as_deref())?;
        let on_profile = Login::of(&self.hub.store, &self.cfg).profile.is_some();
        let known = room.is_some();
        crate::analytics::handoff_carried(&self.hub, &self.cfg.backend, on_profile, Carried::Chat, text.len(), known);
        Some(text)
    }

    /// The last progress note of the turn that runs in `home` now, which no message of its chat holds yet. A turn that
    /// was stopped, or answered through `send_message`, leaves its own behind: what it was doing is over.
    fn home_note(&self, home: &str) -> Option<String> {
        let running = self.hub.runtime(home);
        let started = running.started_at.filter(|_| running.turn_runs() && !running.turn_ended())?;
        let last = self.hub.store.last_of_kind(&Lane::main(home), EntryKind::Agent, self.fresh(home))?;
        if last.created_at < started || last.data["final"] == true {
            return None;
        }
        last.data["text"].as_str().map(str::to_owned)
    }
}
