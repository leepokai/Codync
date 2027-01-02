//! Where each agent's conversation waits while another one answers. Moving to another agent parks the main session
//! under the old agent (`kv` `fallback.session.<bot>.<agent>`) and resumes the new agent's own, so going back picks
//! up where it was. Two steps on one login, on two models, share its session. `bots.session_id` is always the session
//! of the agent the bot is on; `fallback.on.<bot>` names that step (`fallback::step_key`) for a host restart.

use super::super::Actor;
use crate::agent::fallback;
use crate::chat::memory::section::fresh_key;
use crate::hub::{AgentStep, Hub};
use crate::store::{BotConfig, Store};

fn on_key(bot: &str) -> String {
    format!("fallback.on.{bot}")
}

/// Bot `bot` is on one of its fallbacks: its main session is that agent's.
pub(crate) fn on_fallback(store: &Store, bot: &str) -> bool {
    store.kv_get(&on_key(bot)).is_some()
}

/// `login`: the step's login (`fallback::login`), an agent's id when it runs on the computer's own.
fn parked_key(bot: &str, login: &str) -> String {
    format!("fallback.session.{bot}.{login}")
}

/// The chat's last entry when the main session left the agent on `login`: what it saw.
fn left_key(bot: &str, login: &str) -> String {
    format!("fallback.left.{bot}.{login}")
}

/// A login can open several sessions over its lifetime. Bind the delta to the one
/// that left. Older unbound positions safely fall back to a fresh recap.
#[derive(serde::Serialize, serde::Deserialize)]
struct Position {
    session: String,
    through: i64,
    revision: i64,
}

impl Position {
    fn confirmed(&self, store: &Store, bot: &str, opened: &str) -> Option<i64> {
        if self.session != opened || self.through < 0 || self.through > store.last_seq(bot) {
            return None;
        }
        let revised = store
            .revised_before(bot, self.through, self.revision)
            .inspect_err(|error| tracing::warn!(error = format!("{error:#}"), "could not verify the parked chat"))
            .ok()?;
        (!revised).then_some(self.through)
    }
}

impl Actor {
    pub(super) fn left(&self) -> Option<i64> {
        let key = left_key(&self.base.id, &fallback::login::of(&self.cfg));
        let position: Position = self.hub.store.kv_get_json(&key)?;
        position.confirmed(&self.hub.store, &self.base.id, self.session_id.as_deref()?)
    }
}

/// This bookkeeping failing costs a resume or a catch-up, not the turn: logged.
pub(super) fn logged(bot: &str, what: &str, result: anyhow::Result<()>) {
    if let Err(error) = result {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't {what}");
    }
}

/// The step of its chain the bot's main session is on, or was on when it last ran (0: its own agent), as kept for a
/// host restart.
pub(crate) fn kept_step(store: &Store, base: &BotConfig) -> usize {
    store.kv_get(&on_key(&base.id)).and_then(|b| fallback::step_of(base, &b)).unwrap_or(0)
}

/// The step of its chain the bot's main session is on now; none on an agent that left the chain.
pub(super) fn on_step(store: &Store, base: &BotConfig) -> Option<usize> {
    store.kv_get(&on_key(&base.id)).map_or(Some(0), |on| fallback::step_of(base, &on))
}

/// Thread `was`, which no actor runs, once its chain became `now`'s: the step of `was` its main session is on (its
/// session is that agent's) when `now` no longer has it.
pub(crate) fn lost_step(store: &Store, was: &BotConfig, now: &BotConfig) -> Option<usize> {
    let on = store.kv_get(&on_key(&was.id))?;
    let step = fallback::step_of(was, &on).filter(|&step| step > 0)?;
    fallback::step_of(now, &on).is_none().then_some(step)
}

/// Bot `base`, which no actor runs, goes back to its own agent: its next start resumes there, not on the fallback it
/// was on (`kept_step`). Its session is the fallback's: the switch that owes the recap is the caller's (`owe_switch`).
pub(crate) fn leave_fallback(hub: &Hub, base: &BotConfig) -> anyhow::Result<()> {
    hub.store.kv_delete(&on_key(&base.id))?;
    hub.set_runtime(&base.id, |r| r.agent_step = None);
    Ok(())
}

