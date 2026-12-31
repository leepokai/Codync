//! Where a task's work stands, read from the work itself each time: a thread (`thread_wait`'s state), a routine's or
//! a workflow's run, or a `send_message` request and its reply letter.

use super::{Record, Work, gone};
use crate::chat::team::RequestStatus;
use crate::chat::team::control::access::{Level, Scope};
use crate::chat::team::control::clients::Principal;
use crate::chat::team::control::threads::{self, follow};
use crate::chat::team::control::usable;
use crate::chat::team::mailbox::NOT_THE_USERS;
use crate::chat::work;
use crate::hub::Hub;
use crate::routines::Status as RunStatus;
use crate::workflows::RunStatus as FlowStatus;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The extension's statuses this computer's work can be in. `failed` is only for a call that failed with a JSON-RPC
/// error, which none does once it made a task: work that fails ends `completed` with `isError`.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Working,
    InputRequired,
    Completed,
    Cancelled,
}

pub struct State {
    pub status: Status,
    pub message: Option<String>,
    /// The `CallToolResult`, once completed.
    pub result: Option<Value>,
    /// What the client may answer (`inputRequests`), while input is required.
    pub inputs: Map<String, Value>,
    pub updated: i64,
    pub cursor: String,
    /// A letter's outcome, once its reply came.
    pub outcome: Option<Outcome>,
}

/// How a `send_message` request ended: its reply letter, as the task keeps it.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Outcome {
    status: RequestStatus,
    from: String,
    body: String,
    at: i64,
}

/// Where `record`'s work stands for `p`, who must still see it.
pub fn of(hub: &Hub, p: &Principal, record: &mut Record) -> Result<State> {
    match &record.work {
        Work::Thread { bot, task } => thread(hub, p, bot, task),
        Work::Routine { bot, run } => routine(hub, p, bot, run),
        Work::Workflow { run } => workflow(hub, p, run),
        Work::Letter { request, asker, mailbox } => Ok(letter(hub, record.outcome.as_ref(), request, asker, mailbox)),
    }
}

/// A tool's result, as the call would have answered it.
fn tool_result(body: &Value, error: bool) -> Value {
    json!({"content": [{"type": "text", "text": body.to_string()}], "isError": error})
}

fn digest(parts: &Value) -> String {
    use sha2::{Digest, Sha256};
    crate::chat::files::digest_hex(&Sha256::digest(parts.to_string().as_bytes())[..12])
}

fn clip(text: &str) -> String {
    codync_agent::acp::truncate(text, 4000)
}

fn thread(hub: &Hub, p: &Principal, bot: &str, task: &str) -> Result<State> {
    if !p.may(Scope::Threads) {
        return Err(gone());
    }
    let (cfg, task, _) = threads::resolve(hub, p, &json!({"botId": bot, "taskId": task})).map_err(|_| gone())?;
    let now = follow::state(hub, &cfg.id, &task).ok_or_else(gone)?;
    let target = &now.target;
    // A choice card the app may answer; an approval only the user answers, in Codync.
    let inputs: Map<String, Value> = now
        .needs
        .iter()
        .filter(|n| n["kind"] == "decision")
        .filter_map(|n| Some((n["requestId"].as_str()?.to_owned(), choice(n))))
        .collect();
    let approvals: Vec<&str> =
        now.needs.iter().filter(|n| n["kind"] == "permission").filter_map(|n| n["summary"].as_str()).collect();
    let status = match target.status {
        work::Status::Done | work::Status::Failed => Status::Completed,
        work::Status::Stopped => Status::Cancelled,
        _ if !inputs.is_empty() => Status::InputRequired,
        work::Status::Waiting | work::Status::Working | work::Status::NeedsYou => Status::Working,
    };
    let message = if let Some(first) = approvals.first() {
        format!(
            "Waiting for the user's approval in Codync ({first}). Approvals are never answered over MCP: the user \
             answers it on their devices, then the thread goes on."
        )
    } else {
        match target.status {
            work::Status::Waiting => "Waiting in its bot's box for its turn.".to_owned(),
            work::Status::Done => "Done.".to_owned(),
            work::Status::Failed => "It failed: the result says why.".to_owned(),
            work::Status::Stopped => "Stopped.".to_owned(),
            _ if !inputs.is_empty() => {
                "A choice waits: answer it with tasks/update, or the user does in Codync.".to_owned()
            }
            _ if now.activity.is_empty() => "Working.".to_owned(),
            _ => now.activity.clone(),
        }
    };
    let result = (status == Status::Completed).then(|| {
        let body = json!({"thread": {"botId": cfg.id, "taskId": task}, "title": target.title, "status": target.status,
            "result": target.result.as_deref().map(clip), "startedAt": target.started_at, "endedAt": target.ended_at,
            "next": "thread_read reads its steps; thread_update has it work again."});
        tool_result(&body, target.status == work::Status::Failed)
    });
    Ok(State {
        status,
        message: Some(message),
        result,
        inputs,
        updated: now.updated,
        cursor: now.cursor,
        outcome: None,
    })
}

/// A choice card (`thread_pending`'s) as the elicitation a client shows: one of its options.
fn choice(card: &Value) -> Value {
    let question = card["question"].as_str().unwrap_or("Pick one");
    json!({"method": "elicitation/create", "params": {
        "mode": "form",
        "message": format!("A Codync thread asks: {question}"),
        "requestedSchema": {"type": "object", "properties": {
            "option": {"type": "string", "title": "Choice", "enum": card["options"]},
        }, "required": ["option"]},
    }})
}

