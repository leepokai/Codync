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

fn own_key(bot: &str) -> String {
    format!("idle.own.{bot}")
}

/// What the user's own agent config sets for the bot's agent's idle compaction, as its last start read it.
pub fn own(store: &Store, bot: &str) -> Option<bool> {
    store.kv_get(&own_key(bot)).and_then(|v| v.parse().ok())
}

/// Whether the bot's idle chats get compacted at all: the user's own agent config, else the bot's switch.
fn on(store: &Store, cfg: &BotConfig) -> bool {
    own(store, &cfg.id).unwrap_or(cfg.idle_compaction)
}

/// Whether Codync compacts the bot's idle chats itself: on, and not left to the agent's own.
pub fn codync_compacts(store: &Store, cfg: &BotConfig) -> bool {
    on(store, cfg) && !idle_compaction::agents_own_runs(&cfg.backend, own(store, &cfg.id))
}

/// The bot's `idleCompaction` and `idleCompactionFrom` (`agent` where the user's own agent config decides).
pub fn wire(store: &Store, cfg: &BotConfig) -> (Value, Value) {
    let from = own(store, &cfg.id).map_or(Value::Null, |_| "agent".into());
    (on(store, cfg).into(), from)
}

/// Reads what the user's own agent config sets, before a launch, for [`own`] and the agent's options.
/// An agent without one of its own (the bot moved to it from one with) leaves nothing read.
pub async fn read(hub: &Hub, cfg: &BotConfig, env: &[(String, String)]) {
    let read = if idle_compaction::native(&cfg.backend).is_none() {
        None
    } else {
        let claude = crate::agent::project_settings::claude_home(&hub.store, cfg);
        let (backend, cwd, env) = (cfg.backend.clone(), cfg.cwd.clone(), env.to_vec());
        tokio::task::spawn_blocking(move || {
            idle_compaction::users_own(&backend, &env, std::path::Path::new(&cwd), claude.as_ref())
        })
        .await
        .ok()
        .flatten()
    };
    let saved = match read {
        Some(on) => hub.store.kv_set(&own_key(&cfg.id), &on.to_string()),
        None => hub.store.kv_delete(&own_key(&cfg.id)),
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
        store.kv_set(&own_key(&claude.id), "true").expect("kv");
        assert!(codync_compacts(&store, &claude), "Claude Code's own doesn't run in stream-json");
        assert_eq!(wire(&store, &claude), (json!(true), json!("agent")));

        let opencode = bot("opencode", true);
        assert!(codync_compacts(&store, &opencode), "its own is off by default");
        store.kv_set(&own_key(&opencode.id), "true").expect("kv");
        assert!(!codync_compacts(&store, &opencode), "never both on one session");
        store.kv_set(&own_key(&opencode.id), "false").expect("kv");
        assert!(!codync_compacts(&store, &opencode), "the user's own off wins");
        assert_eq!(wire(&store, &opencode), (json!(false), json!("agent")));
    }
}
