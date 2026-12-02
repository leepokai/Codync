//! The user's messages in a chat: typed (`send`) or relayed from a voice call (`chat::calls`).

use crate::agent::bot::Cmd;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::{Result, anyhow};
use serde_json::Value;
use std::sync::Arc;

/// Posts `data` (the message's text and what it carries) as the user's newest message in `cfg`'s chat and hands it
/// on: to the bot's agent, or to a group's members.
pub fn post(hub: &Arc<Hub>, cfg: &BotConfig, data: Value) -> Result<Entry> {
    let e = save(hub, cfg, data)?;
    hand_on(hub, cfg, &e)?;
    Ok(e)
}

/// [`post`]'s first half, `data` saved as the user's newest message in `cfg`'s chat: for a caller to whom a message
/// that was never saved differs from one that was saved and not taken.
pub fn save(hub: &Hub, cfg: &BotConfig, mut data: Value) -> Result<Entry> {
    // `/side` is answered by a throwaway agent, not a turn of the bot's own: it isn't queued behind one. Only the
    // user's own typing in a bot's or group's chat: what the host, a call or a card passes on (`from`) and a thread's
    // messages (its brief, words that reopen it) are never a command.
    let typed = data["from"].is_null() && !cfg.is_thread();
    if typed && data["text"].as_str().and_then(crate::chat::side::parse).is_some() {
        data["side"] = true.into();
    }
    // A group has no agent of its own to queue behind: its message is simply sent.
    data["status"] = (if cfg.is_group() || data["side"] == true { "sent" } else { "queued" }).into();
    // An aside takes the turn the chat is on: a new one would read as the running turn to every client.
    let turn = if data["side"] == true { hub.store.live_turn(&cfg.id) } else { hub.store.max_turn(&cfg.id) + 1 };
    let e = hub
        .add_entry(&Lane::main(&cfg.id), EntryKind::User, turn, &data)
        .ok_or_else(|| anyhow!("couldn't save the message"))?;
    // Before the turn starts, so its reply lands unread. Not a thread's: a message to one is posted under its box's
    // lock, which marking it seen takes (`work::mark_seen`); the app showing the thread marks it.
    if !cfg.is_thread()
        && let Err(error) = hub.mark_read(&cfg.id)
    {
        tracing::warn!(%error, bot = %cfg.id, "couldn't mark bot read after send");
    }
    Ok(e)
}

/// [`post`]'s second half: the saved message `e` goes to the bot's agent, or to a group's members.
pub fn hand_on(hub: &Arc<Hub>, cfg: &BotConfig, e: &Entry) -> Result<()> {
    // `/side <question>`: answered off to the side, never as a turn the bot's queue has to run.
    if e.data["side"] == true {
        crate::chat::side::handle(hub, cfg, e);
        return Ok(());
    }
    report_skills(hub, cfg, e);
    let lane = Lane::main(&cfg.id);
    if cfg.is_group() {
        // Each member reads it in its room prompt (`chat::group`).
        crate::chat::group::start(hub, cfg, lane);
    } else {
        // `/skill …` reaches the agent as "read this skill first"; the chat keeps what was typed.
        let prompt = crate::chat::prompt::of_entry(hub, cfg, e);
        hub.send_cmd(&cfg.id, Cmd::Send { lane, entry_id: e.id.clone(), text: prompt })?;
    }
    Ok(())
}

/// `skill_command_sent` for a user's message that names skills the bot (a group: any of its members) has on.
fn report_skills(hub: &Hub, cfg: &BotConfig, e: &Entry) {
    if let Some((place, skills)) = skill_usage(hub, cfg, &e.data) {
        crate::analytics::skill_command_sent(hub, place, skills);
    }
}

fn skill_usage(hub: &Hub, cfg: &BotConfig, data: &Value) -> Option<(crate::market::SkillPlace, usize)> {
    if data["from"] == "host" {
        return None;
    }
    let enabled = if cfg.is_group() {
        crate::chat::group::members_skills(hub, cfg).into()
    } else {
        crate::chat::context::enabled_skills(&hub.store, cfg)
    };
    crate::market::asked_skills(&enabled, data["text"].as_str()?, crate::market::Words::of(data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use serde_json::json;

    #[test]
    fn thread_skill_usage_counts_only_its_owners_skills_in_user_messages() {
        let hub = hub();
        let mut owner = bot("owner", "Owner", "/tmp");
        owner.skills = vec!["deploy".into()];
        hub.store.save_bot(&owner).unwrap();
        let mut thread = bot("thread", "Thread", "/tmp");
        thread.thread_of = Some(owner.id.clone());
        assert!(matches!(
            skill_usage(&hub, &thread, &json!({"text":"use /deploy now"})),
            Some((crate::market::SkillPlace::Text, 1))
        ));
        assert!(skill_usage(&hub, &thread, &json!({"text":"/other"})).is_none());
        assert!(skill_usage(&hub, &thread, &json!({"text":"/deploy", "from":"host"})).is_none());
    }
}
