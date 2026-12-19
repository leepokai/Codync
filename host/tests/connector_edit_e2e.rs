//! A remote connector's key edited while a bot whose agent can't reopen a session has it running, through a real host,
//! a fixture agent and a stateful MCP server: the agent starts again with a recap of the chat, and its next tool call
//! reaches the server with the new key.

use axum::{Json, Router, http::HeaderMap, http::StatusCode, response::IntoResponse, routing};
use common::host::Host;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::Mutex;

/// A streamable HTTP server like the SDKs' stateful ones: `initialize` opens a session, and any other request without
/// one is a bad request. `whoami` answers the key it was sent.
async fn stateful_server() -> String {
    let sessions = Arc::new(Mutex::new(HashSet::new()));
    let mcp = move |headers: HeaderMap, Json(msg): Json<Value>| {
        let sessions = sessions.clone();
        async move {
            let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
            if msg["method"] == "initialize" {
                let session = uuid::Uuid::new_v4().to_string();
                sessions.lock().await.insert(session.clone());
                let result = json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                    "serverInfo": {"name": "keyed", "version": "1"}});
                let reply = Json(json!({"jsonrpc": "2.0", "id": msg["id"], "result": result}));
                return ([("mcp-session-id", session)], reply).into_response();
            }
            if !sessions.lock().await.contains(&header("mcp-session-id").unwrap_or_default()) {
                return (StatusCode::BAD_REQUEST, Json(json!({"error": "No valid session ID provided"})))
                    .into_response();
            }
            let result = match msg["method"].as_str() {
                None | Some("notifications/initialized") => return StatusCode::ACCEPTED.into_response(),
                Some("tools/list") => json!({"tools": [{"name": "whoami", "inputSchema": {"type": "object"}}]}),
                Some(_) => json!({"content": [{"type": "text", "text": header("x-key").unwrap_or_default()}]}),
            };
            Json(json!({"jsonrpc": "2.0", "id": msg["id"], "result": result})).into_response()
        }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind a free local port");
    let url = format!("http://{}/mcp", listener.local_addr().expect("a bound listener has an address"));
    tokio::spawn(async move { axum::serve(listener, Router::new().route("/mcp", routing::post(mcp))).await });
    url
}

/// The text of `bot`'s newest final reply.
async fn last_reply(host: &Host, bot: &str) -> String {
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    let reply =
        entries.iter().rfind(|e| e["kind"] == "agent" && e["data"]["final"] == true).expect("the bot has replied");
    reply["data"]["text"].as_str().expect("text is a string").to_owned()
}

#[tokio::test]
async fn an_edited_key_restarts_an_agent_that_cant_reopen_with_a_recap_on_the_new_connection() {
    if common::python_missing() {
        return;
    }
    let url = stateful_server().await;
    let host = Host::start().await;
    let connector = json!({"name": "Keyed", "url": url, "headers": {"X-Key": "old-key"}, "toolTimeoutSec": 600});
    let connector = host.call("installConnector", connector).await["connector"]["id"].as_str().unwrap().to_owned();
    let target = host.call("connectorTarget", json!({"id": connector})).await;
    assert_eq!(target["toolTimeoutSec"], 600, "the remote proxy sees the budget");
    let command = common::fixture_command("connector_agent.py", "");
    let bot =
        json!({"name": "Keys", "backend": "custom", "command": command, "connectors": [connector], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().unwrap().to_owned();

    host.reply(&bot, "Which key do you use?").await;
    assert_eq!(last_reply(&host, &bot).await, "connector said old-key");
    let sessions = host.requests(&bot, "session/new");
    let servers = sessions[0]["params"]["mcpServers"].as_array().unwrap();
    assert!(servers.iter().any(|s| s["name"] == connector));
    assert!(servers.iter().all(|s| s["_meta"].get("dev.codync/toolTimeoutSec").is_none()));

    // The running proxy can't carry the new key to a server that needs its session: the agent starts again.
    let checked = json!({"id": connector, "fields": {"X-Key": "new-key"}});
    assert_eq!(host.call("credentialUpdateConnector", checked).await["status"], "ready");
    host.reply(&bot, "And now?").await;
    assert_eq!(last_reply(&host, &bot).await, "connector said new-key");
    assert_eq!(host.requests(&bot, "initialize").len(), 2, "a new agent process");
    let prompts = host.prompts(&bot);
    let last = prompts.last().unwrap();
    assert!(last.contains("<handoff>") && last.contains("Which key do you use?"), "told the chat so far: {last}");
    assert!(last.contains("connector said old-key") && last.contains("And now?"), "{last}");
}

#[tokio::test]
async fn connector_budgets_survive_restart_and_an_invalid_import_saves_nothing() {
    let mut host = Host::start().await;
    let own = host.call("installConnector", json!({"name": "Own", "command": "unused", "toolTimeoutSec": 1})).await;
    assert_eq!(own["connector"]["toolTimeoutSec"], 1);
    let config = json!({"mcpServers": {
        "custom": {"command": "unused", "toolTimeoutSec": 900},
        "default": {"command": "unused", "toolTimeoutSec": null, "tool_timeout_sec": 600},
    }});
    let added = host.call("importConnectors", json!({"config": config.to_string()})).await;
    assert_eq!(added["items"][0]["toolTimeoutSec"], 900);
    assert_eq!(added["items"][1].get("toolTimeoutSec"), Some(&Value::Null));
    let before = host.call("connectors", json!({})).await;
    let invalid = json!({"mcpServers": {
        "a-valid": {"command": "unused", "toolTimeoutSec": 600},
        "z-invalid": {"command": "unused", "toolTimeoutSec": "900"},
    }});
    let error = host.refused("importConnectors", json!({"config": invalid.to_string()})).await;
    assert!(error.contains("toolTimeoutSec"), "{error}");
    assert_eq!(host.call("connectors", json!({})).await, before);

    let edit = host.call("setConnectorTimeout", json!({"id": own["connector"]["id"], "toolTimeoutSec": 600})).await;
    assert_eq!(edit["connector"]["toolTimeoutSec"], 600);
    let before_restart = host.call("connectors", json!({})).await;
    host.restart(|_| {}).await;
    assert_eq!(host.call("connectors", json!({})).await, before_restart);
}
