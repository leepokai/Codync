//! A subagent, as the agent that runs it reports it.

/// What an agent says of a subagent it runs: Claude's adapter on the `Agent` call that launched it, Devin's on updates
/// of the subagent's own id. The facts come over several updates (what it was asked as it starts, the totals when it
/// ends), so each field is `Some` only in the update that carries it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Subagent {
    /// The agent's id for it (`agentId`).
    pub id: Option<String>,
    /// Its agent type, such as `general-purpose`.
    pub kind: Option<String>,
    /// The model it ran on.
    pub model: Option<String>,
    /// Launched to run in the background: it reports no totals.
    pub background: Option<bool>,
    /// Tokens it used in all, once it finished.
    pub tokens: Option<u64>,
    /// How many tools it called, once it finished.
    pub tool_uses: Option<u64>,
    /// How long it ran, once it finished.
    pub duration_ms: Option<u64>,
    /// How it ended, in Devin's update saying so (Claude's `Agent` call ends with its subagent instead).
    pub ended: Option<SubagentEnd>,
}

/// How a subagent ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubagentEnd {
    Completed,
    Failed,
}

impl SubagentEnd {
    /// The status of a tool call that ended this way.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }
}
