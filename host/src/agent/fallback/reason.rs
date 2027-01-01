//! Which failures move a bot on to its next agent, read from what the agent answered over ACP: the JSON-RPC code,
//! the adapter's category (`errorKind`) or, without one, the provider's own words (`failure_words`), and the host's own
//! `Failure`. The agents retry what is worth retrying before they answer with an error, so Codync never asks the same
//! agent again in that turn. The one exception is a failure while the computer is offline, which no category tells
//! apart (Claude's adapter calls a refused connection `server_error`): the actor checks the network first (`network`),
//! and then the turn waits for it on the same chain instead (`agent::bot::fallback::went_offline`).

use codync_agent::acp::{Failure, FailureKind, RpcError, failure_words, provider_auth, signed_out};
use serde::{Deserialize, Serialize};

/// Why an agent couldn't answer, and how long it rests for it (see `rest`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    /// The plan's usage limit: it comes back when the limit resets.
    UsageLimit,
    /// No credits left, or the account is on hold.
    OutOfCredits,
    RateLimited,
    /// The provider is overloaded or failing.
    Overloaded,
    SignedOut,
    /// The provider of the bot's model refused its key or the model, on an agent that runs models of many providers
    /// (`codync_agent::acp::provider_auth`): the agent's sign-in and its other providers are fine.
    ProviderAuth,
    /// The agent couldn't be installed, didn't start, stopped answering, or exited.
    NotStarting,
    /// It said nothing for so long that the user moved the turn on (`Actor::tend_silence`).
    Silent,
    /// The agent doesn't have the step's model.
    ModelMissing,
    /// The step's model is known but the agent refused its configuration.
    OptionRefused,
    /// A fallback step lacks the mode the bot works in and any no freer than it, or won't switch to it.
    ModeMissing,
}

impl Reason {
    /// Its rest ends by time alone: a usage limit, a rate limit, an overload. A sign-in, credits or an agent that won't
    /// start need the user.
    pub fn ends_by_time(self) -> bool {
        match self {
            Self::UsageLimit | Self::RateLimited | Self::Overloaded => true,
            Self::OutOfCredits
            | Self::SignedOut
            | Self::ProviderAuth
            | Self::NotStarting
            | Self::Silent
            | Self::ModelMissing
            | Self::OptionRefused
            | Self::ModeMissing => false,
        }
    }

    /// A network failure may read as it (Claude's adapter calls a refused connection an overload; an unreachable
    /// sign-in server, signed out); the others only the agent's account explains (`went_offline`).
    pub fn may_be_network(self) -> bool {
        match self {
            Self::Overloaded | Self::SignedOut | Self::NotStarting | Self::Silent => true,
            Self::UsageLimit
            | Self::OutOfCredits
            | Self::RateLimited
            | Self::ProviderAuth
            | Self::ModelMissing
            | Self::OptionRefused
            | Self::ModeMissing => false,
        }
    }

    /// The provider said it of the account, however the agent was started. A one-shot job (`jobs`) starts its agent its
    /// own way (a read-only sandbox, which may hide the sign-in; a cheaper model), so its other failures may be its own.
    pub fn of_account(self) -> bool {
        match self {
            Self::UsageLimit | Self::OutOfCredits => true,
            Self::RateLimited
            | Self::Overloaded
            | Self::SignedOut
            | Self::ProviderAuth
            | Self::NotStarting
            | Self::Silent
            | Self::ModelMissing
            | Self::OptionRefused
            | Self::ModeMissing => false,
        }
    }

