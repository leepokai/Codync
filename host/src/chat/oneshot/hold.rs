//! A tool-less job ([`super::Tools::Off`]) on a harness that can't drop its tools: it is held read only the way a plan
//! thread is (`codync_agent::readonly`): the launch config that makes Codex's sandbox read only and OpenCode ask, then
//! the session's read-only mode, else its asking mode. Every request it sends is refused (`super::collect`) and it
//! runs in the empty background folder. An agent nothing holds (no such mode, and not one that asks before every
//! change as it opens) doesn't run the job: [`Unheld`].

use anyhow::{Context, Result};
use codync_agent::acp::Acp;
use codync_agent::modes::Modes;
use serde_json::Value;

/// What held a tool-less job read only (`side_answered`'s `held`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    /// Claude Code's session was opened with no tools at all.
    NoTools,
    /// The session's read-only mode, else its asking mode.
    Mode,
    /// The mode it opened in: it lists no careful mode, but asks before every change there
    /// (`codync_agent::readonly::hold` in place: Codex's sandbox, OpenCode's config).
    Opening,
}

/// The agent can't be held read only, so it wasn't given the job.
#[derive(Debug)]
pub struct Unheld {
    agent: String,
}

impl std::fmt::Display for Unheld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} has no mode that holds it read only, so it can't answer side questions.", self.agent)
    }
}

impl std::error::Error for Unheld {}

/// Puts session `sid` (listed as `session`) of agent `backend` in its read-only mode, else its asking mode, and says
/// what held it. Fails with [`Unheld`] when it has neither and doesn't ask before every change in the mode it opened in.
pub(super) async fn hold_mode(acp: &Acp, backend: &str, sid: &str, session: &Value) -> Result<Held> {
    let modes = Modes::from_session(session, backend);
    let Some((modes, mode)) = modes.as_ref().and_then(|m| Some((m, m.careful()?))) else {
        if codync_agent::readonly::hold(backend).in_place() {
            return Ok(Held::Opening);
        }
        return Err(Unheld { agent: crate::agent::fallback::name(backend) }.into());
    };
    if modes.current.as_deref() != Some(mode.id.as_str()) {
        let (method, params) = crate::agent::bot::mode_request(sid, modes.config_id.as_deref(), &mode.id);
        acp.request(method, params).await.with_context(|| format!("couldn't switch the agent to {}", mode.name))?;
    }
    Ok(Held::Mode)
}
