//! Automatic bot names, as in Grok Bot: a bot created without a name is called
//! [`PLACEHOLDER`] until its first few conversations show what it's for. Then
//! a one-shot agent of the bot's harness (see `oneshot`) is asked for a short
//! name, at the end of a turn. The user renaming it, or asking the bot to rename itself
//! (`profile`), ends this. The description stays the user's: it holds standing instructions.

use crate::hub::Hub;
use crate::prompt::{Element, Tag};
use crate::store::Store;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

/// A finished user ↔ bot exchange.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Turn {
    pub user: String,
    pub agent: String,
}

pub const PLACEHOLDER: &str = "New Bot";
/// Conversations before the first naming attempt.
const NAME_AFTER: usize = 3;
/// The most recent conversations shown to the namer (it retries after each one).
const WINDOW: usize = 6;
pub const MAX_NAME_CHARS: usize = 40;

fn key(bot_id: &str) -> String {
    format!("naming.turns.{bot_id}")
}

fn pending(store: &Store, bot_id: &str) -> Vec<Turn> {
    store.kv_get(&key(bot_id)).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// Records a finished conversation and, once there are enough, names the bot.
pub async fn observe(hub: &Arc<Hub>, bot_id: &str, turn: Turn) -> Result<()> {
    let Some(cfg) = hub.store.bot(bot_id)?.filter(|b| !b.deleted && b.config.auto_name).map(|b| b.config) else {
        return Ok(());
    };
    let mut turns = pending(&hub.store, bot_id);
    turns.push(turn);
    let skip = turns.len().saturating_sub(WINDOW);
    turns.drain(..skip);
    hub.store.kv_set(&key(bot_id), &serde_json::to_string(&turns)?)?;
    if turns.len() < NAME_AFTER {
        return Ok(());
    }
    // Paused: naming spends, so the turns stay recorded and the bot is named after a resume instead.
    if hub.paused(bot_id) {
        return Ok(());
    }
    let raw = match crate::chat::oneshot::one_shot(hub, &cfg, SYSTEM_PROMPT, &user_prompt(&turns)).await {
        Ok(raw) => raw,
        // A pause landed while the namer's agent or its session was set up: nothing was spent, and the turns stay
        // for the next conversation after the resume.
        Err(error) if error.downcast_ref::<crate::chat::oneshot::Paused>().is_some() => return Ok(()),
        Err(error) => return Err(error),
    };
    let Some(name) = parse(&raw) else {
        tracing::info!(bot = %bot_id, "purpose not clear yet; naming later");
        return Ok(());
    };
    // The namer answered for a bot that has since been paused: it is named after a resume, from the turns still kept.
    // The check reads the saved flag and the admission bit a pause closes first. It is a snapshot, not a ticket: a
    // pause that begins between it and the update below can still land the rename (nothing is spent — the one-shot's
    // own generation gate covers the agent, session and prompt — and the bot is then named during the pause rather
    // than after the resume). A ticket here would invert the lock: `update_bot` takes the pause transition itself, so
    // a held ticket would have each side waiting for the other.
    if hub.paused(bot_id) || hub.pause.blocked(bot_id) {
        return Ok(());
    }
    // The user may have renamed it while the namer ran.
    if !hub.store.bot(bot_id)?.is_some_and(|b| !b.deleted && b.config.auto_name) {
        return Ok(());
    }
    let patch = json!({"id": bot_id, "name": name, "autoName": false});
    let hub2 = hub.clone();
    tokio::task::spawn_blocking(move || hub2.team_writes.host_update(&hub2, &patch)).await??;
    hub.store.kv_set(&key(bot_id), "[]")?;
    tracing::info!(bot = %bot_id, "named from its conversations");
    Ok(())
}

const SYSTEM_PROMPT: &str = "\
You name a personal assistant bot after its first conversations with the user.
Read the conversations and work out what the user relies on this bot for.
Output exactly one line:
name: <a short name for the bot, 1-4 words, saying what it does, like a job title or a team nickname>
Write it in the language and script the user writes in (Traditional and Simplified Chinese are different). No quotes, no emoji, no trailing punctuation.
Output exactly NONE if the conversations don't show a clear purpose yet (only greetings, tests or small talk).";

fn user_prompt(turns: &[Turn]) -> String {
    let body = turns
        .iter()
        .map(|t| format!("User: {}\nBot: {}", t.user.trim(), t.agent.trim()))
        .collect::<Vec<_>>()
        .join("\n\n");
    Element::new(Tag::ChatSnapshot).ours("Conversations so far, oldest first:").data(&body).to_string()
}

fn parse(raw: &str) -> Option<String> {
    let name = raw.lines().find_map(|line| {
        let (tag, rest) = line.trim().trim_start_matches(['-', '*', ' ']).split_once(':')?;
        tag.trim().eq_ignore_ascii_case("name").then(|| rest.trim().trim_matches(['"', '“', '”', '「', '」']))
    })?;
    let name = name.trim_end_matches(['.', '。']).trim();
    (!name.is_empty() && !name.eq_ignore_ascii_case("none") && name.chars().count() <= MAX_NAME_CHARS)
        .then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::Hub;
    use crate::remote::identity::Identity;
    use crate::store::{BotConfig, Store};

    #[test]
    fn names_are_parsed() {
        assert_eq!(parse("name: 「記帳助手」").as_deref(), Some("記帳助手"));
        assert_eq!(parse("Sure!\n- Name: Release Captain.").as_deref(), Some("Release Captain"));
    }

    #[test]
    fn unclear_or_bad_names_are_rejected() {
        assert_eq!(parse("NONE"), None);
        assert_eq!(parse("name: NONE"), None);
        assert_eq!(parse("name: "), None);
        assert_eq!(parse(&format!("name: {}", "x".repeat(41))), None);
    }

    /// A paused bot is not named: naming spends, so the turns stay recorded for the namer to pick up after a
    /// resume. The backend here cannot launch, so reaching the namer at all would surface as its error.
    #[tokio::test]
    async fn a_paused_bot_is_not_named_and_its_turns_wait() {
        let dir = std::env::temp_dir().join(format!("codync-naming-paused-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "naming-paused".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b",
            "name": PLACEHOLDER,
            "backend": "not-an-agent",
            "cwd": dir,
            "autoName": true,
            "paused": true,
        }))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();

        for i in 0..NAME_AFTER {
            let turn = Turn { user: format!("user {i}"), agent: format!("agent {i}") };
            observe(&hub, "b", turn).await.unwrap();
        }

        assert_eq!(hub.store.bot("b").unwrap().unwrap().config.name, PLACEHOLDER, "a paused bot keeps its name");
        assert_eq!(pending(&hub.store, "b").len(), NAME_AFTER, "the turns wait for the resume");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
