//! What Devin's adapter says of its subagents in `_meta["cognition.ai/subagent_…"]` (its SDK, `@cognition-ai/sdk`, types
//! the payloads as `SubagentContext`, `SubagentStarted` and `SubagentCompleted`). The calls a subagent makes arrive on
//! the session, each naming its subagent, with no status and no end of their own. The subagent itself starts and ends
//! in updates of its own id, which no tool call has.

use super::{Subagent, SubagentEnd};
use serde_json::Value;

/// The id of the subagent that made this call.
pub(super) fn made_by(u: &Value) -> Option<String> {
    text(&u["_meta"]["cognition.ai/subagent_context"]["parentAgentId"])
}

/// What an update says of a subagent itself: that it started (again, for one that had ended) or that it ended. `None`
/// for any other update.
pub(super) fn subagent(u: &Value) -> Option<Subagent> {
    let ended = &u["_meta"]["cognition.ai/subagent_completed"];
    if let Some(id) = text(&ended["agentId"]) {
        let end = if ended["success"] == false { SubagentEnd::Failed } else { SubagentEnd::Completed };
        return Some(Subagent { id: Some(id), ended: Some(end), ..Subagent::default() });
    }
    let started = &u["_meta"]["cognition.ai/subagent_started"];
    let id = text(&started["agentId"])?;
    Some(Subagent {
        id: Some(id),
        kind: text(&started["profile"]),
        model: text(&started["model"]),
        background: started["isBackground"].as_bool(),
        ..Subagent::default()
    })
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}
