//! Requests between bots that the last host process left open, settled once its bots run again, so none ends without
//! its sender hearing. One between this computer's bots that never started is sent again: nothing of it ran. One that
//! was running stays open while the threads it started go on, and fails otherwise, since its work may be half done. An
//! outcome its sender's turn never took (`relaying`) goes to that turn again. One to or from another computer, or the
//! cloud assistant, just ends: the wait for it didn't outlive the host.

use super::conversation::{self, End};
use super::{
    Back, BotReply, BotRequest, MessageLifetime, REQUEST_QUOTE_BYTES, RequestStatus, relayed, relaying_key,
    request_prompt, send_reply, visible_bot,
};
use crate::analytics::errors::host_error;
use crate::hub::Hub;
use crate::store::{Entry, INTERRUPTED};
use codync_agent::acp::truncate;
use codync_network::Access;
use std::sync::Arc;

/// Why a request the last host process left waiting can't be sent again.
const RECIPIENT_GONE: &str = "The recipient was deleted or hidden before it could answer.";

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

/// One request left open, on its message `entry` in a conversation.
fn settle(hub: &Arc<Hub>, entry: &Entry) {
    let Some(record) = conversation::record(hub, &entry.id) else { return };
    let here =
        conversation::get(&hub.store, &entry.bot_id).is_some_and(|c| c.conversation.is_some_and(|c| c.peer.is_none()));
    if !here {
        conversation::finish(hub, &entry.id, &End::Failed(INTERRUPTED), false);
        return;
    }
    let text = entry.data["text"].as_str().unwrap_or_default();
    let recipient = visible_bot(hub, &record.to);
    let name = recipient.as_ref().map_or_else(|_| hub.bot_name(&record.to), |cfg| cfg.name.clone());
    let target_epoch = {
        let _transition = hub.pause.transition();
        recipient.as_ref().map_or(0, |cfg| hub.pause.epoch(&cfg.id))
    };
    hub.team.readmit(&record.from);
    // A run that resumed still waits for its answer; one this ends at once is answered here and stops waiting.
    if let Some(run) = &record.run {
        crate::chat::work::run_reply::rewait(hub, &record.from, run, &record.id);
    }
    let back = Back::Local { sender: record.from.clone(), origin: record.origin.clone(), run: record.run.clone() };
    let mut lifetime = MessageLifetime::new(hub, &record.id, text, back, &name, target_epoch, record.hops);
    lifetime.entry = Some(entry.id.clone());
    lifetime.admitted = true;
    let started = record.status == RequestStatus::Sent;
    match recipient {
        // Its threads picked up where they were, or their reports are on their way again: it waits for them.
        Ok(cfg)
            if started
                && (crate::chat::work::unfinished_from(&hub.store, &cfg.id, &entry.bot_id)
                    || crate::chat::work::reporting_to(&hub.store, &cfg.id, &entry.bot_id)) =>
        {
            lifetime.start();
            let request = BotRequest {
                lead: String::new(),
                access: Access::Allow,
                member: cfg.id,
                conversation: entry.bot_id.clone(),
                pause_epoch: target_epoch,
                lifetime,
            };
            hub.team.push(request, true);
        }
        Ok(_) if started => lifetime.end(&End::Failed(INTERRUPTED), "failed"),
        Ok(cfg) => {
            let sender = hub.bot_name(&record.from);
            let who = format!("Another Codync bot, {sender},");
            let prompt = request_prompt(&who, &sender, &record.from, &record.id, Access::Allow, text);
            // Not taken: the lifetime ends it, and the sender hears so.
            if let Err(error) = lifetime.deliver(&cfg.id, &entry.bot_id, Access::Allow, prompt) {
                tracing::warn!(request = record.id, error = format!("{error:#}"), "couldn't send a bot request again");
            }
        }
        Err(_) => lifetime.end(&End::Failed(RECIPIENT_GONE), "failed"),
    }
}

/// An outcome the sender's turn never took goes to that turn again, as kept.
fn relay(hub: &Hub, entry: &Entry) {
    let Some(record) = conversation::record(hub, &entry.id) else { return };
    let outcome = if record.status == RequestStatus::Completed {
        Ok(hub.store.kv_get(&relaying_key(&entry.id)).unwrap_or_default())
    } else {
        Err(record.detail.unwrap_or_else(|| "it ended without a reply".to_owned()))
    };
    let reply = BotReply {
        request_id: record.id,
        quote: truncate(entry.data["text"].as_str().unwrap_or_default(), REQUEST_QUOTE_BYTES),
        from_name: hub.bot_name(&record.to),
        outcome,
        hops: record.hops,
        access: conversation::carry(hub, &entry.id, record.origin.as_deref()),
        entry: Some(entry.id.clone()),
    };
    // A sender that was deleted has no turn to take it.
    if hub.store.bot(&record.from).ok().flatten().is_none_or(|row| row.deleted) {
        relayed(hub, &[reply], &[]);
        return;
    }
    send_reply(hub, &record.from, record.origin.as_deref(), record.run.as_deref(), reply);
}
