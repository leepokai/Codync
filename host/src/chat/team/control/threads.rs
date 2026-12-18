//! The thread tools: who sees which of this computer's threads, and what an outside app starts, writes to, reads and
//! steers there (starting one is `launch`, listing them `list`, waiting on one `follow`). A thread is named by its
//! bot and task (`{botId, taskId}`); one the caller may not see is `not_found`.

use super::access::{ACT_DIRECTLY, Code, Level, Refusal, Scope, within};
use super::clients::Principal;
use super::{Caller, calls, denied, invalid, text};
use crate::agent::bot::Cmd;
use crate::chat::work::{self, external, external::StartedBy, external::Target};
use crate::hub::Hub;
use crate::store::{BotConfig, Entry};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) mod follow;
mod launch;
mod list;
pub use follow::wait;
pub use launch::launch;
pub use list::list;

/// Threads one app may have going at once (waiting or working), on the whole computer.
pub const MAX_LIVE: usize = 8;
/// How long `thread_wait` waits at most: on this computer, and through the cloud, which gives a call 10 seconds.
const WAIT_LOCAL_SECS: u64 = crate::chat::team::mailbox::WAIT_MAX_SECS;
const WAIT_CLOUD_SECS: u64 = 8;
pub const MAX_MESSAGE: usize = 32_000;

fn not_found() -> anyhow::Error {
    Refusal::err(Code::NotFound, "no such thread you may see")
}

/// A routine's run or another bot's request is its owner's work: ending it or running it again is theirs to do.
pub(super) fn not_own() -> anyhow::Error {
    denied(format!("that thread is a routine's run or another bot's request. {ACT_DIRECTLY}"))
}

/// A box of threads: a live bot's, or the computer's box of threads without one (who sees which is [`sees`]).
fn bot_of(hub: &Hub, bot: &str) -> Option<BotConfig> {
    let cfg = hub.store.bot(bot).ok().flatten().filter(|r| !r.deleted)?.config;
    (!cfg.is_thread() && !cfg.is_group()).then_some(cfg)
}

/// Whether `p` sees a thread of `cfg`'s that `client` started (none: the user or the bot did). Its own, while it may
/// still reach where it is; another's only on a bot (never a thread without one) with the all-threads scope.
fn sees(p: &Principal, cfg: &BotConfig, client: Option<&str>) -> bool {
    if cfg.plain {
        // Its own threads without a bot, while its rows naming any agent still let it read.
        return client == Some(p.id.as_str()) && p.plain_threads && p.level_anywhere() >= Level::Read;
    }
    // A bot it may no longer use (hidden since, or left out of its bots) takes its threads along.
    p.uses(cfg) && (client == Some(p.id.as_str()) || p.may(Scope::AllThreads))
}

/// The thread `{botId, taskId}` names, if the caller sees it.
pub(super) fn resolve(hub: &Hub, p: &Principal, args: &Value) -> Result<(BotConfig, String, Target)> {
    let (bot, task) = (text(args, "botId")?, text(args, "taskId")?);
    let cfg = bot_of(hub, bot).ok_or_else(not_found)?;
    let target = external::target(hub, bot, task).ok_or_else(not_found)?;
    if !sees(p, &cfg, target.started_by.as_ref().map(|by| by.client.as_str())) {
        return Err(not_found());
    }
    Ok((cfg, task.to_owned(), target))
}

/// [`resolve`], for a call that acts on the thread: its level must be within the caller's there.
pub(super) fn resolve_to_act(hub: &Hub, me: &Caller, args: &Value) -> Result<(BotConfig, String, Target)> {
    let found = resolve(hub, me.principal, args)?;
    may_act(hub, me, &found.0, &found.2)?;
    Ok(found)
}

/// Refuses acting on the thread `target` of `cfg` (steering, stopping or answering it) when it works above the caller's
/// level there.
pub(super) fn may_act(hub: &Hub, me: &Caller, cfg: &BotConfig, target: &Target) -> Result<()> {
    within(target.level, level_on(hub, me, cfg, target), "That thread")
}

