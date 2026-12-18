//! Requests between bots that the last host process left open, settled once its bots run again, so none ends without
//! its sender hearing. One between this computer's bots that never started is sent again: nothing of it ran. One that
//! was running stays open while the threads it started go on, and fails otherwise, since its work may be half done. An
//! outcome its sender's turn never took (`relaying`) goes to that turn again. One to or from another computer, or the
//! cloud assistant, just ends: the wait for it didn't outlive the host.

use super::conversation::{self, End, Record};
use super::{
    Back, BotReply, BotRequest, Hold, MessageLifetime, REQUEST_QUOTE_BYTES, RequestStatus, relayed, relaying_key,
    request_prompt, send_reply, under_row, visible_bot,
};
use crate::access::Level;
use crate::analytics::errors::host_error;
use crate::chat::work::thread_reply::{self, Asker};
use crate::hub::Hub;
use crate::store::{Entry, INTERRUPTED};
use codync_agent::acp::truncate;
use codync_network::Access;
use std::collections::HashSet;
use std::sync::Arc;

/// Why a request the last host process left waiting can't be sent again.
const RECIPIENT_GONE: &str = "The recipient was deleted or hidden before it could answer.";

/// Why a request isn't sent again once the user closed messages between this computer's bots.
const CLOSED: &str = "The user closed messages between this computer's bots before it was sent.";

/// Why a request failed, where the reason itself may quote the recipient's agent and this computer's own row limits what
/// its bots say to each other ([`super::under_row`]).
pub(super) const WITHHELD: &str =
    "It did not finish; partial work may have happened. The user sees why in the conversation.";

/// Whether `why` a request ended is the host's own fixed words, with nothing in them of the recipient's agent.
pub(super) fn is_host_word(why: &str) -> bool {
    [RECIPIENT_GONE, CLOSED, INTERRUPTED, WITHHELD].contains(&why)
}

/// At host start, after the bots' actors and boxes: replies first, so a request this ends isn't relayed twice.
pub fn restore(hub: &Arc<Hub>) {
    match hub.store.unrelayed_replies() {
        Ok(requests) => requests.iter().for_each(|request| relay(hub, request)),
        Err(error) => host_error!(hub, "couldn't read the replies bots never took", error = format!("{error:#}")),
    }
    match hub.store.open_requests() {
        Ok(requests) => requests.iter().for_each(|request| settle(hub, request)),
        Err(error) => host_error!(hub, "couldn't read the bot requests left open", error = format!("{error:#}")),
    }
}

/// The tasks whose threads wait for an answer [`restore`] will bring them: they keep their session for it
/// (`work::restore`) rather than start their work over. Not one asked on another computer, whose answer is lost.
pub fn asking_tasks(hub: &Hub) -> HashSet<String> {
    let open = hub.store.open_requests().unwrap_or_default();
    let unrelayed = hub.store.unrelayed_replies().unwrap_or_default();
    let here = |id: &str| hub.store.bot(id).is_ok_and(|bot| bot.is_some());
    open.iter()
        .chain(&unrelayed)
        .filter(|entry| conversation::record(hub, &entry.id).is_some_and(|record| here(&record.to)))
        .filter_map(|entry| conversation::asker(hub, &entry.id))
        .map(|asker| asker.task_id)
        .collect()
}

/// Counts a request from elsewhere that kept no level (`step`: where the restart read it).
fn lost(hub: &Hub, record: &Record, step: &str) {
    if record.level_lost() {
        let mut properties = serde_json::Map::new();
        properties.insert("step".into(), step.into());
        crate::analytics::capture(hub, crate::analytics::Event::HeldLevelLost, properties);
    }
}

/// One request left open, on its message `entry` in a conversation.
fn settle(hub: &Arc<Hub>, entry: &Entry) {
    let Some(record) = conversation::record(hub, &entry.id) else { return };
    let asker = conversation::asker(hub, &entry.id);
    let chat = conversation::get(&hub.store, &entry.bot_id).and_then(|c| c.conversation);
    let gone = chat.is_none();
    let peer = chat.and_then(|c| c.peer);
    let app_thread = app_thread(hub, &record, asker.as_ref());
    if gone || (peer.is_some() && !app_thread) {
        conversation::finish(hub, &entry.id, &End::Failed(INTERRUPTED), false);
        return;
    }
    let text = entry.data["text"].as_str().unwrap_or_default();
    let recipient = visible_bot(hub, &record.to);
    let name = recipient.as_ref().map_or_else(|_| hub.bot_name(&record.to), |cfg| cfg.name.clone());
    let sender = sender(&record, asker.as_ref()).to_owned();
    hub.team.readmit(&sender);
    // A thread that resumed still waits for its answer; one this ends at once is answered here and stops waiting.
    if let Some(asker) = &asker {
        thread_reply::rewait(hub, asker, &record.id);
    }
    let back = Back::Local { sender, origin: record.origin.clone(), asker: asker.clone() };
    let mut lifetime = MessageLifetime::new(hub, &record.id, text, back, &name, record.hops);
    lifetime.entry = Some(entry.id.clone());
    lifetime.admitted = true;
    let level = record.access();
    lost(hub, &record, "request");
    let local = peer.is_none().then(|| crate::access::local_level(&hub.store));
    let row = row_now(&record, local);
    // An app's words: the turn on them can't message on, after a restart too.
    let hold = Hold { away: record.away && level.is_ceiling(), ..Hold::message(level).with_row(row) };
    (lifetime.level, lifetime.row) = (record.access(), row);
    let started = record.status == RequestStatus::Sent;
    match recipient {
        // Its threads picked up where they were, or their reports are on their way again: it waits for them.
        Ok(cfg)
            if started
                && (crate::chat::work::unfinished_from(&hub.store, &cfg.id, &entry.bot_id)
                    || crate::chat::work::reporting_to(&hub.store, &cfg.id, &entry.bot_id)) =>
        {
            lifetime.start();
            let request =
                BotRequest { lead: String::new(), hold, member: cfg.id, conversation: entry.bot_id.clone(), lifetime };
            hub.team.push(request, true);
        }
        Ok(_) if !started && local.is_some_and(|row| !row.sends()) => lifetime.end(&End::Failed(CLOSED), "failed"),
        Ok(_) if started => lifetime.end(&End::Failed(INTERRUPTED), "failed"),
        Ok(cfg) => {
            let name = peer.map_or_else(|| hub.bot_name(&record.from), |peer| peer.name);
            let who = Asker::who(asker.as_ref(), &name);
            let prompt = request_prompt(&who, &name, &record.from, &record.id, hold.access(), text);
            // Not taken: the lifetime ends it, and the sender hears so.
            if let Err(error) = lifetime.deliver(&cfg.id, &entry.bot_id, hold, prompt) {
                tracing::warn!(request = record.id, error = format!("{error:#}"), "couldn't send a bot request again");
            }
        }
        Err(_) => lifetime.end(&End::Failed(RECIPIENT_GONE), "failed"),
    }
}

