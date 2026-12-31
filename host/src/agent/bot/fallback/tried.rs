//! The running turn as `kv` keeps it (`fallback.tried.<bot>`): its messages, their words and the agents (logins) it
//! already failed on. A host restart that cuts the turn off, or takes it over, restores it, so it can still move on
//! past those agents (`Actor::passed`). Any end of the turn (an answer, a failure, a stop, a resend or a sign-in that
//! holds its messages) lets it go, so the same messages sent again later start from the top of the chain.

use super::super::Actor;
use crate::store::Store;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(in crate::agent::bot) struct Turn {
    pub(super) entries: Vec<String>,
    pub(super) tried: Vec<String>,
    /// What the agent was asked (none in a record an older host left).
    #[serde(default)]
    pub(super) text: String,
}

fn key(bot: &str) -> String {
    format!("fallback.tried.{bot}")
}

/// The turn bot `bot` was running, as a host that stopped left it.
fn load(store: &Store, bot: &str) -> Option<Turn> {
    store.kv_get_json(&key(bot))
}

/// The logins bot `bot`'s turn of `entries` failed on before a restart; none for another turn.
pub(super) fn kept(store: &Store, bot: &str, entries: &[String]) -> Vec<String> {
    load(store, bot).filter(|k| !entries.is_empty() && k.entries == entries).map(|k| k.tried).unwrap_or_default()
}

impl Actor {
    /// The cut-off turn, for `relay_restored`: read before the next turn's start writes over it.
    pub(in crate::agent::bot) fn kept_turn(&self) -> Option<Turn> {
        load(&self.hub.store, &self.cfg.id).filter(|turn| !turn.text.is_empty())
    }

    /// Keeps the running turn (`relay.attempt`) and what it failed on (`relay.tried`).
    pub(super) fn keep_turn(&self) {
        let Some(attempt) = &self.relay.attempt else { return };
        let turn =
            Turn { entries: attempt.entries.clone(), tried: self.relay.tried.clone(), text: attempt.text.clone() };
        if let Err(error) = self.hub.store.kv_set_json(&key(&self.cfg.id), &turn) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't keep the running turn");
        }
    }

    /// The turn is over, however it ended: it is let go.
    pub(in crate::agent::bot) fn forget_tried(&self) {
        if let Err(error) = self.hub.store.kv_delete(&key(&self.cfg.id)) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't let go of the running turn");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_messages_keep_what_they_failed_on() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let tried = vec!["claude".into(), "codex".into()];
        let kept_for = Turn { entries: vec!["e1".into()], tried, text: "go".into() };
        store.kv_set_json(&key("b"), &kept_for).expect("saved");
        assert_eq!(kept(&store, "b", &["e1".into()]), ["claude", "codex"]);
        assert!(kept(&store, "b", &["e2".into()]).is_empty(), "another turn starts from the top");
        assert!(kept(&store, "b", &[]).is_empty(), "a hidden turn");
        assert!(kept(&store, "other", &["e1".into()]).is_empty(), "another bot's");
    }
}