/// The bot as the agent its main session was on when the host stopped runs it.
pub(in crate::agent::bot) fn resume_step(hub: &Hub, base: &BotConfig) -> BotConfig {
    let step = kept_step(&hub.store, base);
    let cfg = fallback::effective(base, step);
    if step > 0 {
        hub.set_runtime(&base.id, |r| r.agent_step = Some(AgentStep::new(&cfg, step, None)));
    }
    cfg
}

impl Actor {
    /// Moves the main session to step `target`'s agent: parks this agent's session and resumes the other's.
    pub(super) async fn switch_to(&mut self, target: usize) {
        let bot = self.base.id.clone();
        let from_login = fallback::login::of(&self.cfg);
        // What this agent has seen of the chat: not a message that starts a turn it won't answer.
        let revision = self.hub.store.current_rev();
        let unseen = self
            .relay
            .failed
            .is_empty()
            .then_some(self.relay.attempt.as_ref())
            .flatten()
            .and_then(|a| a.entries.iter().filter_map(|id| self.hub.store.entry(id)).map(|e| e.seq).min());
        let left = unseen.map_or_else(|| self.hub.store.last_seq(&bot), |seq| seq - 1);
        // An agent whose main session never came up since the last move saw nothing new, and the recap still owed
        // is of the agent before it.
        let ran = self.relay.recap.is_none();
        let store = &self.hub.store;
        let marked = if ran && let Some(session) = &self.session_id {
            let position = Position { session: session.clone(), through: left, revision };
            store.kv_set_json(&left_key(&bot, &from_login), &position)
        } else {
            Ok(())
        };
        let saved = marked.and_then(|()| match &self.session_id {
            Some(sid) => store.kv_set(&parked_key(&bot, &from_login), sid),
            None => store.kv_delete(&parked_key(&bot, &from_login)),
        });
        logged(&bot, "park the agent's session", saved);
        self.kill_agent().await;
        // A workflow step's session belongs to the agent it ran on.
        for slot in self.run_slots() {
            self.set_session(Some(&slot), None);
        }
        self.owe_recap();
        self.cfg = fallback::effective(&self.base, target);
        let key = parked_key(&bot, &fallback::login::of(&self.cfg));
        let parked = self.hub.store.kv_get(&key).filter(|s| !s.is_empty());
        logged(&bot, "take the agent's parked session", self.hub.store.kv_delete(&key));
        self.set_session(None, parked.as_deref());
        self.mark_step();
    }

    /// Records which agent the bot is on, for a host restart and the apps.
    pub(super) fn mark_step(&self) {
        let (bot, step) = (self.base.id.clone(), self.step().unwrap_or(0));
        let stored = if step == 0 {
            self.hub.store.kv_delete(&on_key(&bot))
        } else {
            self.hub.store.kv_set(&on_key(&bot), &fallback::key_of(&self.cfg))
        };
        logged(&bot, "record the bot's agent", stored);
        // Still on the same agent and model (a settings change elsewhere): it's been on it since it moved.
        let same = self.hub.runtime(&bot).agent_step.filter(|s| {
            s.agent == self.cfg.backend && s.login_profile == self.cfg.login_profile && s.model == self.cfg.model
        });
        let reason = self.relay.stopped.map(|(r, _)| r);
        // On another model of its own login too, while its own model's limit is used up (`settle_model`).
        let other_model = self.cfg.model != fallback::effective(&self.base, step).model;
        // Its place as it is now: two steps of one agent on one login and model (two commands) aren't told apart above.
        let on = (step > 0 || other_model)
            .then(|| same.map_or_else(|| AgentStep::new(&self.cfg, step, reason), |s| AgentStep { step, ..s }));
        self.hub.set_runtime(&bot, |r| r.agent_step = on);
    }

    /// After a settings change (`old` before it): forgets the parked sessions of logins none of whose steps is still in
    /// the chain as it was (one login's steps share its session).
    pub(super) fn forget_changed(&self, old: &BotConfig) {
        let same = |step: usize| {
            fallback::step_of(&self.base, &fallback::key(old, step)).is_some_and(|s| {
                let (a, b) = (fallback::effective(old, step), fallback::effective(&self.base, s));
                (a.command, a.model, a.model_options) == (b.command, b.model, b.model_options)
            })
        };
        let (mut kept, mut changed) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        for step in 0..fallback::steps(old) {
            if same(step) { &mut kept } else { &mut changed }.insert(fallback::login(old, step));
        }
        for login in changed.difference(&kept) {
            if *login != fallback::login::of(&self.cfg) {
                let forgot = self.hub.store.kv_delete(&parked_key(&self.base.id, login));
                logged(&self.base.id, "forget a parked session", forgot);
            }
        }
    }

