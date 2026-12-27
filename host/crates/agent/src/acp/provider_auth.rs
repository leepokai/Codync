//! `OpenCode` runs models of many providers, each with a key of its own, and answers any provider's refusal (a missing or
//! wrong key, a model the key doesn't allow) with ACP's auth-required error, which names neither the provider nor its
//! words (docs/upstream-agents/opencode.md, #840). Signing in to `OpenCode` doesn't fix another provider's key, and its
//! other providers still answer: only the provider in the session's model tells. Its fork Kilo passes the provider's
//! words on as an internal error, so it needs none of this (7.8.32).

use super::{AUTH_REQUIRED, INTERNAL_ERROR, RpcError};

/// The category of a model provider's refusal, as `RpcError.kind`: not the agent's own sign-in.
pub const KIND: &str = "provider_auth";

/// The providers `OpenCode`'s own account opens (Zen and Go).
const OWN: [&str; 2] = ["opencode", "opencode-go"];

/// A prompt's `error` from `backend` on `model` (`provider/model`): an auth-required answer is that provider's refusal
/// unless the provider is `OpenCode`'s own. Any other error, agent or unknown model stays as it is.
pub fn prompt_error(error: anyhow::Error, backend: &str, model: Option<&str>) -> anyhow::Error {
    let asks = error.downcast_ref::<RpcError>().is_some_and(|r| r.code == AUTH_REQUIRED && r.kind.is_none());
    let Some((provider, model)) = model.and_then(|m| m.split_once('/')) else { return error };
    if !asks || crate::backends::agent_id(backend) != "opencode" || OWN.contains(&provider) {
        return error;
    }
    let message = format!(
        "The provider {provider} refused the request. Its key in OpenCode is missing or wrong, or doesn't allow the \
         model {model}."
    );
    RpcError { code: INTERNAL_ERROR, message, kind: Some(KIND.to_owned()) }.into()
}

#[cfg(test)]
mod tests {
    use super::super::{may_end_session, needs_sign_in};
    use super::*;

    fn refused(backend: &str, model: Option<&str>) -> anyhow::Error {
        let asks = RpcError { code: AUTH_REQUIRED, message: "provider authentication required".into(), kind: None };
        prompt_error(asks.into(), backend, model)
    }

    #[test]
    fn another_providers_refusal_names_it_and_asks_for_no_sign_in() {
        let error = refused("opencode", Some("gateway/z-ai/glm-5"));
        assert!(!needs_sign_in(&error), "signing in to the agent doesn't change the provider's key");
        assert!(!may_end_session(&error), "the session goes on");
        let text = error.to_string();
        assert!(text.contains("gateway refused") && text.contains("z-ai/glm-5"), "{text}");
    }

    #[test]
    fn the_agents_own_account_still_asks_to_sign_in() {
        for (backend, model) in [
            ("opencode", Some("opencode/big-pickle")),
            ("opencode", Some("opencode-go/deepseek-v4")),
            ("opencode", None),
            ("claude", Some("gateway/opus")),
        ] {
            assert!(needs_sign_in(&refused(backend, model)), "{backend} {model:?}");
        }
    }

    #[test]
    fn any_other_error_stays() {
        let other = RpcError { code: INTERNAL_ERROR, message: "Can't reach gateway".into(), kind: None };
        let error = prompt_error(other.into(), "opencode", Some("gateway/glm"));
        assert_eq!(error.to_string(), "Can't reach gateway");
    }
}
