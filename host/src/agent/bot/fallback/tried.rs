//! The agents (logins) a turn already failed on, kept in `kv` (`fallback.tried.<bot>`) only while the turn runs: a
//! host restart that cuts the turn off sends the same messages again, and those agents stay passed over. Any end of the
//! turn (an answer, a failure, a stop, a resend or a sign-in that holds its messages) lets it go, so the same messages
//! sent again later start from the top of the chain.

use super::super::Actor;
use crate::store::Store;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Tried {
    entries: Vec<String>,
    tried: Vec<String>,
}

fn key(bot: &str) -> String {
    format!("fallback.tried.{bot}")
}

/// The logins bot `bot`'s turn of `entries` failed on before a restart; none for another turn.
pub(super) fn kept(store: &Store, bot: &str, entries: &[String]) -> Vec<String> {
    let kept: Option<Tried> = store.kv_get_json(&key(bot));
    kept.filter(|k| !entries.is_empty() && k.entries == entries).map(|k| k.tried).unwrap_or_default()
}

impl Actor {
    /// Keeps what the running turn of `entries` failed on (`relay.tried`).
    pub(super) fn keep_tried(&self, entries: &[String]) {
        let kept = Tried { entries: entries.to_vec(), tried: self.relay.tried.clone() };
        if let Err(error) = self.hub.store.kv_set_json(&key(&self.cfg.id), &kept) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't keep the agents a turn failed on");
        }
    }

    /// The turn is over, however it ended: what it failed on is let go.
    pub(in crate::agent::bot) fn forget_tried(&self) {
        if let Err(error) = self.hub.store.kv_delete(&key(&self.cfg.id)) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't let go of a turn's failed agents");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_messages_keep_what_they_failed_on() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let kept_for = Tried { entries: vec!["e1".into()], tried: vec!["claude".into(), "codex".into()] };
        store.kv_set_json(&key("b"), &kept_for).expect("saved");
        assert_eq!(kept(&store, "b", &["e1".into()]), ["claude", "codex"]);
        assert!(kept(&store, "b", &["e2".into()]).is_empty(), "another turn starts from the top");
        assert!(kept(&store, "b", &[]).is_empty(), "a hidden turn");
        assert!(kept(&store, "other", &["e1".into()]).is_empty(), "another bot's");
    }
}
