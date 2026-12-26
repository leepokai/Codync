//! The MCP Tasks extension (`io.modelcontextprotocol/tasks`, [MCP access](../../../../../docs/features/mcp-access.md#tasks)):
//! for a client that declares it on a call, the tools that start work (`thread_launch`, `routine_run`,
//! `workflow_run`, and `send_message` to a bot or a thread) answer with a task. The work itself (a
//! thread, a run, a reply letter) is what lasts: a task's record (`mcp.task.<id>`) only names it and who made it, so
//! `tasks_get` reads where it stands at once, `tasks_update` answers its choice cards, `tasks_cancel` stops it, and
//! `tasks_watch` (the stdio server's listen) and `tasks_listen` (the cloud's) follow it. Only the caller that made a
//! task ever finds it.

use super::access::{ACT_DIRECTLY, Code, Refusal, Scope};
use super::clients::Principal;
use super::threads::{self, not_own};
use super::{Caller, denied, invalid, text};
use crate::analytics::Event;
use crate::chat::work::{self, SEND, external};
use crate::hub::Hub;
use crate::store::now_ms;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

mod listen;
mod state;
pub use listen::{Listens, listen, watch};
use state::{State, Status};

/// The extension's name, in capabilities and the clients' per-request `_meta`.
pub const EXTENSION: &str = "io.modelcontextprotocol/tasks";
const CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const RECORDS: &str = "mcp.task.";
/// A secret of this computer's that task ids are derived with, so no one can work one out.
const SALT: &str = "mcp.taskSalt";
/// How long a task is kept from its creation: the same 7 days as a `clientRequestId`.
pub const TTL_MS: i64 = external::KEPT_MS;
/// How often a client is asked to poll: within the 60 calls a minute an app has for its tasks, with its 8 threads.
pub const POLL_MS: i64 = 10_000;
/// Tasks one watch or listen follows at most.
const MAX_WATCHED: usize = 32;

/// Whether a request's `_meta` declares the extension: only then may its answer be a task.
pub fn declared(meta: &Value) -> bool {
    meta[CLIENT_CAPABILITIES]["extensions"][EXTENSION].is_object()
}

/// What a call's answer may be: a task only for a client that declared the extension on that call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Result,
    Task,
}

impl Shape {
    pub fn of(declared: bool) -> Self {
        if declared { Self::Task } else { Self::Result }
    }
}

/// The work a task follows.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Work {
    Thread {
        bot: String,
        task: String,
    },
    Routine {
        bot: String,
        run: String,
    },
    Workflow {
        run: String,
    },
    /// A `send_message` request, whose outcome comes as a reply letter (`replyTo` it) to `mailbox`; `asker` runs it.
    Letter {
        request: String,
        asker: String,
        mailbox: String,
    },
}