/// The caller's level on the thread `target` of `cfg`: on the bot, and, for a thread another app started, what the row
/// between the two apps leaves of it.
fn level_on(hub: &Hub, me: &Caller, cfg: &BotConfig, target: &Target) -> Level {
    let level = me.ceiling_in(Some(cfg));
    level.min(work::level::between(hub, Some(&by(me, Some(cfg), level)), target.started_by.as_ref()))
}

/// The caller as what it starts or writes on `cfg` (none: where no bot's row applies) at `level` keeps it.
pub(super) fn by(me: &Caller, cfg: Option<&BotConfig>, level: Level) -> StartedBy {
    let from = me.principal.sender.word();
    let rule = cfg.map_or_else(|| me.principal.level_anywhere(), |c| me.principal.level_in(c));
    let limit = me.limit.into_iter().chain((level < rule).then_some(level)).min();
    StartedBy { client: me.principal.id.clone(), label: me.principal.label.clone(), level, from, limit }
}

/// How long `thread_wait` waits for `p` at most.
pub fn wait_secs(p: &Principal) -> u64 {
    if p.is_cloud() { WAIT_CLOUD_SECS } else { WAIT_LOCAL_SECS }
}

/// Refuses another thread to app `client` while [`MAX_LIVE`] of its own are going. Under [`calls::gate`].
fn room(hub: &Hub, client: &str) -> Result<()> {
    if external::live(&hub.store, client) >= MAX_LIVE {
        return Err(Refusal::err(
            Code::RateLimited,
            format!("{MAX_LIVE} of this app's threads are still going: wait for one to end, or stop one"),
        ));
    }
    Ok(())
}

/// The call's `message`, within [`MAX_MESSAGE`].
fn message(args: &Value) -> Result<String> {
    let message = text(args, "message")?;
    if message.len() > MAX_MESSAGE {
        return Err(invalid(format!("a message of at most {MAX_MESSAGE} bytes")));
    }
    Ok(message.to_owned())
}

pub async fn send(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let (cfg, task, target) = resolve(hub, me.principal, args)?;
    let ceiling = level_on(hub, me, &cfg, &target);
    if !ceiling.sends() {
        work::level::record_cross_domain(
            hub,
            Some(&by(me, Some(&cfg), ceiling)),
            target.started_by.as_ref(),
            "thread_send",
            ceiling,
            "refused",
        );
        return Err(denied(format!(
            "thread_send changes things, and this app may only read or is denied on that thread of {}. {ACT_DIRECTLY}",
            cfg.name
        )));
    }
    let message = message(args)?;
    let steer = match args["mode"].as_str() {
        None | Some("queue" | "auto") => false,
        Some("steer") => true,
        Some(_) => return Err(invalid("mode: queue or steer")),
    };
    // A retry with the same `clientRequestId` is the same message (the thread's own nonce), never a second one.
    let key = args["clientRequestId"].as_str().filter(|k| !k.is_empty());
    if key.is_some_and(|k| k.len() > 200) {
        return Err(invalid("clientRequestId is at most 200 characters"));
    }
    let nonce = key.map(|k| calls::request_key(me.principal, "thread_send", k)).unwrap_or_default();
    let key = key.map(str::to_owned);
    let (hub2, p, started) = (hub.clone(), me.principal.clone(), by(me, Some(&cfg), ceiling));
    let bot = cfg.id.clone();
    let (mut out, replayed) = tokio::task::spawn_blocking(move || -> Result<(Value, bool)> {
        let _g = calls::gate();
        // Kept apart from the thread too, so a retry finds it after the task was tried again on a new thread.
        if let Some(made) = key.as_deref().and_then(|k| calls::kept(&hub2.store, &p, "thread_send", k)) {
            return Ok((made, true));
        }
        // Under the box's lock: delivered at `min(ceiling, thread's mode)`, checking `cant_hold` before writing and
        // counting a reopened thread of this app's toward its live cap.
        let sent = external::message(&hub2, &bot, &task, &message, &nonce, &started, |t| {
            if let Some(thread_id) = t.thread.as_deref()
                && let Some(thread_cfg) = work::archive::thread(&hub2.store, &bot, thread_id)
                && !hub2.ceilings.can_hold(&hub2.store, &thread_cfg, ceiling.ceiling())
            {
                work::level::record_cross_domain(
                    &hub2,
                    Some(&started),
                    t.started_by.as_ref(),
                    "thread_send",
                    ceiling,
                    "cant_hold",
                );
                return Err(Refusal::err(
                    Code::CapabilityDenied,
                    format!(
                        "that thread's agent has no mode careful enough to handle a message at {} (cant_hold). {ACT_DIRECTLY}",
                        ceiling.word()
                    ),
                ));
            }
            if t.status.ended() && t.started_by.as_ref().is_some_and(|b| b.client == started.client) {
                room(&hub2, &started.client)?;
            }
            Ok(())
        })?;
        // A message the thread holds already under its nonce is answered as it was.
        let replayed = key.is_some() && sent["reopened"].is_null();
        if !replayed {
            work::level::record_cross_domain(
                &hub2,
                Some(&started),
                target.started_by.as_ref(),
                "thread_send",
                ceiling,
                "sent",
            );
        }
        let out = json!({"entryId": sent["entry"]["id"], "queued": sent["queued"], "reopened": sent["reopened"]});
        // Kept once, when made: a nonce's answer keeps the age of the message it found.
        if let Some(k) = key.as_deref().filter(|_| !replayed) {
            calls::keep(&hub2.store, &p, "thread_send", k, &out)?;
        }
        Ok((out, replayed))
    })
    .await??;
    if steer && !replayed && out["queued"] == true {
        let thread = external::target(hub, &cfg.id, args["taskId"].as_str().unwrap_or_default()).and_then(|t| t.thread);
        if let (Some(thread), Some(entry)) = (thread, out["entryId"].as_str()) {
            hub.send_cmd(&thread, Cmd::Steer { entry_id: entry.to_owned() })?;
        }
    }
    out["replayed"] = replayed.into();
    Ok(out)
}

