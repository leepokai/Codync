//! Context-window metadata and backend-specific usage telemetry. Standard ACP `usage_update` is parsed in
//! `codync_agent::events`; this small module holds the verified vendor shapes so `updates.rs` stays readable.

use serde_json::Value;

/// The current model's context window in a `session/new`/`load` answer, where the agent puts it in model metadata
/// (Grok Build's `_meta.totalContextTokens`). None is never guessed from another model.
pub fn window_from_session(session: &Value) -> Option<u64> {
    let current = session["models"]["currentModelId"].as_str()?;
    session["models"]["availableModels"].as_array()?.iter().find(|m| m["modelId"] == current)?["_meta"]
        ["totalContextTokens"]
        .as_u64()
        .filter(|size| *size > 0)
}

/// Grok Build does not emit standard `usage_update` on an ordinary turn (verified on 1.0.107). Its last
/// `_x.ai/session_notification` `response_completed` of a turn carries that final model call's input and output;
/// their sum is the closest end-of-turn measurement of the live conversation. `turn_completed` is deliberately not
/// used: its totals aggregate every model call and double-count overlapping context.
pub fn grok_response_usage(method: &str, params: &Value) -> Option<(String, u64)> {
    if method != "_x.ai/session_notification" || params["update"]["sessionUpdate"] != "response_completed" {
        return None;
    }
    let sid = params["sessionId"].as_str()?.to_owned();
    let usage = &params["update"]["usage"];
    let input = usage["input_tokens"].as_u64()?;
    let output = usage["output_tokens"].as_u64().unwrap_or(0);
    let used = input.checked_add(output)?;
    (used > 0).then_some((sid, used))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn grok_model_metadata_gives_only_the_current_models_window() {
        let session = json!({"models": {"currentModelId": "grok-4.6", "availableModels": [
            {"modelId": "grok-4.5", "_meta": {"totalContextTokens": 500000}},
            {"modelId": "grok-4.6", "_meta": {"totalContextTokens": 500000}},
            {"modelId": "small", "_meta": {"totalContextTokens": 128000}}
        ]}});
        assert_eq!(window_from_session(&session), Some(500_000));
        let small = json!({"models": {"currentModelId": "small", "availableModels": session["models"]["availableModels"].clone()}});
        assert_eq!(window_from_session(&small), Some(128_000));
        assert_eq!(window_from_session(&json!({"models": {"currentModelId": "unknown", "availableModels": []}})), None);
    }

    #[test]
    fn a_grok_response_completion_is_end_of_turn_context_evidence() {
        let params = json!({"sessionId": "s", "update": {"sessionUpdate": "response_completed",
            "usage": {"input_tokens": 1000, "output_tokens": 20}}});
        assert_eq!(grok_response_usage("_x.ai/session_notification", &params), Some(("s".into(), 1020)));
        let turn = json!({"sessionId": "s", "update": {"sessionUpdate": "turn_completed",
            "usage": {"inputTokens": 1000, "outputTokens": 20}}});
        assert_eq!(
            grok_response_usage("_x.ai/session_notification", &turn),
            None,
            "aggregate turn usage double-counts"
        );
    }
}