    /// Translation key for the compact switch divider.
    pub fn switch_label(self) -> &'static str {
        match self {
            Self::UsageLimit => "Usage limit",
            Self::OutOfCredits => "Out of credits",
            Self::RateLimited => "Rate limited",
            Self::Overloaded => "Overloaded",
            Self::SignedOut => "Signed out",
            Self::ProviderAuth => "Provider refused",
            Self::NotStarting => "Couldn't start",
            Self::Silent => "Can't answer",
            Self::OptionRefused => "Model option unavailable",
            Self::ModelMissing => "Model unavailable",
            Self::ModeMissing => "Mode unavailable",
        }
    }

    /// How the chat says it: "Claude Code reached its usage limit".
    pub fn phrase(self) -> &'static str {
        match self {
            Self::UsageLimit => "reached its usage limit",
            Self::OutOfCredits => "is out of credits",
            Self::RateLimited => "is rate limited",
            Self::Overloaded => "is overloaded",
            Self::SignedOut => "is signed out",
            Self::ProviderAuth => "was refused by its model's provider",
            Self::NotStarting => "couldn't start",
            Self::Silent => "said nothing for a long time",
            Self::OptionRefused => "refused a model option",
            Self::ModelMissing => "doesn't have this bot's model",
            Self::ModeMissing => "doesn't have this bot's mode",
        }
    }
}

/// How Claude's adapter words a usage limit (the Agent SDK's `USAGE_LIMIT_ERROR_PREFIXES`); it reports it as a
/// `rate_limit` or `billing_error` with this text in the message.
const USAGE_LIMIT_TEXT: [&str; 12] = [
    "You've hit your",
    "You've reached your",
    "You're out of usage credits",
    "Your org is out of usage",
    "Your seat type doesn't include usage credits",
    "Your seat type doesn't include usage",
    "Your usage allocation has been disabled by your admin",
    "Your group's usage limit is set to $0",
    "requires usage credits",
    "You're out of extra usage",
    "Your seat type doesn't include extra usage",
    "usage limit",
];

/// Whether `text` opens with a usage-limit or rate-limit notice streamed by an agent instead of a real reply
/// ("You've hit your 5-hour limit…", "Usage Limit Reached…", "⚠ Individual quota reached…"): skipped when picking a
/// failed turn's progress notes.
pub fn is_limit_notice(text: &str) -> bool {
    let trimmed = text.trim_start();
    codync_agent::acp::refusal::is_limit_notice(trimmed)
        || USAGE_LIMIT_TEXT
            .iter()
            .any(|prefix| trimmed.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix)))
}

/// When `error` itself carries a relative reset duration (`Resets in 3h50m12s.`, as Antigravity's quota notice does),
/// the timestamp `now` plus that duration; `None` when none is named.
pub fn resets_at(error: &anyhow::Error, now: i64) -> Option<i64> {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<RpcError>())
        .and_then(|rpc| codync_agent::acp::refusal::resets_in_ms(&rpc.message))
        .and_then(|ms| now.checked_add(ms))
}

/// Whether the login has credit left, only too little for what `error`'s request asked
/// (`failure_words::is_unaffordable`).
pub fn unaffordable(error: &anyhow::Error) -> bool {
    error.chain().find_map(|cause| cause.downcast_ref::<RpcError>()).is_some_and(failure_words::is_unaffordable)
}

/// Why `error` moves the bot on, or `None` when it shouldn't (a stop, a refusal, a bug in the request).
pub fn of(error: &anyhow::Error) -> Option<Reason> {
    // The user decides on its card whether the agent may trust the folder: no other agent takes over meanwhile
    // (`Actor::invite_folder_trust`). Its `Failure` is context, which the chain below doesn't find.
    if codync_agent::trust::refused(error) {
        return None;
    }
    // Context too, around what the download or the installer said.
    if error.downcast_ref::<Failure>().is_some_and(|f| f.kind == FailureKind::InstallFailed) {
        return Some(Reason::NotStarting);
    }
    for cause in error.chain() {
        if cause.is::<crate::agent::bot::WentSilent>() {
            return Some(Reason::Silent);
        }
        if let Some(f) = cause.downcast_ref::<crate::agent::bot::StartFailure>() {
            return (f.kind == crate::agent::bot::StartKind::OptionRefused).then_some(Reason::OptionRefused);
        }
        if let Some(f) = cause.downcast_ref::<Failure>() {
            return match f.kind {
                FailureKind::NotSetUp
                | FailureKind::InstallFailed
                | FailureKind::Timeout
                | FailureKind::Exited
                | FailureKind::StartRace => Some(Reason::NotStarting),
                FailureKind::NoModel => Some(Reason::ModelMissing),
                FailureKind::ModeMissing => Some(Reason::ModeMissing),
                FailureKind::FolderUntrusted => None,
            };
        }
        if let Some(r) = cause.downcast_ref::<RpcError>() {
            return of_rpc(r);
        }
    }
    None
}

