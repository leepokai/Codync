//! A prompt that ends in a `refusal` (or, on `agy acp`, an `end_turn` right after its `"\n⚠ <error>\n"` chunk)
//! after the adapter said it hit a quota can be a usage limit, not a normal reply or decline:
//! the `.par` Antigravity build writes `Usage Limit Reached` as regular text then answers `stopReason: "refusal"`,
//! and `agy acp` (1.5.5+ and the 1.5.29+ registry build) streams `"\n⚠ Individual quota reached. ... Resets in ...\n"`
//! as one `agent_message_chunk` (at the start of a turn or mid-turn) then answers `stopReason: "end_turn"` with no
//! error object. Turn both into the RPC error the fallback chain already understands, while leaving ordinary replies
//! that merely mention a quota untouched.

use super::{INTERNAL_ERROR, RpcError};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Prefix `agy acp` uses when forwarding an unwrapped upstream error (e.g. Gemini API key 429).
const EXECUTOR_ERROR: &str = "agent executor error:";
/// Sanity upper bound for a relative `Resets in <duration>` wait (365 days), preventing overflow.
const MAX_RESET_MS: i64 = 365 * 86_400_000;

/// The error kind carried on the [`RpcError`] built from a limit notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitKind {
    UsageLimitExceeded,
    RateLimitExceeded,
}

impl LimitKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UsageLimitExceeded => "usage_limit_exceeded",
            Self::RateLimitExceeded => "rate_limit_exceeded",
        }
    }
}

/// The words an adapter opens its streamed text (or `agy acp` error chunk) with when it stops on a limit, and the
/// error kind each one is: an exhausted quota rests the agent until it resets, a rate limit only briefly.
const LIMIT_TEXT: [(&str, LimitKind); 12] = [
    ("individual quota reached", LimitKind::UsageLimitExceeded),
    ("third-party quota reached", LimitKind::UsageLimitExceeded),
    ("5-hour usage limit reached", LimitKind::UsageLimitExceeded),
    ("5-hour third-party usage limit reached", LimitKind::UsageLimitExceeded),
    ("usage limit reached", LimitKind::UsageLimitExceeded),
    ("you have reached your current quota", LimitKind::UsageLimitExceeded),
    ("you have exhausted your capacity", LimitKind::UsageLimitExceeded),
    ("quota exhausted", LimitKind::UsageLimitExceeded),
    ("quota exceeded", LimitKind::UsageLimitExceeded),
    ("out of quota", LimitKind::UsageLimitExceeded),
    ("rate limit exceeded", LimitKind::RateLimitExceeded),
    ("too many requests", LimitKind::RateLimitExceeded),
];

/// A limit notice streamed by `agy acp` as a single `agent_message_chunk` (`"\n⚠ <error>\n"`) right before ending
/// the turn with `stopReason: "end_turn"`. Held until the turn ends: if any more content arrives, the raw chunk is
/// emitted as ordinary reply text instead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitNotice {
    /// The exact raw chunk as streamed, kept so it can be flushed into the reply if more content follows.
    pub raw: String,
    /// The trimmed notice body (without the leading `⚠ `), carried on the resulting [`RpcError`].
    pub message: String,
    /// `usage_limit_exceeded` or `rate_limit_exceeded`.
    pub kind: LimitKind,
}

fn is_antigravity(backend: &str, adapter: Option<&str>) -> bool {
    backend == "antigravity" || adapter.is_some_and(crate::backends::antigravity::is_server)
}

fn strip_warning_prefix(text: &str) -> &str {
    let text = text.trim_start();
    match text.strip_prefix('⚠') {
        Some(rest) => rest.trim_start_matches('\u{fe0f}').trim_start(),
        None => text,
    }
}

fn limit_kind_in_body(body: &str) -> Option<LimitKind> {
    let body = body.trim_start();
    if let Some((_, kind)) = LIMIT_TEXT
        .iter()
        .find(|(words, _)| body.get(..words.len()).is_some_and(|start| start.eq_ignore_ascii_case(words)))
    {
        return Some(*kind);
    }
    if body.get(..EXECUTOR_ERROR.len()).is_some_and(|start| start.eq_ignore_ascii_case(EXECUTOR_ERROR)) {
        let lower = body.to_ascii_lowercase();
        if let Some(kind) = limit_named(&lower) {
            return Some(kind);
        }
        if lower.contains("resource_exhausted") {
            return Some(if lower.contains("quota") {
                LimitKind::UsageLimitExceeded
            } else {
                LimitKind::RateLimitExceeded
            });
        }
    }
    None
}

