//! Windows has no shim (`crate::shim`): the same calls, with agents that end with the app.
#![expect(
    clippy::unused_async,
    clippy::unused_async_trait_impl,
    reason = "Windows stub: keeps the Unix shim's async signatures"
)]

use super::{Acp, Attached, Incoming};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc;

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

    pub async fn attach_with_replay(socket: &Path, ack: u64, adopt: Option<i64>) -> Result<Attached> {
        Self::attach(socket, ack, adopt).await
    }

    pub fn socket(&self) -> Option<&Path> {
        None
    }

    pub fn replaying(&self, _inbox: &mpsc::UnboundedReceiver<Incoming>) -> bool {
        false
    }

    pub fn queued_turn_start_prefix(&self, _inbox: &mpsc::UnboundedReceiver<Incoming>) -> usize {
        0
    }

    pub async fn detach(
        &self,
        _inbox: &mut mpsc::UnboundedReceiver<Incoming>,
        _waiting: Option<i64>,
    ) -> Option<(PathBuf, u64)> {
        None
    }

    pub fn handled(&self, _inbox: &mpsc::UnboundedReceiver<Incoming>, _hold: Option<i64>) -> Option<u64> {
        None
    }

    pub fn line(&self, _inbox: &mpsc::UnboundedReceiver<Incoming>) -> Option<String> {
        None
    }

    pub async fn ack(&self, _handled: u64) {}
}