/// The agent can't run until the user signs in, installs it or fixes its provider's key, so retrying won't help: the same
/// tests `analytics::turns::failure_kind` sorts into `not_installed` and `sign_in`.
pub fn needs_setup(error: &anyhow::Error) -> bool {
    if let Some(f) = error.downcast_ref::<Failure>() {
        return matches!(f.kind, FailureKind::NotSetUp);
    }
    codync_agent::acp::needs_sign_in(error) || matches!(of(error), Some(Reason::SignedOut | Reason::ProviderAuth))
}

/// An error the agent answered with that nothing explains: neither a category nor words the host reads.
pub fn unread(error: &anyhow::Error) -> Option<&RpcError> {
    let answered = error.chain().find_map(|cause| cause.downcast_ref::<RpcError>())?;
    (failure_words::is_unread(answered) && of(error).is_none() && !codync_agent::trust::refused(error))
        .then_some(answered)
}

/// Why an agent's error answer moves the bot on (see [`of`]).
pub fn of_rpc(r: &RpcError) -> Option<Reason> {
    if signed_out(r) {
        return Some(Reason::SignedOut);
    }
    let usage_text = USAGE_LIMIT_TEXT.iter().any(|t| r.message.contains(t));
    // Claude's adapter sends Claude Code's error category (`rate_limit`…); Codex's its turn's `codexErrorInfo`
    // (`usage_limit_exceeded`…), and the crate reads Vibe's exhausted allowance as the same, and `OpenCode`'s name for
    // what failed as either's; CodeBuddy its `category` (`auth`…); Copilot its own (`connection`).
    Some(match failure_words::category(r) {
        Some("usage_limit_exceeded") => Reason::UsageLimit,
        Some("rate_limit" | "billing_error" | "account_on_hold") if usage_text => Reason::UsageLimit,
        Some("billing_error" | "account_on_hold") => Reason::OutOfCredits,
        Some("rate_limit" | "rate_limit_exceeded") => Reason::RateLimited,
        Some(
            "overloaded"
            | "server_error"
            | "server_overloaded"
            | "internal_server_error"
            | "response_too_many_failed_attempts"
            | "response_stream_connection_failed"
            | "response_stream_disconnected"
            | "http_connection_failed"
            | "connection"
            | "network",
        ) => Reason::Overloaded,
        Some("model_not_found") => Reason::ModelMissing,
        Some(provider_auth::KIND | provider_auth::VARIABLE_UNSET) => Reason::ProviderAuth,
        _ if usage_text => Reason::UsageLimit,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use codync_agent::acp::AUTH_REQUIRED;

    #[test]
    fn each_reason_says_whether_the_network_the_clock_or_the_account_explains_it() {
        use Reason::*;
        let all = [
            UsageLimit,
            OutOfCredits,
            RateLimited,
            Overloaded,
            SignedOut,
            ProviderAuth,
            NotStarting,
            Silent,
            ModelMissing,
            OptionRefused,
            ModeMissing,
        ];
        let network: Vec<Reason> = all.into_iter().filter(|r| r.may_be_network()).collect();
        assert_eq!(network, [Overloaded, SignedOut, NotStarting, Silent], "an account's limit moves on even offline");
        let by_time: Vec<Reason> = all.into_iter().filter(|r| r.ends_by_time()).collect();
        assert_eq!(by_time, [UsageLimit, RateLimited, Overloaded]);
        let of_account: Vec<Reason> = all.into_iter().filter(|r| r.of_account()).collect();
        assert_eq!(of_account, [UsageLimit, OutOfCredits], "what a background job may rest an agent for");
    }

    fn rpc(code: i64, message: &str, kind: Option<&str>) -> anyhow::Error {
        RpcError { code, message: message.into(), kind: kind.map(Into::into) }.into()
    }

    #[test]
    fn claude_and_codex_usage_limits_move_on() {
        let claude =
            rpc(-32603, "Internal error: You've hit your limit · resets 3pm (Asia/Taipei)", Some("rate_limit"));
        assert_eq!(of(&claude), Some(Reason::UsageLimit));
        assert_eq!(of(&rpc(-32603, "Internal error", Some("usage_limit_exceeded"))), Some(Reason::UsageLimit));
        assert_eq!(
            of(&rpc(-32603, "Internal error: Your org is out of usage · add funds to continue", Some("billing_error"))),
            Some(Reason::UsageLimit)
        );
        assert_eq!(
            of(&rpc(-32603, "Internal error: credit balance too low", Some("billing_error"))),
            Some(Reason::OutOfCredits)
        );
    }

    #[test]
    fn transient_and_access_failures_move_on() {
        assert_eq!(of(&rpc(-32603, "Internal error: 429", Some("rate_limit"))), Some(Reason::RateLimited));
        assert_eq!(of(&rpc(-32603, "Internal error", Some("overloaded"))), Some(Reason::Overloaded));
        assert_eq!(of(&rpc(-32603, "Internal error", Some("server_overloaded"))), Some(Reason::Overloaded));
        assert_eq!(of(&rpc(-32603, "Can't reach gateway.example", Some("network"))), Some(Reason::Overloaded));
        assert_eq!(of(&rpc(AUTH_REQUIRED, "Authentication required", None)), Some(Reason::SignedOut));
        assert_eq!(of(&rpc(-32603, "Internal error", Some("model_not_found"))), Some(Reason::ModelMissing));
        let gone = Failure::error(FailureKind::Exited, "agent process exited");
        assert_eq!(of(&gone.context("prompting")), Some(Reason::NotStarting));
        let no_model = Failure::error(FailureKind::NoModel, "Couldn't select model gpt-5.5: not supported");
        assert_eq!(of(&no_model), Some(Reason::ModelMissing));
        let no_mode = Failure::error(FailureKind::ModeMissing, "OpenCode doesn't have bypassPermissions");
        assert_eq!(of(&no_mode), Some(Reason::ModeMissing));
    }

    #[tokio::test]
    async fn an_agent_that_cant_be_installed_moves_on() {
        let no_download =
            serde_json::json!({"id": "broken-agent", "name": "Broken", "version": "1.0.0", "distribution": {}});
        let error = codync_agent::registry::command(&no_download, |_| {}).await.expect_err("nothing to install");
        assert_eq!(of(&error.context("starting")), Some(Reason::NotStarting), "the next agent takes the turn");
        assert!(Reason::NotStarting.may_be_network(), "a download that failed offline waits for the network");
    }

    #[test]
    fn an_untrusted_folder_waits_for_the_user_instead_of_moving_on() {
        let refusal = rpc(-32600, "Invalid request: Workspace Trust Required: /w is not trusted.", None);
        let typed = codync_agent::trust::typed(refusal);
        assert_eq!(of(&typed), None, "no other agent takes the turn while its card asks");
        assert!(!needs_setup(&typed), "not a sign-in");
    }

    #[test]
    fn claude_code_exiting_ends_a_turn_without_moving_the_chain_on() {
        // What the Claude adapter ends its own turn with when the process exits.
        let exited = rpc(-32603, "Claude Code exited", None);
        assert_eq!(of(&exited), None, "a crash isn't a usage limit, so it isn't read as one");
    }

    #[test]
    fn only_a_missing_install_or_sign_in_needs_setup() {
        assert!(needs_setup(&Failure::error(FailureKind::NotSetUp, "Codex isn't set up")));
        assert!(needs_setup(&rpc(AUTH_REQUIRED, "Authentication required", None)));
        assert!(!needs_setup(&Failure::error(FailureKind::Exited, "agent process exited")));
        assert!(!needs_setup(&rpc(-32603, "Internal error", Some("overloaded"))));
        assert!(!needs_setup(&anyhow::anyhow!("anything else")));
    }

    #[test]
    fn a_refused_provider_key_is_not_the_agent_signed_out() {
        for unset in [vec![], vec!["GATEWAY_KEY".to_owned()]] {
            let asks = rpc(AUTH_REQUIRED, "provider authentication required", None);
            let refused = provider_auth::prompt_error(asks, "opencode", Some("gateway/glm"), |_| unset);
            assert_eq!(of(&refused), Some(Reason::ProviderAuth), "{refused}");
            assert!(needs_setup(&refused), "trying again doesn't change the key: {refused}");
        }
    }

    #[test]
    fn a_providers_words_move_the_bot_on_where_the_adapter_names_no_category() {
        for (words, reason) in [
            ("Internal error (You exceeded your current quota, please check your plan)", Reason::UsageLimit),
            ("Weekly/Monthly Limit Exhausted. Your limit will reset at 2027-01-05", Reason::UsageLimit),
            ("Insufficient Balance", Reason::OutOfCredits),
            ("Rate limit reached for requests", Reason::RateLimited),
            ("The model is overloaded. Please try again later.", Reason::Overloaded),
            ("Cannot connect to API: connect ECONNREFUSED 127.0.0.1:11434", Reason::Overloaded),
            ("Model not found: gateway/glm-9", Reason::ModelMissing),
        ] {
            assert_eq!(of(&rpc(-32603, words, None)), Some(reason), "{words}");
            assert_eq!(of(&rpc(-32603, words, Some("unknown"))), Some(reason), "a category that says nothing: {words}");
            assert_eq!(of(&rpc(-32603, words, Some("invalid_request"))), None, "one that does is believed: {words}");
        }
        for category in ["connection", "http_connection_failed", "response_stream_disconnected"] {
            assert_eq!(of(&rpc(-32603, "Internal error", Some(category))), Some(Reason::Overloaded), "{category}");
        }
    }

    #[test]
    fn words_about_a_sign_in_get_its_card_whatever_else_they_name() {
        let refused = rpc(-32603, "Authentication failed: the provider is temporarily unavailable", None);
        assert_eq!(of(&refused), None, "moved on, the turn would never ask for the sign-in");
        assert!(codync_agent::acp::needs_sign_in(&refused));
    }

    #[test]
    fn a_bad_request_or_an_uncategorized_error_stays() {
        assert_eq!(of(&rpc(-32603, "Internal error", None)), None);
        assert_eq!(of(&rpc(-32603, "Internal error", Some("invalid_request"))), None);
        assert_eq!(of(&rpc(-32602, "Invalid params", None)), None);
        assert_eq!(of(&anyhow::anyhow!("no session")), None);
    }

    #[test]
    fn a_quota_in_a_streamed_refusal_rests_the_agent_like_any_usage_limit() {
        let text = "Usage Limit Reached\nYou have reached your current quota for this period.";
        let refusal = serde_json::json!({"stopReason": "refusal"});
        let error = codync_agent::acp::refusal::prompt_result(refusal.clone(), text).expect_err("an RpcError");
        assert_eq!(of(&error), Some(Reason::UsageLimit), "it goes through the same cooldown as Claude's limit");
        let error = codync_agent::acp::refusal::prompt_result(refusal, "Too many requests").expect_err("an RpcError");
        assert_eq!(of(&error), Some(Reason::RateLimited), "a rate limit rests it only briefly");
    }

    #[test]
    fn antigravity_individual_quota_and_resets_in_are_recognized() {
        let chunk = "\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s.\n";
        assert!(is_limit_notice(chunk));
        let notice =
            codync_agent::acp::refusal::antigravity_limit_chunk("antigravity", None, chunk).expect("limit notice");
        let error =
            codync_agent::acp::refusal::end_turn_limit_result(serde_json::json!({"stopReason": "end_turn"}), notice)
                .expect_err("an RpcError");
        assert_eq!(of(&error), Some(Reason::UsageLimit));
        let now = 1_700_000_000_000_i64;
        assert_eq!(resets_at(&error, now), Some(now + (3 * 3600 + 50 * 60 + 12) * 1000));
        assert_eq!(
            resets_at(
                &rpc(-32603, "Internal error: You've hit your limit · resets 3pm (Asia/Taipei)", Some("rate_limit")),
                now
            ),
            None
        );
    }
}
