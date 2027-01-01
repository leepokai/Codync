//! What failed a turn, read from the words of an error that came without a category. OpenCode 1.x, Kilo, Hermes, Cursor
//! and others pass on what the model's provider said, as it said it, and a bot on them stayed with an agent that
//! couldn't answer (#1793). It is for moving a bot on alone: `RpcError.kind` stays the adapter's own, as a session that
//! failed without one may be over ([`may_end_session`](super::may_end_session)).
//!
//! Whole phrases, as the providers document them: a wrong match rests a login for hours, or takes a model out of a bot's
//! list. Words about a sign-in say nothing here, whatever else they name: its card is the answer to them
//! ([`needs_sign_in`](super::needs_sign_in)).

use super::refusal::{LimitKind, limit_named};
use super::{RpcError, says_auth};

/// The categories an adapter sends for what it can't tell: Claude's `unknown`, Codex's `other`.
const NAMELESS: [&str; 2] = ["unknown", "other"];

/// What an error can be about instead of the model's provider: a tool server, the computer's disk.
const ELSEWHERE: &[&str] = &["mcp", "disk quota"];

// In each list `*` is any one word: a model's name, a period.

/// The account has nothing left to pay with, or too little for the request ([`is_unaffordable`]).
const UNPAID: &[&str] = &[
    "insufficient balance",
    "insufficient account balance",
    "insufficient credit",
    "insufficient funds",
    "balance is insufficient",
    "balance is depleted",
    "credits are depleted",
    "credit balance is too low",
    "credit balance exhausted",
    "out of credits",
    "requires more credits",
    "used all available credits",
    "payment required",
    "payment_required",
    "余额不足",
    "欠费",
];

/// What `OpenRouter` adds to "requires more credits" where some credit is left: "… but can only afford 1200".
const SOME_CREDIT_LEFT: &str = "or fewer max_tokens";

/// An allowance used up, beside the notices [`limit_named`] knows.
const QUOTA: &[&str] = &[
    "usage limit",
    "usage_limit",
    "quota_exceeded",
    "insufficient_quota",
    "insufficient quota",
    "quota is insufficient",
    "quota reached",
    "quota has been exhausted",
    "exceeded your * quota",
    "exceeded your current token quota",
    "exceeded the * usage quota",
    "reached your * quota",
    "monthly limit exhausted",
    "spending limit",
    "spend limit",
    "key limit exceeded",
    "使用上限",
];

/// How Gemini ends the words of a limit by the minute, which are otherwise those of one by the day.
const BACK_SOON: &str = "please retry in";

const RATE: &[&str] = &[
    "rate limit",
    "rate-limit",
    "rate_limit",
    "ratelimit",
    "resource_exhausted",
    "resource has been exhausted",
    "reached organization max",
    "too many tokens, please wait",
    "throttl",
    "速率限制",
];

const NO_MODEL: &[&str] = &[
    "model not found",
    "model_not_found",
    "modelnotfound",
    "model not exist",
    "model * not found",
    "model * does not exist",
    "not found the model",
    "unknown model",
    "no such model",
    "is not a valid model",
    "no endpoints found for",
    "is not found for api version",
    "not exist or you may not have access",
    "模型不存在",
];

const OVERLOADED: &[&str] = &[
    "overloaded",
    "service unavailable",
    "service_unavailable",
    "temporarily unavailable",
    "currently unavailable",
    "high demand",
    "at capacity",
    "internal server error",
    "internal_server_error",
    "bad gateway",
    "gateway timeout",
    "server had an error",
    "server is busy",
    "访问量过大",
];

const UNREACHED: &[&str] = &[
    "econnrefused",
    "econnreset",
    "enotfound",
    "etimedout",
    "eai_again",
    "ehostunreach",
    "enetunreach",
    "getaddrinfo",
    "no such host",
    "dns error",
    "fetch failed",
    "network error",
    "socket hang up",
    "socket connection was closed",
    "connection error",
    "connection refused",
    "connection reset",
    "connection timed out",
    "request timed out",
    "error sending request",
    "cannot connect to api",
    "unable to connect",
    "stream disconnected",
    "server disconnected",
];

/// What stands before an HTTP status in an error's words ("status code 503", "API Error: 529").
const BEFORE_STATUS: [&str; 4] = ["status", "code", "http", "error"];

