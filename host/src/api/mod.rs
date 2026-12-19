//! HTTP API: `POST /api/<method>` commands + `GET /events` SSE for this computer's own
//! apps and helpers (loopback + `Authorization: Bearer <token>`), and `GET /channel`, the
//! direct end-to-end encrypted channel phones use (see `channel`).

mod bots;
pub mod devices;
mod events;
mod files;
mod folders;
mod host;
mod http;
mod marketplace;
mod mcp;
mod network;
mod remote;
mod workflows;

pub(crate) use events::CATCH_UP_PER_BOT;
pub use events::{events_stream, term_events};
pub use http::router;

use crate::api::devices::{Caller, Forbidden};
use crate::hub::Hub;
use crate::market;
use anyhow::{Result, anyhow};
use axum::http::StatusCode;
use serde_json::Value;
use std::ops::ControlFlow;
use std::sync::Arc;

pub(crate) const SEND_TO_EXPECTED_THREAD: &str = "sendToExpectedThread";
pub(crate) const UPLOAD_TO_EXPECTED_THREAD: &str = "uploadToExpectedThread";
pub(crate) const RECALL_QUEUED_FOR_EDIT: &str = "recallQueuedForEdit";

/// `POST /api/<method>` with a method this host doesn't know (404, not 400).
#[derive(Debug)]
struct UnknownMethod;

impl std::fmt::Display for UnknownMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("unknown method")
    }
}

impl std::error::Error for UnknownMethod {}

/// HTTP status and message for a failed call; channels send the same pair in `err`.
pub fn error_status(e: &anyhow::Error) -> (StatusCode, String) {
    if e.is::<UnknownMethod>() {
        (StatusCode::NOT_FOUND, e.to_string())
    } else if e.is::<Forbidden>() {
        (StatusCode::FORBIDDEN, e.to_string())
    } else if e.is::<crate::remote::cloud::Conflict>() {
        (StatusCode::CONFLICT, e.to_string())
    } else {
        // `{:#}` keeps the context chain ("starting `npx …`: No such file or directory").
        (StatusCode::BAD_REQUEST, format!("{e:#}"))
    }
}

fn str_arg<'a>(b: &'a Value, k: &str) -> Result<&'a str> {
    b[k].as_str().ok_or_else(|| anyhow!("`{k}` is required"))
}

/// Runs one API method for `caller` (permissions per spec §6.6).
pub async fn dispatch(hub: &Arc<Hub>, caller: &Caller, requested: &str, b: Value) -> Result<Value> {
    let method = match requested {
        SEND_TO_EXPECTED_THREAD => "send",
        UPLOAD_TO_EXPECTED_THREAD => "upload",
        method => method,
    };
    devices::permit(caller, method)?;
    if method != requested && b.get("expectedThreadId").is_none() {
        return Err(anyhow!("`expectedThreadId` is required"));
    }
    // Beside `a bot's agent changed`: which client asked for that change.
    if matches!(method, "updateBot" | "setChatModel")
        && let Some(backend) = b["backend"].as_str()
        && let Some(bot) = b["id"].as_str().or_else(|| b["botId"].as_str())
        && let Ok(Some(row)) = hub.store.bot(bot)
        && row.config.backend != backend
    {
        let source = match caller {
            Caller::Local => "local",
            Caller::Device { .. } => "device",
            Caller::Pairing { .. } => "pairing",
        };
        tracing::info!(method, source, backend, bot, "asked for a bot's agent");
    }
    let observed = crate::analytics::observe_call(hub, caller, method, &b);
    // The key the bridge gave a tool call, for an action it asks for (`crate::actions`).
    let call = b["callId"].as_str().map(str::to_owned);
    let result = crate::actions::with_call(call, Box::pin(route(hub, caller, method, b))).await;
    let report = observed.and_then(|(event, properties)| match &result {
        Ok(answer) => crate::analytics::answered(event, properties, answer).map(|p| (event, p)),
        Err(error) => crate::analytics::failed(event, properties, error),
    });
    if let Some((event, properties)) = report {
        crate::analytics::capture(hub, event, properties);
    }
    result
}

async fn route(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<Value> {
    if method == "setIcon" {
        return crate::icons::set(hub, &b).await;
    }
    if method == "icons" {
        return Ok(serde_json::to_value(crate::icons::snapshot(&hub.store)?)?);
    }
    if method.contains("onnector")
        || method.starts_with("composio")
        || method == "setComposioKey"
        || method.starts_with("credential")
        // Only signing in reads the vault; other computer tools work without a keyring.
        || (method == "computerCall" && b["name"] == "type_login")
        || method.starts_with("voice")
        || matches!(method, "setVoiceKey" | "setVoiceServer")
        || matches!(method, "agentAuth" | "agentAuthenticate" | "setAgentEnv" | "setLoginProfileKeys")
    {
        market::vault::unlock(hub.clone()).await?;
    }
    if method == "readFile" {
        return files::read(hub, &b).await;
    }
    // Each method group answers its own methods and hands the body back otherwise.
    let b = match host::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match marketplace::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match mcp::call(hub, method, b)? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match network::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match workflows::call(hub, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    let b = match bots::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => return Ok(v),
        ControlFlow::Continue(b) => b,
    };
    match remote::call(hub, caller, method, b).await? {
        ControlFlow::Break(v) => Ok(v),
        ControlFlow::Continue(_) => Err(UnknownMethod.into()),
    }
}
