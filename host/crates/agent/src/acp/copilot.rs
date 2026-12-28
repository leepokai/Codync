//! GitHub Copilot's own ACP extension: a client that asks for them is sent its raw session events
//! (`github.com/copilot/sessionEvent`). `assistant.usage` tells of each model call what the `session/prompt` answer
//! doesn't: how long the provider keeps what the call wrote to the prompt cache, and that call's tokens alone (the
//! answer's `usage` counts the session so far).

use crate::events::{Event, ModelCall, Update};
use chrono::DateTime;
use serde_json::{Value, json};
use std::time::Duration;

/// The notification each session event comes in.
pub const SESSION_EVENT: &str = "github.com/copilot/sessionEvent";
/// The event of a model call.
const USAGE: &str = "assistant.usage";

/// What `initialize`'s `clientCapabilities._meta` adds to hear of each model call ([`Event::ModelCall`]).
pub fn events_meta() -> Value {
    json!({"github.com/copilot": {"events": [USAGE]}})
}

/// The model call a notification (`method`, `params`) tells of, as an update of its session. None for anything else,
/// and for a call that isn't the conversation's own: a subagent's or a summary's has a prompt and a cache of its own.
pub fn model_call(method: &str, params: &Value) -> Option<Update> {
    let data = &params["data"];
    if method != SESSION_EVENT || params["type"] != USAGE || data["interactionType"] != "conversation-agent" {
        return None;
    }
    let tokens = |key: &str| data[key].as_u64().unwrap_or(0);
    let call = ModelCall {
        input: tokens("inputTokens"),
        cached_read: tokens("cacheReadTokens"),
        cached_write: tokens("cacheWriteTokens"),
        cached_for: cached_for(params),
    };
    Some(Update { session: Some(params["sessionId"].as_str()?.to_owned()), event: Event::ModelCall(call) })
}

/// How long the call's cache lasts: its effective time, else its policy's, else until when it is said to last. Copilot's
/// package names all three (`schemas/session-events.schema.json`), its docs the last alone; the real one was only seen
/// sending the policy's, after a write (a check of `tools/agent-upstream` watches for it).
fn cached_for(event: &Value) -> Option<Duration> {
    let data = &event["data"];
    let stated = ["cacheTtlSeconds", "cachePolicyTtlSeconds"].iter().find_map(|key| data[key].as_u64());
    let lasts = stated.map(Duration::from_secs).or_else(|| {
        let at = |v: &Value| DateTime::parse_from_rfc3339(v.as_str()?).ok();
        let left = (at(&data["cacheExpiresAt"])? - at(&event["timestamp"])?).to_std().ok()?;
        // In whole minutes: the event comes a moment after the call the time counts from.
        Some(Duration::from_mins((left.as_secs() + 30) / 60))
    });
    lasts.filter(|time| *time >= Duration::from_mins(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An event as Copilot 1.0.129 sent it of a call that wrote its prompt to an hour's cache.
    fn usage(data: &Value) -> Value {
        let mut event = json!({"sessionId": "s1", "type": "assistant.usage", "timestamp": "2026-12-22T23:20:54.575Z",
            "data": {"model": "claude-opus-5-5", "inputTokens": 6012, "outputTokens": 3, "cacheReadTokens": 0,
                "cacheWriteTokens": 6000, "initiator": "user", "interactionType": "conversation-agent",
                "cacheDetailsReported": true, "cachePolicyTtlSeconds": 3600}});
        for (key, value) in data.as_object().expect("fields to change") {
            event["data"][key] = value.clone();
        }
        event
    }

    fn call(data: &Value) -> Option<ModelCall> {
        let update = model_call(SESSION_EVENT, &usage(data))?;
        assert_eq!(update.session.as_deref(), Some("s1"));
        match update.event {
            Event::ModelCall(call) => Some(call),
            other => panic!("not a model call: {other:?}"),
        }
    }

    #[test]
    fn a_call_says_its_tokens_and_how_long_its_cache_lasts() {
        let hour = Some(Duration::from_hours(1));
        assert_eq!(
            call(&json!({})),
            Some(ModelCall { input: 6012, cached_read: 0, cached_write: 6000, cached_for: hour })
        );
        let read = json!({"cacheReadTokens": 6000, "cacheWriteTokens": 0, "cachePolicyTtlSeconds": null});
        assert_eq!(
            call(&read),
            Some(ModelCall { input: 6012, cached_read: 6000, cached_write: 0, cached_for: None }),
            "one that only reads the cache doesn't say"
        );
        let effective = call(&json!({"cacheTtlSeconds": 300})).expect("a call").cached_for;
        assert_eq!(effective, Some(Duration::from_mins(5)), "goes before its policy's");
    }

    #[test]
    fn until_when_the_cache_lasts_counts_from_the_call() {
        let until =
            |at: &str| call(&json!({"cachePolicyTtlSeconds": null, "cacheExpiresAt": at})).expect("a call").cached_for;
        assert_eq!(until("2026-12-22T23:25:54.431Z"), Some(Duration::from_mins(5)));
        assert_eq!(until("2026-12-23T00:20:54.612Z"), Some(Duration::from_hours(1)));
        for said_nothing in ["2026-12-22T23:20:54.575Z", "2026-12-22T22:20:54.575Z", "soon"] {
            assert_eq!(until(said_nothing), None, "{said_nothing}");
        }
    }

    #[test]
    fn only_the_conversations_own_calls_are_read() {
        for other in ["conversation-subagent", "conversation-compaction", "conversation-background"] {
            assert_eq!(call(&json!({"interactionType": other})), None, "{other}");
        }
        assert_eq!(model_call("session/update", &usage(&json!({}))), None);
        let mut turn_ended = usage(&json!({}));
        turn_ended["type"] = "assistant.turn_end".into();
        assert_eq!(model_call(SESSION_EVENT, &turn_ended), None);
    }
}