/// What this computer's own row holds `record`'s request and its answer to after a restart: as strictly as when it was
/// asked, and as the row `local` does now (none: not between this computer's own bots).
fn row_now(record: &Record, local: Option<Level>) -> Access {
    crate::access::stricter(record.row(), local.map_or(Access::Allow, Level::ceiling))
}

/// An outcome the sender's turn never took goes to that turn again, as kept.
fn relay(hub: &Hub, entry: &Entry) {
    let Some(record) = conversation::record(hub, &entry.id) else { return };
    let asker = conversation::asker(hub, &entry.id);
    let sender = sender(&record, asker.as_ref()).to_owned();
    let peer = conversation::get(&hub.store, &entry.bot_id).and_then(|c| c.conversation).and_then(|c| c.peer);
    let local = peer.is_none().then(|| crate::access::local_level(&hub.store));
    let row = row_now(&record, local);
    let outcome = if record.status == RequestStatus::Completed {
        Ok(hub.store.kv_get(&relaying_key(&entry.id)).unwrap_or_default())
    } else {
        Err(record.detail.clone().unwrap_or_else(|| "it ended without a reply".to_owned()))
    };
    // An answer from elsewhere holds the turn that reads it as it did when it came in; this computer's own row
    // doesn't apply to it, nor to this host's word that none came.
    let elsewhere = peer.is_some() && !app_thread(hub, &record, asker.as_ref());
    lost(hub, &record, "answer");
    let (outcome, hold) = if elsewhere {
        (outcome, Hold::away(record.answered_at()))
    } else {
        let (outcome, row) = under_row(outcome, row);
        (outcome, Hold::message(record.access()).with_row(row))
    };
    let reply = BotReply {
        request_id: record.id,
        quote: truncate(entry.data["text"].as_str().unwrap_or_default(), REQUEST_QUOTE_BYTES),
        from_name: hub.bot_name(&record.to),
        hold,
        outcome,
        hops: record.hops,
        entry: Some(entry.id.clone()),
        elsewhere,
    };
    // A sender that was deleted has no turn to take it.
    if hub.store.bot(&sender).ok().flatten().is_none_or(|row| row.deleted) {
        relayed(hub, &[reply], &[]);
        return;
    }
    send_reply(hub, &sender, record.origin.as_deref(), asker.as_ref(), reply);
}

/// Whether an outside app's thread here asked one of this computer's bots: that is in the app's own conversation with
/// the bot, whose other side is a peer, but a bot here answers it.
fn app_thread(hub: &Hub, record: &Record, asker: Option<&Asker>) -> bool {
    asker.is_some() && hub.store.bot(&record.to).is_ok_and(|bot| bot.is_some())
}

/// The bot the request is answered to: an app's is asked in the app's name, by a thread of one of this computer's bots.
fn sender<'a>(record: &'a Record, asker: Option<&'a Asker>) -> &'a str {
    asker.map_or(&record.from, |a| &a.bot_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};

    /// An app's thread asking a bot here does so in the app's conversation with the bot, which has a peer: the answer
    /// it waits for is still one of this computer's, held to the request's level after a restart, not as one from
    /// elsewhere.
    #[tokio::test]
    async fn an_apps_thread_waiting_on_a_bot_here_is_not_answered_from_elsewhere() {
        let hub = hub();
        hub.store.save_bot(&bot("b", "Bo", "/tmp")).expect("saved");
        let record = |to: &str| -> Record {
            serde_json::from_value(serde_json::json!({"id": "r", "from": "app", "to": to, "status": "completed",
                "hops": 0, "level": "ask"}))
            .expect("a record")
        };
        let asker = Asker { task_id: "t".into(), title: "T".into(), bot_id: "a".into(), app: None, to_chat: false };
        assert!(app_thread(&hub, &record("b"), Some(&asker)));
        assert!(!app_thread(&hub, &record("rev@laptop"), Some(&asker)), "another computer answers");
        assert!(!app_thread(&hub, &record("b"), None), "no thread asked");
    }
}