/// What waits on the user in `thread`: its open approval and choice cards, as an app may read them.
fn needs(hub: &Hub, bot: &str, thread: Option<&str>) -> Vec<Value> {
    let Some(thread) = thread else { return Vec::new() };
    let cards = hub.store.open_cards(bot, thread).unwrap_or_default();
    cards.iter().map(card).collect()
}

fn card(e: &Entry) -> Value {
    if crate::chat::decision::is_card(e) {
        json!({"requestId": e.id, "kind": "decision", "question": e.data["question"],
            "options": crate::chat::decision::choices(e), "at": e.created_at})
    } else {
        json!({"requestId": e.id, "kind": "permission", "summary": e.data["title"].as_str().or(e.data["text"].as_str()),
            "at": e.created_at,
            "note": "An approval request: the user answers it on their devices. It can't be answered through MCP."})
    }
}

fn entry_text(e: &Entry) -> String {
    let d = &e.data;
    let words = d["text"].as_str().or(d["title"].as_str()).or(d["question"].as_str()).unwrap_or_default();
    words.to_owned()
}

pub fn read(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let (cfg, _, target) = resolve(hub, me.principal, args)?;
    let most = usize::try_from(args["maxCharsPerItem"].as_u64().unwrap_or(2000).clamp(100, 4000)).unwrap_or(2000);
    let clip = |s: &str| codync_agent::acp::truncate(s, most);
    let thread = target.thread.clone();
    let summary = json!({"title": target.title, "status": target.status, "startedAt": target.started_at,
        "endedAt": target.ended_at, "result": target.result.as_deref().map(clip),
        "startedBy": target.started_by.as_ref().map(|b| b.label.clone()),
        "needsYou": needs(hub, &cfg.id, thread.as_deref())});
    let Some(thread) = thread else {
        return Ok(json!({"thread": summary, "steps": [], "note": "It hasn't started yet."}));
    };
    if args["view"].as_str().unwrap_or("summary") == "summary" {
        let reply = hub.store.last_reply(&thread).as_ref().map(entry_text);
        return Ok(json!({"thread": summary, "lastReply": reply.as_deref().map(clip)}));
    }
    let limit = args["limit"].as_i64().unwrap_or(50).clamp(1, 100);
    let before = args["before"].as_i64().unwrap_or(i64::MAX);
    let steps = hub.store.history(&thread, before, limit)?;
    let next = (i64::try_from(steps.len()).unwrap_or(0) == limit).then(|| steps.first().map(|e| e.seq)).flatten();
    let steps: Vec<Value> = steps
        .iter()
        .map(|e| {
            let mut step = json!({"seq": e.seq, "kind": e.kind, "at": e.created_at, "text": clip(&entry_text(e))});
            // A tool's result (a failed command's error, say) and how it ended, held to the same size.
            if e.kind == "tool" {
                step["status"] = e.data["status"].clone();
                step["output"] = clip(e.data["output"].as_str().unwrap_or_default()).into();
            }
            step
        })
        .collect();
    Ok(json!({"thread": summary, "steps": steps, "next": next}))
}