/// The category of `error` as an adapter that names one sends it: what its adapter said, else what its words say.
/// `None` when neither tells, or when another agent wouldn't do better.
pub fn category(error: &RpcError) -> Option<&str> {
    error.kind.as_deref().filter(|kind| !NAMELESS.contains(kind)).or_else(|| of_words(&error.message))
}

/// Whether nothing says what `error` is: no category of its adapter's, and words that aren't known.
pub fn is_unread(error: &RpcError) -> bool {
    category(error).is_none() && !says_auth(&error.message)
}

/// Whether `error` says the account's credit is too small for this request, not that it is gone. An agent asks for as
/// many tokens each time, so its model can't answer until credit is added, while a cheaper one on the account still may.
pub fn is_unaffordable(error: &RpcError) -> bool {
    error.message.to_lowercase().contains(SOME_CREDIT_LEFT)
}

fn of_words(message: &str) -> Option<&'static str> {
    let text = message.to_lowercase();
    let any = |phrases: &[&str]| phrases.iter().any(|phrase| says(&text, phrase));
    if says_auth(&text) || any(ELSEWHERE) {
        return None;
    }
    let limit = limit_named(&text);
    let used_up = limit == Some(LimitKind::UsageLimitExceeded) || any(QUOTA);
    Some(if any(UNPAID) {
        "billing_error"
    } else if used_up && !text.contains(BACK_SOON) {
        LimitKind::UsageLimitExceeded.as_str()
    } else if used_up || limit.is_some() || any(RATE) {
        LimitKind::RateLimitExceeded.as_str()
    } else if any(NO_MODEL) {
        "model_not_found"
    } else if any(OVERLOADED) {
        "overloaded"
    } else if any(UNREACHED) {
        "network"
    } else {
        return status(&text).and_then(of_status);
    })
}

/// Whether `text` holds `phrase`, whose `*` stands for one word.
fn says(text: &str, phrase: &str) -> bool {
    let Some((before, after)) = phrase.split_once('*') else { return text.contains(phrase) };
    text.match_indices(before).any(|(at, _)| {
        let rest = &text[at + before.len()..];
        let word = rest.find(char::is_whitespace).unwrap_or(rest.len());
        word > 0 && rest[word..].starts_with(after)
    })
}

/// The HTTP status `text` starts with, or names after a word that announces one.
fn status(text: &str) -> Option<u16> {
    let mut before = None;
    for word in text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()) {
        if before.is_none_or(|before| BEFORE_STATUS.contains(&before))
            && let Ok(status @ 400..=599) = word.parse()
        {
            return Some(status);
        }
        before = Some(word);
    }
    None
}