impl Work {
    fn word(&self) -> &'static str {
        match self {
            Self::Thread { .. } => "thread",
            Self::Routine { .. } => "routine",
            Self::Workflow { .. } => "workflow",
            Self::Letter { .. } => "letter",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    work: Work,
    /// Who made it ([`owner`]): no one else finds it.
    owner: String,
    created: i64,
    /// A letter's outcome once read: the letter itself may be read with `check_inbox` and go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    outcome: Option<state::Outcome>,
    /// Its end reached its client once (counted once in analytics).
    #[serde(default)]
    delivered: bool,
}

/// Each principal's own key: an app, each session on this computer without a token, each cloud assistant app.
fn owner(p: &Principal) -> String {
    crate::chat::files::digest_hex(&Sha256::digest(json!([p.id, p.session, p.via]).to_string().as_bytes()))
}

fn salt(hub: &Hub) -> Result<String> {
    if let Some(salt) = hub.store.kv_get(SALT) {
        return Ok(salt);
    }
    let salt = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    hub.store.kv_set(SALT, &salt)?;
    Ok(salt)
}

/// The id of `owner`'s task on `work` (`extra` tells a thread's messages apart): the same for a retry, which finds the
/// same work, and unguessable without this computer's salt.
fn id_of(hub: &Hub, owner: &str, tool: &str, work: &Work, extra: &str) -> Result<String> {
    let seed = json!([salt(hub)?, owner, tool, work, extra]).to_string();
    Ok(crate::chat::files::digest_hex(&Sha256::digest(seed.as_bytes())))
}

/// A task id as this computer makes them: 64 hex digits, so it can't name another key.
fn well_formed(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn gone() -> anyhow::Error {
    Refusal::err(Code::NotFound, "Task not found: no such task of yours here, or it expired")
}

fn load(hub: &Hub, p: &Principal, id: &str) -> Result<Record> {
    if !well_formed(id) {
        return Err(gone());
    }
    let record: Record =
        hub.store.kv_get(&format!("{RECORDS}{id}")).and_then(|v| serde_json::from_str(&v).ok()).ok_or_else(gone)?;
    if record.owner != owner(p) || now_ms() - record.created > TTL_MS {
        return Err(gone());
    }
    Ok(record)
}

/// `p`'s task `id`, to act on: a thread's only while `p` still has the threads scope, as for reading it.
fn load_to_act(hub: &Hub, p: &Principal, id: &str) -> Result<Record> {
    let record = load(hub, p, id)?;
    if matches!(record.work, Work::Thread { .. }) && !p.may(Scope::Threads) {
        return Err(gone());
    }
    Ok(record)
}

fn save(hub: &Hub, id: &str, record: &Record) -> Result<()> {
    hub.store.kv_set(&format!("{RECORDS}{id}"), &serde_json::to_string(record)?)
}

/// Forgets the tasks past their time.
fn sweep(hub: &Hub, now: i64) {
    // ponytail: scans every task on each new one, as `calls::keep` does; an index by time if apps make thousands.
    for key in hub.store.kv_prefix(RECORDS) {
        let created = hub
            .store
            .kv_get(&key)
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            .and_then(|v| v["created"].as_i64());
        if created.is_none_or(|at| now - at > TTL_MS)
            && let Err(error) = hub.store.kv_delete(&key)
        {
            tracing::warn!(key, error = format!("{error:#}"), "couldn't sweep an MCP task");
        }
    }
}

/// Makes `p`'s task on `work`, kept before it is answered (a `tasks_get` for it finds it at once), and answers the
/// `CreateTaskResult`. A retry that finds the same work answers the same task.
pub fn create(hub: &Arc<Hub>, p: &Principal, tool: &str, work: &Work, extra: &str, note: &str) -> Result<Value> {
    let owner = owner(p);
    let id = id_of(hub, &owner, tool, work, extra)?;
    let now = now_ms();
    if load(hub, p, &id).is_err() {
        sweep(hub, now);
        save(hub, &id, &Record { work: work.clone(), owner, created: now, outcome: None, delivered: false })?;
        counted(hub, p, "created", Some(work));
    }
    let (mut task, _) = look(hub, p, &id)?;
    task["resultType"] = "task".into();
    if task["statusMessage"].is_null() {
        task["statusMessage"] = note.into();
    }
    Ok(task)
}

/// The task a worker tool's result `made` started, for a client that takes tasks; `made` itself otherwise, or when the
/// call started nothing that runs on (a message to a thread that won't run).
pub fn of_result(hub: &Arc<Hub>, p: &Principal, tool: &str, args: &Value, made: Value) -> Result<Value> {
    let named = |v: &Value| v.as_str().map(str::to_owned);
    let (work, extra, note) = match tool {
        "thread_launch" => {
            let (Some(bot), Some(task)) = (named(&made["thread"]["botId"]), named(&made["thread"]["taskId"])) else {
                return Ok(made);
            };
            let note = format!("Thread started (botId {bot}, taskId {task}): thread_read reads its steps.");
            (Work::Thread { bot, task }, String::new(), note)
        }
        // Into the work of its own thread, whose end answers it.
        "thread_update" => {
            let (Some(bot), Some(task)) = (named(&made["thread"]["botId"]), named(&made["thread"]["taskId"])) else {
                return Ok(made);
            };
            if external::target(hub, &bot, &task).is_none_or(|t| t.status.ended()) {
                return Ok(made);
            }
            // Words that wait with the task are no message yet: the request tells them apart.
            let entry = named(&made["entryId"]).or_else(|| named(&made["requestId"])).unwrap_or_default();
            (Work::Thread { bot, task }, entry, "The thread has it: the task ends with its work.".to_owned())
        }
        SEND => {
            let (Some(request), Some(inbox)) = (named(&made["requestId"]), &p.inbox) else { return Ok(made) };
            let note = format!("Sent to {}: the task ends with its reply.", made["name"].as_str().unwrap_or("it"));
            let (asker, mailbox) = (inbox.asker.clone(), inbox.mailbox.clone());
            (Work::Letter { request, asker, mailbox }, String::new(), note)
        }
        "routine_run" => {
            let (Some(bot), Some(run)) = (named(&args["botId"]), named(&made["run"]["run"]["id"])) else {
                return Ok(made);
            };
            (Work::Routine { bot, run }, String::new(), "The routine's run is queued.".to_owned())
        }
        "workflow_run" => {
            let Some(run) = named(&made["run"]["run"]["id"]) else { return Ok(made) };
            (Work::Workflow { run }, String::new(), "The workflow runs.".to_owned())
        }
        _ => return Ok(made),
    };
    // The work started either way: a task that couldn't be made leaves the client the plain result.
    create(hub, p, tool, &work, &extra, &note).or_else(|error| {
        tracing::warn!(tool, error = format!("{error:#}"), "couldn't make an MCP task: answered without one");
        Ok(made)
    })
}

/// Task `id` as `tasks/get` answers it (`DetailedTask`), and the cursor that changes whenever it does.
fn look(hub: &Arc<Hub>, p: &Principal, id: &str) -> Result<(Value, String)> {
    let mut record = load(hub, p, id)?;
    let state = state::of(hub, p, &mut record)?;
    // A letter's outcome is kept from its first read: the letter may go with check_inbox.
    if matches!(record.work, Work::Letter { .. }) && record.outcome.is_none() {
        record.outcome.clone_from(&state.outcome);
        if record.outcome.is_some() {
            save(hub, id, &record)?;
        }
    }
    Ok((detail(id, &record, &state), state.cursor))
}

fn iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn detail(id: &str, record: &Record, state: &State) -> Value {
    let mut task = json!({"taskId": id, "status": state.status, "createdAt": iso(record.created),
        "lastUpdatedAt": iso(state.updated.max(record.created)), "ttlMs": TTL_MS, "pollIntervalMs": POLL_MS});
    if let Some(message) = &state.message {
        task["statusMessage"] = message.clone().into();
    }
    match state.status {
        Status::InputRequired => task["inputRequests"] = Value::Object(state.inputs.clone()),
        Status::Completed => task["result"] = state.result.clone().unwrap_or_else(|| json!({"content": []})),
        Status::Working | Status::Cancelled => {}
    }
    task
}

/// `tasks_get`.
pub fn get(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let id = text(args, "taskId")?;
    let (task, _) = look(hub, me.principal, id)?;
    delivered(hub, me.principal, id, &task);
    Ok(task)
}

/// Counts a task's end the first time its client reads it.
fn delivered(hub: &Hub, p: &Principal, id: &str, task: &Value) {
    if !matches!(task["status"].as_str(), Some("completed" | "cancelled")) {
        return;
    }
    let Ok(mut record) = load(hub, p, id) else { return };
    if record.delivered {
        return;
    }
    record.delivered = true;
    if let Err(error) = save(hub, id, &record) {
        tracing::warn!(error = format!("{error:#}"), "couldn't mark an MCP task delivered");
    }
    counted(hub, p, "polled", Some(&record.work));
}

/// `tasks_update`: answers the task's open choice cards (its `inputRequests`) under the same rules as
/// `thread_pending`'s `answer`. Keys that aren't open, and declined or cancelled requests, are left alone.
pub async fn update(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let id = text(args, "taskId")?;
    let record = load_to_act(hub, me.principal, id)?;
    let Some(responses) = args["inputResponses"].as_object().filter(|r| !r.is_empty()) else {
        return Err(invalid("inputResponses: the answers to the task's inputRequests, by key"));
    };
    let Work::Thread { bot, task } = &record.work else { return Ok(json!({})) };
    let (cfg, _, target) = threads::resolve(hub, me.principal, &json!({"botId": bot, "taskId": task}))?;
    let Some(thread) = target.thread.as_deref() else { return Ok(json!({})) };
    threads::may_act(hub, me, &cfg, &target)?;
    threads::not_followed(&target)?;
    let open = hub.store.open_cards(&cfg.id, thread).unwrap_or_default();
    let mut answered = 0;
    for (key, response) in responses {
        let Some(card) = open.iter().find(|c| &c.id == key && crate::chat::decision::is_card(c)) else { continue };
        if response["action"] != "accept" {
            continue;
        }
        let wanted = response["content"]["option"].as_str().unwrap_or_default();
        let Some(option) = crate::chat::decision::pick(&crate::chat::decision::choices(card), wanted, false) else {
            return Err(invalid(format!("{key}: option must be one of the choices its inputRequest lists")));
        };
        // Marked as the app's choice, as its messages are: never taken for the user's words.
        crate::chat::decision::respond(hub, &card.id, &option, Some(threads::by(me, Some(&cfg), target.level))).await?;
        answered += 1;
    }
    if answered > 0 {
        counted(hub, me.principal, "inputAnswered", Some(&record.work));
    }
    Ok(json!({}))
}

/// `tasks_cancel`: stops the task's thread, as `thread_steer` `stop` would. The owner's work (a routine's or a
/// workflow's run, another bot's request) and a message to a bot are never stopped from here.
pub async fn cancel(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let id = text(args, "taskId")?;
    let record = load_to_act(hub, me.principal, id)?;
    let Work::Thread { bot, task } = &record.work else {
        return Err(denied(format!(
            "this task is a routine's or a workflow's run, or a message someone answers in their own time: only the user stops it. {ACT_DIRECTLY}"
        )));
    };
    let (cfg, task, target) = threads::resolve_to_act(hub, me, &json!({"botId": bot, "taskId": task}))?;
    if !target.own {
        return Err(not_own());
    }
    if !target.status.ended() {
        let (hub2, bot) = (hub.clone(), cfg.id);
        tokio::task::spawn_blocking(move || work::stop(&hub2, &bot, Some(&task))).await??;
    }
    counted(hub, me.principal, "cancelled", Some(&record.work));
    Ok(json!({}))
}

/// `mcp_task`: what happened to a task (a stream of them: no `kind`), of which kind, and whether over the cloud.
fn counted(hub: &Hub, p: &Principal, action: &str, work: Option<&Work>) {
    let properties = json!({"action": action, "kind": work.map(Work::word), "cloud": p.is_cloud()});
    crate::analytics::capture(hub, Event::McpTask, properties.as_object().cloned().unwrap_or_default());
}

/// The task ids a watch or listen names, at most [`MAX_WATCHED`].
fn named_tasks(args: &Value) -> Result<Vec<(String, Option<String>)>> {
    let list = args["tasks"].as_array().ok_or_else(|| invalid("tasks: the task ids to follow"))?;
    if list.len() > MAX_WATCHED {
        return Err(invalid(format!("at most {MAX_WATCHED} tasks at once")));
    }
    Ok(list
        .iter()
        .filter_map(|t| {
            let id = t.as_str().or(t["taskId"].as_str())?;
            Some((id.to_owned(), t["cursor"].as_str().map(str::to_owned)))
        })
        .collect())
}

/// Each of `wanted` that changed since its cursor (all of them without one) as `{task, cursor}`, and the ids that
/// aren't the caller's tasks (any more).
fn changed(hub: &Arc<Hub>, p: &Principal, wanted: &[(String, Option<String>)]) -> (Vec<Value>, Vec<String>) {
    let (mut tasks, mut lost) = (Vec::new(), Vec::new());
    for (id, since) in wanted {
        match look(hub, p, id) {
            Ok((task, cursor)) if since.as_deref() != Some(cursor.as_str()) => {
                delivered(hub, p, id, &task);
                tasks.push(json!({"task": task, "cursor": cursor}));
            }
            Ok(_) => {}
            Err(_) => lost.push(id.clone()),
        }
    }
    (tasks, lost)
}

/// Whether a task (as `tasks/get` answers it) has ended: nothing about it changes any more.
fn ended(task: &Value) -> bool {
    matches!(task["status"].as_str(), Some("completed" | "cancelled"))
}

/// Whether `tool` is one of the extension's methods (`tasks/get` is `tasks_get` here), never listed as a tool.
pub fn method(tool: &str) -> bool {
    tool.starts_with("tasks_")
}

#[cfg(test)]
mod tests;
