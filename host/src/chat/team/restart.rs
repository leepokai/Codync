//! Requests between bots that the last host process left open, settled once its bots run again, so none ends without
//! its sender hearing. One between this computer's bots that never started is sent again: nothing of it ran. One that
//! was running stays open while the threads it started go on, and fails otherwise, since its work may be half done. An
//! outcome its sender's turn never took (`relaying`) goes to that turn again. One to or from another computer, or the
//! cloud assistant, just ends: the wait for it didn't outlive the host.

use super::conversation::{self, End, Record};
use super::{
    Back, BotReply, BotRequest, MessageLifetime, REQUEST_QUOTE_BYTES, RequestStatus, Via, heard, relayed, relaying_key,
    request_prompt, send_reply, visible,
};
use crate::agent::bot::Delivery;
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
/// its bots say to each other, or what that had read was held ([`super::under_row`]).
// interface-text-ok: the agent reads it
pub(super) const WITHHELD: &str =
    "It did not finish; partial work may have happened. The user sees why in the conversation.";
/// [`WITHHELD`] as an agent on another computer hears it: only the conversation here says why.
// interface-text-ok: the agent reads it
pub(super) const WITHHELD_ELSEWHERE: &str =
    "It did not finish; partial work may have happened. The user sees why in the conversation on that computer.";

/// What a thread that told another hears instead of its answer, where the user closed the way back between them
/// (`conversation::closed_to`).
// interface-text-ok: the agent reads it
pub(super) const NO_WAY_BACK: &str = "The user's access rules don't let that thread send anything back to this one, \
    so no answer comes. Go on without it.";

/// Whether `why` a request ended is the host's own fixed words, with nothing in them of the recipient's agent.
pub(super) fn is_host_word(why: &str) -> bool {
    [RECIPIENT_GONE, CLOSED, INTERRUPTED, WITHHELD, NO_WAY_BACK].contains(&why)
}

/// At host start, after the bots' actors and boxes: replies first, so a request this ends isn't relayed twice.
pub fn restore(hub: &Arc<Hub>) {
    match hub.store.unrelayed_replies() {
        Ok(requests) => requests
            .iter()
            .filter(|entry| hub.adoptions.recipient(&Delivery::Reply(entry.id.clone())).is_none())
            .for_each(|request| relay(hub, request)),
        Err(error) => host_error!(hub, "couldn't read the replies bots never took", error: &error),
    }
    match hub.store.open_requests() {
        Ok(requests) => requests.iter().for_each(|request| settle(hub, request)),
        Err(error) => host_error!(hub, "couldn't read the bot requests left open", error: &error),
    }
    hub.adoptions.requests_ready();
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
    let row = hub.store.bot(&record.to).ok().flatten().filter(|row| !row.deleted);
    let query = asker.is_none() && row.as_ref().is_some_and(|r| r.config.in_box() && r.config.owner() == record.from);
    let recipient =
        row.filter(|row| query || visible(row)).map(|r| r.config).ok_or_else(|| anyhow::anyhow!(RECIPIENT_GONE));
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
    lifetime.via = Via::to(hub, &record.to);
    let local = peer.is_none().then(|| crate::access::local_level(&hub.store));
    let started = record.status == RequestStatus::Sent;
    match recipient {
        // A sibling's message isn't sent again: the thread it went to answered from a session the restart cut off.
        _ if lifetime.via == Via::TellThread && !query => lifetime.end(&End::Failed(INTERRUPTED), "failed"),
        // Its actor claimed the turn, or its threads or their reports are still on the way.
        Ok(cfg)
            if started
                && (hub.adoptions.recipient(&Delivery::Request(record.id.clone())).as_deref()
                    == Some(&crate::chat::group::chats::id(&entry.bot_id, &cfg.id))
                    || crate::chat::work::unfinished_from(&hub.store, &cfg.id, &entry.bot_id)
                    || crate::chat::work::reporting_to(&hub.store, &cfg.id, &entry.bot_id)) =>
        {
            lifetime.start();
            let request = BotRequest {
                lead: String::new(),
                member: cfg.id,
                conversation: entry.bot_id.clone(),
                asked_at: entry.created_at,
                lifetime,
            };
            hub.team.push(request, true);
        }
        Ok(_) if !query && !started && local.is_some_and(|row| !row.sends()) => {
            lifetime.end(&End::Failed(CLOSED), "failed");
        }
        Ok(_) if started => lifetime.end(&End::Failed(INTERRUPTED), "failed"),
        Ok(cfg) => {
            let name = peer.map_or_else(|| hub.bot_name(&record.from), |peer| peer.name);
            let who = Asker::who(asker.as_ref(), &name);
            // Its side session is held to what the rules say now.
            let level = conversation::get(&hub.store, &entry.bot_id)
                .map_or(Access::Ask, |talk| conversation::level(hub, &talk, &cfg.id));
            let prompt = if query {
                super::query_prompt(text)
            } else {
                request_prompt(&who, &name, &record.from, &record.id, level, text)
            };
            // Not taken: the lifetime ends it, and the sender hears so.
            if let Err(error) = lifetime.deliver(&cfg.id, &entry.bot_id, prompt) {
                tracing::warn!(request = record.id, error = format!("{error:#}"), "couldn't send a bot request again");
            }
        }
        Err(_) => lifetime.end(&End::Failed(RECIPIENT_GONE), "failed"),
    }
}

