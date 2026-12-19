//! *Compact while idle*, per bot: who summarizes an idle chat before its prompt cache goes cold
//! ([cold rebase](../../../docs/plans/cold-rebase.md#compact-while-idle)). On unless the user turns it off. Where the
//! agent's own idle compaction runs in the mode Codync drives it in and the user turned it on in the agent's own
//! config, the agent does it and Codync doesn't; everywhere else Codync does (`agent::bot::compaction`), and the
//! agent's own is turned off for the process where it is on by default (Claude Code), so no session is compacted
//! twice. What the user set in the agent's own config wins, and the apps show it as coming from their agent config.
//! Which agents have one, where it runs and how it's read are the agent crate's (`codync_agent::idle_compaction`).

use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use codync_agent::idle_compaction;
use serde_json::Value;

/// The key a reading of `what` in the user's own agent config is kept under: per bot, agent and login, as a fallback
/// agent (or login) reads its own config, and the apps show the bot's own agent's.
pub(crate) fn reading_key(what: &str, cfg: &BotConfig) -> String {
    format!("{what}.own.{}.{}.{}", cfg.id, cfg.backend, cfg.login_profile.as_deref().unwrap_or_default())
}

fn own_key(cfg: &BotConfig) -> String {
    reading_key("idle", cfg)
}

/// What the user's own agent config sets for idle compaction of `cfg`'s agent and login, as its last start read it.
pub fn own(store: &Store, cfg: &BotConfig) -> Option<bool> {
    store.kv_get(&own_key(cfg)).and_then(|v| v.parse().ok())
}

/// Whether Codync compacts the bot's idle chats itself: on (the user's own agent config, else the bot's switch), and
/// not left to the agent's own.
pub fn codync_compacts(store: &Store, cfg: &BotConfig) -> bool {
    let own = own(store, cfg);
    own.unwrap_or(cfg.idle_compaction) && !idle_compaction::agents_own_runs(&cfg.backend, own)
}

/// The bot's `idleCompaction` and `idleCompactionFrom` (`agent` where the user's own agent config decides).
pub fn wire(store: &Store, cfg: &BotConfig) -> (Value, Value) {
    let own = own(store, cfg);
    (own.unwrap_or(cfg.idle_compaction).into(), own.map_or(Value::Null, |_| "agent".into()))
}

/// Reads what the user's own agent config sets, before a launch, for [`own`] and the agent's options.
/// An agent with no idle compaction of its own clears what an earlier agent of the bot's had set.
pub async fn read(hub: &Hub, cfg: &BotConfig, env: &[(String, String)]) {
    let own = if idle_compaction::native(&cfg.backend).is_some() {
        let claude = crate::agent::project_settings::claude_home(&hub.store, cfg);
        let (backend, cwd, env) = (cfg.backend.clone(), cfg.cwd.clone(), env.to_vec());
        let read = tokio::task::spawn_blocking(move || {
            idle_compaction::users_own(&backend, &env, std::path::Path::new(&cwd), claude.as_ref())
        })
        .await;
        read.ok().flatten()
    } else {
        None
    };
    let saved = match own {
        Some(on) => hub.store.kv_set(&own_key(cfg), &on.to_string()),
        None => hub.store.kv_delete(&own_key(cfg)),
    };
    if let Err(error) = saved {
        tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't record the agent's own idle compaction");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn store() -> Store {
        Store::open(&std::env::temp_dir().join(format!("codync-idle-{}.db", uuid::Uuid::new_v4()))).expect("store")
    }

    fn bot(backend: &str, idle: bool) -> BotConfig {
        serde_json::from_value(json!({"id": format!("i-{backend}"), "name": "B", "backend": backend, "cwd": "/work",
            "idleCompaction": idle}))
        .expect("bot")
    }

    #[test]
    fn codync_compacts_unless_the_agents_own_does_or_the_user_turned_it_off() {
        let store = store();
        assert!(codync_compacts(&store, &bot("claude", true)));
        assert!(!codync_compacts(&store, &bot("claude", false)));
        assert_eq!(wire(&store, &bot("claude", true)), (json!(true), Value::Null));

        let claude = bot("claude", false);
        store.kv_set(&own_key(&claude), "true").expect("kv");
        assert!(codync_compacts(&store, &claude), "Claude Code's own doesn't run in stream-json");
        assert_eq!(wire(&store, &claude), (json!(true), json!("agent")));

        let opencode = bot("opencode", true);
        assert!(codync_compacts(&store, &opencode), "its own is off by default");
        store.kv_set(&own_key(&opencode), "true").expect("kv");
        assert!(!codync_compacts(&store, &opencode), "never both on one session");
        store.kv_set(&own_key(&opencode), "false").expect("kv");
        assert!(!codync_compacts(&store, &opencode), "the user's own off wins");
        assert_eq!(wire(&store, &opencode), (json!(false), json!("agent")));
    }

    #[tokio::test]
    async fn an_agent_without_its_own_clears_what_the_last_one_set() {
        let hub = crate::chat::calls::context::tests::hub();
        let codex = BotConfig { idle_compaction: true, ..bot("codex", true) };
        hub.store.kv_set(&own_key(&codex), "false").expect("kv");
        read(&hub, &codex, &[]).await;
        assert_eq!(own(&hub.store, &codex), None);
        assert!(codync_compacts(&hub.store, &codex));
        assert_eq!(wire(&hub.store, &codex), (json!(true), Value::Null));
    }
}
