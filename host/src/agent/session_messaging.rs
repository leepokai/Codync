//! The agent's own messaging between separate sessions of this computer, closed for every bot, thread and group chat
//! unless the user allows it in the bot's Limits: they talk through Codync (`message_bot`, `tell_thread`,
//! conversations), which the user sees and which follows access levels, never behind its back
//! ([bot collaboration](../../../docs/features/bot-collaboration.md#the-agents-own-session-messaging)). One switch
//! for all of a bot's sessions (threads and group chats follow the bot): Claude Code's prompt cache needs the same
//! tool list in each, and the `ListAgents` deny rule is part of it. Which agents
//! have one and how each is closed is the agent crate's (`codync_agent::session_messaging`); Claude Code's goes
//! through its session settings (`agent::bot::launch`).

use crate::store::BotConfig;
use anyhow::Context;
use codync_agent::session_messaging;
use serde_json::Value;

/// Whether Codync can close the bot's agent's own messaging between sessions, and so offers the user a switch for it.
pub fn switchable(cfg: &BotConfig) -> bool {
    !cfg.is_group() && !cfg.plain && session_messaging::closable(&cfg.backend)
}

/// Whether the bot's sessions keep the agent's own messaging between sessions: the user allowed it, or a thread without
/// a bot, which runs the agent on its own with none of Codync's tools to talk through.
pub fn open(cfg: &BotConfig) -> bool {
    cfg.plain || cfg.agent_messaging
}

/// Fits the switch to an edited bot: it was allowed for one agent, so another agent (unless the edit allows it too) has
/// it closed.
pub fn settle(cfg: &mut BotConfig, before: &BotConfig, patch: &Value) {
    if cfg.backend != before.backend && patch.get("agentMessaging").is_none() {
        cfg.agent_messaging = false;
    }
}

/// Closes the agent's own messaging between sessions for one launch, through its environment `env` (Qwen Code),
/// unless it stays open. An error means it couldn't be closed: the launch stops rather than open it against the
/// user's switch.
pub async fn apply(cfg: &BotConfig, env: &mut Vec<(String, String)>) -> anyhow::Result<()> {
    if open(cfg) || !session_messaging::closable(&cfg.backend) {
        return Ok(());
    }
    let (backend, mut owned) = (cfg.backend.clone(), std::mem::take(env));
    let dir = crate::service::data_dir().join("agents");
    let closed = tokio::task::spawn_blocking(move || {
        let result = session_messaging::close(&backend, &mut owned, &dir);
        (owned, result)
    })
    .await;
    let (owned, result) = closed?;
    *env = owned;
    result.context("couldn't close the agent's own messaging between sessions")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bot(backend: &str, more: Value) -> BotConfig {
        let mut cfg = json!({"id": "a", "name": "B", "backend": backend, "cwd": "/work/app"});
        if let (Some(cfg), Value::Object(more)) = (cfg.as_object_mut(), more) {
            cfg.extend(more);
        }
        serde_json::from_value(cfg).unwrap()
    }

    #[test]
    fn the_switch_is_offered_only_where_codync_can_close_it() {
        assert!(switchable(&bot("claude", json!({}))));
        assert!(switchable(&bot("qwen", json!({}))), "in a project folder too");
        assert!(!switchable(&bot("codex", json!({}))), "nothing to close");
        assert!(!switchable(&bot("claude", json!({"plain": true}))), "the box of threads without a bot");
    }

    #[test]
    fn closed_unless_the_user_allows_it_or_the_agent_runs_on_its_own() {
        assert!(!open(&bot("claude", json!({}))));
        assert!(!open(&bot("claude", json!({"agentMessaging": null}))), "a client sending back no switch");
        assert!(open(&bot("claude", json!({"agentMessaging": true}))));
        assert!(open(&bot("claude", json!({"threadOf": "b", "plain": true}))));
    }

    #[tokio::test]
    async fn a_launch_stops_when_it_cannot_be_closed() {
        let dir = crate::service::data_dir().join(format!("broken-qwen-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let broken = dir.join("settings.json");
        std::fs::write(&broken, "{ not json").unwrap();
        let mut env = vec![("QWEN_CODE_SYSTEM_SETTINGS_PATH".to_owned(), broken.to_string_lossy().into_owned())];
        assert!(apply(&bot("qwen", json!({})), &mut env).await.is_err());
        assert!(
            apply(&bot("qwen", json!({"agentMessaging": true})), &mut env).await.is_ok(),
            "allowed: nothing to close"
        );
    }

    #[test]
    fn another_agent_closes_it_again() {
        let before = bot("claude", json!({"agentMessaging": true}));
        let mut moved = bot("codex", json!({"agentMessaging": true}));
        settle(&mut moved, &before, &json!({"backend": "codex"}));
        assert!(!moved.agent_messaging);
        let mut kept = bot("claude", json!({"agentMessaging": true}));
        settle(&mut kept, &before, &json!({"name": "C"}));
        assert!(kept.agent_messaging);
    }
}
