//! The `codync` server's side of the MCP Tasks extension: `tasks/get`, `tasks/update` and `tasks/cancel` go to the
//! host as `tasks_get`, `tasks_update` and `tasks_cancel` (`chat::team::control::tasks`, which answers them), and a
//! `subscriptions/listen` for task ids becomes a stream of `notifications/tasks` on stdout, fed by `tasks_watch`.

use super::{Ack, WAIT_REPLY, host_call, network_body};
use crate::local_api::Key;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

pub use crate::chat::team::control::tasks::{EXTENSION, declared};

const SUBSCRIPTION: &str = "io.modelcontextprotocol/subscriptionId";
/// The longest one `tasks_watch` waits (the host's own limit for a session here).
const WATCH_SECS: u64 = crate::chat::team::mailbox::WAIT_MAX_SECS;
/// The least time between two watches: a busy task's changes come together, within the host's calls a minute.
const PACE: Duration = Duration::from_secs(2);
/// After the host didn't answer (an update restarts it).
const RETRY: Duration = Duration::from_secs(5);

/// `-32021`: the client didn't declare the extension on this request.
fn missing() -> Value {
    json!({"code": -32021, "message": "Missing required client capability",
        "data": {"requiredCapabilities": {"extensions": {EXTENSION: {}}}}})
}

/// Why the host refused or failed a task call, as a JSON-RPC error: an unknown task or a bad request is `-32602`.
fn refused(text: &str) -> Value {
    let invalid = text.contains("(code: not_found)") || text.contains("(code: invalid_request)");
    json!({"code": if invalid { -32602 } else { -32000 }, "message": text})
}

/// A refusal that only says to call less often: a listen waits and asks again rather than end.
fn rate_limited(error: &Value) -> bool {
    error["message"].as_str().is_some_and(|m| m.contains("(code: rate_limited)"))
}

/// The host wasn't reached, or said nothing it could: worth asking again, unlike a refusal.
struct Unreached(String);

impl From<Unreached> for Value {
    fn from(Unreached(why): Unreached) -> Self {
        json!({"code": -32603, "message": format!("can't reach the Codync host: {why}")})
    }
}

/// One of the extension's methods through the host's `agentCall`, as `tool`, for the session the request's `params`
/// name (as its `tools/call` did).
async fn host(
    port: u16,
    key: &Key,
    client: &str,
    params: &Value,
    tool: &str,
    args: Value,
) -> Result<Result<Value, Value>, Unreached> {
    let mut body = network_body(client, params).await;
    body["name"] = tool.into();
    body["arguments"] = args;
    body["tasks"] = true.into();
    let res = host_call(port, key, "agentCall", &body, WAIT_REPLY).await.map_err(|e| Unreached(e.to_string()))?;
    let ok = res.status().is_success();
    let v = res.json::<Value>().await.map_err(|e| Unreached(e.to_string()))?;
    if ok {
        return Ok(Ok(v));
    }
    Ok(Err(refused(v["error"].as_str().unwrap_or("the Codync host refused the call"))))
}

/// `tasks/get`, `tasks/update` or `tasks/cancel`.
pub(super) async fn method(port: u16, key: &Key, client: &str, method: &str, params: &Value) -> Result<Value, Value> {
    if let Some(refusal) = super::refuse_bot(std::env::var_os(super::BOT_ENV)) {
        return Err(json!({"code": -32000, "message": refusal["content"][0]["text"]}));
    }
    if !declared(&params["_meta"]) {
        return Err(missing());
    }
    let (tool, args) = match method {
        "tasks/get" => ("tasks_get", json!({"taskId": params["taskId"]})),
        "tasks/update" => {
            ("tasks_update", json!({"taskId": params["taskId"], "inputResponses": params["inputResponses"]}))
        }
        _ => ("tasks_cancel", json!({"taskId": params["taskId"]})),
    };
    let mut v = host(port, key, client, params, tool, args).await??;
    v["resultType"] = "complete".into();
    Ok(v)
}

/// `subscriptions/listen` (request `id`): acknowledges the task ids among `params.notifications.taskIds` that are the
/// client's tasks, sends each one's state at once and every change after as `notifications/tasks`, and ends (with its
/// result) once they have all ended. Other notification kinds aren't offered: this server's tools never change.
pub(super) async fn listen(
    port: u16,
    key: &Key,
    client: &str,
    id: &Value,
    params: &Value,
    out: &UnboundedSender<(Value, Option<Ack>)>,
) -> Result<Value, Value> {
    let wanted: Vec<Value> = params["notifications"]["taskIds"].as_array().cloned().unwrap_or_default();
    if !wanted.is_empty() && !declared(&params["_meta"]) {
        return Err(missing());
    }
    let meta = json!({SUBSCRIPTION: id});
    let notify = |method: &str, mut params: Value| {
        params["_meta"] = meta.clone();
        let _ = out.send((json!({"jsonrpc": "2.0", "method": method, "params": params}), None));
    };
    let first = if wanted.is_empty() {
        json!({"tasks": []})
    } else {
        host(port, key, client, params, "tasks_watch", json!({"tasks": wanted, "waitSecs": 0})).await??
    };
    let mut watching = Vec::new();
    let tasks = first["tasks"].as_array().cloned().unwrap_or_default();
    let acked: Vec<&Value> = tasks.iter().map(|t| &t["task"]["taskId"]).collect();
    let filter = if wanted.is_empty() { json!({}) } else { json!({"taskIds": acked}) };
    notify("notifications/subscriptions/acknowledged", json!({"notifications": filter}));
    follow(&tasks, &mut watching, &notify);
    while !watching.is_empty() {
        let started = tokio::time::Instant::now();
        let args = json!({"tasks": watching.iter().map(|(id, cursor)| json!({"taskId": id, "cursor": cursor})).collect::<Vec<_>>(),
            "waitSecs": WATCH_SECS});
        match host(port, key, client, params, "tasks_watch", args).await {
            Ok(Ok(v)) => {
                let gone: Vec<&str> = v["gone"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                watching.retain(|(id, _)| !gone.contains(&id.as_str()));
                follow(v["tasks"].as_array().map_or(&[][..], Vec::as_slice), &mut watching, &notify);
            }
            // Over the calls a minute (other streams, polls): the tasks still run, so it asks again later.
            Ok(Err(error)) if rate_limited(&error) => tokio::time::sleep(RETRY).await,
            // Refused otherwise (revoked, gone…): the stream ends with why.
            Ok(Err(error)) => return Err(error),
            Err(Unreached(_)) => tokio::time::sleep(RETRY).await,
        }
        tokio::time::sleep(PACE.saturating_sub(started.elapsed())).await;
    }
    Ok(json!({"resultType": "complete", "_meta": meta}))
}

/// Notifies each of `tasks` (`{task, cursor}`, as `tasks_watch` answers), and keeps following those that haven't ended.
fn follow(tasks: &[Value], watching: &mut Vec<(String, String)>, notify: &impl Fn(&str, Value)) {
    for t in tasks {
        let (Some(id), Some(cursor)) = (t["task"]["taskId"].as_str(), t["cursor"].as_str()) else { continue };
        notify("notifications/tasks", t["task"].clone());
        watching.retain(|(w, _)| w != id);
        if !matches!(t["task"]["status"].as_str(), Some("completed" | "cancelled" | "failed")) {
            watching.push((id.to_owned(), cursor.to_owned()));
        }
    }
}
