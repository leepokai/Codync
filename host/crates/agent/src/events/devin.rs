//! What Devin's adapter adds to a tool call in `_meta["cognition.ai/..."]`: which subagent a mirrored call
//! belongs to, and a mirrored subagent's end. The mirror reports a subagent's calls on the parent's session
//! (`subagent_context`), but never closes them: the only end the wire carries is the subagent's own, an update
//! on the subagent's agent id (not a tool call's) whose `_meta` holds `subagent_completed`.

use serde_json::Value;

/// A mirrored subagent's end, as an update on its agent id reports it. The subagent's calls are never closed
/// by the mirror, so this is the only signal their work is over: a subagent's calls cannot outlive it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SubagentEnd {
    /// Whether the subagent finished its work (`success`).
    pub success: Option<bool>,
}

/// The agent id of the subagent whose work this call mirrors (`subagent_context.parentAgentId`). Unlike
/// [`crate::events::ToolCall::parent`], not the id of the tool call that launched the subagent.
pub(super) fn parent_agent(u: &Value) -> Option<String> {
    u["_meta"]["cognition.ai/subagent_context"]["parentAgentId"].as_str().map(str::to_owned)
}

/// What an update on a subagent's agent id says about its end (`subagent_completed`). `None` for any other
/// update, including the subagent's start (`subagent_started`), which closes nothing.
pub(super) fn subagent_end(u: &Value) -> Option<SubagentEnd> {
    let end = &u["_meta"]["cognition.ai/subagent_completed"];
    if end.is_null() {
        return None;
    }
    Some(SubagentEnd { success: end["success"].as_bool() })
}
