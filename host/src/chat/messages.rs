//! The user's messages in a chat: typed (`send`) or relayed from a voice call (`chat::calls`).

use crate::agent::bot::Cmd;
use crate::analytics;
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
    // `/plan <topic>` opens a plan thread (`chat::work::plan`): like `/side`, never a turn of the bot's own.
    if typed && !cfg.is_group() && data["text"].as_str().and_then(crate::chat::work::plan::parse).is_some() {
        data["plan"] = true.into();
    }
    let aside = data["side"] == true || data["plan"] == true;
    // A group has no agent of its own to queue behind: its message is simply sent.
    data["status"] = (if cfg.is_group() || aside { "sent" } else { "queued" }).into();
    // An aside takes the turn the chat is on: a new one would read as the running turn to every client.
    let turn = if aside { hub.store.live_turn(&cfg.id) } else { hub.store.max_turn(&cfg.id) + 1 };
    let e = hub
        .add_entry(&Lane::main(&cfg.id), EntryKind::User, turn, &data)
        .ok_or_else(|| anyhow!("couldn't save the message"))?;
    // Before the turn starts, so its reply lands unread. Not a thread's: a message to one is posted under its box's
    // lock, which marking it seen takes (`work::mark_seen`); the app showing the thread marks it.
    if !cfg.is_thread()
        && let Err(error) = hub.mark_read(&cfg.id)
    {
        tracing::warn!(error = format!("{error:#}"), bot = %cfg.id, "couldn't mark bot read after send");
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
    if e.data["plan"] == true {
        crate::chat::work::plan::handle_command(hub, cfg, e);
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

/// At host start, before any actor runs or work is restored: the user's messages the last host left queued behind a
/// turn. Read this early so a message this host posts and queues itself as it starts (a waiting task's opening
/// message) isn't handed on a second time by [`hand_on_queued`].
pub fn left_queued(hub: &Hub) -> Vec<Entry> {
    hub.store.queued_at_start().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the queued messages");
        Vec::new()
    })
}

/// At host start, once the bots' actors run: the messages [`left_queued`] read go to their bots again, oldest first,
/// each behind whatever its bot takes over or resumes. One with no chat to run in (its bot gone, a thread whose task
/// ended) is marked failed.
pub fn hand_on_queued(hub: &Arc<Hub>, queued: Vec<Entry>) {
    for e in queued {
        let outcome = hand_on_again(hub, &e);
        if !matches!(outcome, analytics::QueuedRestore::Sent) {
            let mut data = e.data.clone();
            data["status"] = "failed".into();
            hub.set_entry(&e.id, &data);
        }
        analytics::queued_message_restored(hub, outcome);
    }
}

/// [`hand_on_queued`] for one message.
fn hand_on_again(hub: &Hub, e: &Entry) -> analytics::QueuedRestore {
    let Some(cfg) = hub.store.bot(&e.bot_id).ok().flatten().filter(|row| !row.deleted).map(|row| row.config) else {
        return analytics::QueuedRestore::NoBot;
    };
    if cfg.is_thread() && crate::chat::work::card_task(&hub.store, &cfg).is_none() {
        return analytics::QueuedRestore::TaskEnded;
    }
    let prompt = crate::chat::prompt::of_entry(hub, &cfg, e);
    let sent = hub.send_cmd(&cfg.id, Cmd::Send { lane: Lane::main(&cfg.id), entry_id: e.id.clone(), text: prompt });
    match sent {
        Ok(()) => analytics::QueuedRestore::Sent,
        Err(error) => {
            tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't hand on a queued message");
            analytics::QueuedRestore::NoBot
        }
    }
}

/// `skill_command_sent` for a user's message that names skills the bot (a group: any of its members) has on, or its
/// agent's own skills later in the text (a warning too when one's file is gone).
fn report_skills(hub: &Hub, cfg: &BotConfig, e: &Entry) {
    if e.data["from"] != "host"
        && !cfg.is_group()
        && let Some(text) = e.data["text"].as_str()
        && crate::agent::bot::opens_with_unlisted_skill(hub, cfg, text)
    {
        let agent = hub.running_agent(cfg);
        tracing::warn!(bot = %cfg.id, agent, "the agent didn't list the skill a message opens with; sent as text");
        analytics::agent_skill_unlisted(hub, &agent);
    }
    if let Some(asked) = skill_usage(hub, cfg, &e.data) {
        if asked.agent_skills_missing > 0 {
            tracing::warn!(bot = %cfg.id, missing = asked.agent_skills_missing, "the agent's skill files are gone; sent as text");
        }
        analytics::skill_command_sent(hub, asked);
    }
}

fn skill_usage(hub: &Hub, cfg: &BotConfig, data: &Value) -> Option<crate::market::SkillsAsked> {
    if data["from"] == "host" {
        return None;
    }
    let text = data["text"].as_str()?;
    let (enabled, agent) = if cfg.is_group() {
        (crate::chat::group::members_skills(hub, cfg).into(), crate::agent::bot::NamedSkills::default())
    } else {
        (crate::chat::context::enabled_skills(&hub.store, cfg), crate::agent::bot::agent_skills(hub, cfg, text))
    };
    let skills = crate::market::Askable { enabled: &enabled, agent: &agent.found };
    crate::market::asked_skills(skills, &agent.gone, text, crate::market::Words::of(data))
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
        let usage = skill_usage(&hub, &thread, &json!({"text":"use /deploy now"})).unwrap();
        assert_eq!((usage.skills, usage.agent_skills, usage.agent_skills_missing), (1, 0, 0));
        assert_eq!(json!(usage.place), "text");
        assert!(skill_usage(&hub, &thread, &json!({"text":"/other"})).is_none());
        assert!(skill_usage(&hub, &thread, &json!({"text":"/deploy", "from":"host"})).is_none());
    }

    /// A message left queued whose chat can't take it any more (its bot gone, a thread whose task ended, a bot whose
    /// actor doesn't run) doesn't wait for ever: it reads failed, as every queued message did after a restart.
    #[test]
    fn a_queued_message_with_no_chat_to_run_in_fails_at_host_start() {
        let hub = hub();
        let owner = bot("b1", "Mika", "/tmp");
        hub.store.save_bot(&owner).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..owner };
        hub.store.save_bot(&thread).expect("saved");
        let queued = |chat: &str| {
            let data = json!({"text": "later", "status": "queued"});
            hub.add_entry(&Lane::main(chat), EntryKind::User, 1, &data).expect("added").id
        };
        let ids = [queued("gone"), queued("thread-1"), queued("b1")];

        hand_on_queued(&hub, left_queued(&hub));
        for id in &ids {
            assert_eq!(hub.store.entry(id).expect("still there").data["status"], "failed", "{id}");
        }
        assert!(hub.store.queued_at_start().expect("read").is_empty());
    }

    /// A message this host posts and queues as it starts (a waiting task's opening message, already sent to its actor)
    /// isn't in what the last host left, so it isn't handed on, and run, a second time.
    #[test]
    fn a_message_queued_after_the_start_snapshot_isnt_handed_on_again() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let left = left_queued(&hub);
        let data = json!({"text": "opening", "status": "queued"});
        let id = hub.add_entry(&Lane::main("b1"), EntryKind::User, 1, &data).expect("added").id;

        hand_on_queued(&hub, left);
        assert_eq!(hub.store.entry(&id).expect("still there").data["status"], "queued");
    }
}