/// The error kind of the limit notice `text`, what the adapter streamed this turn, opens with. A later mention inside
/// a content-policy refusal is not that notice.
fn limit_kind(text: &str) -> Option<LimitKind> {
    limit_kind_in_body(strip_warning_prefix(text))
}

/// The single-line error body of an `agy acp` `"\n⚠ <error>\n"` chunk, or `None` for any other agent or shape.
fn antigravity_warning_body<'a>(backend: &str, adapter: Option<&str>, chunk: &'a str) -> Option<&'a str> {
    if !is_antigravity(backend, adapter) {
        return None;
    }
    let inner = chunk.strip_prefix("\n⚠ ")?.strip_suffix('\n')?;
    let inner = inner.trim_start_matches('\u{fe0f}').trim();
    (!inner.is_empty() && !inner.contains(['\n', '\r'])).then_some(inner)
}

/// `agy` names each allowance it counts apart ("Individual", "Third-party", …) in one sentence, `<name> quota reached.`:
/// any name counts here, since only its warning line is read, never a reply that mentions a quota.
fn antigravity_limit_kind(body: &str) -> Option<LimitKind> {
    limit_kind_in_body(body).or_else(|| {
        let lower = body.to_ascii_lowercase();
        let first_sentence = lower.split('.').next().unwrap_or_default().trim_end();
        (first_sentence.ends_with("quota reached")
            || first_sentence.ends_with("usage limit reached")
            || (lower.contains("quota") && lower.contains("has already been exhausted")))
        .then_some(LimitKind::UsageLimitExceeded)
    })
}

/// Whether `chunk` is a single `agent_message_chunk` formatted by `agy acp` (`"\n⚠ <limit error>\n"`) for a quota
/// or rate limit. Only recognized for Antigravity, and only treated as a failed turn when no further content arrives
/// before `session/prompt` ends (`end_turn_limit_result`).
pub fn antigravity_limit_chunk(backend: &str, adapter: Option<&str>, chunk: &str) -> Option<LimitNotice> {
    let body = antigravity_warning_body(backend, adapter, chunk)?;
    let kind = antigravity_limit_kind(body)?;
    Some(LimitNotice { raw: chunk.to_owned(), message: body.to_owned(), kind })
}

/// Whether `chunk` is an `agy acp` `"\n⚠ <error>\n"` chunk that mentions a quota/limit/429 yet is not recognized by
/// [`antigravity_limit_chunk`]: reported on `turn_finished` (`end_turn_mentions_limit`) so new upstream wordings
/// surface in analytics without sending any text.
pub fn antigravity_unrecognized_limit_chunk(backend: &str, adapter: Option<&str>, chunk: &str) -> bool {
    let Some(body) = antigravity_warning_body(backend, adapter, chunk) else {
        return false;
    };
    if antigravity_limit_kind(body).is_some() {
        return false;
    }
    let lower = body.to_ascii_lowercase();
    ["quota", "usage limit", "rate limit", "too many requests", "resource_exhausted", "429"]
        .iter()
        .any(|needle| lower.contains(needle))
}

/// Resolves a `session/prompt` answer when `notice` was the final content chunk of an Antigravity turn: an `end_turn`
/// or `refusal` becomes the limit [`RpcError`]; any other stop reason (e.g. `cancelled`) returns the answer and the
/// held raw chunk so nothing is lost.
pub fn end_turn_limit_result(result: Value, notice: LimitNotice) -> Result<(Value, String)> {
    if matches!(result["stopReason"].as_str(), Some("end_turn" | "refusal")) {
        Err(RpcError { code: INTERNAL_ERROR, message: notice.message, kind: Some(notice.kind.as_str().into()) }.into())
    } else {
        Ok((result, notice.raw))
    }
}

/// Whether `text` opens with a limit or quota notice streamed by an adapter (not a real reply from the model).
pub fn is_limit_notice(text: &str) -> bool {
    limit_kind(text).is_some()
}

/// Whether `text` names a limit anywhere, not only at its start: a refusal that does, yet stays a refusal, may be a
/// limit notice this module doesn't recognize yet (analytics tells those apart, never sending the text).
pub fn mentions_limit(text: &str) -> bool {
    limit_named(&text.to_lowercase()).is_some()
}

/// The limit `text` (in lowercase) names, wherever it does.
pub(super) fn limit_named(text: &str) -> Option<LimitKind> {
    LIMIT_TEXT.iter().find(|(words, _)| text.contains(words)).map(|(_, kind)| *kind)
}

