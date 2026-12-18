//! Which agents a bot has run on their registry build (`kv` `agent.used.<backend>`). uv's cache isn't read, so this is
//! what tells a uvx agent in use from one nobody started; it also keeps the model list of an agent in use readable when
//! its build has an update.

use crate::store::Store;
use codync_agent::backends;
use codync_agent::registry::Candidate;
use std::collections::BTreeSet;

/// Set once the agents in use before Codync noted them were, so that runs on one start only.
const SEEDED: &str = "agent.usedSeeded";

fn key(backend: &str) -> String {
    format!("agent.used.{backend}")
}

/// A bot's agent just started on `backend`'s registry build.
pub(crate) fn note(store: &Store, backend: &str) {
    if let Err(e) = store.kv_set(&key(backend), "1") {
        tracing::warn!(backend, error = format!("{e:#}"), "couldn't note that a bot used the agent");
    }
}

/// A bot has run on `backend`'s registry build.
pub(super) fn by_a_bot(store: &Store, backend: &str) -> bool {
    store.kv_get(&key(backend)).is_some()
}

/// `candidates` hold nothing but the registry build: no CLI of the agent's own runs instead.
pub(super) fn only_builds(candidates: &[Candidate]) -> bool {
    candidates.iter().all(|c| matches!(c, Candidate::Build(_)))
}

/// Once, before any bot starts or changes: notes the registry agents whose bots hold a session, as they ran before
/// Codync noted it.
pub async fn seed(store: &Store) {
    if store.kv_get(SEEDED).is_some() {
        return;
    }
    for backend in holding_sessions(store) {
        if backends::launch_candidates_async(&backend).await.is_ok_and(|launch| only_builds(&launch.candidates)) {
            note(store, &backend);
        }
    }
    if let Err(e) = store.kv_set(SEEDED, "1") {
        tracing::warn!(error = format!("{e:#}"), "couldn't record that the agents in use were noted");
    }
}

/// The agents of the bots and threads that hold a session of their own agent. Left out: a bot with its own command, one
/// on a fallback (the session is the fallback's), and one cut off mid-turn, whose agent may have been changed since
/// the session began: its next start is noted.
fn holding_sessions(store: &Store) -> BTreeSet<String> {
    let rows = [store.bots(), store.thread_bots()].into_iter().flatten().flatten();
    rows.filter(|row| {
        let id = &row.config.id;
        row.session_id.is_some()
            && row.config.command.as_deref().is_none_or(|c| c.trim().is_empty())
            && !crate::agent::bot::on_fallback(store, id)
            && !crate::agent::bot::resumable(store, id)
    })
    .map(|row| row.config.backend)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_bot_counts_once_its_own_agent_ran() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        for (id, backend, command, session) in [
            ("ran", "ran", "", Some("s")),
            ("never-started", "never-started", "", None),
            ("own-command", "own-command", "my-agent", Some("s")),
            ("on-fallback", "on-fallback", "", Some("s")),
            ("mid-turn", "mid-turn", "", Some("s")),
        ] {
            let cfg = json!({"id": id, "name": id, "backend": backend, "cwd": "/tmp", "command": command});
            store.save_bot(&serde_json::from_value(cfg).unwrap()).unwrap();
            store.set_session(id, session).unwrap();
        }
        store.kv_set("fallback.on.on-fallback", "claude").unwrap();
        store
            .update_entries_kv(&[], &[], &[], &[crate::agent::bot::running_row("mid-turn", crate::store::now_ms())])
            .unwrap();
        assert_eq!(holding_sessions(&store), BTreeSet::from(["ran".to_owned()]));
    }
}
