//! A prompt that ends in a `refusal` after the adapter said it hit a quota can be a usage limit, not a decline:
//! Antigravity writes `Usage Limit Reached` into the chat as regular text, then answers `stopReason: "refusal"`
//! with no error object. Turn that one into the RPC error the fallback chain already understands. The notice
//! has to open the turn's text: a content-policy refusal that only mentions the words stays a refusal.

use super::{INTERNAL_ERROR, RpcError};
use anyhow::Result;
use serde_json::Value;

/// The words an adapter opens its streamed text with when it stops on a limit, and the error kind each one is: an
/// exhausted quota rests the agent until it resets, a rate limit only briefly.
const LIMIT_TEXT: [(&str, &str); 7] = [
    ("usage limit reached", "usage_limit_exceeded"),
    ("you have reached your current quota", "usage_limit_exceeded"),
    ("quota exhausted", "usage_limit_exceeded"),
    ("quota exceeded", "usage_limit_exceeded"),
    ("out of quota", "usage_limit_exceeded"),
    ("rate limit exceeded", "rate_limit_exceeded"),
    ("too many requests", "rate_limit_exceeded"),
];

/// The error kind of the limit notice `text`, what the adapter streamed this turn, opens with. A later mention inside
/// a content-policy refusal is not that notice.
fn limit_kind(text: &str) -> Option<&'static str> {
    let text = text.trim_start();
    LIMIT_TEXT
        .iter()
        .find(|(words, _)| text.get(..words.len()).is_some_and(|start| start.eq_ignore_ascii_case(words)))
        .map(|&(_, kind)| kind)
}

/// Whether `text` opens with a limit or quota notice streamed by an adapter (not a real reply from the model).
pub fn is_limit_notice(text: &str) -> bool {
    limit_kind(text).is_some()
}

/// Whether `text` names a limit anywhere, not only at its start: a refusal that does, yet stays a refusal, may be a
/// limit notice this module doesn't recognize yet (analytics tells those apart, never sending the text).
pub fn mentions_limit(text: &str) -> bool {
    let text = text.to_lowercase();
    LIMIT_TEXT.iter().any(|(words, _)| text.contains(words))
}

/// A `session/prompt` answer, with a refusal whose streamed `text` opens with a limit notice returned as the error
/// adapters otherwise send for that limit. A refusal about anything else stays a plain refusal.
pub fn prompt_result(result: Value, text: &str) -> Result<Value> {
    match limit_kind(text).filter(|_| result["stopReason"] == "refusal") {
        Some(kind) => {
            Err(RpcError { code: INTERNAL_ERROR, message: text.trim().to_owned(), kind: Some(kind.into()) }.into())
        }
        None => Ok(result),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn refusal() -> Value {
        json!({"stopReason": "refusal"})
    }

    fn kind_of(text: &str) -> Option<String> {
        let error = prompt_result(refusal(), text).err()?;
        error.downcast_ref::<RpcError>().expect("an RpcError").kind.clone()
    }

    #[test]
    fn antigravitys_quota_message_in_a_refusal_is_a_usage_limit_error() {
        let text = ["Usage Limit Reached", "\nYou have reached your current quota for this period."].concat();
        let error = prompt_result(refusal(), &text).expect_err("a usage limit in a refusal");
        let rpc = error.downcast_ref::<RpcError>().expect("an RpcError");
        assert_eq!((rpc.code, rpc.kind.as_deref()), (INTERNAL_ERROR, Some("usage_limit_exceeded")));
        assert!(rpc.message.contains("You have reached your current quota"));
    }

    #[test]
    fn a_quota_spoken_in_caps_or_across_chunks_is_recognized() {
        let text = ["  USAGE LIMIT ", "REACHED"].concat();
        assert_eq!(kind_of(&text).as_deref(), Some("usage_limit_exceeded"), "case and leading space aside");
    }

    #[test]
    fn a_rate_limit_in_a_refusal_is_a_rate_limit_not_a_quota() {
        let kind = kind_of("Too many requests, please retry shortly.");
        assert_eq!(kind.as_deref(), Some("rate_limit_exceeded"));
    }

    #[test]
    fn a_content_policy_refusal_that_mentions_a_quota_stays_a_refusal() {
        let text = "I can't help with that. Talking about a usage limit reached on an account is not allowed.";
        assert!(prompt_result(refusal(), text).is_ok());
        assert!(mentions_limit(text), "analytics still sees the mention");
    }

    #[test]
    fn a_plain_refusal_or_a_normal_answer_stays() {
        assert!(prompt_result(refusal(), "I'm not able to help with that request.").is_ok());
        assert!(!mentions_limit("I'm not able to help with that request."));
        let done = json!({"stopReason": "end_turn"});
        assert!(prompt_result(done, "Usage Limit Reached").is_ok(), "a normal answer is not failed");
        assert!(prompt_result(refusal(), "é").is_ok(), "a text shorter than every notice is none");
    }
}
