//! A new bot's defaults, for a client's `createBot` and a bot's `create_bot` (`chat::manage`) alike.

use crate::hub::Hub;
use crate::market;
use crate::store::BotConfig;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::sync::Arc;

/// The bot or group `b` asks for, with the defaults for what the caller left out.
pub async fn with_defaults(hub: &Arc<Hub>, mut b: Value) -> Result<BotConfig> {
    b["id"] = "".into();
    // A lead is made by the host or picked by the user (`chat::lead`), never on creation; the box of threads
    // without a bot only by the host (`chat::work::plain`).
    b["lead"] = false.into();
    b["plain"] = false.into();
    // Whether its chat uses its project's agent config is the user's answer, given after (`agent::project_settings`).
    if let Some(bot) = b.as_object_mut() {
        bot.remove("projectSettings");
        // Its Sandbox setting too (`setBotSandbox`); a sandboxed bot's `create_bot` gives its own (`chat::manage`).
        bot.remove("sandbox");
    }
    // An older app names when threads get worktrees with a bool.
    if let Some(on) = b["threadWorktrees"].as_bool().filter(|_| b["worktreeMode"].is_null()) {
        b["worktreeMode"] = json!(crate::store::WorktreeMode::default().with_switch(on));
    }
    // Connectors are on for a new bot unless the client picked them.
    if b["connectors"].is_null() && b["kind"] != "group" {
        b["connectors"] = default_connectors(hub).await?;
    }
    // Skills too: every installed one is on unless the client picked them, but a bot's skill stays with that bot.
    if b["skills"].is_null() && b["kind"] != "group" {
        b["skills"] = json!(market::Installed::Skills.ids(&hub.store)?);
    }
    // A bot works in its agent's Auto mode and asks about the rest, unless the client picked a mode.
    if b["mode"].is_null() && b["kind"] != "group" {
        b["mode"] = codync_agent::modes::AUTO.into();
    }
    // And the agent, when the client names none -- or names one turned off for new picks.
    let named = b["backend"].as_str().unwrap_or("");
    let disabled = crate::agent::agents::disabled_set(&hub.store);
    let named_disabled = !named.is_empty() && disabled.contains(codync_agent::backends::agent_id(named));
    if (named.is_empty() || named_disabled) && b["kind"] != "group" {
        let agents = codync_agent::backends::list_async().await?;
        b["backend"] = default_backend(&agents, &disabled).into();
    }
    serde_json::from_value(b).context("invalid bot")
}

/// Every connector a new bot gets. With none saved the credential store stays shut, which is what keeps the
/// lead bot of a new computer from opening it at start-up.
async fn default_connectors(hub: &Arc<Hub>) -> Result<Value> {
    if !market::connectors_saved(&hub.store)? {
        return Ok(json!([]));
    }
    // Without a credential store (headless Linux) no connector can run, so the bot starts with none.
    Ok(match market::vault::unlock(hub.clone()).await {
        Ok(()) => json!(market::connector_ids(&hub.store)?),
        Err(e) => {
            tracing::warn!(error = format!("{e:#}"), "credential store unavailable; new bot starts without connectors");
            json!([])
        }
    })
}

/// A new bot's agent (`agents` as `backends::list` gives them): Claude when it runs here, else the
/// first one Codync knows that does, never one turned off for new picks. A registry agent nobody
/// chose is never the default; with none eligible the answer stays "claude" for want of a better one
/// and the launch then fails naming it.
fn default_backend<'a>(agents: &'a [Value], disabled: &std::collections::BTreeSet<String>) -> &'a str {
    let runnable = || {
        agents.iter().filter(|a| {
            a["available"] == true
                && a["id"].as_str().is_none_or(|id| !disabled.contains(codync_agent::backends::agent_id(id)))
        })
    };
    if runnable().any(|a| a["id"] == "claude") {
        return "claude";
    }
    runnable().find(|a| a["curated"] == true).and_then(|a| a["id"].as_str()).unwrap_or("claude")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_new_bot_never_starts_with_a_project_settings_answer() {
        let dir = std::env::temp_dir().join(format!("codync-new-bot-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(&dir.join("t.db")).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "test".into(), identity, "token".into(), 0);
        let asked = json!({"name": "a", "backend": "claude", "connectors": [], "skills": [], "mode": "auto",
            "projects": ["/code/app"], "projectSettings": {"project": "/code/app", "on": true}});
        assert_eq!(with_defaults(&hub, asked.clone()).await.unwrap().project_settings, None);
        let mut wire = asked;
        wire["projectSettings"] = json!({"project": "/code/app", "state": "on", "files": []});
        assert_eq!(with_defaults(&hub, wire).await.unwrap().project_settings, None, "the shape clients get, sent back");
        // Windows can't delete the database while the hub holds it open.
        drop(hub);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_default_agent_is_claude_then_the_first_known_one() {
        let none = std::collections::BTreeSet::new();
        assert_eq!(default_backend(&[], &none), "claude", "nothing installed");
        let mut agents = vec![
            json!({"id": "goose", "available": true, "curated": false}),
            json!({"id": "codex", "available": true, "curated": true}),
            json!({"id": "claude", "available": false, "curated": true}),
        ];
        assert_eq!(default_backend(&agents, &none), "codex");
        agents[2]["available"] = true.into();
        assert_eq!(default_backend(&agents, &none), "claude");
        let off: std::collections::BTreeSet<String> = ["claude".to_owned()].into_iter().collect();
        assert_eq!(default_backend(&agents, &off), "codex", "a disabled Claude is never the default");
    }
}