pub async fn steer(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    // ponytail: the level is checked just before the box's lock, not under it; a thread's setup changing in between
    // only matters for a write (thread_send checks under the lock).
    use work::Steer;
    const HOW: &str = "how: first, stop, retry or drop";
    // To the front at most: an app never makes other work give way (`now`) or replaces it.
    let Ok(how @ (Steer::First | Steer::Stop | Steer::Retry | Steer::Drop)) =
        serde_json::from_value(json!(text(args, "how")?))
    else {
        return Err(invalid(HOW));
    };
    let (cfg, task, target) = resolve_to_act(hub, me, args)?;
    if how != Steer::First && !target.own {
        return Err(not_own());
    }
    let mine = target.started_by.filter(|b| b.client == me.principal.id).map(|b| b.client);
    let (hub2, bot) = (hub.clone(), cfg.id.clone());
    tokio::task::spawn_blocking(move || match how {
        Steer::First => work::first(&hub2, &bot, &task),
        // One task only: never every one of the box.
        Steer::Stop => work::stop(&hub2, &bot, Some(&task)),
        Steer::Retry => {
            let _g = calls::gate();
            mine.as_deref().map_or(Ok(()), |client| room(&hub2, client))?;
            work::retry(&hub2, &bot, &task)
        }
        Steer::Drop => work::drop_task(&hub2, &bot, &task),
        Steer::Now | Steer::Replace | Steer::Anyway => Err(invalid(HOW)),
    })
    .await??;
    let status = external::target(hub, &cfg.id, args["taskId"].as_str().unwrap_or_default()).map(|t| t.status);
    Ok(json!({"status": status}))
}

pub fn interrupt(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let (_, _, target) = resolve_to_act(hub, me, args)?;
    // Stopping it ends the run or the request, as thread_steer's stop would: the owner's to do.
    if !target.own {
        return Err(not_own());
    }
    let thread = target.thread.context("it hasn't started: nothing runs")?;
    if hub.has_actor(&thread) {
        hub.send_cmd(&thread, Cmd::Stop)?;
    }
    Ok(json!({}))
}

pub async fn pending(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let (cfg, _, target) = resolve(hub, me.principal, args)?;
    let cards = target.thread.as_deref().map(|t| hub.store.open_cards(&cfg.id, t).unwrap_or_default());
    let cards = cards.unwrap_or_default();
    let named = || {
        let id = text(args, "requestId")?;
        cards.iter().find(|c| c.id == id).ok_or_else(|| Refusal::err(Code::NotFound, "nothing waits under that id"))
    };
    match args["action"].as_str().unwrap_or("list") {
        "list" => Ok(json!({"pending": cards.iter().map(card).collect::<Vec<_>>()})),
        "read" => Ok(card(named()?)),
        "answer" => {
            may_act(hub, me, &cfg, &target)?;
            let found = named()?;
            if !crate::chat::decision::is_card(found) {
                return Err(denied(format!(
                    "that is an approval request: the user answers it on their devices. {ACT_DIRECTLY}"
                )));
            }
            let option = text(args, "option")?;
            // Its choice is marked as its own, as its messages are: never taken for the user's words.
            crate::chat::decision::respond(hub, &found.id, option, Some(by(me, Some(&cfg), target.level))).await
        }
        _ => Err(invalid("action: list, read or answer")),
    }
}

#[cfg(test)]
pub(super) mod tests;