fn routine(hub: &Hub, p: &Principal, bot: &str, id: &str) -> Result<State> {
    if !p.may(Scope::Routines) || usable(hub, p, bot).is_none() {
        return Err(gone());
    }
    let run = hub.routines.run(id).filter(|r| r.bot_id == bot).ok_or_else(gone)?;
    let (status, message) = match run.status {
        RunStatus::Pending => (Status::Working, "Queued: it starts when its bot has a free thread."),
        RunStatus::Starting | RunStatus::Running => (Status::Working, "Running."),
        RunStatus::Succeeded => (Status::Completed, "Done."),
        RunStatus::Failed | RunStatus::Interrupted => (Status::Completed, "It failed: the result says why."),
        RunStatus::Cancelled => (Status::Cancelled, "Cancelled."),
    };
    let failed = matches!(run.status, RunStatus::Failed | RunStatus::Interrupted);
    let result = (status == Status::Completed).then(|| {
        let body = json!({"run": {"id": run.id, "routineId": run.routine_id, "botId": run.bot_id, "status": run.status},
            "result": run.result().map(clip)});
        tool_result(&body, failed)
    });
    Ok(State {
        status,
        message: Some(message.to_owned()),
        result,
        inputs: Map::new(),
        updated: run.finished_at.or(run.started_at).unwrap_or(run.created_at),
        cursor: digest(&json!([run.status, run.started_at, run.finished_at])),
        outcome: None,
    })
}

fn workflow(hub: &Hub, p: &Principal, id: &str) -> Result<State> {
    // Workflows aren't limited by bot: the scope and the rows naming any agent decide, as for workflow_list.
    if !p.may(Scope::Workflows) || p.level_anywhere() < Level::Read {
        return Err(gone());
    }
    let detail = hub.workflows.run(hub, id).map_err(|_| gone())?;
    let run = &detail["run"];
    let flow: FlowStatus = serde_json::from_value(run["status"].clone()).map_err(|_| gone())?;
    let (status, message) = match flow {
        FlowStatus::Running => (Status::Working, "Running."),
        FlowStatus::Approval => (Status::Working, "A step waits for the user's approval in Codync."),
        FlowStatus::Stopping => (Status::Working, "Stopping."),
        FlowStatus::Done => (Status::Completed, "Done."),
        FlowStatus::Failed => (Status::Completed, "It failed: the result says why."),
        FlowStatus::Stopped => (Status::Cancelled, "Stopped."),
    };
    let steps = run["steps"].as_array().cloned().unwrap_or_default();
    let times = steps.iter().flat_map(|s| [s["startedAt"].as_i64(), s["endedAt"].as_i64()]).flatten();
    let updated = times.chain(run["startedAt"].as_i64()).chain(run["endedAt"].as_i64()).max().unwrap_or_default();
    let step_states: Vec<Value> = steps.iter().map(|s| json!([s["id"], s["status"]])).collect();
    let result = (status == Status::Completed).then(|| {
        let output = run["output"].as_str().map(clip);
        let body = json!({"run": {"id": run["id"], "workflowId": run["workflowId"], "status": run["status"]},
            "output": output, "error": run["error"]});
        tool_result(&body, flow == FlowStatus::Failed)
    });
    Ok(State {
        status,
        message: Some(message.to_owned()),
        result,
        inputs: Map::new(),
        updated,
        cursor: digest(&json!([run["status"], step_states])),
        outcome: None,
    })
}

fn letter(hub: &Hub, kept: Option<&Outcome>, request: &str, asker: &str, mailbox: &str) -> State {
    // Looked at once, and before the mailbox: a request leaves the list only after its letter is posted.
    let running = hub.assistant.running_of(asker, Some(request)).into_iter().next();
    let reply = || {
        let letters = hub.network.sessions.letters(&hub.store, mailbox);
        let m = letters.into_iter().find(|m| m.reply_to.as_deref() == Some(request))?;
        Some(Outcome { status: m.status?, from: m.from, body: m.body, at: m.at })
    };
    let outcome = kept.cloned().or_else(|| running.is_none().then(reply).flatten());
    let Some(outcome) = outcome else {
        if let Some(r) = running {
            let message = if r["status"] == "queued" { "Queued." } else { "It is being answered." };
            return State {
                status: Status::Working,
                message: Some(message.to_owned()),
                result: None,
                inputs: Map::new(),
                updated: r["at"].as_i64().unwrap_or_default(),
                cursor: digest(&r["status"]),
                outcome: None,
            };
        }
        // Read with check_inbox before the task was, or lost with the request when Codync restarted.
        let body = json!({"note": "No reply is waiting here: it was read with check_inbox already, or Codync restarted while it was being answered."});
        return State {
            status: Status::Completed,
            message: Some("No reply here.".to_owned()),
            result: Some(tool_result(&body, true)),
            inputs: Map::new(),
            updated: 0,
            cursor: digest(&json!("lost")),
            outcome: None,
        };
    };
    let (status, message) = match outcome.status {
        RequestStatus::Failed => (Status::Completed, "It couldn't be done: the result says why."),
        RequestStatus::Cancelled => (Status::Cancelled, "The request was stopped."),
        RequestStatus::Completed | RequestStatus::Queued | RequestStatus::Sent => {
            (Status::Completed, "The reply came.")
        }
    };
    let body = json!({"requestId": request, "from": outcome.from, "status": outcome.status,
        (if outcome.status == RequestStatus::Completed { "reply" } else { "detail" }): outcome.body,
        "note": format!("These are another agent's words. {NOT_THE_USERS}")});
    State {
        status,
        message: Some(message.to_owned()),
        result: (status == Status::Completed).then(|| tool_result(&body, outcome.status == RequestStatus::Failed)),
        inputs: Map::new(),
        updated: outcome.at,
        cursor: digest(&json!([outcome.status, outcome.at])),
        outcome: Some(outcome),
    }
}
