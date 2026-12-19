//! What Claude Code and Codex say in their own protocols, read without an ACP adapter in between: Claude Code's
//! `stream-json` (`claude -p --input-format stream-json --output-format stream-json --verbose
//! --include-partial-messages`) and Codex's `codex app-server` (protocol v2: thread, turn, item).
//!
//! Each line the agent writes becomes one [`Record`]: the line as sent, its native type, and the [`Event`]s read
//! from it, in order. A line this module can't read is still a record, with no events, so nothing the agent said is
//! lost and a newer CLI adding a kind never breaks reading. The design follows OAR's record stream
//! (<https://github.com/botiverse/oar>, Apache-2.0: `docs/spec/record-stream.md`, `docs/runtimes/claude.md`,
//! `docs/runtimes/codex.md`); no code is copied from it.
//!
//! On top of the readers sit Codync's own ACP adapters for both ([`run`]): an app keeps speaking ACP to them, and
//! they speak each CLI's native protocol.

pub mod claude;
pub mod codex;
pub mod serve;
pub mod to_acp;

use crate::events::{Event, ToolCall};
use serde_json::Value;
use std::path::PathBuf;

/// The CLI an adapter drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runtime {
    Claude,
    Codex,
}

impl Runtime {
    /// By the harness id Codync knows it as (`claude`, `codex`).
    pub fn of(id: &str) -> Option<Self> {
        match id {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            _ => None,
        }
    }
}

/// Serves ACP on this process's stdin and stdout for `runtime`, started as `bin`, until the client closes stdin; then
/// every session's process ends.
pub async fn run(runtime: Runtime, bin: PathBuf) -> anyhow::Result<()> {
    #[cfg(unix)]
    crate::shim::record::keep_own();
    match runtime {
        Runtime::Claude => {
            let agent = claude::agent::ClaudeAgent::new(bin);
            let served = serve::serve_stdio(agent.clone()).await;
            agent.stop_all().await;
            served
        }
        Runtime::Codex => {
            let agent = codex::agent::CodexAgent::new(bin);
            let served = serve::serve_stdio(agent.clone()).await;
            agent.stop_all().await;
            // Each app-server is stopped in the background: wait for them before this process exits.
            crate::acp::stopped().await;
            served
        }
    }
}

/// One line an agent wrote, and what it says.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Record {
    /// The agent's own name for the line's kind: Claude Code's `type[/subtype]` (`stream_event:<event type>` for a
    /// streamed API event), Codex's notification method or the method a reply answers.
    pub kind: String,
    /// The session it is about: Claude Code's `session_id`, Codex's `threadId` (another thread is a subagent's).
    pub session: Option<String>,
    /// What the agent said, in order. Empty for a line read as nothing.
    pub events: Vec<Event>,
    /// The line as the agent sent it.
    pub native: Value,
}

/// The text of a string field, empty strings left out.
fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

/// A tool call's change that sets only its status (and, when given, its content).
fn status_update(id: &str, status: &str) -> ToolCall {
    ToolCall { id: id.to_owned(), status: Some(status.to_owned()), ..ToolCall::default() }
}

#[cfg(test)]
mod tests;
