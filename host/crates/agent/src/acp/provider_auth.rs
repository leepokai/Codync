//! `OpenCode` runs models of many providers, each with a key of its own, and answers any provider's refusal (a missing or
//! wrong key, a model the key doesn't allow) with ACP's auth-required error, which names neither the provider nor its
//! words (docs/upstream-agents/opencode.md, #840). Signing in to `OpenCode` doesn't fix another provider's key, and its
//! other providers still answer: only the provider in the session's model tells. Its fork Kilo passes the provider's
//! words on as an internal error, so it needs none of this (7.8.32).

use super::opencode_failure::{missing_variables, never_asked};
use super::{AUTH_REQUIRED, INTERNAL_ERROR, RpcError, says_auth};
use crate::opencode::signed_in_to;
use crate::user_config::{opencode_provider, opencode_variables, var};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// The category of a model provider's refusal, as `RpcError.kind`: not the agent's own sign-in.
pub const KIND: &str = "provider_auth";

/// [`KIND`]'s where the agent lacks a variable that provider's settings read ([`unset_variables`]): its key, or its
/// address.
pub const VARIABLE_UNSET: &str = "provider_variable_unset";

/// The providers `OpenCode`'s own account opens (Zen and Go).
const OWN: [&str; 2] = ["opencode", "opencode-go"];

/// `OpenCode`'s ids: its own, and the one its version 2 had in the registry beside 1.x, which still runs it.
const OPENCODE: [&str; 2] = ["opencode", "opencode-v2"];

/// The settings that hold a provider's key.
const KEYS: [&str; 4] = ["apiKey", "authToken", "accessToken", "gatewayApiKey"];

/// Whether `backend` runs `model` on an account with the model's provider, not on the agent's own: what that account is
/// refused (its key, a limit, its credit) says nothing of the login's other models. The agent's default (`None`) counts
/// as one, as its provider isn't known here.
pub fn on_a_providers_account(backend: &str, model: Option<&str>) -> bool {
    OPENCODE.contains(&crate::backends::agent_id(backend))
        && model.and_then(|m| m.split_once('/')).is_none_or(|(provider, _)| !OWN.contains(&provider))
}

