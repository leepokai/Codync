//! What an outside party says of a thread it sees (docs/features/conversations.md#sending-a-message). `send_message` to
//! `thread:<taskId>` is a message of its conversation with that thread, which a copy of the thread answers from its side
//! session: its own work goes on. New words for the work itself go in with `thread_update`, which only whoever started
//! the thread has: its running turn reads them at its next step, and its answer comes when the thread ends.

use super::{by, by_task, fits, level_on, not_followed, resolve, room};
use crate::chat::send::{FromOutside, ToThread};
use crate::chat::team::RequestStatus;
use crate::chat::team::assistant;
use crate::chat::team::control::access::{ACT_DIRECTLY, Code, Level, Refusal};
use crate::chat::team::control::clients::Principal;
use crate::chat::team::control::{Caller, calls, denied, invalid, text};
use crate::chat::work::external::{Asked, StartedBy, Target};
use crate::chat::work::{self, ThreadRefused, asks};
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::Result;
use serde_json::{Value, json};
use std::sync::Arc;

/// What `clientRequestId`s and `cross_domain_message`'s `via` call this: the tool's name before it became
/// `send_message`, so a retry sent across an update still finds its message, and the event's history stays one series.
const VIA: &str = "thread_send";

/// The same for `thread_update`.
const UPDATE: &str = "thread_update";

/// What a call may have been kept as, its own name first: one that came as `thread_send` was, before this host took
/// that as an update, kept as that.
type Names = &'static [&'static str];

/// Words the rules let in, on their way to the thread `task` of `bot`.
struct Sending {
    bot: BotConfig,
    task: String,
    title: String,
    text: String,
    /// The sender, at the level it has there now.
    by: StartedBy,
    level: Level,
}

pub async fn send(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let message = serde_json::from_value::<FromOutside>(args.clone()).map_err(anyhow::Error::from);
    let message = message.and_then(FromOutside::into_thread).map_err(|e| invalid(format!("{e:#}")))?;
    let ToThread { task, text, client_request_id } = message;
    let (bot, target) = by_task(hub, me.principal, &task)?;
    let sending = checked(hub, me, (bot, task), &target, text)?;
    once(hub, me, &[VIA], client_request_id, sending, move |hub, p, sending, _| ask(hub, p, sending, &target)).await
}

