//! Windows has no shim (`crate::shim`): the same calls, with agents that end with the app.
#![allow(clippy::unused_async, clippy::unused_async_trait_impl, reason = "the same signatures as on Unix")]

use super::{Acp, Answer, Incoming};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc;

/// An agent a shim holds again; never on Windows.
pub struct Attached {
    pub acp: Arc<Acp>,
    pub inbox: mpsc::UnboundedReceiver<Incoming>,
    pub answer: Option<Answer>,
}

impl Acp {
    /// [`spawn`](Self::spawn): no shim on Windows.
    pub async fn spawn_shimmed(
        command: &str,
        cwd: &str,
        env: &[(String, String)],
        _shim: &crate::shim::Shim,
    ) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<Incoming>)> {
        Self::spawn(command, cwd, env)
    }

    pub async fn attach(_socket: &Path, _ack: u64, _adopt: Option<i64>) -> Result<Attached> {
        anyhow::bail!("agent shims run on macOS and Linux")
    }

    pub fn socket(&self) -> Option<&Path> {
        None
    }

    pub async fn detach(&self, _inbox: &mut mpsc::UnboundedReceiver<Incoming>) -> Option<(PathBuf, u64)> {
        None
    }
}
