//! The running host's local API, as the programs of this computer call it: the `codync-host` commands, the terminal UI
//! and the bots' tool servers (`Key` over loopback).
mod direct;
mod key;

pub(crate) use direct::health;
pub(crate) use key::Key;

use anyhow::{Context, Result};
use std::time::Duration;

/// What a local command says when it can't reach the running host.
pub(crate) const NOT_RUNNING: &str =
    "codync-host isn't running here. Start it with `codync-host install` (or `serve`).";

/// `local_call` found no host to ask: none ran here yet, or nothing answers on the port. Another user's program there is
/// [`Unreached::NotYours`].
#[derive(Debug)]
pub(crate) struct NotRunning;

impl std::fmt::Display for NotRunning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(NOT_RUNNING)
    }
}

impl std::error::Error for NotRunning {}

/// Why a call to the host got no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unreached {
    /// Nothing takes calls on the port, and why. The call wasn't made.
    NotListening(String),
    /// Another user's program has this port. The call wasn't made.
    NotYours(u16),
    /// No answer in time.
    TimedOut,
    /// The connection broke off before the whole answer came.
    BrokeOff(String),
}

impl Unreached {
    /// Whether the host may have got the call, and done what it asked.
    pub fn may_have_arrived(&self) -> bool {
        matches!(self, Self::TimedOut | Self::BrokeOff(_))
    }
}

impl std::fmt::Display for Unreached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotListening(why) | Self::BrokeOff(why) => f.write_str(why),
            Self::NotYours(port) => f.write_str(&crate::service::port_taken(*port, "it belongs to another user")),
            Self::TimedOut => f.write_str("no answer in time"),
        }
    }
}

impl std::error::Error for Unreached {}

/// Calls `method` on the running host. Without one the error is [`NotRunning`] or [`Unreached::NotYours`].
pub(crate) async fn local_call(port: u16, method: &str, body: serde_json::Value) -> Result<serde_json::Value> {
    local_call_for(port, method, body, Duration::from_secs(20)).await
}

/// `local_call` for a method that may take longer than 20 seconds.
pub(crate) async fn local_call_for(
    port: u16,
    method: &str,
    body: serde_json::Value,
    timeout: Duration,
) -> Result<serde_json::Value> {
    let unreached = |e| match e {
        Unreached::NotYours(_) => anyhow::Error::new(e),
        _ => anyhow::Error::new(NotRunning),
    };
    let key = Key::own_for(&format!("http://127.0.0.1:{port}")).await.map_err(unreached)?;
    let res = key.post(port, method, &body, timeout).await.map_err(unreached)?;
    let status = res.status();
    let v: serde_json::Value = res.json().await.context("reading the host's answer")?;
    if !status.is_success() {
        anyhow::bail!("{}", v["error"].as_str().unwrap_or("the host refused"));
    }
    Ok(v)
}