/// `thread_update`: new words for the work of a thread the caller started, with a new title when it gives one.
pub async fn update(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let (bot, task, target) = resolve(hub, me.principal, args)?;
    let words = text(args, "text")?.to_owned();
    if !work::level::same_domain(&hub.store, Some(&by(me, Some(&bot), Level::Allow)), target.started_by.as_ref()) {
        if args[assistant::OR_ASK] == true {
            let asked = json!({
                "to": format!("thread:{task}"), "text": words,
                "clientRequestId": args["clientRequestId"], "accessLimit": args["accessLimit"],
            });
            return send(hub, me, &asked).await;
        }
        return Err(denied(
            "you may only change the work of a thread you started: send_message to thread:<taskId> asks this one \
             something, or tells it what it should know",
        ));
    }
    let title = args["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(work::checked_title).transpose();
    let title = title.map_err(|e| invalid(format!("{e:#}")))?;
    let key = args["clientRequestId"].as_str().filter(|id| !id.is_empty()).map(str::to_owned);
    let sending = checked(hub, me, (bot, task), &target, words)?;
    let names: Names = if args[assistant::OR_ASK] == true { &[UPDATE, VIA] } else { &[UPDATE] };
    once(hub, me, names, key, sending, move |hub, p, sending, key| {
        let mut out = into_work(hub, p, sending, key)?;
        if let Some(title) = title {
            // The words went in by now: a title that can't be saved is no reason to have them sent again.
            match work::title_by_app(hub, &sending.bot.id, &sending.task, &title) {
                Ok(named) => out["titled"] = named.into(),
                Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't retitle an app's thread"),
            }
        }
        Ok(out)
    })
    .await
}

/// `text` for the thread `task` of `bot`, once the rules let the caller write there.
fn checked(
    hub: &Hub,
    me: &Caller<'_>,
    (bot, task): (BotConfig, String),
    target: &Target,
    text: String,
) -> Result<Sending> {
    let level = level_on(hub, me, &bot, target);
    let by = by(me, Some(&bot), level);
    if !level.sends() {
        record(hub, &by, target, level, "refused");
        return Err(denied(format!(
            "that changes things, and this app may only read or is denied on that thread of {}. {ACT_DIRECTLY}",
            bot.name
        )));
    }
    fits(&text)?;
    Ok(Sending { bot, task, title: target.title.clone(), text, by, level })
}

/// Does `act` with `sending` unless the call `key` (`clientRequestId`) of the tool `names` did: a retry with the same one is
/// the same call.
async fn once(
    hub: &Arc<Hub>,
    me: &Caller<'_>,
    names: Names,
    key: Option<String>,
    sending: Sending,
    act: impl FnOnce(&Arc<Hub>, &Principal, &Sending, Option<&str>) -> Result<Value> + Send + 'static,
) -> Result<Value> {
    if key.as_ref().is_some_and(|k| k.len() > 200) {
        return Err(invalid("clientRequestId is at most 200 characters"));
    }
    let (hub, p) = (hub.clone(), me.principal.clone());
    tokio::task::spawn_blocking(move || {
        let _g = calls::gate();
        // Kept apart from the thread too, so a retry finds it after the task was tried again on a new thread.
        if let Some(mut made) =
            key.as_deref().and_then(|k| names.iter().find_map(|via| calls::kept(&hub.store, &p, via, k)))
        {
            made["replayed"] = true.into();
            return Ok(made);
        }
        let mut out = act(&hub, &p, &sending, key.as_deref())?;
        out["thread"] = json!({"botId": sending.bot.id, "taskId": sending.task});
        // Kept once, when made: a nonce's answer keeps the age of the message it found.
        if let Some(k) = key.as_deref().filter(|_| out["replayed"] == false) {
            calls::keep(&hub.store, &p, names[0], k, &out)?;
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

/// Words into the work of a thread the sender started. Checked under the box's lock (`work::by_app`): what holds them,
/// that the user didn't stop it, and the live cap one that ended counts toward again.
fn into_work(hub: &Arc<Hub>, p: &Principal, sending: &Sending, key: Option<&str>) -> Result<Value> {
    let Sending { bot, task, text, by, level, .. } = sending;
    let nonce = key.map(|k| calls::request_key(p, UPDATE, k)).unwrap_or_default();
    let request = uuid::Uuid::new_v4().to_string();
    let mailbox = p.inbox.as_ref().map(|inbox| inbox.mailbox.clone());
    let asked = mailbox.map(|mailbox| Asked { request: request.clone(), mailbox, entry: String::new() });
    if let Some(inbox) = &p.inbox {
        assistant::thread_asked(hub, inbox, &request, &sending.title, task, text);
    }
    let sent = work::by_app(hub, &bot.id, task, (text, &nonce), (by, asked.as_ref()), |t| {
        if let Some(thread) = t.thread.as_deref()
            && let Some(thread) = work::archive::thread(&hub.store, &bot.id, thread)
            && !hub.ceilings.can_hold(&hub.store, &thread, level.ceiling())
        {
            return Err(cant_hold(*level));
        }
        not_followed(t)?;
        users_stop(t)?;
        if t.status.ended() { room(hub, &by.client) } else { Ok(()) }
    })
    .inspect_err(|_| hub.assistant.take(&request))?;
    let mut out = json!({"entryId": sent["entry"]["id"], "state": sent["state"]});
    // Words the thread holds already under their nonce are answered as they were: that request had its answer, or will.
    if sent["replayed"] == true {
        hub.assistant.take(&request);
        out["replayed"] = true.into();
        return Ok(out);
    }
    out["replayed"] = false.into();
    if asked.is_some() {
        if sent["queued"] == false {
            hub.assistant.started(&request);
        }
        out["requestId"] = request.into();
        let note = "In the thread's work. When it ends, its result comes to your inbox (check_inbox), with replyTo = \
                    this requestId; thread_wait and thread_read follow it meanwhile.";
        out["note"] = note.into();
    }
    Ok(out)
}

/// Refuses starting again what the user stopped: only they do.
pub(super) fn users_stop(target: &Target) -> Result<()> {
    if target.users_stop {
        Err(denied(format!("the user stopped that thread, so only they start it again. {ACT_DIRECTLY}")))
    } else {
        Ok(())
    }
}

/// A request to a thread, which its side session answers: one that works, or one the sender started, whose work may have
/// ended too.
fn ask(hub: &Arc<Hub>, p: &Principal, sending: &Sending, target: &Target) -> Result<Value> {
    let Sending { bot, task, title, text, by, level, .. } = sending;
    let inbox = p.inbox.as_ref().ok_or_else(|| invalid("no inbox for its answer"))?;
    if assistant::full(hub, inbox) {
        return Err(Refusal::err(Code::RateLimited, assistant::FULL));
    }
    let own = work::level::same_domain(&hub.store, Some(by), target.started_by.as_ref());
    let party = asks::Outside { by, own, level: level.ceiling() };
    // What followed in its thread's session is someone else's work, which a side session of it would tell of.
    let may = |target: &Target| if own { not_followed(target) } else { Ok(()) };
    let told = asks::from_outside(hub, bot, task, &party, text, may).map_err(|error| {
        match error.downcast_ref::<ThreadRefused>().map(|r| r.category) {
            Some("cant_hold") => {
                record(hub, by, target, *level, "cant_hold");
                cant_hold(*level)
            }
            Some(_) => invalid(format!("{error:#}")),
            None => error,
        }
    })?;
    let request = assistant::ask_thread(hub, inbox, by, task, &told, text)?;
    if !told.own {
        asks::ended_meanwhile(hub, bot, &told.thread);
    }
    record(hub, by, target, *level, "sent");
    let work = if told.ended { "its work stays as it ended" } else { "its own work goes on" };
    Ok(json!({
        "requestId": request, "name": title, "status": RequestStatus::Queued, "replayed": false,
        "note": format!(
            "Queued. The thread's side session answers while {work}: the reply comes to your inbox (check_inbox), with \
             replyTo = this requestId."
        ),
    }))
}