/// The category of a provider's HTTP `status`, where it alone tells one.
pub(crate) fn of_status(status: u16) -> Option<&'static str> {
    match status {
        402 => Some("billing_error"),
        429 => Some("rate_limit"),
        500..=599 => Some("overloaded"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{AUTH_REQUIRED, INTERNAL_ERROR};
    use super::*;

    fn error(message: &str, kind: Option<&str>) -> RpcError {
        RpcError { code: INTERNAL_ERROR, message: message.into(), kind: kind.map(Into::into) }
    }

    fn all_read(expected: Option<&str>, messages: &[&str]) {
        for message in messages {
            assert_eq!(category(&error(message, None)), expected, "{message}");
        }
    }

    #[test]
    fn an_account_with_nothing_left_is_told_from_a_used_up_allowance() {
        all_read(
            Some("billing_error"),
            &[
                "Internal error (Insufficient Balance)",
                "Insufficient balance or no resource package. Please recharge.",
                "Your credit balance is too low to access the Anthropic API. Please go to Plans & Billing.",
                "Your team has either used all available credits or reached its monthly spending limit.",
                "您的账户已欠费，请充值后重试",
                "HTTP 402: no money",
            ],
        );
        all_read(
            Some("usage_limit_exceeded"),
            &[
                "You exceeded your current quota, please check your plan and billing details.",
                "Internal error: You have exceeded your monthly quota",
                "You have exceeded the 5-hour usage quota. It will reset at 2027-01-01 05:00:00.",
                "You have reached your specified API usage limits. You will regain access on 2027-02-01.",
                "Usage limit reached for 5 hour. Your limit will reset at 2027-01-01 05:00:00",
                "Weekly/Monthly Limit Exhausted. Your limit will reset at 2027-01-05",
                "Quota exceeded for this account",
                "已达到 5 小时的使用上限。您的限额将在 05:00 重置",
            ],
        );
    }

    #[test]
    fn credit_too_small_for_one_request_is_told_from_none_left() {
        let short = error(
            "This request requires more credits, or fewer max_tokens. You requested up to 32000 tokens, but can only \
             afford 1200. To increase, visit https://openrouter.ai/settings/credits and add more credits",
            None,
        );
        assert_eq!(category(&short), Some("billing_error"));
        assert!(is_unaffordable(&short), "a cheaper model may still answer");
        assert!(!is_unaffordable(&error("Insufficient Balance", None)), "no model of the account answers");
    }

    #[test]
    fn a_limit_that_passes_in_moments_rests_nobody_for_an_hour() {
        all_read(
            Some("rate_limit_exceeded"),
            &[
                "Rate limit reached for model `glm-5` on tokens per minute (TPM): Limit 6000. Please try again in 7.6s.",
                "429 Too Many Requests",
                "You exceeded your current quota, please check your plan and billing details. * Quota exceeded for \
                 metric: generate_content_requests, limit: 5\nPlease retry in 12.19s.",
                "Resource has been exhausted (e.g. check quota).",
                "ThrottlingException: Too many tokens, please wait before trying again.",
                "您的账户已达到速率限制，请您控制请求频率",
            ],
        );
        all_read(Some("rate_limit"), &["API call failed after 3 retries: HTTP 429: slow down"]);
    }

    #[test]
    fn a_model_the_provider_lacks_is_read_only_where_the_words_say_it_of_the_model() {
        all_read(
            Some("model_not_found"),
            &[
                "Model not found: gateway/glm-9. Did you mean: glm-5?",
                "The model `gpt-9` does not exist or you do not have access to it.",
                "model 'qwen3:32b' not found",
                "models/gemini-9 is not found for API version v1beta, or is not supported for generateContent.",
                "No endpoints found for acme/large.",
                "Unknown Model, please check the model code.",
                "模型不存在，请检查模型代码",
            ],
        );
        all_read(
            None,
            &[
                "The model said the file was not found",
                "The model returned an answer that does not exist in the schema",
                "session not found",
            ],
        );
    }

    #[test]
    fn a_provider_that_is_down_or_out_of_reach_is_read_from_its_words_or_its_status() {
        all_read(
            Some("overloaded"),
            &[
                "The model is overloaded. Please try again later.",
                "This model is currently experiencing high demand. Spikes in demand are usually temporary.",
                "API Error: 529 {\"type\":\"error\"}",
                "Request failed with status code 503",
                "500 status code (no body)",
                "该模型当前访问量过大，请您稍后再试",
            ],
        );
        all_read(
            Some("network"),
            &[
                "Internal error: Cannot connect to API: connect ECONNREFUSED 127.0.0.1:11434",
                "Unable to connect. Is the computer able to access the url?",
                "Can't reach the API server (ENOTFOUND)",
                "stream disconnected before completion: error sending request for url",
                "Request timed out.",
            ],
        );
    }

    #[test]
    fn words_that_blame_no_provider_say_nothing() {
        all_read(
            None,
            &[
                "Internal error",
                "The Claude Agent session has ended",
                "Prompt is too long: 215000 tokens > 200000 maximum",
                "Claude Code exited",
                "MCP server files: connection refused",
                "write failed: Disk quota exceeded",
                "Ran out of patience after 503 steps",
                "",
            ],
        );
    }

    #[test]
    fn words_about_a_sign_in_stay_with_its_card() {
        all_read(None, &["Authentication failed: service unavailable", "OAuth token refresh failed: 429"]);
        let refused = RpcError { code: AUTH_REQUIRED, ..error("Authentication required", None) };
        assert!(!is_unread(&refused), "a sign-in is known");
        assert!(is_unread(&error("Internal error", None)));
    }

    #[test]
    fn a_category_is_believed_over_the_words_unless_it_says_nothing() {
        let too_long = error("Rate limit: request too large", Some("invalid_request"));
        assert_eq!(category(&too_long), Some("invalid_request"));
        for nameless in NAMELESS {
            let busy = error("exceeded retry limit, last status: 429 Too Many Requests", Some(nameless));
            assert_eq!(category(&busy), Some("rate_limit_exceeded"), "{nameless}");
            assert!(is_unread(&error("Something went wrong", Some(nameless))), "{nameless}");
        }
    }
}
