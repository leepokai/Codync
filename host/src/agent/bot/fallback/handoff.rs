//! A switch the user made to another login (another agent, or another login profile of it: `Cmd::Reconfigure`). The
//! main session is left as on a move down the chain, so the next message carries a recap of the chat; until then a
//! line in the chat says a handoff is pending (`agentSwitch.manual`, `state`), and once it goes, it unfolds to what
//! was carried. A move to another folder, or a switch of model, owes the same recap, without a line. What is owed is
//! kept (`kv` `fallback.handoff.<bot>`), so a host restart in between still carries it. Another login of the same
//! agent, where its logins share their sessions, reopens the session it left instead (`Owed::resume`): the recap is
//! told only when that fails, and the line says which happened. A thread switched while no actor runs owes the same
//! (`owe_switch`).

use super::super::Actor;
use crate::agent::fallback;
use crate::agent::fallback::carry::Change;
use crate::hub::Hub;
use crate::store::{BotConfig, EntryKind, Lane, Store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

fn key(bot: &str) -> String {
    format!("fallback.handoff.{bot}")
}

/// The handoff the next main-chat message carries: its line (none for a move to another folder or model), what the
/// user changed, `relay.recap` as it was owed, and the login it left.
#[derive(Serialize, Deserialize)]
pub(super) struct Owed {
    pub(super) line: Option<String>,
    /// None in a row an older host kept: a folder move then was the only one owed without a line.
    #[serde(default)]
    change: Option<Change>,
    pub(super) from: String,
    pub(super) session: Option<String>,
    login: Option<String>,
    /// The session left is reopened on the login switched to, if it can be (`carries_session`): no recap then.
    #[serde(default)]
    pub(super) resume: bool,
}

impl Owed {
    /// What the recap tells `login`: a move to another folder or model on the same login it left
    /// (`fallback::login::of`) is its own conversation; anything else, one down the chain, another agent's.
    pub(super) fn change(&self, login: &str) -> Change {
        if self.line.is_none() && self.login.as_deref() == Some(login) {
            self.change.unwrap_or(Change::Folder)
        } else {
            Change::Agent
        }
    }
}

/// The line's state (`agentSwitch.state`).
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum State {
    Pending,
    HandedOff,
    /// Nothing was carried: the chat had nothing to tell, or the user started a new session.
    Switched,
}

impl State {
    /// `resumed`: switched into the session it left (`agentSwitch.resumed`).
    fn text(self, from: &str, to: &str, resumed: bool) -> String {
        let what = match self {
            Self::Pending => "Context handoff pending",
            Self::HandedOff => "Context handed off",
            Self::Switched if resumed => "Same session",
            Self::Switched => "Switched",
        };
        format!("{what}: {from} → {to}")
    }
}

/// `line`'s `agentSwitch` set to `state`, with its text.
fn set_state(line: &mut Value, state: State) {
    let change = &line["agentSwitch"];
    let (from, to) = (change["fromName"].as_str().unwrap_or_default(), change["toName"].as_str().unwrap_or_default());
    let text = state.text(from, to, change["resumed"] == true);
    line["agentSwitch"]["state"] = json!(state);
    line["text"] = text.into();
}

/// Bot `cfg` moved to its own folder while no actor ran (`hub::projects::migrate`): its next message carries a recap
/// of `session`, the main session it left, as after a move `Cmd::Reconfigure` makes. A handoff already owed carries it
/// as it is.
pub(crate) fn owe_move(store: &Store, cfg: &BotConfig, session: Option<String>) -> anyhow::Result<()> {
    if store.kv_get(&key(&cfg.id)).is_some() {
        return Ok(());
    }
    let owed = Owed {
        line: None,
        change: Some(Change::Folder),
        from: cfg.backend.clone(),
        session,
        login: Some(fallback::login::of(cfg)),
        resume: false,
    };
    store.kv_set(&key(&cfg.id), &serde_json::to_string(&owed)?)
}

/// Whether a move from agent `from` to `to` can reopen the session `from` left: another login of the same agent,
/// whose logins share their sessions (`Agent::shares_sessions`).
pub(in crate::agent::bot) fn carries_session(from: &str, to: &BotConfig) -> bool {
    from == to.backend
        && codync_agent::accounts::agent(&to.backend).is_some_and(codync_agent::accounts::Agent::shares_sessions)
}

/// Thread `from`, as saved, moved by the user to `to`'s login while no actor runs it (`setThreadModel`): its next
/// message carries the conversation of `session` (its main one), as `Actor::switched_by_user` does. A login that can't
/// reopen that session (`carries_session`) lets it go: it starts a new one, told the thread so far.
pub(crate) fn owe_switch(hub: &Hub, from: &BotConfig, to: &BotConfig, session: Option<String>) -> anyhow::Result<()> {
    if fallback::login::of(to) == fallback::login::of(from) {
        return Ok(());
    }
    let owed: Option<Owed> = hub.store.kv_get(&key(&from.id)).and_then(|v| serde_json::from_str(&v).ok());
    let left = owed.as_ref().map(|o| (o.from.clone(), o.session.clone()));
    let left = left.or_else(|| session.map(|s| (from.backend.clone(), Some(s))));
    let resume = left.as_ref().is_some_and(|(agent, _)| carries_session(agent, to));
    if owe(hub, &from.id, from, to, owed, left) {
        crate::analytics::agent_switched_by_user(hub, &to.backend, to.login_profile.is_some());
    }
    if !resume {
        hub.store.set_session(&to.id, None)?;
        // Its new conversation starts empty: the header's ring goes until its agent reports again (as
        // `Actor::set_session` does for a running thread).
        crate::chat::work::context_use::forget(hub, &to.id);
    }
    Ok(())
}

/// What the chat calls the agent `cfg` runs, with its login profile ("Claude Code (Work)").
fn called(store: &Store, cfg: &BotConfig) -> String {
    fallback::named(store, &cfg.backend, cfg.login_profile.as_deref())
}

/// Owes `bot`'s next message a recap of `left` (the agent and session the conversation was on) for the user's switch
/// from `from` to `to`, with a pending line in its chat. A line still pending (`owed`) moves on instead. Whether a
/// new switch was owed.
fn owe(
    hub: &Hub,
    bot: &str,
    from: &BotConfig,
    to: &BotConfig,
    owed: Option<Owed>,
    left: Option<(String, Option<String>)>,
) -> bool {
    let to_name = called(&hub.store, to);
    if let Some(mut owed) = owed
        && let Some(id) = owed.line.clone()
        && let Some(mut line) = hub.store.entry(&id)
    {
        // Back where it came from: the line names the login it just left instead.
        if line.data["agentSwitch"]["fromName"] == to_name.as_str() {
            line.data["agentSwitch"]["from"] = from.backend.clone().into();
            line.data["agentSwitch"]["fromName"] = called(&hub.store, from).into();
        }
        line.data["agentSwitch"]["to"] = to.backend.clone().into();
        line.data["agentSwitch"]["toName"] = to_name.into();
        if let Some(change) = line.data["agentSwitch"].as_object_mut() {
            change.remove("resumed");
        }
        set_state(&mut line.data, State::Pending);
        hub.set_entry(&id, &line.data);
        owed.resume = carries_session(&owed.from, to);
        keep(hub, bot, &owed);
        return false;
    }
    let Some((agent, session)) = left else { return false };
    let mut data = json!({
        "style": "info",
        "agentSwitch": {
            "from": from.backend, "to": to.backend, "back": false, "reason": null, "resetsAt": null,
            "carried": null, "manual": true, "fromName": called(&hub.store, from), "toName": to_name,
        },
    });
    set_state(&mut data, State::Pending);
    // In the bot's own chat, whichever lane a running turn is in: the recap is of that chat.
    let main = Lane::main(bot);
    let Some(line) = hub.add_entry(&main, EntryKind::Notice, hub.store.max_turn(bot), &data).map(|e| e.id) else {
        return false;
    };
    let resume = carries_session(&agent, to);
    keep(hub, bot, &Owed { line: Some(line), change: Some(Change::Agent), from: agent, session, login: None, resume });
    true
}

fn keep(hub: &Hub, bot: &str, owed: &Owed) {
    let saved = serde_json::to_string(owed).map_err(anyhow::Error::from);
    super::park::logged(bot, "keep the owed handoff", saved.and_then(|v| hub.store.kv_set(&key(bot), &v)));
}

impl Actor {
    pub(super) fn owed(&self) -> Option<Owed> {
        self.hub.store.kv_get(&key(&self.base.id)).and_then(|v| serde_json::from_str(&v).ok())
    }

    /// `Cmd::Reconfigure`, before the bot takes `to`: from a login that has a conversation to another one, the next
    /// message carries it, or reopens it where `to` can (`carries_session`). A second switch before that message moves the
    /// same line on.
    pub(in crate::agent::bot) fn switched_by_user(&mut self, to: &BotConfig) {
        if fallback::login::of(to) == fallback::login::of(&self.cfg) {
            return;
        }
        let owed = self.owed();
        let pending = owed.as_ref().and_then(|o| o.line.as_deref()).and_then(|id| self.hub.store.entry(id)).is_some();
        if !pending {
            if self.session_id.is_none() && owed.is_none() {
                return;
            }
            // A move to another folder still owed: the recap is of the session that move left.
            if self.relay.recap.is_none() {
                self.relay.recap = owed.as_ref().map(|o| (o.from.clone(), o.session.clone()));
            }
            self.owe_recap();
        }
        if owe(&self.hub, &self.base.id, &self.cfg, to, owed, self.relay.recap.clone()) {
            crate::analytics::agent_switched_by_user(&self.hub, &to.backend, to.login_profile.is_some());
        }
    }

    /// `Cmd::Reconfigure` to another folder or model (`change`) on the same login: the agent starts again in a new
    /// session (`restart_agent`), so the next message carries a recap of the chat, as after a switch of login. No
    /// line: the chat shows the folder or model in the bot's settings, not as a step of its conversation. A handoff
    /// already owed carries it as it is; with no session and none owed there is no conversation to carry.
    pub(in crate::agent::bot) fn changed_in_place(&mut self, change: Change) {
        self.owe_in_place(change, false);
    }

    /// The chain moved the bot to another model on its login (`settle_model`): the agent reopens its session on it,
    /// and only when that fails is the recap told (`Owed::resume`).
    pub(in crate::agent::bot) fn changed_model_in_place(&mut self) {
        self.owe_in_place(Change::Model, true);
    }

    fn owe_in_place(&mut self, change: Change, resume: bool) {
        if self.owed().is_some() || (change == Change::Model && self.session_id.is_none()) {
            return;
        }
        self.owe_recap();
        let Some((from, session)) = self.relay.recap.clone() else { return };
        let login = Some(fallback::login::of(&self.cfg));
        keep(&self.hub, &self.base.id, &Owed { line: None, change: Some(change), from, session, login, resume });
    }

    /// A rebase into a new session (`rebase`, an agent with no compact command): the next message carries a recap of
    /// the chat, kept across a host restart.
    pub(in crate::agent::bot) fn owe_rebase(&mut self) {
        self.owe_in_place(Change::Rebase, false);
    }

    /// A rewind (`rewind`): the session was let go, so the next message carries a recap of the chat as it stands now,
    /// told as a rewind, on the agent the bot is on. Not from a session: its summary holds what was taken back.
    pub(in crate::agent::bot) fn owe_rewind(&mut self) {
        let login = Some(fallback::login::of(&self.cfg));
        let from = self.cfg.backend.clone();
        let owed = Owed { line: None, change: Some(Change::Rewind), from, session: None, login, resume: false };
        keep(&self.hub, &self.base.id, &owed);
    }

    /// A rewind's recap is still owed: the next message's new session hears the chat as it stands from it.
    pub(in crate::agent::bot) fn rewind_owed(&self) -> bool {
        self.owed().is_some_and(|owed| owed.change == Some(Change::Rewind))
    }

    /// The user's switch stops being pending: handed off with what `carry_in` put on its line once the prompt went
    /// (`told`), or switched when that was nothing, or the user started a new session instead (`told`: false).
    pub(in crate::agent::bot) fn handed_off(&self, told: bool) {
        let Some(owed) = self.owed() else { return };
        if let Some(id) = &owed.line
            && let Some(mut line) = self.hub.store.entry(id)
        {
            if !told {
                line.data["agentSwitch"]["carried"] = Value::Null;
            }
            let carried = line.data["agentSwitch"]["carried"].is_string();
            set_state(&mut line.data, if carried { State::HandedOff } else { State::Switched });
            self.hub.set_entry(id, &line.data);
        }
        super::park::logged(&self.base.id, "forget the owed handoff", self.hub.store.kv_delete(&key(&self.base.id)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handoff_an_older_host_kept_is_still_owed() {
        let parse = |v: &str| serde_json::from_str::<Owed>(v).expect("an older host's row parses");
        let switch = parse(r#"{"line":"e1","from":"claude","session":"s1","login":null}"#);
        assert_eq!(switch.change("codex"), Change::Agent);
        let moved = parse(r#"{"line":null,"from":"claude","session":"s1","login":"claude"}"#);
        assert_eq!(moved.change("claude"), Change::Folder);
        assert_eq!(moved.change("codex"), Change::Agent, "carried down the chain, told as another agent");
    }
}
