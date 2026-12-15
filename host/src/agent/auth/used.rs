//! Which agents a bot has run on their registry build. uv's cache isn't read, so this is what tells a uvx agent in use
//! from one nobody started; it also keeps the model list of an agent in use readable when its build has an update.

use crate::store::{BotRow, Store};

fn key(backend: &str) -> String {
    format!("agent.used.{backend}")
}

/// A bot's agent just started on `backend`'s registry build.
pub(crate) fn note(store: &Store, backend: &str) {
    if let Err(e) = store.kv_set(&key(backend), "1") {
        tracing::warn!(backend, error = format!("{e:#}"), "couldn't note that a bot used the agent");
    }
}

/// A bot has run on `backend`'s registry build: noted, or a bot on it holds a session (it last started before
/// Codync noted this).
pub(super) fn by_a_bot(store: &Store, backend: &str) -> bool {
    store.kv_get(&key(backend)).is_some()
        || [store.bots(), store.thread_bots()]
            .into_iter()
            .flatten()
            .flatten()
            .any(|row| holds_session(store, &row, backend))
}

fn holds_session(store: &Store, row: &BotRow, backend: &str) -> bool {
    row.session_id.is_some()
        && row.config.backend == backend
        && row.config.command.as_deref().is_none_or(|c| c.trim().is_empty())
        // Its session is of the fallback it moved to.
        && !crate::agent::bot::on_fallback(store, &row.config.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_bot_counts_once_its_agent_ran() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let bot = |id: &str, command: &str| {
            let cfg = json!({"id": id, "name": id, "backend": "fast-agent", "cwd": "/tmp", "command": command});
            store.save_bot(&serde_json::from_value(cfg).unwrap()).unwrap();
        };
        bot("b1", "");
        bot("b2", "my-agent");
        store.set_session("b2", Some("s")).unwrap();
        assert!(!by_a_bot(&store, "fast-agent"), "one never started, one on its own command");
        store.set_session("b1", Some("s")).unwrap();
        assert!(by_a_bot(&store, "fast-agent"));
        assert!(!by_a_bot(&store, "minion-code"));
        store.kv_set("fallback.on.b1", "claude").unwrap();
        assert!(!by_a_bot(&store, "fast-agent"), "its session is the fallback's");
        note(&store, "fast-agent");
        assert!(by_a_bot(&store, "fast-agent"));
    }
}
