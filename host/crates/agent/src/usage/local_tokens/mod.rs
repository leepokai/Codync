//! Adapter interface for reading observed token usage from local CLI agents' own session metadata.
//!
//! Distinct from subscription plan limits ([`super`]): this reads only usage counters, never prompts, chat content,
//! credentials, paths or API keys. Every adapter is read-only, starts no model turn, and fails closed on an unknown
//! schema or a partial write. The host decides which agents the user opted into, when to read, and how to aggregate.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub mod claude;
pub mod codex;
pub mod pi;

/// A supported local source of observed token usage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Agent {
    Codex,
    Pi,
    ClaudeCode,
}

impl Agent {
    pub const ALL: [Self; 3] = [Self::Codex, Self::Pi, Self::ClaudeCode];

    /// The id used on the wire and in the host's opt-in setting.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Pi => "pi",
            Self::ClaudeCode => "claude",
        }
    }

    /// The name shown in the opt-in chooser, matching the harness catalog.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Pi => "Pi",
            Self::ClaudeCode => "Claude Code",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|agent| agent.id() == id)
    }
}

/// One observed usage event, attributed to the model that actually reported it.
///
/// `input`, `cached_input` and `output` are the numbers the agent itself reported; `None` means the field was absent,
/// never zero. `cached_input` is already a subset of `input` in Codex and Claude Code's reports (see each adapter);
/// `total` is the agent's reported total when it gives one, else `None`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageEvent {
    /// Stable key across re-reads and repeated/cumulative entries (never a path or raw content).
    pub key: String,
    /// Milliseconds since the Unix epoch, from the record's own timestamp.
    pub at_ms: i64,
    /// Provider reported by the agent, e.g. `openai`, `anthropic`, `magpie`.
    pub provider: Option<String>,
    /// Model identifier reported by the agent, e.g. `gpt-5.4`, `claude-opus-5-6`.
    pub model: Option<String>,
    pub input: Option<u64>,
    pub cached_input: Option<u64>,
    pub output: Option<u64>,
    pub total: Option<u64>,
    /// Request count when the record represents one request; `None` when not reported.
    pub requests: Option<u64>,
    /// Cost reported by the agent itself (Pi's `cost.total`), when it supplies one.
    /// Not a price estimate: the host tags it as reported, never computed from a guessed price list.
    pub reported_cost: Option<f64>,
    pub currency: Option<String>,
    /// Session fingerprint (opaque id from the metadata, never a path), so one session can be counted once.
    pub session: String,
    /// Whether this is the first seen event of `session` in the scan.
    pub session_start: bool,
}

/// What an adapter found, with the reason when it could not read safely.
#[derive(Debug, Default)]
pub struct ReadResult {
    pub events: Vec<UsageEvent>,
    /// Files skipped because they were unreadable, truncated, or had an unsupported schema.
    pub skipped_files: usize,
    /// Files that were only partially read (a concurrent write, or a size cap).
    pub partial_files: usize,
}

/// An adapter from an agent's local metadata directory to [`UsageEvent`]s.
pub trait Adapter: Send + Sync {
    fn agent(&self) -> Agent;

    /// Root directory holding this agent's session metadata, or `None` when absent.
    fn root(&self, home: &Path) -> Option<PathBuf>;

    /// Reads all files with a timestamp greater than `since_ms` (exclusive).
    /// `max_bytes` caps one file's read so a corrupt or huge log can't stall the host.
    fn read(&self, root: &Path, since_ms: i64, max_bytes: u64) -> ReadResult;
}

pub fn adapters() -> Vec<Box<dyn Adapter>> {
    vec![Box::new(codex::Codex), Box::new(pi::Pi), Box::new(claude::ClaudeCode)]
}

/// Parses an RFC 3339 timestamp to epoch milliseconds, failing closed on anything else.
pub fn iso_ms(value: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(value).ok().map(|at| at.timestamp_millis()).filter(|ms| *ms > 0)
}

/// A non-negative integer from JSON, rejecting floats, negatives, strings and overflow.
pub fn count(value: &serde_json::Value) -> Option<u64> {
    value.as_u64()
}

/// Rejects non-finite or negative money values.
pub fn money(value: &serde_json::Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite() && *n >= 0.0)
}

/// A small non-empty string from JSON, for model/provider identifiers only.
pub fn label(value: &serde_json::Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty() && text.len() <= 200).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_agent_has_a_stable_id() {
        assert_eq!(Agent::ALL.map(Agent::id), ["codex", "pi", "claude"]);
        assert_eq!(Agent::from_id("claude"), Some(Agent::ClaudeCode));
        assert_eq!(Agent::from_id("cursor"), None);
    }
}

#[cfg(test)]
pub(crate) mod tests_support {
    use std::path::PathBuf;

    pub fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/usage/local_tokens/fixtures").join(name)
    }
}
