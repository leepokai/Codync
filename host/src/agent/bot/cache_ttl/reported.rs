//! What says a cache's TTL outright, read as it is: what the provider's API answers a turn or a model call with, as the
//! agent passes it on, and the state of the account it runs on. Which providers and agents report one, and in which
//! field, is in `prompt_caches.json` (`reports`).

use codync_agent::events::ModelCall;
use codync_mem::cache_ttl::{CacheTtl, Source};
use serde_json::Value;

/// By the tokens a turn wrote for each TTL (`usage._meta.cacheWrites`, which Codync's adapter fills from Claude Code's
/// `cache_creation.ephemeral_5m_input_tokens` and `ephemeral_1h_input_tokens`).
pub(super) fn by_usage(usage: &Value) -> Option<CacheTtl> {
    let writes = &usage["_meta"]["cacheWrites"];
    CacheTtl::written(writes["5m"].as_u64().unwrap_or(0), writes["1h"].as_u64().unwrap_or(0))
}

/// By one model call, from an agent that tells each (GitHub Copilot's `assistant.usage`).
pub(super) fn by_call(call: ModelCall) -> Option<CacheTtl> {
    let ms = i64::try_from(call.cached_for?.as_millis()).ok()?;
    Some(CacheTtl::exact(ms, Source::Usage))
}

/// By the account's state: on usage credits (Claude Code's `isUsingOverage`) the main conversation gets five minutes,
/// known before the first turn there reports it.
pub(super) fn by_account(limits: &Value) -> Option<CacheTtl> {
    (limits["isUsingOverage"] == true).then(|| CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Limits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use codync_agent::acp::copilot;
    use codync_agent::events::Event;
    use codync_mem::prompt_caches;
    use serde_json::json;

    /// Copilot's own event of a call that wrote its prompt to an hour's cache.
    fn copilots() -> Value {
        json!({"sessionId": "s1", "type": "assistant.usage", "data": {"inputTokens": 900, "cacheWriteTokens": 890,
            "interactionType": "conversation-agent", "cachePolicyTtlSeconds": 3600}})
    }

    #[test]
    fn every_agent_that_says_it_is_read() {
        let hour = CacheTtl::exact(CacheTtl::ONE_HOUR, Source::Usage);
        for agent in prompt_caches::reporting() {
            // What the agent sends of an hour's cache, as the field `prompt_caches.json` names carries it.
            let read = match agent {
                "claude" => by_usage(&json!({"_meta": {"cacheWrites": {"5m": 0, "1h": 900}}})),
                "copilot" => copilot::model_call("github.com/copilot/sessionEvent", &copilots()).and_then(|update| {
                    let Event::ModelCall(call) = update.event else { return None };
                    by_call(call)
                }),
                _ => None,
            };
            assert_eq!(read, Some(hour), "{agent} says it by now: read its field here");
        }
    }

    #[test]
    fn what_a_turn_wrote_for_each_time_says_it_exactly() {
        let wrote = |five: u64, hour: u64| by_usage(&json!({"_meta": {"cacheWrites": {"5m": five, "1h": hour}}}));
        assert_eq!(wrote(300, 900), Some(CacheTtl::exact(CacheTtl::ONE_HOUR, Source::Usage)));
        assert_eq!(wrote(300, 0), Some(CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Usage)));
        assert_eq!(wrote(0, 0), None, "a turn that wrote nothing");
        assert_eq!(by_usage(&json!({"cachedReadTokens": 5, "cachedWriteTokens": 900})), None, "a count alone");
    }

    #[test]
    fn only_an_account_on_usage_credits_says_it() {
        let five = Some(CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Limits));
        assert_eq!(by_account(&json!({"isUsingOverage": true})), five);
        assert_eq!(by_account(&json!({"isUsingOverage": false})), None, "a plan's own time isn't said there");
        assert_eq!(by_account(&json!({"status": "allowed"})), None);
    }
}
