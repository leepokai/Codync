//! Grok Build's own session notifications.

use super::Usage;
use serde_json::Value;

/// Grok Build does not emit standard `usage_update` on an ordinary turn. Its transient `_x.ai/session_notification`
/// `session_status` carries the context reading Grok itself shows in `context_window`. `response_completed` is one
/// model response's accounting, with cache reads and writes separate from fresh input, and `turn_completed` aggregates
/// accounting over model calls; neither measures the conversation that remains in the window, so neither is a fallback.
pub(super) fn usage(method: &str, params: &Value) -> Option<Usage> {
    if method != "_x.ai/session_notification" || params["update"]["sessionUpdate"] != "session_status" {
        return None;
    }
    let window = &params["update"]["context_window"];
    let used = window["context_tokens"].as_u64()?;
    let size = window["context_window_size"].as_u64();
    (used > 0).then_some(Usage { used: Some(used), size, claude_rate_limit: None })
}