/// A `session/prompt` answer, with a refusal whose streamed `text` opens with a limit notice returned as the error
/// adapters otherwise send for that limit. A refusal about anything else stays a plain refusal.
pub fn prompt_result(result: Value, text: &str) -> Result<Value> {
    match limit_kind(text).filter(|_| result["stopReason"] == "refusal") {
        Some(kind) => Err(RpcError {
            code: INTERNAL_ERROR,
            message: strip_warning_prefix(text).trim().to_owned(),
            kind: Some(kind.as_str().into()),
        }
        .into()),
        None => Ok(result),
    }
}

/// Parses a relative `Resets in <duration>` clause (such as Antigravity's `Resets in 3h50m12s.` or Kimi's
/// `resets in 6d 23h 22m`) into milliseconds from now. Returns `None` when none is found, zero, or out of bounds.
pub fn resets_in_ms(text: &str) -> Option<i64> {
    const NEEDLE: &[u8] = b"resets in ";
    let bytes = text.as_bytes();
    let start = bytes.windows(NEEDLE.len()).position(|w| w.eq_ignore_ascii_case(NEEDLE))?;
    let mut rest = &text[start + NEEDLE.len()..];
    let mut total: i64 = 0;
    let mut any = false;
    loop {
        rest = rest.trim_start_matches(' ');
        let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len == 0 {
            break;
        }
        let n = rest[..digits_len].parse::<i64>().ok()?;
        rest = rest[digits_len..].trim_start_matches(' ');
        let unit_len = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
        if unit_len == 0 {
            break;
        }
        let Some(unit) = duration_unit_ms(&rest[..unit_len]) else {
            break;
        };
        total = total.checked_add(n.checked_mul(unit)?)?;
        if total > MAX_RESET_MS {
            return None;
        }
        any = true;
        rest = &rest[unit_len..];
    }
    (any && total > 0).then_some(total)
}

