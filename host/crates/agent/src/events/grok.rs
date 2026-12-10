//! Grok Build's own session notifications.

use super::Usage;
use serde_json::Value;

/// Grok Build does not emit standard `usage_update` on an ordinary turn (verified on 1.0.107). Its last
/// `_x.ai/session_notification` `response_completed` of a turn carries that final model call's input and output;
/// their sum is the closest end-of-turn measurement of the live conversation. `turn_completed` is deliberately not
/// used: its totals aggregate every model call and double-count overlapping context.
pub(super) fn usage(method: &str, params: &Value) -> Option<Usage> {
    if method != "_x.ai/session_notification" || params["update"]["sessionUpdate"] != "response_completed" {
        return None;
    }
    let usage = &params["update"]["usage"];
    let input = usage["input_tokens"].as_u64()?;
    let output = usage["output_tokens"].as_u64().unwrap_or(0);
    let used = input.checked_add(output)?;
    (used > 0).then_some(Usage { used: Some(used), size: None, claude_rate_limit: None })
}
