//! What failed a turn on `OpenCode` 2.x, which names it in its answer (docs/upstream-agents/opencode.md, #1690): the
//! type of its session error in `data.errorName`, with the provider's HTTP status. The message is the provider's own
//! words, whatever they are, so they don't tell a used-up quota from any other error. A refused key has no type: it is
//! ACP's auth-required error (`provider_auth`). Its fork Kilo calls every provider's error `APIError` (7.11.3), which
//! tells nothing apart.

use super::RpcError;
use serde_json::Value;

/// The category of a model the login can't run.
const NO_MODEL: &str = "model_not_found";

/// How `OpenCode` says, in its own words, that it asked no provider: its settings make no address to ask.
const NO_ADDRESS: [&str; 2] = ["Cannot initialize ", "Invalid request URL: "];

/// `error`'s category in the words the other agents' adapters use. `None` when it isn't a session's, or when another
/// agent would fail the same way (a request too long, a filtered answer) or nothing is known of it.
pub(super) fn kind(error: &Value) -> Option<&'static str> {
    let data = &error["data"];
    if data["service"] != "session" {
        return None;
    }
    let words = error["message"].as_str().unwrap_or_default();
    Some(match data["errorName"].as_str()? {
        // 402, Payment Required: the account has no credit left. Any other status is a quota that comes back.
        "provider.quota" if data["status"] == 402 => "billing_error",
        // The provider's own quota, a ChatGPT login's, and those of OpenCode's own plans. `go-active` is the free quota
        // used up in a workspace that also has Go.
        "provider.quota"
        | "provider.chatgpt-limit"
        | "provider.chatgpt-workspace-limit"
        | "provider.free-limit"
        | "provider.go-active"
        | "provider.go-limit"
        | "provider.budget-limit"
        | "provider.model-budget-limit" => "usage_limit_exceeded",
        // A Go subscription that ended or is paused.
        "provider.go-access" => "account_on_hold",
        "provider.rate-limit" => "rate_limit_exceeded",
        "provider.internal" | "provider.timeout" => "server_error",
        // The provider couldn't be reached at all.
        "provider.transport" => "network",
        "provider.no-route" => NO_MODEL,
        // `OpenCode` calls every other refusal of a request the same; 404 is a model or an address the provider lacks.
        "provider.invalid-request" if data["status"] == 404 => NO_MODEL,
        // No status: it was never sent.
        "provider.invalid-request" if data["status"].is_null() && has_no_address(words) => NO_MODEL,
        _ => return None,
    })
}

fn has_no_address(message: &str) -> bool {
    NO_ADDRESS.iter().any(|own| message.contains(own))
}

/// Whether `failure` says that the settings of the model's provider make no address to ask
/// ([`provider_auth`](super::provider_auth) looks for the variable that is missing in it).
pub(super) fn never_asked(failure: &RpcError) -> bool {
    failure.kind.as_deref() == Some(NO_MODEL) && has_no_address(&failure.message)
}

/// The variables `failure` itself names as missing in its provider's address (`${NAME}` there).
pub(super) fn missing_variables(failure: &RpcError) -> impl Iterator<Item = &str> {
    let names = failure.message.split_once(" required to resolve the provider endpoint").map(|(before, _)| {
        let names = before.trim_end_matches(" is").trim_end_matches(" are");
        names.rsplit_once(": ").map_or(names, |(_, names)| names)
    });
    names.into_iter().flat_map(|names| names.split(", "))
}

#[cfg(test)]
mod tests {
    use super::super::{AUTH_REQUIRED, INTERNAL_ERROR, may_end_session, rpc_error, signed_out};
    use serde_json::{Value, json};

    /// `OpenCode`'s answer to a prompt whose turn failed as `name`, with the provider's `message` and HTTP `status`.
    fn failed(name: &str, message: &str, status: u16) -> Value {
        let code = if name == "provider.quota" { -32003 } else { INTERNAL_ERROR };
        json!({
            "code": code,
            "message": message,
            "data": {"service": "session", "errorName": name, "status": status},
        })
    }

    fn kind(error: &Value) -> Option<String> {
        rpc_error(error).kind
    }

