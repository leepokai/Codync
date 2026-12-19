//! *Compact while idle*, per bot: whether Codync compacts an idle chat before its prompt cache goes cold
//! ([cold rebase](../../../docs/plans/cold-rebase.md#compact-while-idle)), always through the agent's own compact
//! command (`agent::bot::compaction`), or into a new session with a summary where it has none. On unless the user
//! turns it off. The agents' self-triggered idle compaction stays off in Codync's launch (Claude Code's in its session
//! settings, OpenCode's for its process), so no session is compacted twice; what the user set for it in the agent's
//! own config is the switch's value, and the apps show it as coming from their agent config. Which agents have one and
//! how it's read and kept off are the agent crate's (`codync_agent::idle_compaction`).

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
fn own(store: &Store, cfg: &BotConfig) -> Option<bool> {
    store.kv_get(&own_key(cfg)).and_then(|v| v.parse().ok())
}

/// Whether Codync compacts the bot's idle chats: the user's own agent config, else the bot's switch.
pub fn on(store: &Store, cfg: &BotConfig) -> bool {
    own(store, cfg).unwrap_or(cfg.idle_compaction)
}

/// What the apps show of it: `idleCompaction` (on or off), `idleCompactionFrom` (`agent` where the user's own agent
/// config decides) and `idleCompactionVia` (the agent's own command Codync runs, or null where it lists none and
/// Codync starts a new session with a summary).
pub fn wire(store: &Store, cfg: &BotConfig) -> [(&'static str, Value); 3] {
    let own = own(store, cfg);
    let via = crate::agent::bot::compact_command(store, cfg);
    [
        ("idleCompaction", own.unwrap_or(cfg.idle_compaction).into()),
        ("idleCompactionFrom", own.map_or(Value::Null, |_| "agent".into())),
        ("idleCompactionVia", via.into()),
    ]
}

/// [`wire`]'s fields where the bot shows no switch: all null.
pub fn hidden() -> [(&'static str, Value); 3] {
    ["idleCompaction", "idleCompactionFrom", "idleCompactionVia"].map(|key| (key, Value::Null))
}

/// Before a launch: reads what the user's own agent config sets, for [`own`], then keeps the agent's self-triggered
/// idle compaction off for the process (`env`). An agent with no idle compaction of its own clears what an earlier
/// agent of the bot's had set.
pub async fn apply(hub: &Hub, cfg: &BotConfig, env: &mut Vec<(String, String)>) {
    let own = if idle_compaction::has_own(&cfg.backend) {
        let claude = crate::agent::project_settings::claude_home(&hub.store, cfg);
        let (backend, cwd, read_env) = (cfg.backend.clone(), cfg.cwd.clone(), env.clone());
        let read = tokio::task::spawn_blocking(move || {
            idle_compaction::users_own(&backend, &read_env, std::path::Path::new(&cwd), claude.as_ref())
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
    idle_compaction::keep_off(&cfg.backend, env);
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
    fn the_switch_or_the_users_own_config_decides_and_codync_runs_the_agents_own_command() {
        let store = store();
        let shown = |cfg: &BotConfig| wire(&store, cfg).map(|(_, v)| v);
        assert_eq!(shown(&bot("claude", true)), [json!(true), Value::Null, json!("/compact")]);
        assert_eq!(shown(&bot("codex", false)), [json!(false), Value::Null, json!("/compact")], "said while off too");
        assert_eq!(shown(&bot("gemini", true)), [json!(true), Value::Null, Value::Null], "a new session instead");

        let claude = bot("claude", false);
        store.kv_set(&own_key(&claude), "true").expect("kv");
        assert!(on(&store, &claude), "the user's own config wins, and Codync runs it");
        assert_eq!(shown(&claude), [json!(true), json!("agent"), json!("/compact")]);

        let opencode = bot("opencode", true);
        store.kv_set(&own_key(&opencode), "true").expect("kv");
        assert!(on(&store, &opencode), "on through Codync's run, never the agent's own");
        store.kv_set(&own_key(&opencode), "false").expect("kv");
        assert!(!on(&store, &opencode), "the user's own off wins");
        assert_eq!(shown(&opencode)[..2], [json!(false), json!("agent")]);
    }

    #[tokio::test]
    async fn an_agent_without_its_own_clears_what_the_last_one_set() {
        let hub = crate::chat::calls::context::tests::hub();
        let codex = bot("codex", true);
        hub.store.kv_set(&own_key(&codex), "false").expect("kv");
        apply(&hub, &codex, &mut Vec::new()).await;
        assert_eq!(own(&hub.store, &codex), None);
        assert!(on(&hub.store, &codex));
    }

    #[tokio::test]
    async fn opencodes_own_is_read_as_the_users_and_kept_off_for_the_process() {
        let hub = crate::chat::calls::context::tests::hub();
        let opencode = bot("opencode", false);
        let mut env = vec![("OPENCODE_FLAGS".to_owned(), "idle_compaction".to_owned())];
        apply(&hub, &opencode, &mut env).await;
        assert_eq!(own(&hub.store, &opencode), Some(true), "the user's value, read before it's kept off");
        assert!(on(&hub.store, &opencode));
        let value = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        assert_eq!(value("OPENCODE_FLAGS").as_deref(), Some(""));
        let config: Value = serde_json::from_str(&value("OPENCODE_CONFIG_CONTENT").expect("config")).expect("json");
        assert_eq!(config["experimental"]["idle_compaction"], json!(false));
    }
}
