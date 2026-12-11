//! The user's messages in a chat: typed (`send`) or relayed from a voice call (`chat::calls`).

use crate::agent::bot::Cmd;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, Lane};
use anyhow::{Context, Result};
use serde_json::Value;
use std::sync::Arc;

/// Posts `data` (the message's text and what it carries) as the user's newest message in `cfg`'s chat and hands it
/// on: to the bot's agent, or to a group's members.
pub fn post(hub: &Arc<Hub>, cfg: &BotConfig, data: Value) -> Result<Entry> {
    let (e, added) = save_once(hub, cfg, data)?;
    if added {
        hand_on(hub, cfg, &e)?;
    }
    Ok(e)
}

/// [`post`]'s first half, `data` saved as the user's newest message in `cfg`'s chat: for a caller to whom a message
/// that was never saved differs from one that was saved and not taken.
pub fn save(hub: &Hub, cfg: &BotConfig, data: Value) -> Result<Entry> {
    save_once(hub, cfg, data).map(|(entry, _)| entry)
}

pub(super) fn save_once(hub: &Hub, cfg: &BotConfig, mut data: Value) -> Result<(Entry, bool)> {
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
    let received_since = data["mcp"].is_object().then(|| crate::store::now_ms() - crate::chat::work::external::KEPT_MS);
    let (entry, added) =
        hub.add_user_entry(&Lane::main(&cfg.id), turn, &data, received_since).context("couldn't save the message")?;
    // Before the turn starts, so its reply lands unread. Not a thread's: a message to one is posted under its box's
    // lock, which marking it seen takes (`work::mark_seen`); the app showing the thread marks it.
    if added
        && !cfg.is_thread()
        && let Err(error) = hub.mark_read(&cfg.id)
    {
        tracing::warn!(error = format!("{error:#}"), bot = %cfg.id, "couldn't mark bot read after send");
    }
    Ok((entry, added))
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

/// `skill_command_sent` for a user's message that names skills the bot (a group: any of its members) has on, or its
/// agent's own skills later in the text (a warning too when one's file is gone).
fn report_skills(hub: &Hub, cfg: &BotConfig, e: &Entry) {
    if e.data["from"] == "host" {
        return;
    }
    let text = e.data["text"].as_str().unwrap_or_default();
    let (enabled, agent) = if cfg.is_group() {
        (crate::chat::group::members_skills(hub, cfg), crate::agent::bot::NamedSkills::default())
    } else {
        (cfg.skills.clone(), crate::agent::bot::agent_skills(hub, cfg, text))
    };
    let skills = crate::market::Askable { enabled: &enabled, agent: &agent.found };
    let Some(asked) = crate::market::asked_skills(skills, &agent.gone, text, crate::market::Words::of(&e.data)) else {
        return;
    };
    if asked.agent_skills_missing > 0 {
        tracing::warn!(bot = %cfg.id, missing = asked.agent_skills_missing, "the agent's skill files are gone; sent as text");
    }
    crate::analytics::skill_command_sent(hub, asked);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::identity::Identity;
    use crate::store::{EntryKind, Store};
    use serde_json::json;
    use std::sync::Barrier;

    #[tokio::test]
    async fn sends_that_both_missed_the_nonce_check_post_once() {
        let dir = std::env::temp_dir().join(format!("codync-send-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = Hub::new(
            Store::open(std::path::Path::new(":memory:")).unwrap(),
            "test".into(),
            Identity::load_or_create(&dir).unwrap(),
            "token".into(),
            0,
        );
        std::fs::remove_dir_all(dir).unwrap();
        let bot = |id: &str| {
            let cfg =
                serde_json::from_value(json!({"id": id, "name": id, "cwd": "/tmp", "backend": "custom"})).unwrap();
            hub.store.save_bot(&cfg).unwrap();
            cfg
        };
        let a = bot("a");
        let b = bot("b");
        let mut actor = hub.attach_bot_for_test("a");
        let mut other_actor = hub.attach_bot_for_test("b");
        let mut events = hub.events.subscribe();
        let both_checked = Barrier::new(2);
        let send =
            |cfg: &BotConfig, nonce: &str| post(&hub, cfg, json!({"text": "hello", "clientNonce": nonce})).unwrap();
        let attempt = || {
            let previous = hub.store.find_by_nonce("a", "same");
            both_checked.wait();
            assert!(previous.is_none());
            send(&a, "same")
        };
        let (first, duplicate) = std::thread::scope(|scope| {
            let first = scope.spawn(attempt);
            let duplicate = attempt();
            (first.join().unwrap(), duplicate)
        });
        assert_eq!(first.id, duplicate.id);
        let different = send(&a, "unique");
        let other = send(&b, "same");
        let empty = send(&a, "");
        let also_empty = send(&a, "");
        assert_ne!(empty.id, also_empty.id);
        assert_ne!(first.id, other.id);

        let main = [&first.id, &different.id, &empty.id, &also_empty.id];
        let stored = hub.store.history("a", i64::MAX, 10).unwrap();
        assert!(stored.iter().map(|e| &e.id).eq(main));
        let broadcasts = std::iter::from_fn(|| events.try_recv().ok())
            .filter(|v| v["type"] == "entry")
            .map(|v| v["entry"]["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>();
        assert!(broadcasts.iter().eq([&first.id, &different.id, &other.id, &empty.id, &also_empty.id]));
        let delivered = std::iter::from_fn(|| actor.try_recv().ok()).filter_map(|cmd| match cmd {
            Cmd::Send { entry_id, .. } => Some(entry_id),
            _ => None,
        });
        assert!(delivered.eq(main.into_iter().cloned()));
        assert!(matches!(other_actor.try_recv().unwrap(), Cmd::Send { entry_id, .. } if entry_id == other.id));
        assert!(other_actor.try_recv().is_err());
        let legacy = hub
            .store
            .insert_entry(&Lane::main("b"), EntryKind::User, 2, &json!({"text": "before", "clientNonce": "legacy"}))
            .unwrap();
        assert_eq!(send(&b, "legacy").id, legacy.id);
        assert!(other_actor.try_recv().is_err());
    }
}
