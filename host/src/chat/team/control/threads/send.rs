//! `send_message` to `thread:<taskId>` from an outside party: a message of its conversation with that thread
//! (docs/features/conversations.md#sending-a-message). A thread it started is that conversation's side itself: the words
//! reach its running work, now or queued, and its answer comes when the thread ends. Any other thread it sees answers
//! from its side session, as another thread's message is answered: its own work goes on, and nobody but the user and
//! whoever started it steers or restarts it.

use super::{by, by_task, fits, level_on, not_followed, room};
use crate::agent::bot::Cmd;
use crate::chat::send::{FromOutside, ToThread};
use crate::chat::team::RequestStatus;
use crate::chat::team::assistant;
use crate::chat::team::control::access::{ACT_DIRECTLY, Code, Level, Refusal};
use crate::chat::team::control::clients::Principal;
use crate::chat::team::control::{Caller, calls, denied, invalid};
use crate::chat::work::external::{self, Asked, StartedBy, Target};
use crate::chat::work::{self, ThreadRefused, peer};
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::Result;
use serde_json::{Value, json};
use std::sync::Arc;

/// What `clientRequestId`s and `cross_domain_message`'s `via` call this: the tool's name before it became
/// `send_message`, so a retry sent across an update still finds its message, and the event's history stays one series.
const VIA: &str = "thread_send";

/// One message the rules let in, on its way to the thread `task` of `bot`.
struct Sending {
    bot: BotConfig,
    task: String,
    title: String,
    text: String,
    now: bool,
    resume: bool,
    /// The sender, at the level it has there now.
    by: StartedBy,
    level: Level,
}

pub async fn send(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let message = serde_json::from_value::<FromOutside>(args.clone()).map_err(anyhow::Error::from);
    let message = message.and_then(FromOutside::into_thread).map_err(|e| invalid(format!("{e:#}")))?;
    let ToThread { task, text, now, resume, client_request_id: key } = message;
    let (bot, target) = by_task(hub, me.principal, &task)?;
    let level = level_on(hub, me, &bot, &target);
    let by = by(me, Some(&bot), level);
    if !level.sends() {
        record(hub, &by, &target, level, "refused");
        return Err(denied(format!(
            "send_message changes things, and this app may only read or is denied on that thread of {}. {ACT_DIRECTLY}",
            bot.name
        )));
    }
    fits(&text)?;
    // A retry with the same `clientRequestId` is the same message (the thread's own nonce), never a second one.
    if key.as_ref().is_some_and(|k| k.len() > 200) {
        return Err(invalid("clientRequestId is at most 200 characters"));
    }
    // Another session's or app's thread is that party's, also where this one may see and steer it.
    let own = work::level::same_domain(&hub.store, Some(&by), target.started_by.as_ref());
    let sending = Sending { bot, task, title: target.title.clone(), text, now, resume, by, level };
    let (hub2, p) = (hub.clone(), me.principal.clone());
    tokio::task::spawn_blocking(move || {
        let _g = calls::gate();
        // Kept apart from the thread too, so a retry finds it after the task was tried again on a new thread.
        if let Some(mut made) = key.as_deref().and_then(|k| calls::kept(&hub2.store, &p, VIA, k)) {
            made["replayed"] = true.into();
            return Ok(made);
        }
        let mut out =
            if own { to_own(&hub2, &p, &sending, key.as_deref())? } else { to_other(&hub2, &p, &sending, &target)? };
        out["thread"] = json!({"botId": sending.bot.id, "taskId": sending.task});
        // Kept once, when made: a nonce's answer keeps the age of the message it found.
        if let Some(k) = key.as_deref().filter(|_| out["replayed"] == false) {
            calls::keep(&hub2.store, &p, VIA, k, &out)?;
        }
        Ok(out)
    })
    .await?
}

fn record(hub: &Hub, by: &StartedBy, target: &Target, level: Level, outcome: &str) {
    work::level::record_cross_domain(hub, Some(by), target.started_by.as_ref(), VIA, level, outcome);
}

fn cant_hold(level: Level) -> anyhow::Error {
    denied(format!(
        "that thread's agent has no mode careful enough to handle a message at {} (cant_hold). {ACT_DIRECTLY}",
        level.word()
    ))
}