    /// `newSession`: every agent's conversation starts over, not only the current one's, and none is told what was
    /// said before.
    pub(in crate::agent::bot) fn forget_parked(&mut self) {
        self.drop_parked();
        let bot = &self.base.id;
        logged(
            bot,
            "mark the new session",
            self.hub.store.kv_set(&fresh_key(bot), &self.hub.store.last_seq(bot).to_string()),
        );
    }

    /// Every agent's parked session goes, and whatever handoff was owed is settled: `forget_parked`, without marking
    /// a new start, so a rewind's recap still reads what came before.
    pub(in crate::agent::bot) fn drop_parked(&mut self) {
        let bot = self.base.id.clone();
        // A login removed while active may have been parked after the chain changed.
        logged(&bot, "forget parked positions", self.hub.store.kv_delete_prefix(&left_key(&bot, "")));
        let forgot = self.hub.store.kv_delete_prefix(&parked_key(&bot, ""));
        if forgot.is_err() {
            crate::analytics::capture(
                &self.hub,
                crate::analytics::Event::ParkedSessionResetFailed,
                serde_json::Map::new(),
            );
        }
        logged(&bot, "forget parked sessions", forgot);
        self.relay.recap = None;
        self.handed_off(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{EntryKind, Lane};
    use serde_json::json;

    #[cfg(unix)]
    #[tokio::test]
    async fn dropping_sessions_removes_only_this_bots_positions_including_removed_logins() {
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-park-{}", uuid::Uuid::new_v4()));
        let hub = crate::chat::calls::context::tests::hub();
        let mut cfg = turbo_cfg("park", &dir, None, false);
        cfg.fallbacks = vec![crate::store::Fallback { backend: "codex".into(), ..Default::default() }];
        hub.store.save_bot(&cfg).unwrap();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
        let actor = &mut fixture.actor;
        actor.set_session(None, Some("original"));
        let seen = hub.add_entry(&actor.lane, EntryKind::User, 1, &json!({"text":"seen"})).unwrap();
        actor.switch_to(1).await;
        assert_eq!(actor.left(), None);
        hub.add_entry(&actor.lane, EntryKind::User, 2, &json!({"text":"missed"})).unwrap();
        actor.switch_to(0).await;
        assert_eq!(actor.session_id.as_deref(), Some("original"));
        assert_eq!(actor.left(), Some(seen.seq));
        actor.session_id = Some("different".into());
        assert_eq!(actor.left(), None);
        actor.session_id = Some("original".into());
        let ours = left_key(&actor.base.id, "removed");
        let other = left_key("another", "removed");
        for key in [&ours, &other] {
            hub.store.kv_set(key, "1").unwrap();
        }
        actor.drop_parked();
        assert_eq!(actor.left(), None);
        assert_eq!(hub.store.kv_get_json::<i64>(&ours), None);
        assert_eq!(hub.store.kv_get_json::<i64>(&other), Some(1));
    }

    #[test]
    fn a_return_requires_the_same_session_and_unchanged_earlier_messages() {
        let hub = crate::chat::calls::context::tests::hub();
        let store = &hub.store;
        let lane = Lane::main("a");
        let first = store.insert_entry(&lane, EntryKind::User, 1, &json!({"text":"review only"})).unwrap();
        let position = Position { session: "one".into(), through: first.seq, revision: store.current_rev() };
        for through in [-1, first.seq + 1] {
            let invalid = Position { through, session: "one".into(), revision: store.current_rev() };
            assert_eq!(invalid.confirmed(store, "a", "one"), None);
        }
        for turn in 2..=11 {
            store.insert_entry(&lane, EntryKind::User, turn, &json!({"text":"continue"})).unwrap();
            assert_eq!(position.confirmed(store, "a", "one"), Some(first.seq));
        }
        assert_eq!(position.confirmed(store, "a", "other"), None);
        store.update_entry_turn(&first.id, None, &json!({"text":"stop"})).unwrap();
        assert_eq!(position.confirmed(store, "a", "one"), None);
    }
}