/// A reply may reach a local chat from a different conversation, including a remote one.
pub(crate) fn local_reply(hub: &Hub, id: &str) -> bool {
    hub.store
        .entry(id)
        .and_then(|entry| conversation::get(&hub.store, &entry.bot_id))
        .and_then(|group| group.conversation)
        .is_some_and(|talk| talk.peer.is_none())
}

/// A reply interrupted between writing the actor and acknowledging delivery still needs a sender turn.
pub(crate) fn retry_reply(hub: &Hub, id: &str) {
    if conversation::record(hub, id).is_some_and(|r| r.relaying)
        && let Some(entry) = hub.store.entry(id)
    {
        relay(hub, &entry);
    }
}

/// An outcome the sender's turn never took goes to that turn again, as kept.
fn relay(hub: &Hub, entry: &Entry) {
    let Some(record) = conversation::record(hub, &entry.id) else { return };
    let asker = conversation::asker(hub, &entry.id);
    let sender = sender(&record, asker.as_ref()).to_owned();
    let peer = conversation::get(&hub.store, &entry.bot_id).and_then(|c| c.conversation).and_then(|c| c.peer);
    let outcome = if record.status == RequestStatus::Completed {
        Ok(super::conclusion::outward(&hub.store.kv_get(&relaying_key(&entry.id)).unwrap_or_default()))
    } else {
        Err(record.detail.clone().unwrap_or_else(|| "it ended without a reply".to_owned()))
    };
    // Read at the sender's side of the conversation, as the rules say now.
    let elsewhere = peer.is_some() && !app_thread(hub, &record, asker.as_ref());
    let (outcome, hold) = heard(hub, Some(&entry.id), &sender, outcome, record.kept());
    let reply = BotReply {
        request_id: record.id,
        quote: truncate(entry.data["text"].as_str().unwrap_or_default(), REQUEST_QUOTE_BYTES),
        from_name: hub.bot_name(&record.to),
        hold,
        outcome,
        hops: record.hops,
        entry: Some(entry.id.clone()),
        elsewhere,
        via: Via::to(hub, &record.to),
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
    /// it waits for is still one of this computer's, not one from elsewhere.
    #[tokio::test]
    async fn an_apps_thread_waiting_on_a_bot_here_is_not_answered_from_elsewhere() {
        let hub = hub();
        hub.store.save_bot(&bot("b", "Bo", "/tmp")).expect("saved");
        let record = |to: &str| -> Record {
            serde_json::from_value(serde_json::json!({"id": "r", "from": "app", "to": to, "status": "completed",
                "hops": 0}))
            .expect("a record")
        };
        let asker = Asker { task_id: "t".into(), title: "T".into(), bot_id: "a".into(), app: None, to_chat: false };
        assert!(app_thread(&hub, &record("b"), Some(&asker)));
        assert!(!app_thread(&hub, &record("rev@laptop"), Some(&asker)), "another computer answers");
        assert!(!app_thread(&hub, &record("b"), None), "no thread asked");
    }
}