/// Blocking: the variables the user's settings of `model` (`provider/model`) read that are unset for an `OpenCode`
/// started with `env` in `cwd`, and that it needs there. What only a terminal's startup files set is unset, so a key
/// kept that way is missing.
pub fn unset_variables(model: &str, env: &[(String, String)], cwd: &Path) -> Vec<String> {
    let Some((provider, model)) = model.split_once('/') else { return Vec::new() };
    let is_unset = |name: &&str| var(env, name).is_none();
    let mut settings = opencode_provider(provider, env, cwd);
    if let Some(models) = settings["models"].as_object_mut() {
        models.retain(|id, _| id == model);
    }
    let own_keys: Vec<Value> = settings["settings"]
        .as_object_mut()
        .map_or_else(Vec::new, |own| KEYS.iter().filter_map(|key| own.remove(*key)).filter(|key| key != "").collect());
    let listed: Vec<&str> = settings["env"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut unset: BTreeSet<&str> = opencode_variables(&settings).into_iter().filter(is_unset).collect();
    // The key it sends is the one saved with its own sign-in, else the first of the `env` list that is set, else the
    // config's own.
    if listed.iter().all(is_unset) && !has_saved_key(provider, env) {
        if own_keys.is_empty() {
            unset.extend(listed.first());
        } else {
            unset.extend(own_keys.iter().flat_map(opencode_variables).filter(is_unset));
        }
    }
    unset.into_iter().map(str::to_owned).collect()
}

fn has_saved_key(provider: &str, env: &[(String, String)]) -> bool {
    signed_in_to(provider, env).unwrap_or_else(|error| {
        tracing::info!(error = format!("{error:#}"), "can't tell whether OpenCode saved a key of the refused provider");
        false
    })
}

/// A prompt's `error` from `backend` on `model` (`provider/model`): an auth-required answer is that provider's refusal
/// unless the provider is `OpenCode`'s own, and so are its own words about a sign-in, which stay: `OpenCode`'s Claude
/// Agent runs Claude Code, whose login only Claude Code can make. `unset`: the model's [`unset_variables`], which the
/// message names, for a provider without an address too. Any other error, agent or unknown model stays as it is.
pub fn prompt_error(
    error: anyhow::Error,
    backend: &str,
    model: Option<&str>,
    unset: impl FnOnce(&str) -> Vec<String>,
) -> anyhow::Error {
    let Some(failure) = error.downcast_ref::<RpcError>() else { return error };
    let refused = failure.kind.is_none() && failure.code == AUTH_REQUIRED;
    let says_why = failure.kind.is_none() && says_auth(&failure.message);
    if !(refused || says_why || never_asked(failure)) || !on_a_providers_account(backend, model) {
        return error;
    }
    let Some((on, (provider, model))) = model.and_then(|m| Some((m, m.split_once('/')?))) else { return error };
    let mut unset: BTreeSet<String> = unset(on).into_iter().collect();
    unset.extend(missing_variables(failure).map(str::to_owned));
    let (kind, message) = if !unset.is_empty() {
        let variables = unset.into_iter().collect::<Vec<_>>().join(", ");
        let message = format!(
            "The request to the provider {provider} failed. Its settings in OpenCode read {variables}, which agents \
             Codync starts don't have, even when your terminal does. Under “Login profiles” in Marketplace, choose \
             “Add API key” for OpenCode and import it from your login shell, then pick that login profile for this bot."
        );
        (VARIABLE_UNSET, message)
    } else if refused {
        let message = format!(
            "The provider {provider} refused the request. Its key in OpenCode is missing or wrong, or doesn't allow \
             the model {model}."
        );
        (KIND, message)
    } else if says_why {
        (KIND, failure.message.clone())
    } else {
        return error;
    };
    RpcError { code: INTERNAL_ERROR, message, kind: Some(kind.to_owned()) }.into()
}

#[cfg(test)]
mod tests {
    use super::super::{may_end_session, needs_sign_in};
    use super::*;
    use serde_json::json;

    fn refused(backend: &str, model: Option<&str>) -> anyhow::Error {
        refused_without(&[], backend, model)
    }

    /// [`refused`] where `unset` are the variables its provider's settings read and the agent lacks.
    fn refused_without(unset: &[&str], backend: &str, model: Option<&str>) -> anyhow::Error {
        let asks = RpcError { code: AUTH_REQUIRED, message: "provider authentication required".into(), kind: None };
        prompt_error(asks.into(), backend, model, |_| unset.iter().map(|&name| name.to_owned()).collect())
    }

    #[test]
    fn another_providers_refusal_names_it_and_asks_for_no_sign_in() {
        let error = refused("opencode", Some("gateway/z-ai/glm-5"));
        assert!(!needs_sign_in(&error), "signing in to the agent doesn't change the provider's key");
        assert!(!may_end_session(&error), "the session goes on");
        let text = error.to_string();
        assert!(text.contains("gateway refused") && text.contains("z-ai/glm-5"), "{text}");
    }

    /// `OpenCode`'s Claude Agent runs Claude Code: a sign-in to `OpenCode` doesn't sign that in (2.7.0).
    #[test]
    fn a_providers_own_words_about_its_sign_in_stay_and_ask_for_none_here() {
        let words = "Internal error: Claude Code is not logged in. Run `claude auth login` in a terminal.";
        let on = |model| {
            let error = RpcError { code: INTERNAL_ERROR, message: words.into(), kind: None };
            prompt_error(error.into(), "opencode", Some(model), |_| Vec::new())
        };
        let error = on("claude-agent/sonnet");
        assert!(!needs_sign_in(&error), "no sign-in card for OpenCode");
        assert_eq!(error.to_string(), words, "they say what helps");
        assert_eq!(error.downcast_ref::<RpcError>().and_then(|e| e.kind.as_deref()), Some(KIND), "the bot moves on");
        assert!(needs_sign_in(&on("opencode/big-pickle")), "a model on OpenCode's own account");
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
    fn only_opencodes_own_models_run_on_its_own_account() {
        for (backend, model, expected) in [
            ("opencode", Some("gateway/glm"), true),
            ("opencode-v2", Some("gateway/glm"), true),
            ("opencode", Some("anthropic/claude-opus-5-6"), true),
            ("opencode", None, true),
            ("opencode", Some("opencode/big-pickle"), false),
            ("opencode-v2", Some("opencode/big-pickle"), false),
            ("opencode", Some("opencode-go/deepseek-v4"), false),
            ("claude", Some("opus"), false),
            ("codex", None, false),
        ] {
            assert_eq!(on_a_providers_account(backend, model), expected, "{backend} {model:?}");
        }
    }

    #[test]
    fn any_other_error_stays() {
        let other = RpcError { code: INTERNAL_ERROR, message: "Can't reach gateway".into(), kind: None };
        let error = prompt_error(other.into(), "opencode", Some("gateway/glm"), |_| vec!["GATEWAY_KEY".to_owned()]);
        assert_eq!(error.to_string(), "Can't reach gateway");
    }

    /// `error` where the settings of `gateway` read `GATEWAY_KEY` and the agent lacks it: what its chat says, and the
    /// category.
    fn without_its_variable(error: anyhow::Error) -> (String, Option<String>) {
        let error = prompt_error(error, "opencode", Some("gateway/glm"), |_| vec!["GATEWAY_KEY".to_owned()]);
        assert!(!needs_sign_in(&error), "signing in to the agent doesn't set the variable");
        (error.to_string(), error.downcast_ref::<RpcError>().and_then(|e| e.kind.clone()))
    }

    #[test]
    fn a_refusal_without_its_providers_variable_names_it() {
        let asks = RpcError { code: AUTH_REQUIRED, message: "provider authentication required".into(), kind: None };
        let (text, kind) = without_its_variable(asks.into());
        assert!(text.contains("the provider gateway failed") && text.contains("GATEWAY_KEY"), "{text}");
        assert_eq!(kind.as_deref(), Some(VARIABLE_UNSET));
        assert!(needs_sign_in(&refused_without(&["GATEWAY_KEY"], "opencode", Some("opencode/big-pickle"))));
    }

    /// `OpenCode`'s answer, in its `words`, to a prompt it sent to no provider.
    fn never_sent(name: &str, words: &str) -> anyhow::Error {
        super::super::rpc_error(&json!({"code": INTERNAL_ERROR, "message": format!("Internal error: {words}"),
            "data": {"service": "session", "errorName": name}}))
        .into()
    }

    /// `OpenCode` 2.7.0 puts nothing where the unset variable of `"baseURL": "{env:NAME}"` stands and sends no request.
    #[test]
    fn an_address_made_of_an_unset_variable_names_it() {
        for (name, words) in [
            ("provider.no-route", "Cannot initialize gateway/glm: OpenAI-compatible providers require a baseURL"),
            ("provider.invalid-request", "Invalid request URL: /v1/chat/completions"),
        ] {
            let (text, kind) = without_its_variable(never_sent(name, words));
            assert!(text.contains("the provider gateway failed") && text.contains(" GATEWAY_KEY,"), "{text}");
            assert_eq!(kind.as_deref(), Some(VARIABLE_UNSET));
            let set = prompt_error(never_sent(name, words), "opencode", Some("gateway/glm"), |_| Vec::new());
            assert_eq!(set.to_string(), format!("Internal error: {words}"), "it says enough");
        }
    }

    /// `"baseURL": "https://${NAME}/v1"`, as the addresses it knows itself are written too.
    #[test]
    fn the_variables_opencode_names_itself_are_named() {
        for (named, variables) in [("GATEWAY_HOST is", " GATEWAY_HOST,"), ("ACCOUNT, REGION are", " ACCOUNT, REGION,")]
        {
            let words = format!("Cannot initialize gateway/glm: {named} required to resolve the provider endpoint");
            let error = never_sent("provider.no-route", &words);
            let text = prompt_error(error, "opencode", Some("gateway/glm"), |_| Vec::new()).to_string();
            assert!(text.contains("the provider gateway failed") && text.contains(variables), "{text}");
        }
    }

    /// Its address reads the variable as `${NAME}`, and its key as `{env:NAME}`.
    #[test]
    fn a_variable_missing_twice_is_named_once() {
        let words = "Cannot initialize gateway/glm: GATEWAY_KEY is required to resolve the provider endpoint";
        let (text, _) = without_its_variable(never_sent("provider.no-route", words));
        assert_eq!(text.matches("GATEWAY_KEY").count(), 1, "{text}");
    }

    /// The variables a prompt to model `glm` of `gateway` lacks where the process has `set`, on configs by their place:
    /// the user's (`user`) or a file of the project (`app`), whose bot works in a folder inside it (`app/src`).
    fn unset_in(configs: &[(&str, Value)], set: &[&str], signed_in: Option<&str>) -> Vec<String> {
        let dir = std::env::temp_dir().join(format!("codync-agent-provider-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("app/src")).expect("dir");
        for (place, config) in configs {
            let file = dir.join(if *place == "user" { "config/opencode/opencode.json" } else { place });
            std::fs::create_dir_all(file.parent().expect("a folder")).expect("dir");
            std::fs::write(file, config.to_string()).expect("write");
        }
        let saved: serde_json::Map<String, Value> =
            signed_in.into_iter().map(|id| (id.to_owned(), json!({"type": "api", "key": "sk-1"}))).collect();
        std::fs::create_dir_all(dir.join("data/opencode")).expect("dir");
        std::fs::write(dir.join("data/opencode/auth.json"), Value::Object(saved).to_string()).expect("write");
        // Empty, so the ones this computer may have set don't count.
        let mut env =
            ["OPENCODE_CONFIG", "OPENCODE_CONFIG_CONTENT"].map(|name| (name.to_owned(), String::new())).to_vec();
        for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data")] {
            env.push((name.to_owned(), dir.join(folder).to_string_lossy().into_owned()));
        }
        env.extend(set.iter().map(|&name| (name.to_owned(), "set".to_owned())));
        let unset = unset_variables("gateway/glm", &env, &dir.join("app/src"));
        std::fs::remove_dir_all(dir).expect("cleanup");
        unset
    }

    /// [`unset_in`] with `config` as the user's own, on a login without a sign-in.
    fn unset(config: &Value, set: &[&str]) -> Vec<String> {
        unset_in(&[("user", config.clone())], set, None)
    }

    const NONE: [&str; 0] = [];

    #[test]
    fn a_providers_unset_variables_are_the_ones_its_settings_read_in_either_shape() {
        let now = json!({"providers": {
            "gateway": {"settings": {"apiKey": "{env:TEST_KEY}", "baseURL": "https://{env:TEST_HOST}/v1"},
                "headers": {"x-team": "{env:TEST_TEAM}"}},
            "other": {"settings": {"apiKey": "{env:TEST_OTHER}"}},
        }});
        assert_eq!(unset(&now, &[]), ["TEST_HOST", "TEST_KEY", "TEST_TEAM"]);
        assert_eq!(unset(&now, &["TEST_KEY", "TEST_HOST", "TEST_TEAM"]), NONE);
        let before = json!({"provider": {"gateway": {"options": {"apiKey": "{env:TEST_KEY}"}}}});
        assert_eq!(unset(&before, &["TEST_HOST"]), ["TEST_KEY"]);
        let written = json!({"provider": {"gateway": {"options": {"apiKey": "sk-1"}}}});
        assert_eq!(unset(&written, &[]), NONE, "the key is in the config itself");
    }

    #[test]
    fn one_of_a_providers_listed_variables_is_enough() {
        let listed = json!({"provider": {"gateway": {"env": ["TEST_KEY", "TEST_OLD_KEY"]}}});
        assert_eq!(unset(&listed, &[]), ["TEST_KEY"]);
        assert_eq!(unset(&listed, &["TEST_OLD_KEY"]), NONE);
    }

    #[test]
    fn a_provider_with_another_key_lacks_no_variable_of_its_key() {
        let gateway = |settings: Value| json!({"provider": {"gateway": settings}});
        let written = gateway(json!({"env": ["TEST_KEY"], "options": {"apiKey": "sk-1"}}));
        assert_eq!(unset(&written, &[]), NONE, "the config's own");
        let either = gateway(json!({"env": ["TEST_KEY"], "options": {"apiKey": "{env:TEST_OWN}"}}));
        assert_eq!(unset(&either, &["TEST_KEY"]), NONE, "the listed one, which goes first");
        assert_eq!(unset(&either, &["TEST_OWN"]), NONE);
        assert_eq!(unset(&either, &[]), ["TEST_OWN"]);
        let address = gateway(json!({"env": ["TEST_KEY"], "options": {"baseURL": "{env:TEST_URL}"}}));
        let on_login = |id| unset_in(&[("user", address.clone())], &[], Some(id));
        assert_eq!(on_login("gateway"), ["TEST_URL"], "the one saved with OpenCode's sign-in");
        assert_eq!(on_login("other"), ["TEST_KEY", "TEST_URL"], "another provider's is none");
    }

    #[test]
    fn the_config_that_wins_says_what_a_provider_reads() {
        let older = |key: &str| json!({"provider": {"gateway": {"options": {"apiKey": key}}}});
        let newer = |key: &str| json!({"providers": {"gateway": {"settings": {"apiKey": key}}}});
        let user = ("user", older("{env:TEST_OLD}"));
        for project in
            ["app/opencode.json", "app/opencode.jsonc", "app/.opencode/opencode.json", "app/src/opencode.json"]
        {
            for shape in [older, newer] {
                assert_eq!(unset_in(&[user.clone(), (project, shape("sk-1"))], &[], None), NONE, "{project}");
                let read = unset_in(&[user.clone(), (project, shape("{env:TEST_KEY}"))], &[], None);
                assert_eq!(read, ["TEST_KEY"], "{project}");
            }
        }
        // Every `.opencode` folder is over every file beside one.
        let both = [("app/.opencode/opencode.json", older("sk-1")), ("app/src/opencode.json", newer("{env:TEST_KEY}"))];
        assert_eq!(unset_in(&both, &[], None), NONE);
    }

    #[test]
    fn what_only_another_model_reads_is_not_missing() {
        let model = |name: &str| json!({"options": {"baseURL": format!("{{env:{name}}}")}});
        let models = json!({"glm": model("TEST_GLM"), "mini": model("TEST_MINI")});
        assert_eq!(unset(&json!({"provider": {"gateway": {"models": models}}}), &[]), ["TEST_GLM"]);
    }
}