fn duration_unit_ms(unit: &str) -> Option<i64> {
    const UNITS: [(&[&str], i64); 4] = [
        (&["d", "day", "days"], 86_400_000),
        (&["h", "hr", "hrs", "hour", "hours"], 3_600_000),
        (&["m", "min", "mins", "minute", "minutes"], 60_000),
        (&["s", "sec", "secs", "second", "seconds"], 1_000),
    ];
    UNITS.iter().find_map(|(names, ms)| names.iter().any(|name| unit.eq_ignore_ascii_case(name)).then_some(*ms))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn refusal() -> Value {
        json!({"stopReason": "refusal"})
    }

    fn end_turn() -> Value {
        json!({"stopReason": "end_turn"})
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
    fn individual_quota_reached_with_warning_icon_is_recognized() {
        let text = "\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s.\n";
        assert!(is_limit_notice(text));
        assert!(mentions_limit(text));
        let error = prompt_result(refusal(), text).expect_err("usage limit in refusal");
        let rpc = error.downcast_ref::<RpcError>().expect("an RpcError");
        assert_eq!((rpc.code, rpc.kind.as_deref()), (INTERNAL_ERROR, Some("usage_limit_exceeded")));
        assert_eq!(
            rpc.message,
            "Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s."
        );
    }

    #[test]
    fn antigravity_end_turn_warning_chunks_become_limit_errors_without_false_positives() {
        let real = "\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s.\n";
        let notice = antigravity_limit_chunk("antigravity", None, real).expect("recognized");
        assert_eq!(notice.kind, LimitKind::UsageLimitExceeded);
        assert_eq!(
            notice.message,
            "Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s."
        );
        let error = end_turn_limit_result(end_turn(), notice.clone()).expect_err("end_turn becomes error");
        let rpc = error.downcast_ref::<RpcError>().expect("an RpcError");
        assert_eq!((rpc.code, rpc.kind.as_deref()), (INTERNAL_ERROR, Some("usage_limit_exceeded")));

        // Stopped turns keep the raw chunk instead of failing as a quota error.
        let (cancelled, raw) = end_turn_limit_result(json!({"stopReason": "cancelled"}), notice).expect("kept");
        assert_eq!(cancelled["stopReason"], "cancelled");
        assert_eq!(raw, real);

        // Recognized by adapter name even on a custom backend.
        assert!(antigravity_limit_chunk("custom", Some("Antigravity ACP Server"), real).is_some());
        // Other agents do not match the Antigravity-only end_turn chunk rule.
        assert!(antigravity_limit_chunk("claude", None, real).is_none());

        // Wrapped API-key 429 executor error and rolling 5-hour limits are recognized too.
        let api_key = "\n⚠ agent executor error: generating and executing: Error 429, Message: Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s., Status: RESOURCE_EXHAUSTED, Details: []\n";
        assert_eq!(
            antigravity_limit_chunk("antigravity", None, api_key).map(|n| n.kind),
            Some(LimitKind::UsageLimitExceeded)
        );
        let five_hour = "\n⚠ 5-hour usage limit reached. Resets in 1h20m.\n";
        assert_eq!(
            antigravity_limit_chunk("antigravity", None, five_hour).map(|n| n.kind),
            Some(LimitKind::UsageLimitExceeded)
        );
        let generic_429 = "\n⚠ agent executor error: Error 429, Message: slow down, Status: RESOURCE_EXHAUSTED\n";
        assert_eq!(
            antigravity_limit_chunk("antigravity", None, generic_429).map(|n| n.kind),
            Some(LimitKind::RateLimitExceeded)
        );

        // Normal replies discussing quota (missing exact `\n⚠ ...\n` single-line envelope) are never matched.
        for prose in [
            "⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s.",
            "The error was:\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s.\n",
            "`⚠ Individual quota reached. Resets in 3h50m12s.`",
            "\n⚠ Individual quota reached.\nNext line of explanation.\n",
            "\n⚠ Please review the migration before running it.\n",
        ] {
            assert!(antigravity_limit_chunk("antigravity", None, prose).is_none(), "must not match prose: {prose:?}");
        }

        // An unrecognized `\n⚠ <quota...>\n` chunk surfaces for analytics; a recognized or unrelated one does not.
        assert!(antigravity_unrecognized_limit_chunk(
            "antigravity",
            None,
            "\n⚠ Team workspace quota cap hit for today.\n"
        ));
        assert!(!antigravity_unrecognized_limit_chunk("antigravity", None, real));
        assert!(!antigravity_unrecognized_limit_chunk("antigravity", None, "\n⚠ File not found.\n"));
    }

    #[test]
    fn antigravitys_quota_warning_is_a_usage_limit_whichever_allowance_ran_out() {
        for (chunk, reset) in [
            ("\n⚠ Third-party quota reached. Resets in 83h12m5s.\n", Some((83 * 3600 + 12 * 60 + 5) * 1000)),
            ("\n⚠ Weekly third-party quota reached. Resets in 2h.\n", Some(2 * 3600 * 1000)),
            ("\n⚠ Weekly usage limit reached.\n", None),
        ] {
            let notice = antigravity_limit_chunk("antigravity", None, chunk).expect(chunk);
            assert_eq!(
                (notice.kind, resets_in_ms(&notice.message)),
                (LimitKind::UsageLimitExceeded, reset),
                "{chunk:?}"
            );
            assert!(!antigravity_unrecognized_limit_chunk("antigravity", None, chunk), "{chunk:?}");
            assert!(antigravity_limit_chunk("claude", None, chunk).is_none(), "only Antigravity's: {chunk:?}");
        }
        assert!(is_limit_notice("⚠ Third-party quota reached. Resets in 83h12m5s."), "not carried over as a note");
        let about_one = "\n⚠ The third-party quota reached its limit last week, so check the billing page.\n";
        assert!(antigravity_limit_chunk("antigravity", None, about_one).is_none(), "a warning about something else");
    }

    #[test]
    fn resets_in_ms_parses_compact_and_spaced_durations() {
        assert_eq!(
            resets_in_ms(
                "Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s."
            ),
            Some((3 * 3600 + 50 * 60 + 12) * 1000)
        );
        assert_eq!(
            resets_in_ms("⚠ Individual quota reached. Resets in 2h6m15s."),
            Some((2 * 3600 + 6 * 60 + 15) * 1000)
        );
        assert_eq!(
            resets_in_ms("Weekly limit  100% left  (resets in 6d 23h 22m)"),
            Some((6 * 86_400 + 23 * 3600 + 22 * 60) * 1000)
        );
        assert_eq!(resets_in_ms("Resets in 2 hours 30 minutes."), Some((2 * 3600 + 30 * 60) * 1000));
        assert_eq!(
            resets_in_ms(
                "Error 429, Message: Individual quota reached. Resets in 45m., Status: RESOURCE_EXHAUSTED, code 500"
            ),
            Some(45 * 60 * 1000)
        );
        assert_eq!(resets_in_ms("You've hit your limit · resets 3pm (Asia/Taipei)"), None);
        assert_eq!(resets_in_ms("Resets in 0s."), None);
        assert_eq!(resets_in_ms("Resets in 500ms."), None);
        assert_eq!(resets_in_ms("Resets in 999999999d."), None);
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
        assert!(prompt_result(end_turn(), "Usage Limit Reached").is_ok(), "a normal answer is not failed");
        assert!(prompt_result(refusal(), "é").is_ok(), "a text shorter than every notice is none");
    }
}