    #[test]
    fn a_providers_used_up_quota_is_a_usage_limit_whatever_its_words() {
        for message in ["You exceeded your current quota, please check your plan.", "额度已用完", ""] {
            let quota = failed("provider.quota", message, 429);
            assert_eq!(kind(&quota).as_deref(), Some("usage_limit_exceeded"), "{message}");
        }
        let before_2_6_7 = json!({"code": INTERNAL_ERROR, "message": "Quota exceeded",
            "data": {"service": "session", "errorName": "provider.quota"}});
        assert_eq!(kind(&before_2_6_7).as_deref(), Some("usage_limit_exceeded"), "older 2.x answers with -32603");
    }

    #[test]
    fn payment_required_is_an_account_out_of_credits() {
        let unpaid = failed("provider.quota", "Insufficient balance", 402);
        assert_eq!(kind(&unpaid).as_deref(), Some("billing_error"));
        let ended = failed("provider.go-access", "Your Go subscription has ended", 403);
        assert_eq!(kind(&ended).as_deref(), Some("account_on_hold"));
    }

    #[test]
    fn the_limits_of_opencodes_own_plans_are_usage_limits() {
        for name in [
            "chatgpt-limit",
            "chatgpt-workspace-limit",
            "free-limit",
            "go-active",
            "go-limit",
            "budget-limit",
            "model-budget-limit",
        ] {
            let limit = failed(&format!("provider.{name}"), "Switch models to keep going.", 429);
            assert_eq!(kind(&limit).as_deref(), Some("usage_limit_exceeded"), "{name}");
        }
    }

    #[test]
    fn a_provider_that_is_busy_failing_or_out_of_reach_is_told_apart_from_a_limit() {
        for (name, expected) in [
            ("provider.rate-limit", "rate_limit_exceeded"),
            ("provider.internal", "server_error"),
            ("provider.timeout", "server_error"),
            ("provider.transport", "network"),
            ("provider.no-route", "model_not_found"),
        ] {
            assert_eq!(kind(&failed(name, "Something went wrong", 500)).as_deref(), Some(expected), "{name}");
        }
    }

    #[test]
    fn a_model_the_provider_lacks_is_a_missing_model_and_no_other_refusal_is() {
        let lacks = failed("provider.invalid-request", "The model `glm-9` does not exist", 404);
        assert_eq!(kind(&lacks).as_deref(), Some("model_not_found"));
        for status in [400, 413, 422] {
            assert_eq!(kind(&failed("provider.invalid-request", "Too long", status)), None, "{status}");
        }
    }

    #[test]
    fn a_provider_without_an_address_to_ask_is_a_missing_model() {
        let error = |words: &str| {
            json!({"code": INTERNAL_ERROR, "message": words,
                "data": {"service": "session", "errorName": "provider.invalid-request"}})
        };
        let unsent = error("Internal error: Invalid request URL: gateway/chat/completions");
        assert_eq!(kind(&unsent).as_deref(), Some("model_not_found"), "the next login may have it");
        assert_eq!(kind(&error("Internal error: Prompt is too long")), None);
    }

    #[test]
    fn a_failure_another_agent_would_share_or_nobody_knows_has_no_category() {
        for name in ["provider.content-filter", "provider.unknown", "provider.invalid-output", "unknown"] {
            assert_eq!(kind(&failed(name, "Something went wrong", 400)), None, "{name}");
        }
        let elsewhere = json!({"code": INTERNAL_ERROR, "message": "no", "data": {"errorName": "provider.quota"}});
        assert_eq!(kind(&elsewhere), None, "not a session's error");
        let kilo =
            json!({"code": INTERNAL_ERROR, "message": "no", "data": {"service": "session", "errorName": "APIError"}});
        assert_eq!(kind(&kilo), None, "Kilo's one name for every error");
    }

    #[test]
    fn a_failed_providers_session_goes_on_and_its_refused_key_stays_a_sign_in() {
        let limited = rpc_error(&failed("provider.rate-limit", "Slow down", 429));
        assert!(!may_end_session(&limited.into()), "the next message goes to the same session");
        let refused = json!({"code": AUTH_REQUIRED, "message": "provider authentication required", "data": {}});
        let refused = rpc_error(&refused);
        assert!(signed_out(&refused) && refused.kind.is_none(), "`provider_auth` reads it from the code");
    }
}
