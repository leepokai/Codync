//! The usage brake: a chain of bot work with no message of the user's in between (a reply turn handing on, a report
//! adding the next task) goes on as long as it needs, but pauses once an agent it runs on is past its bot's
//! `pauseNearLimitPercent` of its plan, where that bot has Pause bot-to-bot work near usage limit on (off by default). The pause leaves one notice in the bot's chat whose Continue button
//! (`continueChain`) sends the bot "Continue" as the user, which starts a fresh chain. And the user's brake on rounds
//! ([`rounds`]), also off by default.

use crate::LockExt;
use crate::agent::fallback;
use crate::analytics::{self, Event};
use crate::chat::messages;
use crate::hub::Hub;
use crate::store::{BotConfig, EntryKind, Lane, LimitKey, now_ms};
use crate::usage;
use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};

/// The notice's text, which older clients show without the button. A translation key.
const NOTICE: &str = "This work paused because its agent is near its usage limit. Continue to let it go on.";

/// What the bot is told when its chain pauses.
pub const PAUSED: &str = "your agent (or the one this would start) is near its usage limit, so work that goes on \
without the user pauses here: the user has a Continue button in the chat; tell them where things stand and end your turn";

/// What paused the chain; the `via` of `chain_paused`.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// `send_message`, to a bot here or on another computer.
    Message,
    /// `add_task`, or `tell_thread` having an ended thread go on.
    Work,
}

/// The handoffs `turn`'s running turn is into its chain, whichever way the chain reached it: a bot's reply, a report on
/// work, a follow-up set on the way; or as far as the work of the thread it is (`work::Work`).
pub fn hops(hub: &Hub, turn: &str) -> u8 {
    hub.team.chain_hops(turn).unwrap_or(0).max(hub.work.hops(turn))
}

/// `turn`'s running turn, acting in `chat`, hands on to `agents` (its own bot, the recipient): past the user's own
/// turn, once one of their agents (as their next turn starts, past a resting login) whose bot has the brake on
/// (`pause_near_limit`) is past that bot's percent, the chain pauses with the user's notice and the bot is told
/// [`PAUSED`]. A chain whose agents' usage isn't known, or whose bots have the brake off, goes on.
/// Returns the hops so far.
pub fn brake<'a>(
    hub: &Hub,
    chat: &str,
    turn: &str,
    via: Via,
    agents: impl IntoIterator<Item = &'a BotConfig>,
) -> Result<u8, &'static str> {
    let hops = hops(hub, turn);
    let near = |cfg: &BotConfig| {
        cfg.pause_near_limit
            && usage::above(
                hub,
                &fallback::starting(&hub.store, cfg, now_ms()),
                f64::from(cfg.pause_near_limit_percent),
            )
    };
    if hops > 0 && agents.into_iter().any(near) {
        paused(hub, chat, turn, via, hops);
        return Err(PAUSED);
    }
    Ok(hops)
}

/// A message `hops` handoffs into its chain is about to reach `receiver` (a bot, or a thread, whose bot's limits hold):
/// refused past that bot's `limits.conversationRounds` (Limit conversation rounds, off by default), the one brake on the
/// rounds of a chain across every conversation, other computers' included. The refusal, for the sender.
pub fn rounds(hub: &Hub, receiver: &BotConfig, hops: u8) -> Result<(), String> {
    let owner = (receiver.owner() != receiver.id).then(|| hub.store.bot(receiver.owner()).ok().flatten()).flatten();
    let limits = owner.as_ref().map_or(&receiver.limits, |row| &row.config.limits);
    let Some(max) = limits.count(LimitKey::ConversationRounds).filter(|max| usize::from(hops) > *max) else {
        return Ok(());
    };
    analytics::capture(hub, Event::ConversationRoundsLimited, Map::from_iter([("limit".into(), json!(max))]));
    let name = owner.as_ref().map_or(&receiver.name, |row| &row.config.name);
    Err(format!(
        "this chain of messages already went {max} rounds, the most {name} takes (its Limit conversation rounds): tell \
         your user where things stand and end your turn"
    ))
}

/// `turn`'s running turn, acting in `chat`, `hops` handoffs in, was paused: the user's notice, once a turn.
fn paused(hub: &Hub, chat: &str, turn: &str, via: Via, hops: u8) {
    if !hub.team.first_pause(turn) {
        return;
    }
    let data = json!({"text": NOTICE, "style": "info", "continueChain": true});
    if hub.add_entry(&Lane::main(chat), EntryKind::Notice, hub.store.max_turn(chat), &data).is_none() {
        tracing::warn!(bot = chat, "couldn't save the usage pause notice");
        return;
    }
    let properties = Map::from_iter([("via".into(), json!(via)), ("hops".into(), json!(hops))]);
    analytics::capture(hub, Event::ChainPaused, properties);
}

/// `continueChain`: the notice's button, once. The bot gets "Continue" as the user's own message.
pub fn continue_chain(hub: &Arc<Hub>, entry_id: &str) -> Result<Value> {
    // Two clients pressing at once: only the call that clears the flag posts.
    // ponytail: one host-wide lock; presses are rare and the critical section is one read and one write.
    static PRESS: Mutex<()> = Mutex::new(());
    let _press = PRESS.locked();
    let mut notice = hub
        .store
        .entry(entry_id)
        .filter(|e| e.kind == "notice" && e.data["continueChain"] == true)
        .ok_or_else(|| anyhow!("that chain was already continued"))?;
    let row = hub.store.bot(&notice.bot_id)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
    // Refused before anything is saved, so pressing again doesn't stack undelivered messages.
    if !row.config.is_group() && !hub.has_actor(&row.config.id) {
        bail!("that bot isn't running");
    }
    // The button goes before the message does: left on after a send, another press would send a second one.
    notice.data["continueChain"] = false.into();
    hub.set_entry(entry_id, &notice.data).ok_or_else(|| anyhow!("couldn't save the notice"))?;
    let entry = match messages::save(hub, &row.config, json!({"text": "Continue"})) {
        Ok(entry) => entry,
        Err(error) => {
            // Nothing is in the chat: the button comes back to press again.
            notice.data["continueChain"] = true.into();
            if hub.set_entry(entry_id, &notice.data).is_none() {
                tracing::warn!(entry = entry_id, "couldn't put the Continue button back on its notice");
            }
            return Err(error);
        }
    };
    // Saved, the message is in the chat even when the bot can't take it: with the button back, each press would add one.
    messages::hand_on(hub, &row.config, &entry)?;
    Ok(json!({"entry": entry}))
}