/// Words into a thread the sender started. Checked under the box's lock (`external::message`): what holds the message,
/// that an ended thread is only restarted when asked to, and the live cap a restarted one counts toward.
fn to_own(hub: &Arc<Hub>, p: &Principal, sending: &Sending, key: Option<&str>) -> Result<Value> {
    let Sending { bot, task, text, by, level, .. } = sending;
    let nonce = key.map(|k| calls::request_key(p, VIA, k)).unwrap_or_default();
    let request = uuid::Uuid::new_v4().to_string();
    let mailbox = p.inbox.as_ref().map(|inbox| inbox.mailbox.clone());
    let asked = mailbox.map(|mailbox| Asked { request: request.clone(), mailbox, entry: String::new() });
    if let Some(inbox) = &p.inbox {
        assistant::thread_asked(hub, inbox, &request, &sending.title, task, text);
    }
    let sent = external::message(hub, &bot.id, task, text, &nonce, by, asked.as_ref(), |t| {
        if let Some(thread) = t.thread.as_deref()
            && let Some(thread) = work::archive::thread(&hub.store, &bot.id, thread)
            && !hub.ceilings.can_hold(&hub.store, &thread, level.ceiling())
        {
            return Err(cant_hold(*level));
        }
        not_followed(t)?;
        match (t.status.ended(), sending.resume) {
            (true, false) => {
                return Err(invalid(
                    "that thread has ended: thread_read shows its result; to have it work again with this message, send \
                     it with intent \"resume\"",
                ));
            }
            (false, true) => {
                return Err(invalid("that thread hasn't ended: leave intent out, and give now to be read at its next step"));
            }
            _ => {}
        }
        if t.status.ended() { room(hub, &by.client) } else { Ok(()) }
    })
    .inspect_err(|_| hub.assistant.take(&request))?;
    let mut out = json!({"entryId": sent["entry"]["id"], "queued": sent["queued"], "reopened": sent["reopened"]});
    // A message the thread holds already under its nonce is answered as it was: its request had its answer, or will.
    if key.is_some() && sent["reopened"].is_null() {
        hub.assistant.take(&request);
        out["replayed"] = true.into();
        return Ok(out);
    }
    out["replayed"] = false.into();
    if asked.is_some() {
        if out["queued"] == false {
            hub.assistant.started(&request);
        }
        out["requestId"] = request.into();
        let note = "Sent into the thread. When it ends, its result comes to your inbox (check_inbox), with replyTo = \
                    this requestId; thread_wait and thread_read follow it meanwhile.";
        out["note"] = note.into();
    }
    if sending.now
        && out["queued"] == true
        && let Some(thread) = external::target(hub, &bot.id, task).and_then(|t| t.thread)
        && let Some(entry) = out["entryId"].as_str()
    {
        hub.send_cmd(&thread, Cmd::Steer { entry_id: entry.to_owned() })?;
    }
    Ok(out)
}

/// A request to a thread someone else started, which its side session answers.
fn to_other(hub: &Arc<Hub>, p: &Principal, sending: &Sending, target: &Target) -> Result<Value> {
    let Sending { bot, task, title, text, by, level, .. } = sending;
    if sending.now || sending.resume {
        return Err(denied(
            "you may only steer or restart a thread you started: without now and intent, this one's side session answers \
             you while its own work goes on",
        ));
    }
    let inbox = p.inbox.as_ref().ok_or_else(|| invalid("no inbox for its answer"))?;
    let told = peer::from_outside(hub, bot, task, by, level.ceiling(), text).map_err(|error| {
        match error.downcast_ref::<ThreadRefused>().map(|r| r.category) {
            Some("cant_hold") => {
                record(hub, by, target, *level, "cant_hold");
                cant_hold(*level)
            }
            Some(_) => invalid(format!("{error:#}")),
            None => error,
        }
    })?;
    if assistant::full(hub, inbox) {
        return Err(Refusal::err(Code::RateLimited, assistant::FULL));
    }
    let request = assistant::ask_thread(hub, inbox, by, task, &told, text)?;
    peer::ended_meanwhile(hub, bot, &told.thread);
    record(hub, by, target, *level, "sent");
    Ok(json!({
        "requestId": request, "name": title, "status": RequestStatus::Queued, "replayed": false,
        "note": "Queued. The thread's side session answers while its own work goes on: the reply comes to your inbox \
                 (check_inbox), with replyTo = this requestId.",
    }))
}
